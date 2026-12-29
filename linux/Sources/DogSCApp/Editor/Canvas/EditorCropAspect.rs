//! Crop coordinates are fractions of the *original* recording, not the
//! project canvas. Locking a pixel aspect requires accounting for both axes.
use super::*;

pub(super) const FULL: [f64; 4] = [0., 0., 1., 1.];
const ASPECTS: [&str; 6] = ["自由", "原始", "16:9", "9:16", "1:1", "4:3"];
const HANDLES: [[i8; 2]; 8] = [
    [-1, -1],
    [1, -1],
    [-1, 1],
    [1, 1],
    [0, -1],
    [0, 1],
    [-1, 0],
    [1, 0],
];

#[derive(Clone, Copy)]
enum Gesture {
    Move,
    Draw,
    Handle([i8; 2]),
}
#[derive(Clone, Copy)]
struct Stroke {
    start: [f64; 2],
    extent: [f64; 2],
    original: [f64; 4],
    gesture: Gesture,
}

pub(super) struct Crop {
    index: usize,
    source: usize,
    pub(super) pixels: [f64; 2],
    pub(super) rect: [f64; 4],
    aspect: usize,
    grid: bool,
    pub(super) preview: bool,
    choice: bool,
    segment_only: bool,
    follows: bool,
    old_right: bool,
    stroke: Option<Stroke>,
    revision: String,
}

