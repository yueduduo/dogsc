//! Ruler bands are painted after clip faces, so scrolling never lets an
//! overlapping thumbnail cover a selection. Keep gaps in disjoint picks.
use super::{
    fill, selection::timings, Action, Context, Tab, TimelinePaint, ACCENT, ROWS, RULER_HEIGHT,
};

pub(super) fn band(range: (f64, f64), ratio: f64, offset: f64, width: f64) -> Option<(f64, f64)> {
    let left = (range.0 * ratio - offset).max(0.);
    let right = (range.1 * ratio - offset).min(width);
    (right > left).then(|| (left, (right - left).max(2.)))
}

impl TimelinePaint<'_> {
    pub(super) fn picked(&self, tab: Tab, index: usize) -> bool {
        if let Some(group) = self.multiple {
            return group.contains((tab, index));
        }
        self.active == tab
            && if tab == Tab::Clip {
                self.project.locate(self.position).0 == index
            } else {
                self.selected == Some(index)
            }
    }

    pub(super) fn ruler_selection(&self, cr: &Context, ratio: f64, offset: f64) {
        for (lane, _, _) in ROWS {
            if self
                .multiple
                .map_or(self.active != lane, |s| s.on(lane).is_empty())
            {
                continue;
            }
            let drag = self.timeline_drag.filter(|d| {
                d.tab == lane && d.action != Action::Marker && d.delta.abs() * ratio >= 3.
            });
            let paint = |index: usize, range: (f64, f64)| {
                let visible = if let Some(d) = drag.filter(|d| d.index == index) {
                    d.range(self.project.duration())
                } else {
                    range
                };
                if let Some((x, w)) = band(visible, ratio, offset, self.width) {
                    fill(cr, (x, RULER_HEIGHT - 2.5, w, 2.5), ACCENT, 1.25);
                }
            };
            let ranges = timings(self.project, lane);
            if let Some(group) = self.multiple {
                for &i in group.on(lane) {
                    if let Some(&span) = ranges.get(i) {
                        paint(i, span);
                    }
                }
            } else {
                let i = if lane == Tab::Clip {
                    Some(self.project.locate(self.position).0)
                } else {
                    self.selected
                };
                if let Some((index, &span)) = i.and_then(|i| ranges.get(i).map(|r| (i, r))) {
                    paint(index, span);
                }
            }
        }
    }
}
