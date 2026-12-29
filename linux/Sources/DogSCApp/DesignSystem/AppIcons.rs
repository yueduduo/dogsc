//! Cairo paths for AppLineIcon, RecorderGlyph, EditorShelfSymbol and TimelineGlyph.
//! Draw directly at the monitor scale. Reuse the GTK foreground for selected,
//! insensitive, light, dark and primary controls.
use cairo::{Context, LineCap, LineJoin};
use gtk::prelude::*;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

pub fn icon(name: &str, size: i32) -> gtk::Image {
    install_tooltips();
    let name = name.to_owned();
    let image = gtk::Image::new();
    // GtkImage otherwise reserves a 16px stock icon even for an 8px chevron.
    image.set_pixel_size(size);
    image.set_size_request(size, size);
    image.set_halign(gtk::Align::Center);
    image.set_valign(gtk::Align::Center);
    image.connect_draw(move |w, cr| {
        let ink = w.style_context().color(w.state_flags());
        cr.set_source_rgba(ink.red(), ink.green(), ink.blue(), ink.alpha());
        let selected = name.starts_with("shelf-")
            && w.ancestor(gtk::Button::static_type())
                .is_some_and(|button| button.style_context().has_class("selected"));
        let (mut dx, dy) = optical_offset(&name, size, w.scale_factor());
        // GtkImage truncates the leading inset of these odd/even pairs.
        // Preserve the logical button bounds when shifting the raster.
        if w.scale_factor() > 1
            && matches!((name.as_str(), size), ("dot-circle", 13) | ("next", 10))
        {
            dx += 0.5;
        }
        draw_state(
            cr,
            &name,
            (w.allocated_width() - size) as f64 / 2. + dx,
            (w.allocated_height() - size) as f64 / 2. + dy,
            size.into(),
            selected,
        );
        glib::Propagation::Stop
    });
    image
}

// Match the physical pixel centres of the 1.5x Mac layout. On HiDPI screens
// GTK centres its integer-sized images between pixels, softening both arms
// of the cross and the small frames. Move only the ink, at most half a
// device pixel. Do not move widgets, hit targets or 1x icons.
pub(crate) fn optical_offset(name: &str, size: i32, scale: i32) -> (f64, f64) {
    if scale < 2 {
        return (0., 0.);
    }
    let half = 0.5 / f64::from(scale);
    match (name, size) {
        ("fit-preview" | "plus" | "grid" | "fullscreen", 12) | ("crop", 13) => (half, -half),
        ("repeat" | "pip" | "wide-monitor" | "narrow-monitor", 12) => (-half, -half),
        ("chevron-down", 7) => (0., -half),
        ("bolt-circle", 14) => (half, half),
        ("prev" | "next", 10) | ("volume" | "mute", 12) => (0., half),
        ("chevron-right", 9) | ("edit-undo-symbolic" | "hand" | "bookmark-new-symbolic", 12) => {
            (half, 0.)
        }
        ("edit-redo-symbolic" | "sun" | "waveform", 12) => (-half, 0.),
        ("timeline-trash", 12) => (-half / 2., 0.),
        ("fit", 12) => (half / 4., -half / 4.),
        _ => (0., 0.),
    }
}

// Match the compact floating panels in the Mac design system. GTK draws
// tooltips in their own windows, outside the editor and recorder CSS roots.
fn install_tooltips() {
    thread_local! {static LOADED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };}
    if LOADED.with(|flag| flag.replace(true)) {
        return;
    }
    let Some(screen) = gdk::Screen::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    let css = br#"
        #dogsc-editor button.ai image, #dogsc-editor button.global image { color: #1764d8; }
        #dogsc-editor.dark button.ai image, #dogsc-editor.dark button.global image { color: #7fb2ff; }
        tooltip.background {
            background-image: none;
            background-color: alpha(mix(@theme_bg_color, @theme_base_color, 0.7), 0.97);
            color: @theme_fg_color;
            padding: 4px 8px;
            border: 1px solid alpha(@theme_fg_color, 0.15);
            border-radius: 6px;
            box-shadow: 0 2px 6px alpha(#121b2c, 0.13);
        }
        tooltip.background label {
            color: @theme_fg_color;
            padding: 0;
            font-family: "Alibaba PuHuiTi 3.0", sans-serif;
            font-size: 12px;
            font-weight: 500;
            text-shadow: none;
        }
    "#;
    if provider.load_from_data(css).is_ok() {
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }
}

struct Pen<'a>(&'a Context);

impl Pen<'_> {
    fn path(&self, points: &[(f64, f64)]) {
        self.0.move_to(points[0].0, points[0].1);
        for (x, y) in &points[1..] {
            self.0.line_to(*x, *y);
        }
    }
    // Cairo supports cubic Béziers. Elevate quadratic segments without
    // changing the curve or its tangents.
    fn quad(&self, cx: f64, cy: f64, x: f64, y: f64) {
        if let Ok((sx, sy)) = self.0.current_point() {
            self.0.curve_to(
                (sx + 2. * cx) / 3.,
                (sy + 2. * cy) / 3.,
                (x + 2. * cx) / 3.,
                (y + 2. * cy) / 3.,
                x,
                y,
            );
        }
    }
    fn outline(&self) {
        let _ = self.0.stroke();
    }
    fn fill(&self) {
        let _ = self.0.fill();
    }
    fn face(&self) {
        self.tint(0.18);
    }
    fn tint(&self, opacity: f64) {
        let cr = self.0;
        let _ = cr.save();
        cr.push_group();
        let _ = cr.fill_preserve();
        let _ = cr.pop_group_to_source();
        let _ = cr.paint_with_alpha(opacity);
        let _ = cr.restore();
    }
    fn shape(&self) {
        self.face();
        self.outline();
    }
    fn line(&self, points: &[(f64, f64)]) {
        self.path(points);
        self.outline();
    }
    fn circle(&self, x: f64, y: f64, r: f64) {
        self.0.new_sub_path();
        self.0.arc(x, y, r, 0., TAU);
        self.0.close_path();
    }
    fn dot(&self, x: f64, y: f64, r: f64) {
        self.circle(x, y, r);
        self.fill();
    }
    fn rect(&self, x: f64, y: f64, w: f64, h: f64, r: f64) {
        let cr = self.0;
        cr.new_sub_path();
        cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.);
        cr.arc(x + w - r, y + h - r, r, 0., FRAC_PI_2);
        cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
        cr.arc(x + r, y + r, r, PI, PI + FRAC_PI_2);
        cr.close_path();
    }
    fn panel(&self, x: f64, y: f64, w: f64, h: f64, r: f64) {
        self.rect(x, y, w, h, r);
        self.shape();
    }
}

// The Mac reference uses 1.5 backing pixels for each design point, so
// strokes with an absolute minimum are scaled along with the 0.75x layout.
// The recorder uses its own unscaled 20-point controls.
const EDITOR_SCALE: f64 = 0.75;

pub fn draw(cr: &Context, name: &str, x: f64, y: f64, size: f64) {
    draw_state(cr, name, x, y, size, false);
}