impl Crop {
    pub(super) fn begin(p: &Project, index: usize, old_right: bool, revision: String) -> Self {
        let segment = &p.segments[index];
        let source = segment.source;
        let s = &p.sources[source];
        let rect = p.segment_scene(segment).crop;
        let count = p.segments.iter().filter(|v| v.source == source).count();
        let pixels = [s.width as f64, s.height as f64];
        let segment_only = segment.crop.is_some() || s.inserted.is_some();
        let (w, h) = crate::scene::canvas_size(p);
        let follows = !segment_only
            && ((source == 0 && p.scene.aspect == "original")
                || (count == p.segments.len()
                    && (w / h - pixels[0] * rect[2] / (pixels[1] * rect[3])).abs() < 0.003));
        let mut c = Self {
            index,
            source,
            pixels,
            rect,
            aspect: 0,
            grid: true,
            preview: false,
            choice: count > 1 && s.inserted.is_none(),
            segment_only,
            follows,
            old_right,
            stroke: None,
            revision,
        };
        c.match_aspect();
        c
    }
    fn ratio(&self, option: usize) -> Option<f64> {
        let [w, h] = self.pixels;
        let ratio = match option {
            1 => w / h,
            2 => 16. / 9.,
            3 => 9. / 16.,
            4 => 1.,
            5 => 4. / 3.,
            _ => return None,
        };
        Some(ratio * h / w)
    }
    fn match_aspect(&mut self) {
        self.aspect = if self.rect == FULL {
            0
        } else {
            [2, 3, 4, 5, 1]
                .into_iter()
                .find(|&i| {
                    (self.rect[2] / self.rect[3] / self.ratio(i).unwrap() - 1.).abs() < 0.004
                })
                .unwrap_or(0)
        }
    }
    fn choose(&mut self, i: usize) {
        self.preview = false;
        self.aspect = i;
        if let Some(r) = self.ratio(i) {
            let [x, y, w, h] = self.rect;
            let (nw, nh) = (r.min(1.), (1. / r).min(1.));
            let candidate = [
                (x + (w - nw) / 2.).clamp(0., 1. - nw),
                (y + (h - nh) / 2.).clamp(0., 1. - nh),
                nw,
                nh,
            ];
            if crate::scene::valid_crop(candidate) {
                self.rect = candidate
            } else {
                self.aspect = 0
            }
        }
    }
    pub(super) fn reset(&mut self) {
        self.rect = FULL;
        self.choose(0);
    }
    fn margins(&self) -> [u32; 4] {
        let [x, y, w, h] = self.rect;
        let [a, b] = self.pixels;
        [x * a, (1. - x - w) * a, y * b, (1. - y - h) * b].map(|v| v.round() as u32)
    }
    // Round the two margins independently so the dimensions displayed in
    // the inspector survive fractional scale factors and a save/reload.
    pub(super) fn aligned(&self) -> [f64; 4] {
        let [l, r, t, b] = self.margins().map(f64::from);
        let [w, h] = self.pixels;
        let rect = [l / w, t / h, (w - l - r) / w, (h - t - b) / h];
        if crate::scene::valid_crop(rect) {
            rect
        } else {
            self.rect
        }
    }
    fn size_text(&self) -> String {
        let [l, r, t, b] = self.margins();
        format!(
            "{} × {}",
            self.pixels[0] as u32 - l - r,
            self.pixels[1] as u32 - t - b
        )
    }
    fn set_margin(&mut self, i: usize, pixels: u32) {
        let axis = i / 2;
        let mut d = [0., 0.];
        let [x, y, w, h] = self.rect;
        d[axis] = (pixels as f64 / self.pixels[axis] - [x, 1. - x - w, y, 1. - y - h][i])
            * if i.is_multiple_of(2) { 1. } else { -1. };
        self.preview = false;
        self.resize(self.rect, [[-1, 0], [1, 0], [0, -1], [0, 1]][i], d);
    }
    fn translate(&mut self, [x, y, w, h]: [f64; 4], [dx, dy]: [f64; 2]) {
        self.rect = [
            (x + dx).clamp(0., (1. - w).max(0.)),
            (y + dy).clamp(0., (1. - h).max(0.)),
            w,
            h,
        ]
    }
    fn start(&mut self, point: [f64; 2], extent: [f64; 2], redraw: bool) {
        if self.preview {
            return;
        }
        let rect = self.rect;
        let handle = HANDLES.into_iter().find(|h| {
            (0..2).all(|i| {
                let fraction = ((h[i] + 1) as f64) / 2.;
                ((point[i] - rect[i] - rect[i + 2] * fraction) * extent[i]).abs() <= 9.
            })
        });
        let inside = (0..2).all(|i| point[i] >= rect[i] && point[i] <= rect[i] + rect[i + 2]);
        let gesture = match (redraw, handle, inside) {
            (false, Some(h), _) => Gesture::Handle(h),
            (false, None, true) => Gesture::Move,
            _ => Gesture::Draw,
        };
        self.stroke = Some(Stroke {
            start: point.map(|v| v.clamp(0., 1.)),
            extent,
            gesture,
            original: rect,
        });
    }
    fn drag(&mut self, point: [f64; 2]) {
        let Some(Stroke {
            gesture,
            start,
            extent,
            original,
        }) = self.stroke
        else {
            return;
        };
        let delta = [point[0] - start[0], point[1] - start[1]];
        match gesture {
            Gesture::Move => self.translate(original, delta),
            Gesture::Handle(h) => self.resize(original, h, delta),
            Gesture::Draw => {
                if (delta[0] * extent[0]).hypot(delta[1] * extent[1]) < 3. {
                    self.rect = original;
                    return;
                }
                self.resize(
                    [start[0], start[1], 0., 0.],
                    delta.map(|d| if d < 0. { -1 } else { 1 }),
                    delta,
                );
            }
        }
    }
    fn resize(&mut self, origin: [f64; 4], handle: [i8; 2], delta: [f64; 2]) {
        let minimum = self
            .pixels
            .map(|v| ((0.02 * v).ceil().max(24.) / v).min(0.5));
        let mut extent = [origin[2], origin[3]];
        let mut limit = [1., 1.];
        for i in 0..2 {
            extent[i] += delta[i] * handle[i] as f64;
            limit[i] = match handle[i] {
                -1 => origin[i] + origin[i + 2],
                1 => 1. - origin[i],
                _ => 1.,
            };
        }
        if let Some(ratio) = self.ratio(self.aspect) {
            let width = if handle[0] == 0
                || (handle[1] != 0
                    && (extent[0] - origin[2]).abs() < (extent[1] * ratio - origin[2]).abs())
            {
                extent[1] * ratio
            } else {
                extent[0]
            };
            let width = width
                .max(minimum[0].max(minimum[1] * ratio))
                .min(limit[0].min(limit[1] * ratio));
            extent = [width, width / ratio];
        } else {
            for i in 0..2 {
                if handle[i] != 0 {
                    extent[i] = extent[i].max(minimum[i]).min(limit[i])
                }
            }
        }
        let mut rect = origin;
        for i in 0..2 {
            let offset = (origin[i + 2] - extent[i]) * (1. - handle[i] as f64) / 2.;
            rect[i] = (origin[i] + offset).clamp(0., (1. - extent[i]).max(0.));
            rect[i + 2] = extent[i];
        }
        if crate::scene::valid_crop(rect) {
            self.rect = rect
        }
    }
    pub(super) fn apply(&self, p: &mut Project) -> bool {
        let (width, height) = crate::scene::canvas_size(p);
        let current = p.segment_scene(&p.segments[self.index]).crop;
        let rect = if current == self.rect {
            current
        } else {
            self.aligned()
        };
        let mut changed = current != rect
            || (p.sources[self.source].inserted.is_none()
                && self.segment_only != p.segments[self.index].crop.is_some());
        if changed {
            p.segments[self.index].crop = self.segment_only.then_some(rect);
            if !self.segment_only {
                if self.source == 0 {
                    // Keep the appearance of inherited crops in older Linux projects.
                    for source in p.sources.iter_mut().skip(1) {
                        source.crop.get_or_insert(p.scene.crop);
                    }
                    p.scene.crop = rect;
                } else {
                    p.sources[self.source].crop = Some(rect)
                }
            }
        }
        let natural = self.source == 0 && !self.segment_only && p.scene.aspect == "original";
        if !(self.choice && self.segment_only) && self.follows != natural {
            let (w, h) = if self.follows {
                (self.pixels[0] * rect[2], self.pixels[1] * rect[3])
            } else {
                (width, height)
            };
            let (cw, ch) = crate::scene::canvas_size(p);
            if (cw / ch - w / h).abs() > 1e-6 {
                p.scene.aspect = format!("{w}:{h}");
                changed = true;
            }
        }
        changed
    }
}

#[path = "EditorCropInspector.rs"]
mod inspector;
#[path = "EditorCanvasPreviewCrop.rs"]
mod preview;
#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/EditorCropTests.rs"]
mod tests;
#[path = "EditorCropTransportControls.rs"]
mod transport;
