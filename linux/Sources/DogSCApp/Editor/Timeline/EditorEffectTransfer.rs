//! GPUI's local clipboard owns the media references that were current on
//! Copy. A later undo may remove a source from the open project.
use super::*;
use crate::editor::timeline::selection::timings;
use crate::project::{Segment, Source};

#[derive(Clone)]
pub(super) enum Clipboard {
    Single(Box<Selection>),
    Group(Arc<CopiedGroup>),
}

impl Clipboard {
    pub(super) fn single(&self) -> Option<&Selection> {
        match self {
            Self::Single(item) => Some(item),
            Self::Group(_) => None,
        }
    }
}

struct Run {
    start: f64,
    clips: Vec<Segment>,
}

struct Timed {
    start: f64,
    end: f64,
    lane: Track,
    item: Selection,
}

pub(super) struct CopiedGroup {
    sources: Vec<Source>,
    runs: Vec<Run>,
    timed: Vec<Timed>,
    first: f64,
    pub(super) end: f64,
}

const ROOM: &str = "片尾剩余时长不足，请在更早的位置粘贴完整片段。";
const STALE: &str = "所选片段已变化，请重新选择。";
const EPS: f64 = 1e-6;

/// Attribute paste accepts one source and any number of compatible targets.
/// Check locks before a title renderer could create a replacement asset.
pub(super) fn attributes(
    p: &mut Project,
    item: &Selection,
    selection: &MultiSelection,
    locks: &[Track],
) -> EditResult<()> {
    let lane = match item {
        Selection::Clip(_) => Track::Clip,
        Selection::Audio(_) => Track::Sound,
        Selection::Mask(_) => Track::Mask,
        Selection::Motion(_) => Track::Motion,
        Selection::Video(_) => Track::Video,
        Selection::Sticker(_) => Track::Sticker,
        Selection::Subtitle(_) => Track::Subtitle,
        Selection::Zoom(_) => Track::Zoom,
    };
    if locks.contains(&lane) {
        return Err("请先解锁目标轨道。".into());
    }
    if selection.on(lane).is_empty() {
        return Err("请选择与复制来源同类型的片段。".into());
    }
    for &i in selection.on(lane) {
        item.transfer(p, lane, i)?;
    }
    Ok(())
}

impl CopiedGroup {
    pub(super) fn capture(p: &Project, group: &MultiSelection) -> EditResult<Self> {
        let mut snapshot = Self {
            sources: Vec::new(),
            runs: Vec::new(),
            timed: Vec::new(),
            first: f64::INFINITY,
            end: 0.,
        };
        let primary = group.on(Track::Clip);
        let packed = primary.len() == group.len();
        let mut previous = None;
        let mut sources = std::collections::BTreeMap::new();
        for (i, (start, end)) in timings(p, Track::Clip).into_iter().enumerate() {
            if !primary.contains(&i) {
                continue;
            }
            if previous.is_none() || !packed && previous != i.checked_sub(1) {
                snapshot.runs.push(Run {
                    start,
                    clips: Vec::new(),
                });
            }
            previous = Some(i);
            // Clone the complete occurrence, including crop, playback rate
            // and per-clip audio overrides, independently of the source.
            let mut clip = p.segments[i].clone();
            let source = p.sources.get(clip.source).ok_or(STALE)?;
            clip.source = *sources.entry(clip.source).or_insert_with(|| {
                snapshot.sources.push(source.clone());
                snapshot.sources.len() - 1
            });
            snapshot.runs.last_mut().ok_or(STALE)?.clips.push(clip);
            snapshot.first = snapshot.first.min(start);
            snapshot.end = snapshot.end.max(end);
        }
        for (lane, _, _) in ROWS {
            let set = group.on(lane);
            if lane == Track::Clip || set.is_empty() {
                continue;
            }
            let ranges = timings(p, lane);
            let mut selected = Vec::with_capacity(set.len());
            for &i in set {
                let &(start, end) = ranges.get(i).ok_or(STALE)?;
                snapshot.first = snapshot.first.min(start);
                snapshot.end = snapshot.end.max(end);
                selected.push(Timed {
                    start,
                    end,
                    lane,
                    item: Selection::capture(p, lane, Some(i), 0),
                });
            }
            // Preserve z-order on visual tracks. Other tracks insert by time,
            // so ascending placement also keeps earlier returned IDs valid.
            if !matches!(lane, Track::Video | Track::Sticker) {
                selected.sort_by(|a, b| a.start.total_cmp(&b.start));
            }
            snapshot.timed.extend(selected);
        }
        let count = snapshot
            .runs
            .iter()
            .map(|run| run.clips.len())
            .sum::<usize>()
            + snapshot.timed.len();
        if count == 0 || count != group.len() {
            return Err(STALE.into());
        }
        Ok(snapshot)
    }