pub(crate) fn draw_state(cr: &Context, name: &str, x: f64, y: f64, size: f64, selected: bool) {
    if !(size.is_finite() && size > 0.) {
        return;
    }
    let path = cr.copy_path().ok();
    cr.new_path();
    let _ = cr.save();
    // A 21pt shelf glyph, for example, needs 15.75 logical pixels. Preserve
    // that optical size inside GTK's integer allocation instead of rounding
    // both path and pen up. Other sizes (including larger previews) pass through.
    let nominal = match name {
        "shelf-media" | "shelf-title" | "shelf-subtitle" | "shelf-music" | "shelf-ai" => 21.,
        "layers" | "play" | "pause" => 18.,
        "folder" | "crop" | "microphone" | "keyboard" | "dot-circle" | "ai" => 17.,
        "timeline-plus" | "timeline-minus" => 14.,
        "prev" | "next" => 13.2,
        _ => 0.,
    } * EDITOR_SCALE;
    let inset = if nominal.ceil() == size {
        (size - nominal) / 2.
    } else {
        0.
    };
    cr.translate(x + inset, y + inset);
    let size = size - 2. * inset;
    // Keep intermediate face groups local even on a large timeline surface.
    cr.rectangle(-1., -1., size + 2., size + 2.);
    cr.clip();
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    let pen = Pen(cr);
    let name = name.strip_suffix("-symbolic").unwrap_or(name);
    // Preserve the original GTK names used by timeline tools.
    let name = match name {
        "cursor" => "timeline-pointer",
        "scissors" | "edit-cut" => "timeline-cut",
        "hand" => "timeline-hand",
        "edit-undo" => "timeline-undo",
        "edit-redo" => "timeline-redo",
        "edit-copy" => "timeline-duplicate",
        "split" => "timeline-split",
        "image-x-generic" => "timeline-picture",
        "waveform" => "timeline-wave",
        "export-video" => "camera-video",
        "export-file" => "pencil",
        "export-folder" => "folder",
        "export-check" => "check",
        "x" => "close",
        "magnet" => "timeline-magnet",
        "fit" => "timeline-fit",
        "lock" => "timeline-locked",
        "unlock" => "timeline-unlocked",
        "media" => "shelf-media",
        _ => name,
    };
    if let Some(kind) = name.strip_prefix("timeline-") {
        cr.scale(size / 24., size / 24.);
        cr.set_line_width((1.1 * EDITOR_SCALE * 24. / size).max(1.92));
        timeline(&pen, kind);
    } else if let Some(kind) = name.strip_prefix("shelf-") {
        cr.scale(size / 22., size / 22.);
        cr.set_line_width((if selected { 1.8 } else { 1.55 }) * 22. / 21.);
        shelf(&pen, kind, selected);
    } else {
        cr.scale(size / 20., size / 20.);
        let min_width = 1.25 * EDITOR_SCALE * 20. / size;
        let width = match name {
            "display" | "region" | "window" | "device" | "phone" | "speaker" | "speaker-muted"
            | "mic" | "mic-muted" | "camera" | "camera-muted" | "note" => {
                (1.25 * 20. / size).max(1.5)
            }
            "sun" | "moon" | "display-brightness" => 1.76,
            "export" | "arrow-up-right" => 2.,
            "preferences" | "settings" | "sliders" => min_width.max(1.82),
            "projects" | "record" | "dot-circle" | "media-record" => {
                (1.18 * EDITOR_SCALE * 20. / size).clamp(1.72, 2.38)
            }
            _ if size >= 28. * EDITOR_SCALE => 1.5,
            _ => 1.5_f64.clamp(min_width, 1.6 * EDITOR_SCALE * 20. / size),
        };
        cr.set_line_width(width);
        render(&pen, name);
    }
    let _ = cr.restore();
    cr.new_path();
    if let Some(path) = path {
        cr.append_path(&path);
    }
}

// EditorShelfSymbol.swift. The active rail uses both a heavier pen and
// different paths, including a longer third bar on the audio waveform.
fn shelf(p: &Pen<'_>, name: &str, selected: bool) {
    let cr = p.0;
    let a = if selected { 1. } else { 0. };
    match name {
        "media" => {
            p.rect(2., 6. + a * 0.5, 16., 12., 3.);
            let top = 3.5 - a * 0.5;
            p.path(&[(6., top), (17.5, top)]);
            p.quad(20.5, top, 20.5, 6.5);
            cr.line_to(20.5, 14.);
            cr.translate(a * 0.5, a * 0.5);
            p.path(&[(8.5, 10.), (12., 12.), (8.5, 14.)]);
            cr.close_path();
        }
        "title" => {
            let y = 4. - 0.45 * a;
            p.path(&[(4., y + 3.), (4., y + 1.)]);
            p.quad(4., y, 5., y);
            cr.line_to(17., y);
            p.quad(18., y, 18., y + 1.);
            cr.line_to(18., y + 3.);
            p.path(&[(11., y), (11., 18.)]);
            p.path(&[(8. - a * 0.5, 18.), (14. + a * 0.5, 18.)]);
        }
        "subtitle" => {
            p.rect(2., 4., 18., 14., 3.5);
            p.path(&[(5.4, 10.25), (8.6 + a, 10.25)]);
            p.path(&[(12. + a, 10.25), (16.6, 10.25)]);
            p.path(&[(5.4, 13.8), (12. - a, 13.8)]);
            p.path(&[(15. - a, 13.8), (16.6, 13.8)]);
        }
        "music" => {
            let lengths = [2. + a, 5. - a, 8. + a, 3.5 + a * 2.5, 1.5 + a];
            for (i, h) in lengths.into_iter().enumerate() {
                let x = (3 + 4 * i) as f64;
                p.path(&[(x, 11. - h), (x, 11. + h)]);
            }
        }
        "ai" => {
            let scale = if selected { 1. } else { 0.94 };
            cr.translate(11. * (1. - scale), 11. * (1. - scale));
            cr.scale(scale * 1.1, scale * 1.1);
            cr.set_line_width(1.5);
            return render(p, "sparkle");
        }
        _ => return,
    }
    p.outline();
}

