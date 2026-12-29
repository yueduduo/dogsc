//! One magnet per pointer gesture. The source of the moving clip is never
//! a destination, and only edges reached by the constrained edit light up.
use super::*;
use crate::editor::timeline::selection::timings;

#[derive(Default)]
pub(super) struct Magnet {
    targets: Option<Vec<f64>>,
    suppressed: Vec<f64>,
    held: Option<(f64, f64)>,
}

impl Magnet {
    pub(super) fn target(&self) -> Option<f64> {
        self.held.map(|pair| pair.0)
    }

    pub(super) fn validate(&mut self, edges: &[f64]) {
        if self
            .target()
            .is_some_and(|t| !edges.iter().any(|e| (e - t).abs() < 1e-4))
        {
            self.held = None;
        }
    }

    pub(super) fn resolve(
        &mut self,
        proposed: f64,
        offsets: &[f64],
        initial: Option<f64>,
        scale: f64,
        bypass: bool,
        targets: impl FnOnce() -> Vec<f64>,
    ) -> f64 {
        if !proposed.is_finite() || scale <= 0. {
            return proposed;
        }
        let capture = 7. / scale;
        let escape = 14. / scale;
        let points = self.targets.get_or_insert_with(|| {
            let mut v = targets();
            v.retain(|t| t.is_finite());
            v.sort_by(f64::total_cmp);
            v.dedup();
            if let Some(origin) = initial {
                self.suppressed = v
                    .iter()
                    .copied()
                    .filter(|&t| offsets.iter().any(|d| (origin + d - t).abs() < 1e-5))
                    .collect();
            }
            v
        });
        self.suppressed
            .retain(|t| offsets.iter().any(|o| (proposed + o - t).abs() <= escape));
        if bypass {
            self.held = None;
            return proposed;
        }
        let mut best: Option<(f64, f64, f64)> = None;
        for &offset in offsets {
            let x = proposed + offset;
            let first = points.partition_point(|&v| v < x - capture);
            for &point in points[first..].iter().take_while(|&&v| v <= x + capture) {
                let distance = (point - x).abs();
                if self.suppressed.contains(&point) || best.is_some_and(|b| distance >= b.0) {
                    continue;
                }
                if let Some(origin) = initial {
                    let relative = point - origin - offset;
                    if relative.abs() <= capture
                        && relative.abs() > 1e-5
                        && relative * (proposed - origin) <= 0.
                    {
                        continue;
                    }
                }
                best = Some((distance, point, offset));
            }
        }
        if let Some((held, offset)) = self.held.filter(|p| offsets.contains(&p.1)) {
            let distance = (proposed + offset - held).abs();
            if distance <= escape
                && !best.is_some_and(|b| {
                    b.0 < distance && (b.0 < 0.5 / scale || b.0 + 2. / scale < distance)
                })
            {
                return held - offset;
            }
        }
        self.held = best.map(|(_, point, offset)| (point, offset));
        self.held.map_or(proposed, |(point, offset)| point - offset)
    }
}

impl TimelineState {
    /// For a moving interval the magnet probes both ends. The returned
    /// value is always the proposed leading edge in output seconds.
    pub(super) fn magnetic(
        &mut self,
        p: &Project,
        proposed: f64,
        offsets: &[f64],
        initial: Option<f64>,
        playhead: Option<f64>,
    ) -> f64 {
        let scale = self.scale(p);
        if !self.snap {
            self.magnet = Magnet::default();
            return proposed;
        }
        let bypass = self.bypass;
        let moving = self.gesture;
        self.magnet
            .resolve(proposed, offsets, initial, scale, bypass, || {
                let duration = p.duration();
                let mut targets = vec![0., duration];
                targets.extend(playhead);
                for (lane, _, _) in ROWS {
                    if self.hidden.contains(&lane) {
                        continue;
                    }
                    for (i, (a, b)) in timings(p, lane).into_iter().enumerate() {
                        let skip = match moving {
                            Some(Gesture::Edit(drag)) => drag.tab == lane && drag.index == i,
                            Some(Gesture::Group(_)) => self
                                .multiple
                                .as_ref()
                                .is_some_and(|s| s.contains((lane, i))),
                            _ => false,
                        };
                        if !skip {
                            targets.extend([a, b]);
                        }
                    }
                }
                let active_id = if let Some(Gesture::Marker(press)) = moving {
                    p.markers.get(press.index).map(|m| m.id)
                } else {
                    None
                };
                for m in &p.markers {
                    if active_id == Some(m.id) {
                        continue;
                    }
                    targets.push(m.time);
                    if m.duration.is_some() {
                        targets.push(m.end(duration));
                    }
                }
                targets
            })
    }

    pub(super) fn drag_delta(&mut self, p: &Project, drag: Drag, x: f64, playhead: f64) -> f64 {
        let delta = self.drag_time(p, drag, x) - drag.press_time;
        let origin = match drag.action {
            Action::Move | Action::In => drag.start,
            Action::Out | Action::Speed(_) => drag.end,
            _ => return delta,
        };
        let offsets = [0., drag.end - drag.start];
        let count = if drag.action == Action::Move { 2 } else { 1 };
        let aligned = self.magnetic(
            p,
            origin + delta,
            &offsets[..count],
            Some(origin),
            Some(playhead),
        );
        let delta = aligned - origin;
        let (a, b) = Drag { delta, ..drag }.range(p.duration());
        self.magnet.validate(&[a, b]);
        delta
    }
}