    /// Runs are inserted in display order. The target is a workspace draft,
    /// committed only after the entire operation and lock checks succeed.
    pub(super) fn place(
        &self,
        p: &mut Project,
        mut start: f64,
    ) -> EditResult<(MultiSelection, f64)> {
        if !start.is_finite() || start < 0. || start > p.duration() + EPS {
            return Err(ROOM.into());
        }
        let mut pasted = MultiSelection::default();
        let mut source_ids = Vec::new();
        for src in &self.sources {
            let id = p
                .sources
                .iter()
                .position(|s| s.video == src.video && s.inserted == src.inserted)
                .unwrap_or_else(|| {
                    p.sources.push(src.clone());
                    p.sources.len() - 1
                });
            source_ids.push(id);
        }
        for (run_number, run) in self.runs.iter().enumerate() {
            let offset = run.start - self.first;
            let proposed = start + offset;
            let (slot, time) = insertion_slot(p, proposed)?;
            if run_number == 0 {
                start = time - offset;
            }
            let duration: f64 = run.clips.iter().map(|s| s.length()).sum();
            let mut markers = std::mem::take(&mut p.markers);
            for m in &mut markers {
                if m.time >= time {
                    m.time += duration;
                }
            }
            // Append temporarily so rebuild can use the old time map for
            // every destination clip, splitting linked tracks at the seam.
            for mut clip in run.clips.iter().cloned() {
                clip.source = source_ids[clip.source];
                p.segments.push(clip);
            }
            let mut order: Vec<_> = p.segments.iter().cloned().enumerate().collect();
            order[slot..].rotate_right(run.clips.len());
            p.rebuild(order);
            p.markers = markers;
            p.refresh_markers();
            for i in slot..slot + run.clips.len() {
                pasted.add((Track::Clip, i));
            }
        }
        let duration = p.duration();
        for timed in &self.timed {
            let at = start + (timed.start - self.first);
            let end = at + (timed.end - timed.start);
            if at < -EPS || end > duration + EPS {
                return Err(ROOM.into());
            }
            if matches!(timed.lane, Track::Subtitle | Track::Zoom | Track::Motion)
                && timings(p, timed.lane)
                    .into_iter()
                    .any(|(x, y)| x < end - EPS && y > at + EPS)
            {
                return Err("粘贴位置已有同轨片段，请选择足够长的空白处。".into());
            }
            let item = timed.item.clone().insert(p, at.max(0.))?;
            pasted.add(item);
        }
        pasted.refocus(None);
        Ok((pasted, start.max(0.)))
    }
}

fn insertion_slot(p: &mut Project, at: f64) -> EditResult<(usize, f64)> {
    if at > p.duration() + EPS {
        return Err(ROOM.into());
    }
    let i = p.locate(at).0;
    let left = main::start_of(p, i);
    let right = left + p.segments[i].length();
    if at - left < 1. / 60. {
        return Ok((i, left));
    }
    if right - at < 1. / 60. {
        return Ok((i + 1, right));
    }
    p.split(at)?;
    Ok((i + 1, at))
}

impl Workspace {
    pub(super) fn place_group(&mut self, group: &CopiedGroup, at: f64) {
        let mut placed = None;
        if self.edit(|draft| {
            placed = Some(group.place(draft, at)?);
            Ok(())
        }) {
            if let Some((selection, at)) = placed {
                self.publish_selection(Arc::new(selection), Some(at));
            }
        }
    }

    pub(super) fn transfer_group(&mut self, cmd: actions::Command, target: Option<usize>) -> bool {
        use actions::Command::*;
        let Some(group) = self
            .timeline
            .multiple
            .clone()
            .filter(|s| s.len() > 1 && target.is_none_or(|i| s.contains((Track::Clip, i))))
        else {
            return false;
        };
        let copied = match CopiedGroup::capture(&self.project, &group) {
            Ok(value) => value,
            Err(e) => {
                self.status = e;
                return true;
            }
        };
        if matches!(cmd, Duplicate) {
            self.place_group(&copied, copied.end);
            return true;
        }
        if matches!(cmd, Cut) && !self.cut_items(&group) {
            return true;
        }
        self.timeline.clipboard = Some(Clipboard::Group(Arc::new(copied)));
        let name = if matches!(cmd, Cut) {
            "剪切"
        } else {
            "复制"
        };
        self.status = format!(
            "已{name} {} 个片段 · {} 粘贴",
            group.len(),
            bindings::label("paste")
        );
        true
    }

    /// Publish the clipboard only after the locked-track checks and saving
    /// the draft succeed. Unlike Delete, Cut may not silently leave one item.
    pub(super) fn cut_items(&mut self, group: &MultiSelection) -> bool {
        if group.on(Track::Clip).len() >= self.project.segments.len() {
            self.status = "无法剪切全部主轨片段，请保留至少一个。".into();
            return false;
        }
        let locks = self.timeline.locks.clone();
        if !self.edit(|p| group.remove(p, &locks).map(|_| ())) {
            return false;
        }
        self.tab(
            if group.on(Track::Clip).is_empty() {
                self.active
            } else {
                Tab::Clip
            },
            None,
        );
        true
    }
}