// EditorTimelineGlyph.swift uses a 24-point coordinate system and outlines
// only. Keeping the paths in one stroke avoids dark seams at intersections.
fn timeline(p: &Pen<'_>, name: &str) {
    let cr = p.0;
    match name {
        "pointer" => {
            p.path(&[(4.5, 3.5), (20., 13.3), (13., 14.2), (9., 20.4)]);
            cr.close_path();
        }
        "cut" => {
            p.path(&[(20.5, 4.), (8., 16.)]);
            p.path(&[(14., 14.), (20., 20.)]);
            p.path(&[(8., 8.), (10., 10.)]);
            p.circle(6.5, 6.5, 3.5);
            p.circle(6.5, 17.5, 3.5);
        }
        "hand" => {
            cr.scale(1.2, 1.2);
            p.path(&[(6., 10.7), (6., 4.2)]);
            p.quad(7.35, 1., 8.8, 4.2);
            cr.line_to(8.8, 9.);
            p.path(&[(8.8, 5.2), (8.8, 2.8)]);
            p.quad(10.25, 0.45, 11.65, 2.8);
            cr.line_to(11.65, 8.7);
            cr.move_to(11.65, 4.4);
            p.quad(13., 1.63, 14.41, 4.4);
            cr.line_to(14.41, 9.3);
            cr.move_to(14.41, 6.9);
            p.quad(15.8, 4., 17., 6.9);
            cr.line_to(17., 11.1);
            p.quad(17., 18.3, 11.4, 18.3);
            p.quad(7.75, 18.4, 5.8, 15.4);
            cr.line_to(2.5, 10.4);
            p.quad(1.5, 7.5, 4.05, 8.6);
            cr.line_to(6., 10.7);
            cr.scale(1. / 1.2, 1. / 1.2);
        }
        "undo" | "redo" => {
            if name == "redo" {
                cr.translate(24., 0.);
                cr.scale(-1., 1.);
            }
            cr.move_to(4., 9.);
            cr.arc(14., 14., 5., -FRAC_PI_2, FRAC_PI_2);
            cr.line_to(9., 19.);
            p.path(&[(9., 4.), (4., 9.), (9., 14.)]);
        }
        "trash" => {
            p.path(&[(3.8, 6.), (20.2, 6.)]);
            p.path(&[(9., 6.), (9., 3.), (15., 3.), (15., 6.)]);
            p.path(&[(5.7, 6.), (6.5, 19.)]);
            p.quad(6.6, 20.8, 8.5, 20.8);
            cr.line_to(15.5, 20.8);
            p.quad(17.4, 20.8, 17.5, 19.);
            cr.line_to(18.3, 6.);
            for x in [10., 14.] {
                p.path(&[(x, 10.), (x, 17.)]);
            }
        }
        "minus" | "plus" => {
            p.path(&[(5., 12.), (19., 12.)]);
            if name == "plus" {
                p.path(&[(12., 5.), (12., 19.)]);
            }
        }
        "split" => {
            p.path(&[(12., 2.), (12., 22.)]);
            for _ in 0..2 {
                p.path(&[(8., 6.), (4., 6.)]);
                p.quad(3., 6., 3., 7.);
                cr.line_to(3., 17.);
                p.quad(3., 18., 4., 18.);
                cr.line_to(8., 18.);
                p.path(&[(7., 10.), (7., 14.)]);
                cr.translate(24., 0.);
                cr.scale(-1., 1.);
            }
        }
        "freeze-frame" => {
            p.rect(3.5, 5.5, 17., 13., 2.5);
            p.path(&[(10., 10.), (10., 14.)]);
            p.path(&[(14., 10.), (14., 14.)]);
            p.path(&[(12., 5.5), (12., 3.)]);
            p.path(&[(12., 18.5), (12., 21.)]);
        }
        "picture-track" => {
            p.rect(2., 4.4, 20., 15.2, 3.6);
            p.path(&[(10., 9.), (15., 12.), (10., 15.)]);
            cr.close_path();
        }
        "layers" => {
            p.rect(7., 7., 14., 14., 3.);
            p.path(&[(3., 16.), (3., 6.)]);
            p.quad(3., 3., 6., 3.);
            cr.line_to(15., 3.);
        }
        "title" => {
            p.path(&[(3.5, 7.), (3.5, 4.), (20.5, 4.), (20.5, 7.)]);
            p.path(&[(12., 4.), (12., 20.)]);
            p.path(&[(8., 20.), (16., 20.)]);
        }
        "video" => {
            p.rect(2.5, 5.5, 14., 13., 2.);
            p.path(&[(16.5, 10.), (22., 6.5), (22., 17.5), (16.5, 14.)]);
        }
        "caption" => {
            p.rect(2., 5., 20., 14., 2.5);
            p.path(&[(6.5, 10.5), (8.2, 10.5)]);
            p.path(&[(12., 10.5), (17.5, 10.5)]);
            p.path(&[(6.5, 14.5), (12.8, 14.5)]);
            p.path(&[(16.2, 14.5), (17.5, 14.5)]);
        }
        "spark" => {
            cr.move_to(10.1, 4.5);
            p.quad(11.3, 12., 18., 13.);
            p.quad(11.3, 14.1, 10.1, 21.2);
            p.quad(9., 14.1, 2., 13.);
            p.quad(9., 12., 10.1, 4.5);
            cr.close_path();
            p.path(&[(18.4, 2.), (18.4, 8.)]);
            p.path(&[(15.4, 5.), (21.4, 5.)]);
            p.path(&[(19.4, 16.4), (19.4, 20.4)]);
            p.path(&[(17.4, 18.4), (21.4, 18.4)]);
        }
        "music" => {
            p.path(&[(9., 17.), (9., 5.), (20., 3.), (20., 15.)]);
            for (x, y) in [(0., 0.), (11., -2.)] {
                cr.translate(x, y);
                cr.move_to(9., 17.);
                cr.curve_to(9.041, 18.262, 8.312, 19.423, 7.157, 19.934);
                cr.curve_to(6.003, 20.446, 4.653, 20.206, 3.746, 19.328);
                cr.curve_to(2.838, 18.449, 2.554, 17.109, 3.028, 15.938);
                cr.curve_to(3.501, 14.767, 4.637, 14.001, 5.9, 14.);
                cr.line_to(9., 14.);
                cr.translate(-x, -y);
            }
            p.path(&[(9., 9.), (20., 7.)]);
        }
        "wave" => {
            for (x, h) in [
                (2., 2.),
                (6., 6.),
                (10., 9.),
                (14., 5.),
                (18., 8.),
                (22., 2.),
            ] {
                p.path(&[(x, 12. - h), (x, 12. + h)]);
            }
        }
        "picture" => {
            p.rect(3., 3.5, 18., 17., 2.);
            p.path(&[(3., 16.), (8., 12.), (11., 15.), (16., 10.), (21., 16.)]);
            p.circle(8.5, 8., 1.5);
        }
        "cube" => {
            p.path(&[
                (12., 2.),
                (3., 7.),
                (3., 17.),
                (12., 22.),
                (21., 17.),
                (21., 7.),
            ]);
            cr.close_path();
            p.path(&[(3., 7.), (12., 12.), (21., 7.)]);
            p.path(&[(12., 12.), (12., 22.)]);
        }
        "motion" => {
            cr.move_to(3., 17.);
            p.quad(10., 15., 10., 10.);
            p.quad(10., 5., 14., 5.);
            p.quad(18., 5., 17., 10.);
            p.quad(16., 15., 15., 16.);
            p.quad(15., 19., 21., 19.);
            p.path(&[(3., 13.), (3., 17.), (7., 17.)]);
            p.path(&[(17., 22.), (21., 19.), (19., 15.)]);
        }
        "lens" => {
            p.circle(12., 12., 8.5);
            p.circle(12., 12., 3.5);
        }
        "zoom" | "focus" => {
            for _ in 0..4 {
                cr.move_to(3., 9.);
                cr.arc(5., 5., 2., PI, PI + FRAC_PI_2);
                cr.line_to(9., 3.);
                cr.translate(24., 0.);
                cr.rotate(FRAC_PI_2);
            }
            p.circle(12., 12., 4.);
        }
        "eye-off" => {
            p.path(&[(3., 3.), (21., 21.)]);
            cr.move_to(9., 5.);
            p.quad(16., 3., 22., 12.);
            cr.line_to(19.5, 15.);
            p.path(&[(5., 7.), (2., 12.)]);
            p.quad(8., 21., 16., 18.);
            cr.move_to(10., 10.);
            cr.curve_to(9.452, 11.147, 9.687, 12.515, 10.586, 13.414);
            cr.curve_to(11.485, 14.313, 12.853, 14.548, 14., 14.);
        }
        "sound" | "mute" => {
            p.path(&[
                (3., 9.),
                (7., 9.),
                (12., 5.),
                (12., 19.),
                (7., 15.),
                (3., 15.),
            ]);
            cr.close_path();
            if name == "mute" {
                p.path(&[(16., 10.), (21., 15.)]);
                p.path(&[(21., 10.), (16., 15.)]);
            } else {
                cr.move_to(15.7, 9.);
                p.quad(18.7, 12., 15.7, 15.);
                cr.move_to(18.7, 6.);
                p.quad(24.5, 12., 18.7, 18.);
            }
        }
        "fit" => {
            p.path(&[(3., 5.), (3., 19.)]);
            p.path(&[(21., 5.), (21., 19.)]);
            p.path(&[(6., 12.), (18., 12.)]);
            p.path(&[(9., 9.), (6., 12.), (9., 15.)]);
            p.path(&[(15., 9.), (18., 12.), (15., 15.)]);
        }
        "stack" => {
            p.path(&[(2., 7.), (12., 2.5), (22., 7.), (12., 11.5)]);
            cr.close_path();
            p.path(&[(3., 11.8), (12., 15.8), (21., 11.8)]);
            p.path(&[(3., 16.4), (12., 20.4), (21., 16.4)]);
        }
        "magnet" => {
            p.path(&[(4., 3.5), (9., 3.5), (9., 12.5)]);
            cr.arc_negative(12., 12.5, 3., PI, 0.);
            cr.line_to(15., 3.5);
            cr.line_to(20., 3.5);
            cr.arc(12., 12.5, 8., 0., PI);
            cr.close_path();
            p.path(&[(4., 8.), (9., 8.)]);
            p.path(&[(15., 8.), (20., 8.)]);
        }
        "down" => p.path(&[(6., 9.), (12., 15.), (18., 9.)]),
        "right" => p.path(&[(9.5, 6.), (15.5, 12.), (9.5, 18.)]),
        "left" => p.path(&[(14.5, 6.), (8.5, 12.), (14.5, 18.)]),
        "copy" | "duplicate" => {
            p.rect(9., 9., 12., 12., 2.);
            p.path(&[(15., 6.), (15., 5.)]);
            p.quad(15., 3., 13., 3.);
            cr.line_to(5., 3.);
            p.quad(3., 3., 3., 5.);
            cr.line_to(3., 13.);
            p.quad(3., 15., 5., 15.);
            cr.line_to(6., 15.);
            if name == "duplicate" {
                p.path(&[(12.5, 15.), (17.5, 15.)]);
                p.path(&[(15., 12.5), (15., 17.5)]);
            }
        }
        "locked" | "unlocked" => {
            p.rect(4.5, 10.75, 15., 10.5, 2.75);
            cr.move_to(7.5, 10.75);
            let end = if name == "locked" {
                TAU
            } else {
                TAU - PI / 18.
            };
            cr.arc(12., 7.25, 4.5, PI, end);
            if name == "locked" {
                cr.line_to(16.5, 10.75);
            }
        }
        "eye" => {
            cr.move_to(2., 12.);
            p.quad(12., -3., 22., 12.);
            p.quad(12., 27., 2., 12.);
            cr.close_path();
            p.circle(12., 12., 3.);
        }
        "check" => p.path(&[(4., 12.), (9., 17.), (20., 6.)]),
        "keyboard" => {
            p.rect(2., 5., 20., 14., 3.);
            for x in [6., 10., 14., 18.] {
                p.path(&[(x, 10.), (x, 10.25)]);
            }
            p.path(&[(8., 14.), (16., 14.)]);
        }
        _ => return,
    }
    p.outline();
}

