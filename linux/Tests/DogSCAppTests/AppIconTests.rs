//! Compare individual Cairo paths with the unmodified 2x screenshots in
//! the Mac repository. Absolute sizes are intentional. We allow the glyph
//! centre to lie between pixels but never resize or rotate either raster.
use super::*;
use cairo::{Format, ImageSurface};
use gdk_pixbuf::Pixbuf;

struct Reference {
    data: glib::Bytes,
    stride: usize,
    channels: usize,
}

impl Reference {
    fn load(name: &str) -> Self {
        let image = Pixbuf::from_file(format!("../docs/images/{name}.png")).unwrap();
        assert_eq!((image.width(), image.height()), (2340, 1530));
        Self {
            data: image.read_pixel_bytes(),
            stride: image.rowstride() as usize,
            channels: image.n_channels() as usize,
        }
    }

    // Every sample has a flat background and dark or blue ink. Use red to
    // distinguish blue from the selection wash. Infer the endpoints locally
    // to compare inactive, disabled and selected paths on equal terms.
    fn sample(&self, x: usize, y: usize, r: usize) -> Vec<f64> {
        let mut values = Vec::new();
        for row in y - r..y + r {
            for col in x - r..x + r {
                values.push(self.data[row * self.stride + col * self.channels]);
            }
        }
        let mut sorted = values.clone();
        sorted.sort_unstable();
        let bg = sorted[sorted.len() * 3 / 4];
        let contrast = f64::from(bg - sorted[0]);
        assert!(contrast > 20., "missing reference at {x}, {y}");
        values
            .into_iter()
            .map(|red| f64::from(bg.saturating_sub(red)) / contrast)
            .collect()
    }
}

fn render_mask(name: &str, active: bool, size: f64, r: usize, dx: f64, dy: f64) -> Vec<f64> {
    let d = (r * 2) as i32;
    let mut mask = ImageSurface::create(Format::A8, d, d).unwrap();
    let cr = Context::new(&mask).unwrap();
    cr.scale(2., 2.);
    let origin = (r as f64 - size) * 0.5;
    draw_state(
        &cr,
        name,
        origin + dx * 0.5,
        origin + dy * 0.5,
        size,
        active,
    );
    drop(cr);
    let stride = mask.stride() as usize;
    let bytes = mask.data().unwrap();
    bytes
        .chunks(stride)
        .flat_map(|row| &row[..2 * r])
        .map(|alpha| f64::from(*alpha) / 255.)
        .collect()
}

fn compare(mac: &Reference, samples: &[(&str, usize, usize, f64, bool)]) {
    let mut errors = Vec::new();
    for &(name, x, y, size, active) in samples {
        let r = size.ceil() as usize;
        let source = mac.sample(x, y, r);
        let mut best = (f64::MAX, 0.);
        let mass = source.iter().sum::<f64>();
        for xoff in -2..=2 {
            for yoff in -2..=2 {
                let mask = render_mask(name, active, size, r, xoff as f64 / 2., yoff as f64 / 2.);
                let error = mask
                    .iter()
                    .zip(&source)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum::<f64>()
                    / mass;
                if error < best.0 {
                    best = (error, mask.iter().sum::<f64>() / mass);
                }
            }
        }
        println!("{name:24} error {:.3}, coverage {:.3}", best.0, best.1);
        if best.0 > 0.08 || (best.1 - 1.).abs() > 0.15 {
            errors.push((name, best));
        }
    }
    assert!(
        errors.is_empty(),
        "shape or stroke coverage differs: {errors:?}"
    );
}

#[test]
fn shelf_matches_selected_and_inactive_mac_paths() {
    for (screen, active) in [("editor", "shelf-subtitle"), ("motion", "shelf-media")] {
        compare(
            &Reference::load(screen),
            &[
                ("shelf-media", 45, 122, 16., active == "shelf-media"),
                ("shelf-title", 45, 216, 16., false),
                ("shelf-subtitle", 45, 311, 16., active == "shelf-subtitle"),
                ("shelf-music", 45, 405, 16., false),
                ("shelf-ai", 45, 500, 16., false),
                ("dot-circle", 45, 954, 13., false),
                ("projects", 45, 1011, 12., false),
            ],
        );
    }
}

#[test]
fn timeline_matches_mac_paths_at_display_size() {
    compare(
        &Reference::load("editor"),
        &[
            ("cursor", 44, 1086, 12., false),
            ("scissors", 96, 1086, 12., false),
            ("hand", 149, 1086, 12., false),
            ("edit-undo-symbolic", 214, 1086, 12., false),
            ("edit-redo-symbolic", 260, 1086, 12., false),
            ("split", 330, 1086, 12., false),
            ("edit-copy-symbolic", 376, 1086, 12., false),
            ("timeline-trash", 422, 1086, 12., false),
            ("bookmark-new-symbolic", 469, 1086, 12., false),
            ("timeline-plus", 518, 1086, 12., false),
            ("microphone", 568, 1086, 13., false),
            ("ai", 646, 1086, 13., false),
            ("image-x-generic-symbolic", 1778, 1086, 12., false),
            ("waveform", 1831, 1086, 12., false),
            ("magnet", 1888, 1086, 12., false),
            ("timeline-eye", 1937, 1086, 12., false),
            ("fit", 2015, 1086, 12., false),
            ("timeline-minus", 2064, 1086, 11., false),
            ("timeline-plus", 2256, 1086, 11., false),
            ("keyboard", 2304, 1086, 13., false),
            ("timeline-stack", 29, 1147, 10.5, false),
            ("timeline-caption", 29, 1203, 11.25, false),
            ("timeline-picture-track", 29, 1308, 11.25, false),
            ("timeline-zoom", 29, 1410, 11.25, false),
            ("timeline-unlocked", 107, 1203, 10.5, false),
            ("timeline-eye", 137, 1203, 11.25, false),
        ],
    );
}

