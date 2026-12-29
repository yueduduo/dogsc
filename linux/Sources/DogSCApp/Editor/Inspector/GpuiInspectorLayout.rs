//! Geometry shared by GPUI layout and pointer handling. Card sizes are in
//! design points. Pointer measurements come from GPUI, after interface zoom.
use super::*;
use crate::project::Sticker;
#[cfg(test)]
use crate::title::Preset;

#[derive(Clone, Copy, Debug)]
pub(super) struct MediaGrid {
    pub columns: usize,
    pub card: f32,
    pub automatic: f32,
    pub available: f32,
}

impl MediaGrid {
    // The Mac editor uses 14 pt margins and gaps, 102 pt target width and
    // 12 pt increments. Adapt to the same scale as the rest of this panel.
    pub const EDGE: f32 = 11.;
    pub const GAP: f32 = 11.;
    pub const ROW: f32 = 14.;
    pub const MIN: f32 = 51.;
    pub const STEP: f32 = 9.5;
    const TARGET: f32 = 81.;

    pub fn new(panel_width: f32, zoom: f32, preferred: Option<f32>) -> Self {
        // Workspace draws a one-GPUI-pixel divider inside the panel.
        let available = (panel_width - 1. / zoom - Self::EDGE * 2.).max(1.);
        let span = available + Self::GAP;
        let count = (span / (Self::TARGET + Self::GAP)).round().max(1.);
        let automatic = (span / count - Self::GAP).max(Self::MIN).min(available);
        let card = preferred.unwrap_or(automatic).max(Self::MIN).min(available);
        // Switching from automatic to manual fixes the tile width even while
        // resizing the window. Only reflow when an entire extra card fits.
        let columns = ((span / (card + Self::GAP) + 1e-5).floor() as usize).max(1);
        Self {
            columns,
            card,
            automatic,
            available,
        }
    }

    pub fn fraction(self) -> f32 {
        (self.card - Self::MIN).max(0.) / (self.available - Self::MIN).max(1.)
    }

    pub fn preferred(self, width: f32) -> Option<f32> {
        let width = width.max(Self::MIN).min(self.available);
        ((self.automatic - width).abs() > 0.25).then_some(width)
    }

    pub fn at(self, fraction: f32) -> Option<f32> {
        self.preferred(Self::MIN + fraction * (self.available - Self::MIN))
    }
}