fn render(p: &Pen<'_>, name: &str) {
    let cr = p.0;
    match name {
        "display" | "video-display" => {
            p.panel(2.5, 4., 15., 10., 2.);
            p.line(&[(10., 14.), (10., 16.5)]);
            p.line(&[(7., 16.5), (13., 16.5)]);
        }
        "window" => {
            p.rect(3., 4., 14., 3.5, 1.5);
            p.face();
            cr.new_path();
            p.rect(3., 4., 14., 12., 2.);
            p.outline();
            p.line(&[(3., 7.5), (17., 7.5)]);
            p.dot(5.5, 5.8, 0.86);
            p.dot(7.7, 5.8, 0.86);
        }
        "region" | "target" | "frame" | "spotlight" => {
            for _ in 0..4 {
                p.line(&[(3.5, 7.), (3.5, 4.5), (4.5, 3.5), (7., 3.5)]);
                cr.translate(20., 0.);
                cr.rotate(FRAC_PI_2);
            }
            if name != "region" {
                p.circle(10., 10., 2.5);
                p.shape();
            }
        }
        "device" | "phone" => {
            p.panel(6., 3., 8., 14., 2.);
            p.rect(8.5, 14.5, 3., 1., 0.5);
            p.fill();
        }
        "mic" | "microphone" | "mic-muted" | "audio-input-microphone" => {
            p.panel(7.5, 3., 5., 9., 2.5);
            cr.arc_negative(10., 10., 5., PI, 0.);
            p.outline();
            p.line(&[(10., 15.), (10., 17.)]);
            if name == "mic-muted" {
                p.line(&[(3., 3.), (17., 17.)]);
            }
        }
        "camera" | "camera-muted" | "camera-video" => {
            p.panel(2.5, 5., 11., 10., 2.);
            p.line(&[(13.5, 9.), (17.5, 6.5), (17.5, 13.5), (13.5, 11.)]);
            if name == "camera-muted" {
                p.line(&[(3., 3.), (17., 17.)]);
            }
        }
        "audio-volume-high" | "audio-volume-muted" | "mute" | "volume" => {
            p.path(&[
                (1.45, 7.3),
                (5.65, 7.3),
                (10., 3.5),
                (10., 16.5),
                (5.65, 12.7),
                (1.45, 12.7),
            ]);
            cr.close_path();
            p.shape();
            if matches!(name, "mute" | "audio-volume-muted") {
                p.path(&[(13.5, 7.7), (18., 12.2)]);
                p.path(&[(18., 7.7), (13.5, 12.2)]);
            } else {
                cr.move_to(13.35, 7.4);
                p.quad(15.55, 10., 13.35, 12.6);
                cr.move_to(16., 4.8);
                p.quad(20.1, 10., 16., 15.2);
            }
            p.outline();
        }
        "speaker" | "speaker-muted" => {
            p.path(&[
                (3.5, 8.),
                (6.5, 8.),
                (10.5, 5.),
                (10.5, 15.),
                (6.5, 12.),
                (3.5, 12.),
            ]);
            cr.close_path();
            p.shape();
            if name == "speaker-muted" {
                p.line(&[(13., 8.), (17., 12.)]);
                p.line(&[(17., 8.), (13., 12.)]);
            } else {
                cr.arc(13.5, 10., 2.5, -FRAC_PI_2, FRAC_PI_2);
                p.outline();
            }
        }
        "note" => {
            p.panel(4., 3.5, 12., 13., 2.);
            for (y, end) in [(7.5, 13.), (10.5, 13.), (13.5, 10.5)] {
                p.line(&[(7., y), (end, y)]);
            }
        }
        "dots" | "more" | "view-more" | "ellipsis" => {
            for x in [5., 10., 15.] {
                p.dot(x, 10., 1.66);
            }
        }
        "grip" => {
            for x in [7.6, 12.4] {
                for y in [5., 10., 15.] {
                    p.dot(x, y, 1.25);
                }
            }
        }
        "recorder-play" => {
            p.path(&[(6., 3.5), (17., 10.), (6., 16.5)]);
            p.fill();
        }
        "recorder-pause" => {
            for x in [5.5, 11.5] {
                p.rect(x, 4.5, 3., 11., 1.);
                p.fill();
            }
        }
        "record" | "media-record" | "dot-circle" => {
            p.circle(10., 10., 7.98);
            p.outline();
            p.dot(10., 10., 4.6);
        }
        "stop" => {
            p.rect(3.4, 3.4, 13.2, 13.2, 3.3);
            p.fill();
        }
        "pause" => {
            for x in [4.4, 11.95] {
                p.rect(x, 3.3, 3.65, 13.4, 1.2);
                p.fill();
            }
        }
        "play" | "next" | "prev" | "media-skip-backward" | "media-skip-forward" => {
            if matches!(name, "prev" | "media-skip-backward") {
                cr.translate(20., 0.);
                cr.scale(-1., 1.);
            }
            let skip = name != "play";
            let half = if skip { 6. } else { 7.85 };
            let r = half * 0.32;
            let x = if skip { 2.9 } else { 4.9 };
            let tip = x + 1.56 * half;
            cr.move_to(x, 10. - half + r);
            p.quad(x, 10. - half - r * 0.27, x + r, 10. - half + r * 0.43);
            cr.line_to(tip - r * 0.4, 10. - r * 0.67);
            p.quad(tip + r * 0.68, 10., tip - r * 0.4, 10. + r * 0.67);
            cr.line_to(x + r, 10. + half - r * 0.43);
            p.quad(x, 10. + half + r * 0.27, x, 10. + half - r);
            cr.close_path();
            if skip {
                p.rect(14.3, 4.1, 2.35, 11.8, 1.07);
            }
            p.fill();
        }
        "mirror" => {
            p.line(&[(10., 2.5), (10., 17.5)]);
            p.path(&[(7.2, 5.), (2., 14.8), (7.2, 14.8)]);
            cr.close_path();
            p.outline();
            p.path(&[(12.8, 5.), (18., 14.8), (12.8, 14.8)]);
            cr.close_path();
            p.shape();
        }
        "wand" | "wand.and.stars" | "wand.and.rays" => {
            // AppLineIcon.Drawing.wand uses a solid accent under the top star.
            p.path(&[
                (14.5, 1.8),
                (15.2, 3.05),
                (16.45, 3.75),
                (15.2, 4.45),
                (14.5, 5.7),
                (13.8, 4.45),
                (12.55, 3.75),
                (13.8, 3.05),
            ]);
            cr.close_path();
            p.fill();
            p.path(&[(4., 16.), (12.5, 7.5)]);
            p.path(&[(11., 6.), (14., 9.)]);
            p.path(&[(14.5, 2.5), (14.5, 5.)]);
            p.path(&[(13.25, 3.75), (15.75, 3.75)]);
            p.path(&[(16.5, 9.), (16.5, 11.)]);
            p.path(&[(15.5, 10.), (17.5, 10.)]);
            p.outline();
        }
        "ai" | "sparkle" | "system-run" => {
            cr.move_to(10., 3.5);
            cr.curve_to(10.6, 6.8, 13.2, 9.4, 16.5, 10.);
            cr.curve_to(13.2, 10.6, 10.6, 13.2, 10., 16.5);
            cr.curve_to(9.4, 13.2, 6.8, 10.6, 3.5, 10.);
            cr.curve_to(6.8, 9.4, 9.4, 6.8, 10., 3.5);
            cr.close_path();
            p.shape();
        }
        "arrow-right" | "arrow-down" | "arrow-left" | "arrow-up" => {
            cr.translate(10., 10.);
            cr.rotate(match name {
                "arrow-down" => FRAC_PI_2,
                "arrow-left" => PI,
                "arrow-up" => -FRAC_PI_2,
                _ => 0.,
            });
            p.line(&[(-7., 0.), (7., 0.)]);
            p.line(&[(1.5, -5.5), (7., 0.), (1.5, 5.5)]);
        }
        "folder" | "folder-plus" | "folder-open" | "document-open" => {
            p.rect(3., 6.8, 14., 9.2, 1.5);
            p.face();
            cr.new_path();
            cr.move_to(3., 6.5);
            p.quad(3., 5., 4.5, 5.);
            cr.line_to(7.7, 5.);
            cr.line_to(9.3, 6.8);
            cr.line_to(15.5, 6.8);
            p.quad(17., 6.8, 17., 8.3);
            cr.line_to(17., 14.5);
            p.quad(17., 16., 15.5, 16.);
            cr.line_to(4.5, 16.);
            p.quad(3., 16., 3., 14.5);
            cr.close_path();
            if name == "folder-plus" {
                p.path(&[(7.5, 11.5), (12.5, 11.5)]);
                p.path(&[(10., 9.), (10., 14.)]);
            }
            p.outline();
        }
        "list" => {
            for y in [6., 10., 14.] {
                p.circle(4.5, y, 0.35);
                p.path(&[(7.5, y), (16., y)]);
            }
            p.outline();
        }
        "appearance" | "half-circle" => {
            cr.arc_negative(10., 10., 6.5, -FRAC_PI_2, -PI - FRAC_PI_2);
            cr.close_path();
            let _ = cr.fill_preserve();
            p.circle(10., 10., 6.5);
            p.outline();
        }
        "subtitle-bold" => {
            // Solid B with two open counters. Font hinting and fallback
            // differ across X11 desktops, so use the toolbar's line grid.
            cr.set_fill_rule(cairo::FillRule::EvenOdd);
            cr.move_to(4., 3.);
            cr.line_to(10.1, 3.);
            cr.curve_to(16.1, 3., 16.7, 8.1, 13.2, 9.5);
            cr.curve_to(17.6, 10.6, 16.9, 17., 10.4, 17.);
            cr.line_to(4., 17.);
            cr.close_path();
            cr.move_to(7., 5.3);
            cr.line_to(10., 5.3);
            cr.curve_to(13.2, 5.3, 13.2, 8.6, 10., 8.6);
            cr.line_to(7., 8.6);
            cr.close_path();
            cr.move_to(7., 10.7);
            cr.line_to(10.2, 10.7);
            cr.curve_to(14., 10.7, 14., 14.6, 10.2, 14.6);
            cr.line_to(7., 14.6);
            cr.close_path();
            let _ = cr.fill();
        }
        "bold" => {
            p.path(&[(6., 4.), (6., 16.), (11., 16.)]);
            cr.curve_to(15.8, 16., 15.8, 9.5, 11., 9.5);
            cr.line_to(6., 9.5);
            cr.move_to(10.5, 9.5);
            cr.curve_to(14.6, 9.5, 14.6, 4., 10.5, 4.);
            cr.line_to(6., 4.);
            p.outline();
        }
        "import" | "download" | "document-save" => {
            p.line(&[(10., 3.), (10., 12.5)]);
            p.line(&[(6.5, 9.), (10., 12.5), (13.5, 9.)]);
            p.line(&[(4., 12.), (4., 16.), (16., 16.), (16., 12.)]);
        }
        "bookmark" | "bookmark-new" => {
            p.path(&[
                (5.5, 3.5),
                (14.5, 3.5),
                (14.5, 16.5),
                (10., 13.),
                (5.5, 16.5),
            ]);
            cr.close_path();
            p.shape();
        }
        "plus" | "list-add" | "minus" => {
            if name != "minus" {
                p.line(&[(10., 4.), (10., 16.)]);
            }
            p.line(&[(4., 10.), (16., 10.)]);
        }
        "export" | "arrow-up-right" => {
            p.line(&[(4., 16.), (15.9, 4.1)]);
            p.line(&[(5.7, 4.1), (15.9, 4.1), (15.9, 14.3)]);
        }
        "export-submit" => {
            p.path(&[(10., 12.5), (10., 3.5)]);
            p.path(&[(6.5, 7.), (10., 3.5), (13.5, 7.)]);
            p.path(&[(4., 11.), (4., 15.5)]);
            p.quad(4., 16.5, 5., 16.5);
            cr.line_to(15., 16.5);
            p.quad(16., 16.5, 16., 15.5);
            cr.line_to(16., 11.);
            p.outline();
        }
        "export-reveal" => {
            p.rect(4., 7., 9., 9., 1.5);
            p.face();
            cr.new_path();
            p.path(&[(8., 12.), (15.5, 4.5)]);
            p.path(&[(10.5, 4.5), (15.5, 4.5), (15.5, 9.5)]);
            p.path(&[(13., 12.), (13., 14.5)]);
            p.quad(13., 16., 11.5, 16.);
            cr.line_to(5.5, 16.);
            p.quad(4., 16., 4., 14.5);
            cr.line_to(4., 8.5);
            p.quad(4., 7., 5.5, 7.);
            cr.line_to(8., 7.);
            p.outline();
        }
        "export-again" => {
            cr.arc_negative(10., 10., 5.5, -40_f64.to_radians(), -320_f64.to_radians());
            p.path(&[(15.5, 3.5), (15.5, 6.6), (12.4, 6.6)]);
            p.outline();
        }
        "replay" => {
            cr.arc(10., 10.9, 6.35, -FRAC_PI_2, 204_f64.to_radians());
            p.line(&[(11.7, 1.9), (9., 4.55), (11.7, 7.2)]);
        }
        "settings-back" => {
            p.line(&[(16., 10.), (4., 10.)]);
            p.line(&[(8.5, 5.5), (4., 10.), (8.5, 14.5)]);
        }
        "editor-layout" => {
            p.rect(3., 12.5, 14., 3.5, 1.5);
            p.face();
            cr.new_path();
            p.rect(3., 4., 14., 12., 2.);
            p.path(&[(3., 12.5), (17., 12.5)]);
            p.line(&[(7., 4.), (7., 12.5)]);
        }
        "export-donate" => {
            p.path(&[(4., 8.), (14., 8.), (14., 12.)]);
            cr.arc(10., 12., 4., 0., PI);
            cr.close_path();
            p.face();
            cr.move_to(14., 9.);
            cr.arc(15., 11., 2., -FRAC_PI_2, FRAC_PI_2);
            cr.line_to(14., 13.);
            p.path(&[(7., 3.5), (7., 5.5)]);
            p.path(&[(10., 3.5), (10., 5.5)]);
            p.outline();
        }
        "export-audio" => {
            for (x, half) in [
                (3., 1.5),
                (6., 4.),
                (9., 6.5),
                (12., 3.),
                (15., 5.),
                (17.5, 1.5),
            ] {
                p.path(&[(x, 10. - half), (x, 10. + half)]);
            }
            p.outline();
        }
        "clock" => {
            p.circle(10., 10., 6.5);
            p.shape();
            p.line(&[(10., 6.5), (10., 10.), (12.5, 11.5)]);
            p.dot(10., 10., 0.9);
        }
        "check" => p.line(&[(4.5, 10.5), (8., 14.), (15.5, 6.)]),
        "close" => {
            p.line(&[(5.5, 5.5), (14.5, 14.5)]);
            p.line(&[(5.5, 14.5), (14.5, 5.5)]);
        }
        "go-down" | "chevron-down" | "chevron-up" | "chevron-right" | "chevron-left" => {
            cr.translate(10., 10.);
            cr.rotate(match name {
                "chevron-up" => PI,
                "chevron-left" => FRAC_PI_2,
                "chevron-right" => -FRAC_PI_2,
                _ => 0.,
            });
            p.line(&[(-5., -2.), (0., 3.), (5., -2.)]);
        }
        "settings" | "preferences" | "sliders" => {
            for (x, y) in [(6.6, 5.65), (13.4, 14.35)] {
                p.line(&[(1.65, y), (x - 2.8, y)]);
                p.line(&[(x + 2.8, y), (18.35, y)]);
                p.circle(x, y, 2.8);
                p.tint(0.155);
                p.outline();
            }
        }
        "sun" | "display-brightness" => {
            p.circle(10., 10., 4.15);
            p.shape();
            for i in 0..8 {
                let a = i as f64 * PI / 4. - PI / 5.;
                let (dy, dx) = a.sin_cos();
                p.path(&[
                    (10. + 6.86 * dx, 10. + 6.86 * dy),
                    (10. + 8.8 * dx, 10. + 8.8 * dy),
                ]);
            }
            p.outline();
        }
        "moon" => {
            cr.move_to(9.36, 2.15);
            cr.curve_to(8.38, 7.36, 12.64, 11.62, 17.85, 10.64);
            cr.curve_to(17.48, 14.84, 14.18, 17.85, 10., 17.85);
            cr.curve_to(5.65, 17.85, 2.15, 14.35, 2.15, 10.);
            cr.curve_to(2.15, 5.82, 5.16, 2.52, 9.36, 2.15);
            cr.close_path();
            let _ = cr.fill_preserve();
            p.outline();
        }
        "bolt" | "bolt-circle" | "lightning" => {
            if name == "bolt-circle" {
                // Retain a full height bolt inside the light preference ring.
                p.circle(10., 10., 8.9);
                cr.set_line_width(1.8);
                let _ = cr.save();
                cr.push_group();
                p.outline();
                let _ = cr.pop_group_to_source();
                let _ = cr.paint_with_alpha(0.16);
                let _ = cr.restore();
                cr.translate(10., 10.);
                cr.scale(12. / 18., 12. / 18.);
                cr.translate(-10., -10.);
            }
            cr.move_to(11.6, 1.65);
            cr.curve_to(12.25, 0.8, 13.35, 1.32, 13., 2.5);
            cr.line_to(11.3, 8.35);
            cr.line_to(15.65, 8.35);
            p.quad(17.35, 8.35, 16.25, 9.85);
            cr.line_to(8.4, 18.35);
            cr.curve_to(7.75, 19.2, 6.65, 18.68, 7., 17.5);
            cr.line_to(8.7, 11.65);
            cr.line_to(4.35, 11.65);
            p.quad(2.65, 11.65, 3.75, 10.15);
            cr.close_path();
            p.fill();
        }
        "pencil" | "document-edit" => {
            p.path(&[(12.5, 4.5), (15.5, 7.5), (8., 15.), (5., 15.), (5., 12.)]);
            cr.close_path();
            p.shape();
            p.line(&[(11., 6.), (14., 9.)]);
        }
        "projects" => {
            p.path(&[(1.7, 6.), (10., 2.), (18.3, 6.), (10., 10.)]);
            cr.close_path();
            p.tint(0.155);
            p.path(&[(2.2, 10.25), (10., 14.05), (17.8, 10.25)]);
            p.path(&[(3., 14.7), (10., 18.1), (17., 14.7)]);
            p.outline();
        }
        "layers" | "stack" | "view-paged" => {
            p.path(&[(10., 3.5), (17., 7.3), (10., 11.1), (3., 7.3)]);
            cr.close_path();
            p.shape();
            p.line(&[(3., 11.2), (10., 15.), (17., 11.2)]);
        }
        "music" | "audio-x-generic" => {
            for (x, h) in [
                (3., 1.5),
                (6., 4.),
                (9., 6.5),
                (12., 3.),
                (15., 5.),
                (17.5, 1.5),
            ] {
                p.line(&[(x, 10. - h), (x, 10. + h)]);
            }
        }
        "title" | "text" | "font-x-generic" => {
            p.line(&[(5., 5.5), (5., 4.), (15., 4.), (15., 5.5)]);
            p.line(&[(10., 4.), (10., 16.)]);
            p.line(&[(8., 16.), (12., 16.)]);
        }
        "subtitle" | "subtitles" | "font-select" => {
            p.panel(2.5, 4.5, 15., 11., 2.);
            p.line(&[(6., 11.5), (10., 11.5)]);
            p.line(&[(12., 11.5), (14., 11.5)]);
            p.line(&[(6., 8.5), (14., 8.5)]);
        }
        "opening" | "video-x-generic" | "video" => {
            p.panel(3., 4., 14., 12., 2.);
            p.path(&[(8.5, 7.5), (12.5, 10.), (8.5, 12.5)]);
            cr.close_path();
            let _ = cr.fill_preserve();
            p.outline();
        }
        "image" | "photo" => {
            let slope = [
                (3.5, 14.5),
                (7.5, 10.5),
                (10.5, 13.5),
                (12.5, 11.5),
                (16.5, 15.5),
            ];
            p.path(&slope);
            cr.line_to(16., 16.);
            cr.line_to(4., 16.);
            cr.close_path();
            p.face();
            cr.new_path();
            p.dot(7.5, 8.5, 1.5);
            p.rect(3., 4., 14., 12., 2.);
            p.circle(7.5, 8.5, 1.3);
            p.line(&slope);
        }
        "mask" | "view-conceal" => {
            cr.arc(10., 10., 6.5, -FRAC_PI_2, FRAC_PI_2);
            cr.close_path();
            p.face();
            cr.new_path();
            cr.arc_negative(10., 10., 6.5, -FRAC_PI_2, -PI - FRAC_PI_2);
            p.outline();
            for (x, y, r) in [
                (12.4, 6.6, 0.8),
                (15., 9.2, 0.8),
                (12.6, 11.2, 0.8),
                (14.6, 13.6, 0.8),
                (11.6, 14.6, 0.7),
            ] {
                p.dot(x, y, r);
            }
        }
        "zoom-in" | "zoom-out" | "zoom" | "zoom-original" | "search" => {
            p.circle(8.5, 8.5, 5.);
            p.shape();
            p.line(&[(12.3, 12.3), (16.5, 16.5)]);
            if name != "search" {
                p.line(&[(6.5, 8.5), (10.5, 8.5)]);
            }
            if !matches!(name, "search" | "zoom-out") {
                p.line(&[(8.5, 6.5), (8.5, 10.5)]);
            }
        }
        "view-list" | "panel-left" | "panel-right" | "view-dual" | "sidebar" => {
            let left = matches!(name, "view-list" | "panel-left" | "sidebar");
            let edge = if left { 6.85 } else { 13.15 };
            p.rect(if left { 2. } else { 13.3 }, 3.85, 4.7, 12.3, 1.8);
            p.face();
            cr.new_path();
            p.rect(1.65, 3.4, 16.7, 13.2, 2.75);
            p.outline();
            p.line(&[(edge, 3.85), (edge, 16.15)]);
        }
        "object-rotate-right" | "cube" => {
            p.path(&[
                (10., 3.),
                (16.5, 6.5),
                (16.5, 13.5),
                (10., 17.),
                (3.5, 13.5),
                (3.5, 6.5),
            ]);
            cr.close_path();
            p.shape();
            p.line(&[(3.5, 6.5), (10., 10.), (16.5, 6.5)]);
            p.line(&[(10., 10.), (10., 17.)]);
        }
        "grid" | "view-grid" => {
            for v in [7.1, 12.9] {
                p.line(&[(v, 2.3), (v, 17.7)]);
                p.line(&[(2.3, v), (17.7, v)]);
            }
        }
        "pip" | "wide-monitor" | "narrow-monitor" => {
            p.rect(2.4, 4., 15.2, 12., 2.5);
            if name == "narrow-monitor" {
                p.path(&[(6.3, 4.), (6.3, 16.)]);
                p.path(&[(13.7, 4.), (13.7, 16.)]);
            } else {
                p.rect(6.5, 7.2, 7., 5.6, 1.1);
            }
            p.outline();
        }
        "fit-preview" | "aspect" => {
            p.rect(1.75, 3.6, 16.5, 12.8, 2.74);
            p.path(&[(4.8, 9.25), (4.8, 6.75), (8.35, 6.75)]);
            p.path(&[(11.65, 13.25), (15.2, 13.25), (15.2, 10.75)]);
            p.outline();
        }
        "layout" => {
            p.rect(3., 4., 14., 12., 2.);
            p.outline();
            p.panel(6., 7., 8., 6., 1.);
        }
        "contract" => {
            p.path(&[(10.8, 4.), (10.8, 9.2), (16., 9.2)]);
            p.path(&[(10.8, 9.2), (16.5, 3.5)]);
            p.path(&[(9.2, 16.), (9.2, 10.8), (4., 10.8)]);
            p.path(&[(9.2, 10.8), (3.5, 16.5)]);
            p.outline();
        }
        "view-fullscreen" | "fullscreen" | "expand" => {
            p.line(&[(11.5, 4.), (16., 4.), (16., 8.5)]);
            p.line(&[(16., 4.), (11., 9.)]);
            p.line(&[(8.5, 16.), (4., 16.), (4., 11.5)]);
            p.line(&[(4., 16.), (9., 11.)]);
        }
        "zoom-fit-best" => {
            for x in [3.5, 16.5] {
                p.line(&[(x, 5.), (x, 15.)]);
            }
            p.line(&[(6.5, 10.), (13.5, 10.)]);
            p.line(&[(8.5, 8.), (6.5, 10.), (8.5, 12.)]);
            p.line(&[(11.5, 8.), (13.5, 10.), (11.5, 12.)]);
        }
        "crop" => {
            p.path(&[(4.95, 1.3), (4.95, 12.85)]);
            p.quad(4.95, 15.05, 7.15, 15.05);
            cr.line_to(18.7, 15.05);
            p.path(&[(1.3, 4.95), (2.05, 4.95)]);
            p.path(&[(8., 4.95), (12.85, 4.95)]);
            p.quad(15.05, 4.95, 15.05, 7.15);
            cr.line_to(15.05, 12.);
            p.path(&[(15.05, 15.1), (15.05, 18.7)]);
            p.outline();
        }
        "media-playlist-repeat" | "repeat" => {
            for _ in 0..2 {
                cr.move_to(2.35, 9.);
                cr.line_to(2.35, 8.);
                p.quad(2.35, 5.1, 5.5, 5.1);
                cr.line_to(16.4, 5.1);
                p.outline();
                p.line(&[(13.4, 2.1), (16.4, 5.1), (13.4, 8.1)]);
                cr.translate(20., 20.);
                cr.rotate(PI);
            }
        }
        "eye" | "eye-off" => {
            cr.move_to(2.5, 10.);
            p.quad(10., 2., 17.5, 10.);
            p.quad(10., 18., 2.5, 10.);
            cr.close_path();
            p.shape();
            if name == "eye" {
                p.circle(10., 10., 2.2);
                let _ = cr.fill_preserve();
                p.outline();
            } else {
                p.line(&[(4., 16.), (16., 4.)]);
            }
        }
        "select" => {
            p.path(&[(5., 3.5), (15.5, 9.), (10.9, 10.2), (8.8, 15.)]);
            cr.close_path();
            p.shape();
        }
        "trim-left" | "trim-right" => {
            if name == "trim-right" {
                cr.translate(20., 0.);
                cr.scale(-1., 1.);
            }
            p.line(&[(8.5, 3.), (8.5, 17.)]);
            p.line(&[(11.5, 5.5), (16., 5.5), (16., 14.5), (11.5, 14.5)]);
            p.line(&[(3.5, 7.), (6., 10.), (3.5, 13.)]);
        }
        "undo" | "redo" => {
            if name.ends_with("redo") {
                cr.translate(20., 0.);
                cr.scale(-1., 1.);
            }
            p.line(&[(7., 5.), (3.5, 8.5), (7., 12.)]);
            cr.move_to(4., 8.5);
            cr.arc(11.5, 12.5, 4., -FRAC_PI_2, FRAC_PI_2);
            cr.line_to(9., 16.5);
            p.outline();
        }
        "edit-delete" | "trash" => {
            p.path(&[(5.5, 6.), (6.2, 15.5), (13.8, 15.5), (14.5, 6.)]);
            p.shape();
            p.line(&[(4., 6.), (16., 6.)]);
            p.line(&[(8., 6.), (8., 4.5), (12., 4.5), (12., 6.)]);
        }
        "copy" | "duplicate" => {
            p.panel(7., 7., 9.5, 9.5, 2.);
            cr.move_to(13., 7.);
            cr.arc_negative(11.5, 5., 1.5, 0., -FRAC_PI_2);
            cr.arc_negative(5.5, 5., 1.5, -FRAC_PI_2, -PI);
            cr.arc_negative(5.5, 11., 1.5, -PI, -PI - FRAC_PI_2);
            cr.line_to(7., 12.5);
            p.outline();
            if name != "copy" {
                p.line(&[(9.8, 11.75), (13.7, 11.75)]);
                p.line(&[(11.75, 9.8), (11.75, 13.7)]);
            }
        }
        "edit-paste" | "paste" => {
            p.panel(5., 4.5, 10., 12., 2.);
            p.rect(7.5, 3., 5., 3., 1.);
            p.outline();
            p.line(&[(7.5, 10.), (12.5, 10.)]);
            p.line(&[(7.5, 13.), (11., 13.)]);
        }
        "refresh" => {
            cr.arc_negative(10., 10., 5.5, (-40f64).to_radians(), (-320f64).to_radians());
            p.outline();
            p.line(&[(15.5, 3.5), (15.5, 6.6), (12.4, 6.6)]);
        }
        "input-keyboard" | "keyboard" => {
            p.panel(2.5, 5., 15., 10., 2.);
            for x in [6., 9., 12., 15.] {
                p.circle(x, 8.5, 0.35);
            }
            p.line(&[(6.5, 11.5), (13.5, 11.5)]);
        }
        "auto" | "smooth" => {
            cr.move_to(3., 14.);
            cr.curve_to(11., 14., 9., 6., 17., 6.);
            p.outline();
            p.dot(3., 14., 1.6);
            p.dot(17., 6., 1.6);
        }
        _ => (),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairo::{Format, ImageSurface};

    fn pixels(glyph: &str, size: i32) -> Vec<u8> {
        let mut surface = ImageSurface::create(Format::ARgb32, size + 4, size + 4).unwrap();
        let cr = Context::new(&surface).unwrap();
        cr.set_source_rgb(0., 0., 0.);
        cr.set_line_width(4.);
        cr.move_to(2., 2.);
        draw(&cr, glyph, 2., 2., size.into());
        assert_eq!(cr.current_point().unwrap(), (2., 2.));
        assert_eq!(cr.line_width(), 4.);
        drop(cr);
        let bytes = surface.data().unwrap().to_vec();
        bytes
    }

    #[test]
    fn subtitle_cleanup_wand_preserves_both_stars_and_diagonal() {
        for size in [10, 12, 20, 24] {
            let data = pixels("wand.and.stars", size);
            assert_eq!(data, pixels("wand", size));
            assert_ne!(data, pixels("sparkle", size));
            for (x, y) in [(14.5, 3.75), (16.5, 10.), (4., 16.), (9., 11.)] {
                let i = ((2 + (y * size as f64 / 20.) as usize) * (size as usize + 4)
                    + 2
                    + (x * size as f64 / 20.) as usize)
                    * 4;
                assert!(data[i..i + 4].iter().any(|a| *a > 20), "{size} at {x}, {y}");
            }
        }
    }

    #[test]
    fn assistant_icons_have_distinct_ink_at_composer_sizes() {
        for size in [10, 11, 12, 20, 22, 24] {
            let mut shapes = std::collections::HashSet::new();
            for name in ["clock", "paste", "refresh", "copy", "repeat"] {
                let bytes = pixels(name, size);
                assert!(
                    bytes.iter().filter(|b| **b > 50).count() > 6,
                    "{name} at {size}"
                );
                assert!(shapes.insert(bytes), "{name} at {size}");
            }
        }
    }

    #[test]
    fn toolbar_and_recorder_icons_have_visible_distinct_silhouettes() {
        let names="media title subtitle music ai layers dot-circle sun settings bolt export mirror arrow-right bookmark-new-symbolic import mic mic-muted camera camera-muted speaker speaker-muted note window region device display more folder recorder-play recorder-pause play pause prev next fullscreen panel-right panel-left crop cursor scissors hand split edit-undo-symbolic edit-redo-symbolic edit-copy-symbolic trash plus minus repeat pip grid fit magnet eye eye-off lock unlock volume mute arrow-down pencil keyboard record stop zoom frame auto cube close";
        for size in [12, 14, 17, 24, 36] {
            for name in names.split_whitespace() {
                let bytes = pixels(name, size);
                assert!(
                    bytes.iter().filter(|v| **v > 50).count() > 7,
                    "empty {name} at {size}"
                );
                assert!(
                    bytes[..(size + 4) as usize * 4].iter().all(|v| *v == 0),
                    "clipped {name}"
                );
            }
            let keys = [
                "folder",
                "ai",
                "bookmark-new-symbolic",
                "record",
                "scissors",
                "split",
            ];
            let shapes = keys
                .iter()
                .map(|name| pixels(name, size))
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(shapes.len(), keys.len());
        }
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/AppIconTests.rs"]
mod references;
