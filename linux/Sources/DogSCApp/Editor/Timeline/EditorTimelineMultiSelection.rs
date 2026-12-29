//! Clip indices are valid for one project revision. The workspace drops this
//! state whenever a different draft is installed, including undo and redo.
use super::{Lane, Project, Result, Tab, ROWS};
use std::{collections::BTreeSet, sync::Arc};

type Item = (Tab, usize);

#[derive(Clone, Default, PartialEq)]
pub(crate) struct MultiSelection {
    // Keep each lane ordered and independent. A noncontiguous range must
    // never absorb intervening clips from another row.
    rows: [BTreeSet<usize>; ROWS.len()],
    anchor: Option<Item>,
    pub(crate) focus: Option<Item>,
}

fn row(tab: Tab) -> usize {
    ROWS.iter().position(|r| r.0 == tab).expect("clip lane")
}

pub(crate) fn timings(p: &Project, lane: Tab) -> Vec<(f64, f64)> {
    macro_rules! ranges {
        ($items:expr) => {
            $items.iter().map(|c| (c.start, c.end)).collect()
        };
    }
    match lane {
        Tab::Clip => {
            let mut end = 0.;
            p.segments
                .iter()
                .map(|s| {
                    let start = end;
                    end += s.length();
                    (start, end)
                })
                .collect()
        }
        Tab::Subtitle => ranges!(p.cues),
        Tab::Keyboard => ranges!(p.keyboard_clips()),
        Tab::Zoom => ranges!(p.zooms),
        Tab::Motion => ranges!(p.screen_motions),
        Tab::Mask => ranges!(p.masks),
        Tab::Sticker => ranges!(p.stickers),
        Tab::Video => ranges!(p.video_clips),
        Tab::Sound => ranges!(p.audio_clips),
        Tab::Style => Vec::new(),
    }
}

impl MultiSelection {
    pub(crate) fn single(item: Item) -> Self {
        let mut out = Self::default();
        out.add(item);
        out.anchor = Some(item);
        out
    }

    pub(crate) fn len(&self) -> usize {
        self.rows.iter().map(BTreeSet::len).sum()
    }

    pub(crate) fn on(&self, tab: Tab) -> &BTreeSet<usize> {
        &self.rows[row(tab)]
    }

    pub(crate) fn contains(&self, (tab, i): Item) -> bool {
        tab != Tab::Style && self.on(tab).contains(&i)
    }

    pub(crate) fn add(&mut self, item: Item) {
        self.rows[row(item.0)].insert(item.1);
        self.focus = Some(item);
    }

    pub(crate) fn refocus(&mut self, preferred: Option<Item>) {
        self.focus = preferred
            .filter(|&item| self.contains(item))
            .or_else(|| self.first());
        self.anchor = self.focus;
    }

    fn first(&self) -> Option<Item> {
        self.on(Tab::Clip)
            .first()
            .map(|&i| (Tab::Clip, i))
            .or_else(|| {
                ROWS.iter()
                    .find_map(|&(tab, _, _)| self.on(tab).first().map(|&i| (tab, i)))
            })
    }

    pub(crate) fn pick(&mut self, p: &Project, target: Item, shift: bool, ctrl: bool) {
        let lane = target.0;
        let anchor = self
            .anchor
            .filter(|&a| a.0 == lane && self.contains(a))
            .or_else(|| self.focus.filter(|f| f.0 == lane))
            .or_else(|| self.on(lane).first().map(|&i| (lane, i)));
        if let Some(anchor) = anchor.filter(|_| shift) {
            let times = timings(p, lane);
            let mut ordered: Vec<_> = (0..times.len()).collect();
            ordered.sort_by(|&a, &b| times[a].0.total_cmp(&times[b].0));
            let index = |i| ordered.iter().position(|&x| x == i);
            if let (Some(a), Some(b)) = (index(anchor.1), index(target.1)) {
                if !ctrl {
                    *self = Self::default();
                }
                self.rows[row(lane)].extend(ordered[a.min(b)..=a.max(b)].iter().copied());
                self.anchor = Some(anchor);
                self.focus = Some(target);
                return;
            }
        }
        if !ctrl && !shift {
            *self = Self::single(target);
        } else if ctrl && self.rows[row(lane)].remove(&target.1) {
            if self.focus == Some(target) {
                self.focus = self.first();
            }
            self.anchor = self.focus;
        } else {
            self.add(target);
            self.anchor = Some(target);
        }
    }

