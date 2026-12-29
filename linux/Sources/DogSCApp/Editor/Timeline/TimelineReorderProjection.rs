//! A drag is always measured against the pre-press timeline. The committed
//! project and its undo stack stay untouched until the pointer is released.
use super::*;
use crate::editor::timeline::selection::timings;

#[derive(Clone, PartialEq)]
pub(super) enum Movement {
    Order(Vec<usize>),
    Offset(f64),
}

pub(super) struct Projection {
    pub(super) movement: Movement,
    pub(super) project: Project,
    pub(super) selected: Arc<MultiSelection>,
    at: f64,
}

impl Movement {
    pub(super) fn resolve(p: &Project, selected: &MultiSelection, drag: Drag) -> Option<Self> {
        if !drag.delta.is_finite() || !selected.contains((drag.tab, drag.index)) {
            return None;
        }
        if drag.tab == Track::Clip {
            // Move a disjoint selection as one block. Use fixed neighbour
            // midpoints, not the moving filmstrip's freshly projected seams.
            let spans = timings(p, Track::Clip);
            let group = selected.on(Track::Clip);
            let first = *group.first()?;
            let last = *group.last()?;
            if last >= spans.len() {
                return None;
            }
            let edge = if drag.delta < 0. {
                spans[first].0
            } else {
                spans[last].1
            } + drag.delta;
            let mut order: Vec<_> = (0..spans.len()).filter(|i| !group.contains(i)).collect();
            let slot = order.partition_point(|&i| (spans[i].0 + spans[i].1) * 0.5 < edge);
            order.splice(slot..slot, group.iter().copied());
            return order
                .iter()
                .copied()
                .ne(0..spans.len())
                .then_some(Self::Order(order));
        }
        // Timed items keep their mutual spacing. Any end stop or exclusive
        // neighbour constrains the whole group, including other lanes.
        let duration = p.duration();
        let (mut lo, mut hi) = (-duration, duration);
        for (lane, _, _) in ROWS {
            let set = selected.on(lane);
            if lane == Track::Clip || set.is_empty() {
                continue;
            }
            let spans = timings(p, lane);
            for &i in set {
                let &(a, b) = spans.get(i)?;
                lo = lo.max(-a);
                hi = hi.min((duration - b).max(0.));
            }
            if matches!(lane, Track::Subtitle | Track::Zoom | Track::Motion) {
                let mut order: Vec<_> = (0..spans.len()).collect();
                order.sort_by(|&i, &j| spans[i].0.total_cmp(&spans[j].0));
                for pair in order.windows(2) {
                    let (i, j) = (pair[0], pair[1]);
                    let gap = (spans[j].0 - spans[i].1).max(0.);
                    match (set.contains(&i), set.contains(&j)) {
                        (true, false) => hi = hi.min(gap),
                        (false, true) => lo = lo.max(-gap),
                        _ => {}
                    }
                }
            }
        }
        let delta = drag.delta.clamp(lo, hi);
        (delta.abs() > 1e-8).then_some(Self::Offset(delta))
    }

    pub(super) fn project(self, p: &Project, group: &MultiSelection, drag: Drag) -> Projection {
        let mut draft = p.clone();
        let mut selected;
        let at = match &self {
            Self::Order(order) => {
                let starts = timings(p, Track::Clip);
                let mut spans: Vec<(f64, f64)> = Vec::new();
                let mut grab = 0;
                selected = MultiSelection::default();
                for (to, &i) in order.iter().enumerate() {
                    if group.contains((Track::Clip, i)) {
                        selected.add((Track::Clip, to));
                    }
                    if i == drag.index {
                        grab = to;
                    }
                    let (a, b) = starts[i];
                    if let Some(prev) = spans.last_mut().filter(|s| (s.1 - a).abs() < 1e-6) {
                        prev.1 = b;
                    } else {
                        spans.push((a, b));
                    }
                }
                draft.rebuild(order.iter().map(|&i| (i, p.segments[i].clone())).collect());
                // Rebuild intersects each source span with each attached item
                // in order. Re-select every retained fragment of selected rows.
                for (lane, _, _) in ROWS {
                    if lane == Track::Clip || group.on(lane).is_empty() {
                        continue;
                    }
                    let times = timings(p, lane);
                    let mut next = 0;
                    for &(a, b) in &spans {
                        for (i, &(x, y)) in times.iter().enumerate() {
                            if b.min(y) - a.max(x) > 1e-6 {
                                if group.contains((lane, i)) {
                                    selected.add((lane, next));
                                }
                                next += 1;
                            }
                        }
                    }
                }
                selected.refocus(Some((Track::Clip, grab)));
                main::start_of(&draft, grab) + (drag.press_time - drag.start)
            }
            Self::Offset(delta) => {
                selected = group.clone();
                macro_rules! slide {
                    ($field:ident,$lane:ident) => {
                        for &i in group.on(Track::$lane) {
                            let clip = &mut draft.$field[i];
                            clip.start = (clip.start + delta).max(0.);
                            clip.end += delta;
                        }
                    };
                }
                slide!(cues, Subtitle);
                slide!(zooms, Zoom);
                slide!(screen_motions, Motion);
                slide!(video_clips, Video);
                slide!(masks, Mask);
                slide!(stickers, Sticker);
                slide!(audio_clips, Sound);
                selected.refocus(Some((drag.tab, drag.index)));
                drag.press_time + delta
            }
        };
        Projection {
            movement: self,
            project: draft,
            selected: Arc::new(selected),
            at,
        }
    }
}

impl Workspace {
    pub(super) fn update_group(&mut self, mut drag: Drag, x: f64) {
        let t = &mut self.timeline;
        drag.delta = t.drag_delta(&self.project, drag, x, self.position);
        let Some(group) = &t.multiple else { return };
        if group.locked(&t.locks) {
            self.status = "所选片段包含锁定轨道，请先解锁。".into();
            t.magnet.validate(&[]);
            t.projection = None;
            return;
        }
        let Some(movement) = Movement::resolve(&self.project, group, drag)
            .filter(|_| drag.delta.abs() * t.scale(&self.project) >= 3.)
        else {
            t.magnet.validate(&[]);
            t.projection = None;
            self.status.clear();
            return;
        };
        if let Movement::Offset(delta) = movement {
            t.magnet.validate(&[drag.start + delta, drag.end + delta]);
        }
        if t.projection
            .as_ref()
            .is_some_and(|preview| preview.movement == movement)
        {
            return;
        }
        let preview = movement.project(&self.project, group, drag);
        if let Err(message) = t.check_tracks(&self.project, &preview.project) {
            self.status = message;
            t.magnet.validate(&[]);
            t.projection = None;
            return;
        }
        self.status = format!("移动所选片段至 {} · Esc 取消", clock(preview.at));
        t.projection = Some(preview);
    }

    pub(super) fn commit_group(&mut self) {
        let Some(preview) = self.timeline.projection.take() else {
            return;
        };
        if self.edit(|p| {
            *p = preview.project;
            Ok(())
        }) {
            self.publish_selection(preview.selected, Some(preview.at));
        }
    }
}