#[test]
fn header_and_monitor_match_mac_paths() {
    compare(
        &Reference::load("editor"),
        &[
            ("pencil", 419, 39, 11., false),
            ("folder", 478, 39, 13., false),
            ("layers", 1718, 39, 14., false),
            ("sun", 1879, 39, 12., false),
            ("settings", 1984, 39, 12., false),
            ("bolt-circle", 2064, 39, 14., false),
            ("panel-left", 495, 116, 12., false),
            ("panel-right", 2303, 117, 12., false),
            ("fit-preview", 593, 1003, 12., false),
            ("crop", 695, 1003, 13., false),
            ("plus", 742, 1003, 12., false),
            ("grid", 791, 1003, 12., false),
            ("repeat", 1537, 1003, 12., false),
            ("pip", 1759, 1003, 12., false),
            ("fullscreen", 1804, 1003, 12., false),
            ("prev", 1138, 938, 10., false),
            ("next", 1254, 938, 10., false),
            ("volume", 1695, 937, 12., false),
        ],
    );
}

#[test]
fn preview_icons_match_the_mac_pixel_grid_without_recentring() {
    let reference = Reference::load("editor");
    // Unlike the path checks above, these are integer anchors on the image
    // grid. A change in the HiDPI origin should fail even for an identical
    // vector path. No fitting or subpixel search is used.
    for (name, x, size) in [
        ("fit-preview", 592, 12),
        ("crop", 694, 13),
        ("plus", 742, 12),
        ("grid", 791, 12),
        ("repeat", 1537, 12),
        ("pip", 1760, 12),
        ("fullscreen", 1804, 12),
    ] {
        assert_eq!(optical_offset(name, size, 1), (0., 0.));
        let (dx, dy) = optical_offset(name, size, 2);
        let mac = reference.sample(x, 1004, 15);
        let mask = render_mask(name, false, size.into(), 15, dx * 2., dy * 2.);
        let error = mask
            .iter()
            .zip(&mac)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            / mac.iter().sum::<f64>();
        println!("{name:24} grid error {error:.3}");
        assert!(error < 0.055, "{name} lost pixel alignment ({error})");
    }
}

#[test]
fn export_icons_preserve_strokes_and_open_spaces() {
    // Landmarks in AppLineIcon's 20-point design space. In particular the
    // submit arrow rises from a tray, while reveal exits an open square.
    for (name, strokes, spaces) in [
        (
            "export-video",
            [(8, 5), (8, 15), (17, 10)],
            [(8, 10), (17, 4)],
        ),
        (
            "export-audio",
            [(3, 10), (9, 4), (15, 15)],
            [(3, 5), (12, 4)],
        ),
        (
            "export-file",
            [(5, 14), (13, 5), (15, 8)],
            [(6, 6), (14, 14)],
        ),
        (
            "export-reveal",
            [(4, 11), (11, 9), (15, 5)],
            [(4, 4), (16, 16)],
        ),
        (
            "export-folder",
            [(3, 9), (7, 5), (13, 16)],
            [(9, 11), (16, 4)],
        ),
        (
            "export-again",
            [(5, 10), (10, 15), (15, 4)],
            [(10, 10), (16, 10)],
        ),
        (
            "export-donate",
            [(7, 4), (10, 8), (17, 11)],
            [(10, 12), (14, 4)],
        ),
        (
            "export-check",
            [(5, 11), (8, 14), (15, 6)],
            [(5, 6), (15, 14)],
        ),
        (
            "export-submit",
            [(10, 4), (4, 14), (13, 16)],
            [(4, 5), (16, 5)],
        ),
    ] {
        let mask = render_mask(name, false, 20., 20, 0., 0.);
        let ink = |(x, y): (usize, usize)| {
            let start = (y * 2 - 1) * 40 + x * 2 - 1;
            [start, start + 1, start + 40, start + 41]
                .map(|i| mask[i])
                .into_iter()
                .fold(0., f64::max)
        };
        for point in strokes {
            assert!(ink(point) > 0.65, "{name} missing stroke at {point:?}");
        }
        for point in spaces {
            assert!(ink(point) < 0.35, "{name} extra stroke at {point:?}");
        }
    }
}

#[test]
fn media_and_motion_controls_match_mac_paths() {
    compare(
        &Reference::load("motion"),
        &[
            ("search", 352, 116, 12., false),
            ("folder-plus", 494, 192, 12., false),
            ("plus", 401, 116, 10., false),
            ("grid", 122, 1019, 10., false),
            ("list", 161, 1019, 10., false),
            ("more", 498, 1019, 12., false),
            ("layout", 1896, 264, 12., false),
            ("appearance", 1896, 546, 12., false),
            ("layers", 1896, 696, 12., false),
            ("bold", 895, 328, 12., false),
            ("eye", 1045, 328, 12., false),
            ("timeline-spark", 29, 1202, 11.25, false),
        ],
    );
}
