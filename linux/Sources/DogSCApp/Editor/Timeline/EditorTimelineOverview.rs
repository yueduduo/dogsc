//! The overview remains interactive at frame scale. Its thumb has a minimum
//! physical size, while a resize always acts on the actual visible interval.
use super::{fill, label, paint_label, rounded, Context, View, INSET, UNIT};

const GRIP: f64 = 8. * UNIT;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Part {
    Leading,
    Trailing,
    Body,
    Outside,
}

#[derive(Clone, Copy)]
pub(crate) struct Geometry {
    start: f64,
    span: f64,
    width: f64,
    x: f64,
    thumb: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct Drag {
    map: Geometry,
    pub(crate) part: Part,
    pub(crate) seek: bool,
    press: f64,
}

impl View {
    pub(crate) const MAX_LEVEL: f64 = 12.;
    pub(crate) const MIN_SPAN: f64 = 1. / 4096.;

    pub(crate) fn overview(&self, width: f64) -> Geometry {
        let width = width.max(1.);
        let span = self.span.clamp(Self::MIN_SPAN, 1.);
        let start = self.start.clamp(0., 1. - span);
        let thumb = (width * span).max(26. * UNIT).min(width);
        let x = self.left()
            + if span < 1. {
                (width - thumb) * start / (1. - span)
            } else {
                0.
            };
        Geometry {
            start,
            span,
            width,
            x,
            thumb,
        }
    }
}

impl Geometry {
    pub(crate) fn part(self, x: f64) -> Part {
        if x < self.x - UNIT || x > self.x + self.thumb + UNIT {
            Part::Outside
        } else if x <= self.x + GRIP {
            Part::Leading
        } else if x >= self.x + self.thumb - GRIP {
            Part::Trailing
        } else {
            Part::Body
        }
    }

    pub(crate) fn press(mut self, x: f64, left: f64, force_seek: bool) -> Drag {
        let part = self.part(x);
        let grip = matches!(part, Part::Leading | Part::Trailing);
        let seek = force_seek || (!grip && self.span >= 0.9999);
        if part == Part::Outside && !seek {
            self.start = ((x - left) / self.width - self.span * 0.5).clamp(0., 1. - self.span);
        }
        Drag {
            map: self,
            part,
            seek,
            press: x,
        }
    }

    fn readout(self) -> String {
        let factor = self.span.recip();
        if factor < 1.005 {
            return crate::localization::text("全览");
        }
        let digits = usize::from(factor < 10.) + 1;
        let text = format!("{factor:.digits$}");
        format!("{}×", text.trim_end_matches('0').trim_end_matches('.'))
    }

    pub(super) fn draw(
        self,
        cr: &Context,
        left: f64,
        h: f64,
        dark: bool,
        hovered: bool,
        pressed: bool,
    ) {
        let band = 15. * UNIT;
        let y = (h - band) / 2.;
        let readout = label(cr, &self.readout(), 11., true);
        let inset = if left < 60. { 4. * UNIT } else { INSET };
        paint_label(
            cr,
            &readout,
            inset,
            h * 0.5,
            left - 2. * inset,
            if dark { 0xabb1bf } else { 0x868d98 },
        );
        let chrome = |alpha| {
            let value = if dark { 1. } else { 0. };
            cr.set_source_rgba(value, value, value, alpha);
        };
        let edge = self.x + self.thumb;
        chrome(0.075);
        cr.rectangle(left, y, (self.x - left).max(0.), band);
        cr.rectangle(edge, y, (left + self.width - edge).max(0.), band);
        let _ = cr.fill();
        rounded(cr, (self.x, y, self.thumb, band), 4. * UNIT);
        if hovered || pressed {
            chrome(if pressed { 0.05 } else { 0.025 });
            let _ = cr.fill_preserve();
        }
        chrome(if pressed {
            0.52
        } else if hovered {
            0.42
        } else {
            0.35
        });
        cr.set_line_width(UNIT);
        let _ = cr.stroke();
        if hovered || pressed || self.span <= 0.9999 {
            for grip in [self.x, edge - GRIP] {
                rounded(cr, (grip, y, GRIP, band), 3. * UNIT);
                chrome(if hovered || pressed { 0.38 } else { 0.24 });
                let _ = cr.fill();
                fill(
                    cr,
                    (
                        grip + 3.25 * UNIT,
                        (h - 7. * UNIT) / 2.,
                        1.5 * UNIT,
                        7. * UNIT,
                    ),
                    0xffffff,
                    0.75 * UNIT,
                );
            }
        }
    }
}

impl Drag {
    /// Return a normalized playback position only for an explicit scrub.
    pub(crate) fn update(self, view: &mut View, x: f64) -> Option<f64> {
        let map = self.map;
        if self.seek {
            let fraction = ((x - view.left()) / map.width).clamp(0., 1.);
            view.start = (fraction - map.span * 0.5).clamp(0., 1. - map.span);
            return Some(fraction);
        }
        let delta = x - self.press;
        let end = map.start + map.span;
        match self.part {
            Part::Leading => {
                view.start = (map.start + delta / map.width).clamp(0., end - View::MIN_SPAN);
                view.span = end - view.start;
            }
            Part::Trailing => {
                view.start = map.start;
                view.span = (map.span + delta / map.width).clamp(View::MIN_SPAN, 1. - map.start);
            }
            Part::Body | Part::Outside => {
                let travel = 1. - map.span;
                view.start = (map.start + delta * travel / (map.width - map.thumb).max(1.))
                    .clamp(0., travel);
                view.span = map.span;
            }
        }
        None
    }
}