// Both dimensions here are measured by the painted element. Avoid scaling
// them again via ui() or the platform device-pixel ratio.
pub(super) fn slider_fraction(x: f32, left: f32, width: f32, radius: f32) -> f32 {
    ((x - left - radius) / (width - radius * 2.).max(1.)).clamp(0., 1.)
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct CanvasRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl From<Bounds<Pixels>> for CanvasRect {
    fn from(b: Bounds<Pixels>) -> Self {
        Self {
            x: b.origin.x.into(),
            y: b.origin.y.into(),
            width: b.size.width.into(),
            height: b.size.height.into(),
        }
    }
}

impl CanvasRect {
    pub fn point(self, mouse: Point<Pixels>) -> (f64, f64) {
        (
            f64::from((f32::from(mouse.x) - self.x) / self.width.max(1.)),
            f64::from((f32::from(mouse.y) - self.y) / self.height.max(1.)),
        )
    }

    pub fn toolbar(self, s: &Sticker, zoom: f32) -> (f32, f32, f32) {
        let width = self.width / zoom;
        let height = self.height / zoom;
        // On a narrow vertical canvas the full font, weight and colour
        // controls stay accessible in the inspector.
        let tools = if width >= 131. {
            126.
        } else if width >= 101. {
            95.
        } else {
            51.
        };
        let x = (s.x as f32 * width).clamp(2., (width - tools - 2.).max(2.));
        let above = s.y as f32 * height - 41.;
        let below = (s.y + s.height) as f32 * height + 5.;
        let top = if above >= 2. { above } else { below };
        (x, top.clamp(2., (height - 27.).max(2.)), tools)
    }
}

/// Keep a grab point in the canvas coordinate system. An animated slide
/// moves the displayed title by only part of the change to its base position.
/// Measure that fraction using the same pose function as the compositor.
pub(super) struct MoveTitle {
    pub revision: String,
    pub index: usize,
    pub time: f64,
    pub delta: (f64, f64),
    start: (f64, f64),
    gain: (f64, f64),
}

impl MoveTitle {
    pub fn new(revision: String, index: usize, time: f64, s: &Sticker, start: (f64, f64)) -> Self {
        let displayed = crate::title::pose(s, time);
        let mut offset = s.clone();
        offset.x += 1.;
        offset.y += 1.;
        let shifted = crate::title::pose(&offset, time);
        let gain = (
            (shifted.x - displayed.x).max(0.01),
            (shifted.y - displayed.y).max(0.01),
        );
        Self {
            revision,
            index,
            time,
            delta: (0., 0.),
            start,
            gain,
        }
    }

    pub fn update(&mut self, p: (f64, f64)) {
        self.delta = (
            (p.0 - self.start.0) / self.gain.0,
            (p.1 - self.start.1) / self.gain.1,
        );
    }

    pub fn apply(&self, s: &mut Sticker) {
        s.x = (s.x + self.delta.0).clamp(0., 1. - s.width);
        s.y = (s.y + self.delta.1).clamp(0., 1. - s.height);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn automatic_grid_fills_the_row_at_any_scale_and_gains_columns() {
        for zoom in [0.7, 0.9, 1., 1.25, 1.5, 2.] {
            let mut previous = 0;
            for n in 400..=2000 {
                let width = n as f32 / 2.;
                let grid = MediaGrid::new(width, zoom, None);
                assert!(grid.columns >= previous);
                previous = grid.columns;
                let occupied = grid.columns as f32 * (grid.card + MediaGrid::GAP) - MediaGrid::GAP;
                assert!((occupied - grid.available).abs() < 0.001, "{grid:?}");
                assert!((grid.at(grid.fraction())).is_none());
                assert!(grid.card >= MediaGrid::MIN);
            }
            assert_eq!(MediaGrid::new(222., zoom, None).columns, 2);
            assert!(MediaGrid::new(420., zoom, None).columns >= 4);
        }
    }

    #[test]
    fn manual_thumbnail_size_survives_reflow_and_resets_to_default() {
        let narrow = MediaGrid::new(200., 1., Some(80.));
        let expanded = MediaGrid::new(500., 1., Some(80.));
        assert_eq!(narrow.card, expanded.card);
        assert_eq!((narrow.columns, expanded.columns), (2, 5));
        let large = MediaGrid::new(200., 1., Some(500.));
        assert_eq!((large.card, large.columns), (large.available, 1));
        assert!(narrow.preferred(narrow.automatic).is_none());
        assert_eq!(narrow.at(0.), Some(MediaGrid::MIN));
        assert_eq!(narrow.at(1.), Some(narrow.available));
    }

    #[test]
    fn slider_and_canvas_follow_the_painted_bounds_after_zoom_and_resize() {
        for zoom in [0.7, 1., 1.5, 2.] {
            let left = 202. * zoom;
            let width = 120. * zoom;
            let radius = 5. * zoom;
            for fraction in [0., 0.25, 0.5, 0.75, 1.] {
                let x = left + radius + (width - 2. * radius) * fraction;
                let value = slider_fraction(x, left, width, radius);
                assert!((value - fraction).abs() < 0.00001);
            }
            let bounds = CanvasRect {
                x: left,
                y: 42.,
                width,
                height: 100. * zoom,
            };
            let mouse = point(px(left + 0.1 * width), px(42. + 25. * zoom));
            let (x, y) = bounds.point(mouse);
            assert!((x - 0.1).abs() < 0.00001 && (y - 0.25).abs() < 0.00001);
        }
    }

    #[test]
    fn slide_drag_follows_pointer_and_limits_original_title_to_canvas() {
        let mut title = Sticker {
            html: None,
            title: None,
            start: 0.,
            end: 5.,
            x: 0.45,
            y: 0.38,
            width: 0.24,
            height: 0.13,
            opacity: 1.,
            image: PathBuf::new(),
            motion: crate::title::StickerMotion {
                animation: Preset::SlideLeft,
                enter_duration: 1.,
                ..Default::default()
            },
        };
        let original = crate::title::pose(&title, 0.4);
        let mut drag = MoveTitle::new("r".into(), 0, 0.4, &title, (0.4, 0.4));
        drag.update((0.5, 0.6));
        drag.apply(&mut title);
        let shown = crate::title::pose(&title, 0.4);
        assert!((shown.x - original.x - 0.1).abs() < 1e-6);
        assert!((shown.y - original.y - 0.2).abs() < 1e-6);
        drag.update((9., -2.));
        drag.apply(&mut title);
        assert_eq!((title.x, title.y), (0.76, 0.));
    }
}