    pub(crate) fn all(p: &Project, rows: &[Lane], locks: &[Tab]) -> Self {
        let mut out = Self::default();
        for lane in rows
            .iter()
            .map(|r| r.tab)
            // Key hints already follow their primary recording during group edits.
            .filter(|lane| *lane != Tab::Keyboard && !locks.contains(lane))
        {
            out.rows[row(lane)].extend(0..timings(p, lane).len());
        }
        out.focus = out.first();
        out.anchor = out.focus;
        out
    }

    pub(crate) fn locked(&self, locks: &[Tab]) -> bool {
        locks
            .iter()
            .any(|&t| t != Tab::Style && !self.on(t).is_empty())
    }

    pub(crate) fn can_delete(&self, p: &Project, locks: &[Tab]) -> bool {
        !self.locked(locks)
            && (self.len() > self.on(Tab::Clip).len()
                || (!self.on(Tab::Clip).is_empty() && p.segments.len() > 1))
    }

    /// Edit only the workspace draft, once. Drop selected overlays before
    /// remapping surviving clips, markers and audio to the new timebase.
    pub(crate) fn remove(&self, p: &mut Project, locks: &[Tab]) -> Result<Option<f64>> {
        if self.locked(locks) {
            return Err("所选片段包含已锁定的轨道，请先解锁。".into());
        }
        if !self.can_delete(p, locks) {
            return Err(if self.len() == 0 {
                "请先选择片段。"
            } else {
                "不能删除最后一段视频。"
            }
            .into());
        }
        for (tab, _, _) in ROWS {
            if self
                .on(tab)
                .last()
                .is_some_and(|&i| i >= timings(p, tab).len())
            {
                return Err("所选片段已变化，请重新选择。".into());
            }
        }
        macro_rules! remove {
            ($field:ident, $tab:ident) => {{
                let set = self.on(Tab::$tab);
                if !set.is_empty() {
                    let mut i = 0;
                    p.$field.retain(|_| {
                        let keep = !set.contains(&i);
                        i += 1;
                        keep
                    });
                }
            }};
        }
        remove!(cues, Subtitle);
        remove!(zooms, Zoom);
        remove!(screen_motions, Motion);
        remove!(masks, Mask);
        remove!(stickers, Sticker);
        remove!(audio_clips, Sound);
        remove!(video_clips, Video);
        for &i in self.on(Tab::Keyboard).iter().rev() {
            p.edit_keyboard(i, false, false, true)?;
        }
        let primary = self.on(Tab::Clip);
        if let Some(&first) = primary.first().filter(|_| p.segments.len() > 1) {
            let at = p.segments[..first].iter().map(|s| s.length()).sum();
            let all = primary.len() == p.segments.len();
            let order = p
                .segments
                .iter()
                .cloned()
                .enumerate()
                .filter(|(i, _)| !primary.contains(i) || all && i + 1 == p.segments.len())
                .collect();
            p.rebuild(order);
            return Ok(Some(at));
        }
        Ok(None)
    }
}

pub(crate) struct Marquee {
    targets: Vec<(Item, f64, f64, f64, f64)>,
    base: MultiSelection,
    pub(crate) selection: Arc<MultiSelection>,
    pub(crate) rect: (f64, f64, f64, f64),
}

impl Marquee {
    pub(crate) fn new(p: &Project, rows: &[Lane], locks: &[Tab], base: MultiSelection) -> Self {
        let mut targets = Vec::new();
        for row in rows
            .iter()
            .filter(|r| r.tab != Tab::Keyboard && !locks.contains(&r.tab))
        {
            for (i, (a, b)) in timings(p, row.tab).into_iter().enumerate() {
                targets.push((
                    (row.tab, i),
                    a,
                    b,
                    row.top + 3.5,
                    row.top + row.height - 3.5,
                ));
            }
        }
        Self {
            targets,
            base,
            selection: Arc::default(),
            rect: (0., 0., 0., 0.),
        }
    }

    // Horizontal coordinates are output seconds, vertical coordinates refer
    // to the scrolled document. Intersect clips, not just their centres.
    pub(crate) fn update(&mut self, from: (f64, f64), to: (f64, f64)) {
        let (a, b) = (from.0.min(to.0), from.0.max(to.0));
        let (y, z) = (from.1.min(to.1), from.1.max(to.1));
        self.rect = (a, y, b, z);
        let mut next = self.base.clone();
        for &(item, start, end, top, bottom) in &self.targets {
            if start < b.max(a + 1e-9) && end > a && top < z.max(y + 1.) && bottom > y {
                next.add(item);
            }
        }
        next.focus = next.first();
        next.anchor = next.focus;
        if next != *self.selection {
            self.selection = Arc::new(next);
        }
    }
}
