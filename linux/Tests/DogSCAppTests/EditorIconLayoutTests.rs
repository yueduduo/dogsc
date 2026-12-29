//! Compare the actual X11 window with the original @2x screenshot. Coordinates
//! select small, labelled areas of the unmodified reference in device pixels.
//! No app resources are generated from these samples.
use super::*;

struct Raster {
    data: glib::Bytes,
    stride: usize,
    channels: usize,
}
impl Raster {
    fn new(p: &Pixbuf) -> Self {
        assert_eq!((p.width(), p.height()), (2340, 1530));
        Self {
            data: p.read_pixel_bytes(),
            stride: p.rowstride() as usize,
            channels: p.n_channels() as usize,
        }
    }
    fn coverage(&self, x: i32, y: i32) -> f64 {
        let i = y as usize * self.stride + x as usize * self.channels;
        let rgb = &self.data[i..i + 3];
        // Ignore shadows, separators, selected-blue backgrounds, and focus rings.
        (222. - f64::from(*rgb.iter().min().unwrap())).max(0.)
    }
    fn bounds(&self, x: i32, y: i32, radius: i32) -> (i32, i32, i32, i32) {
        let mut b = (x + radius, y + radius, x - radius, y - radius);
        let peak = (-radius..radius)
            .flat_map(|dx| (-radius..radius).map(move |dy| self.coverage(x + dx, y + dy)))
            .fold(0., f64::max);
        let threshold = (peak * 0.35).clamp(4., 37.);
        for dx in -radius..radius {
            for dy in -radius..radius {
                if self.coverage(x + dx, y + dy) > threshold {
                    b.0 = b.0.min(x + dx);
                    b.1 = b.1.min(y + dy);
                    b.2 = b.2.max(x + dx);
                    b.3 = b.3.max(y + dy);
                }
            }
        }
        (
            b.0 + b.2,
            b.1 + b.3,
            (b.2 - b.0 + 1).max(0),
            (b.3 - b.1 + 1).max(0),
        )
    }
}

// The reference uses gray for disabled actions. Normalize the two intensities
// independently, but do not resize the shapes or ignore their aspect ratio.
fn similarity(a: &Raster, b: &Raster, center: (i32, i32), radius: i32, offset: (i32, i32)) -> f64 {
    let mut best: f64 = 0.;
    for ox in -1..=1 {
        for oy in -1..=1 {
            let (mut aa, mut bb, mut ab) = (0., 0., 0.);
            let (x, y) = center;
            for dx in -radius..radius {
                for dy in -radius..radius {
                    let u = a.coverage(x + dx, y + dy);
                    let v = b.coverage(x + dx + offset.0 + ox, y + dy + offset.1 + oy);
                    aa += u * u;
                    bb += v * v;
                    ab += u * v;
                }
            }
            best = best.max(ab / (aa * bb).sqrt().max(1.));
        }
    }
    best
}

pub(super) fn compare(p: &Pixbuf, tolerance: i32, max_offset: f64, min_similarity: f64) {
    let reference = Pixbuf::from_file("../docs/images/editor.png").unwrap();
    let mac = Raster::new(&reference);
    let actual = Raster::new(p);
    let controls = [
        ("brand", 143, 39, 18),
        ("presets", 1717, 39, 15),
        ("theme", 1879, 39, 16),
        ("trash-project", 1932, 39, 16),
        ("settings", 1985, 39, 16),
        ("lightning", 2064, 39, 17),
        ("media", 45, 122, 19),
        ("title", 45, 216, 19),
        ("subtitle", 45, 311, 19),
        ("music", 45, 405, 19),
        ("assistant", 45, 500, 19),
        ("project", 45, 954, 20),
        ("layers", 45, 1011, 19),
        ("left-panel", 495, 116, 19),
        ("right-panel", 2303, 117, 19),
        ("back", 1894, 117, 15),
        ("cue-more", 492, 193, 15),
        ("cue-style", 500, 268, 12),
        ("cue-icon", 1896, 435, 15),
        ("cue-chevron", 2306, 435, 14),
        ("font-picker", 2247, 488, 16),
        ("bold", 2295, 488, 16),
        ("fit-preview", 593, 1003, 17),
        ("crop", 695, 1003, 18),
        ("add", 742, 1003, 17),
        ("guides", 791, 1003, 18),
        ("loop", 1537, 1003, 18),
        ("picture", 1759, 1003, 16),
        ("expand", 1804, 1003, 17),
        ("previous", 1138, 938, 16),
        ("next", 1254, 938, 16),
        ("volume", 1694, 937, 18),
        ("pointer", 44, 1086, 19),
        ("cut", 96, 1086, 18),
        ("hand", 149, 1086, 19),
        ("undo", 214, 1086, 17),
        ("redo", 260, 1086, 17),
        ("split", 330, 1086, 17),
        ("copy", 376, 1086, 17),
        ("delete", 422, 1086, 17),
        ("mark", 469, 1086, 17),
        ("plus", 518, 1086, 17),
        ("mic", 568, 1086, 17),
        ("ai", 646, 1086, 17),
        ("thumbnail", 1778, 1086, 18),
        ("wave", 1831, 1086, 18),
        ("magnet", 1887, 1086, 17),
        ("eye", 1937, 1086, 18),
        ("fit-timeline", 2015, 1086, 18),
        ("minus", 2064, 1086, 16),
        ("zoom", 2256, 1086, 16),
        ("keyboard", 2304, 1086, 17),
        ("tracks", 29, 1147, 14),
        ("collapse", 133, 1147, 14),
        ("captions", 29, 1203, 14),
        ("screen", 29, 1306, 14),
        ("zoom-track", 29, 1408, 14),
        ("lock", 107, 1203, 13),
        ("show", 137, 1203, 13),
    ];
    let mut report = Vec::new();
    for (name, x, y, r) in controls {
        let a = mac.bounds(x, y, r);
        let b = actual.bounds(x, y, r);
        // Bounds store the sum of opposite edges. Even/odd ink extents
        // give half-pixel centres that integer division would hide.
        let shift = (f64::from(b.0 - a.0) * 0.5, f64::from(b.1 - a.1) * 0.5);
        let score = similarity(
            &mac,
            &actual,
            (x, y),
            r,
            (shift.0.round() as i32, shift.1.round() as i32),
        );
        assert!(
            a.2 > 0 && a.3 > 0 && b.2 > 0 && b.3 > 0,
            "Missing {name} glyph"
        );
        assert!(
            (a.2 - b.2).abs() <= tolerance && (a.3 - b.3).abs() <= tolerance,
            "{name} changed dimensions: {a:?} / {b:?}"
        );
        assert!(
            shift.0.abs() <= max_offset && shift.1.abs() <= max_offset,
            "{name} moved {shift:?} physical pixels"
        );
        assert!(
            score >= min_similarity,
            "{name} silhouette mismatch: {score}"
        );
        report.push(serde_json::json!([
            name,
            x,
            y,
            r,
            a.2,
            a.3,
            b.2,
            b.3,
            shift.0,
            shift.1,
            (score * 1000.).round() as i32
        ]));
        println!(
            "icon {name:<14} {:>2}x{:<2} {:>2}x{:<2} {:+3} {:+3} {score:.3}",
            a.2, a.3, b.2, b.3, shift.0, shift.1
        );
    }
    if let Some(path) = env::var_os("DOGSC_ICON_REPORT") {
        std::fs::write(
            path,
            format!(
                "const icons = {};\n",
                serde_json::to_string(&report).unwrap()
            ),
        )
        .unwrap();
    }
}
