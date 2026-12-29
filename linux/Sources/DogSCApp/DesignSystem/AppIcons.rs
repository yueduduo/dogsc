//! Native Cairo ports of DesignSystem/{AppLineIcon,RecorderGlyph}.swift.
//! Draw directly at the monitor scale. Reuse the GTK foreground for selected,
//! insensitive, light, dark and primary controls.
use cairo::{Context, LineCap, LineJoin};
use gtk::prelude::*;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

pub fn icon(name: &str, size: i32) -> gtk::Image {
    install_tooltips();
    let name = name.to_owned();
    let image = gtk::Image::new();
    image.set_size_request(size, size);
    image.set_halign(gtk::Align::Center);
    image.set_valign(gtk::Align::Center);
    image.connect_draw(move |w, cr| {
        let ink = w.style_context().color(w.state_flags());
        cr.set_source_rgba(ink.red(), ink.green(), ink.blue(), ink.alpha());
        draw(
            cr,
            &name,
            (w.allocated_width() - size) as f64 / 2.,
            (w.allocated_height() - size) as f64 / 2.,
            size.into(),
        );
        glib::Propagation::Stop
    });
    image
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
    fn outline(&self) {
        let _ = self.0.stroke();
    }
    fn fill(&self) {
        let _ = self.0.fill();
    }
    fn face(&self) {
        let cr = self.0;
        let _ = cr.save();
        cr.push_group();
        let _ = cr.fill_preserve();
        let _ = cr.pop_group_to_source();
        let _ = cr.paint_with_alpha(0.18);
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

pub fn draw(cr: &Context, name: &str, x: f64, y: f64, size: f64) {
    if !(size.is_finite() && size > 0.) {
        return;
    }
    let path = cr.copy_path().ok();
    cr.new_path();
    let _ = cr.save();
    cr.translate(x, y);
    cr.scale(size / 20., size / 20.);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    let width = if size >= 28. {
        size * 0.075
    } else {
        (size * 0.075).clamp(1.25, 1.6)
    };
    cr.set_line_width(width * 20. / size);
    let pen = Pen(cr);
    let name = name.strip_suffix("-symbolic").unwrap_or(name);
    render(&pen, name);
    let _ = cr.restore();
    cr.new_path();
    if let Some(path) = path {
        cr.append_path(&path);
    }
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
        "speaker" | "speaker-muted" | "audio-volume-high" | "audio-volume-muted" | "mute"
        | "volume" => {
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
            if matches!(name, "speaker-muted" | "audio-volume-muted" | "mute") {
                p.line(&[(13., 8.), (17., 12.)]);
                p.line(&[(17., 8.), (13., 12.)]);
            } else {
                cr.arc(13.5, 10., 2.5, -FRAC_PI_2, FRAC_PI_2);
                p.outline();
                if name != "speaker" {
                    cr.arc(12.7, 10., 5.4, -1., 1.);
                    p.outline();
                }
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
            p.circle(10., 10., 7.95);
            p.outline();
            p.dot(10., 10., 4.75);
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
            if name != "play" {
                p.rect(14.3, 4.1, 2.35, 11.8, 1.07);
                p.fill();
                cr.translate(-0.8, 2.35);
                cr.scale(0.765, 0.765);
            }
            cr.move_to(4.9, 4.66);
            cr.curve_to(4.9, 2.5, 5.8, 2.15, 7.41, 3.23);
            cr.line_to(16.14, 8.32);
            cr.curve_to(17.96, 9.44, 17.96, 10.56, 16.14, 11.68);
            cr.line_to(7.41, 16.77);
            cr.curve_to(5.8, 17.85, 4.9, 17.5, 4.9, 15.34);
            cr.close_path();
            p.fill();
        }
        "mirror" => {
            p.line(&[(10., 2.5), (10., 17.5)]);
            p.path(&[(7.2, 5.), (2., 14.8), (7.2, 14.8)]);
            cr.close_path();
            p.shape();
            p.path(&[(12.8, 5.), (18., 14.8), (12.8, 14.8)]);
            cr.close_path();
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
        "folder" | "folder-open" | "document-open" => {
            cr.move_to(3., 6.5);
            cr.curve_to(3., 5.5, 3.5, 5., 4.5, 5.);
            cr.line_to(7.7, 5.);
            cr.line_to(9.3, 6.8);
            cr.line_to(15.5, 6.8);
            cr.arc(15.5, 8.3, 1.5, -FRAC_PI_2, 0.);
            cr.arc(15.5, 14.5, 1.5, 0., FRAC_PI_2);
            cr.arc(4.5, 14.5, 1.5, FRAC_PI_2, PI);
            cr.close_path();
            p.shape();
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
                (10., 13.2),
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
            cr.set_line_width(cr.line_width().max(1.9));
            p.line(&[(4., 16.), (15.9, 4.1)]);
            p.line(&[(5.7, 4.1), (15.9, 4.1), (15.9, 14.3)]);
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
            p.line(&[(-4.5, -2.), (0., 2.5), (4.5, -2.)]);
        }
        "settings" | "preferences" | "sliders" => {
            cr.set_line_width(cr.line_width().max(1.82));
            for (x, y) in [(6.6, 5.65), (13.4, 14.35)] {
                p.line(&[(1.65, y), (x - 2.8, y)]);
                p.line(&[(x + 2.8, y), (18.35, y)]);
                p.circle(x, y, 2.8);
                p.shape();
            }
        }
        "sun" | "display-brightness" => {
            p.circle(10., 10., 4.2);
            p.shape();
            for i in 0..8 {
                let a = i as f64 * PI / 4.;
                let (dy, dx) = a.sin_cos();
                p.line(&[
                    (10. + 6.4 * dx, 10. + 6.4 * dy),
                    (10. + 8.1 * dx, 10. + 8.1 * dy),
                ]);
            }
        }
        "moon" => {
            cr.move_to(15.8, 12.);
            cr.curve_to(11., 14.3, 5.7, 9., 8., 4.1);
            cr.curve_to(0.1, 6., 2.7, 18.2, 11., 16.4);
            cr.curve_to(13.8, 15.9, 15., 14., 15.8, 12.);
            cr.close_path();
            p.shape();
        }
        "bolt" | "lightning" => {
            p.path(&[
                (11.8, 1.5),
                (11.3, 1.4),
                (3.7, 10.1),
                (4.3, 11.5),
                (8.7, 11.5),
                (7., 17.9),
                (8.3, 18.6),
                (16.2, 9.7),
                (15.6, 8.5),
                (11.3, 8.5),
                (13., 2.2),
            ]);
            p.fill();
        }
        "pencil" | "document-edit" => {
            p.path(&[(12.5, 4.5), (15.5, 7.5), (8., 15.), (5., 15.), (5., 12.)]);
            cr.close_path();
            p.shape();
            p.line(&[(11., 6.), (14., 9.)]);
        }
        "layers" | "stack" | "view-paged" | "projects" => {
            p.path(&[(10., 3.5), (17., 7.3), (10., 11.1), (3., 7.3)]);
            cr.close_path();
            p.shape();
            p.line(&[(3., 11.2), (10., 15.), (17., 11.2)]);
            if name == "projects" {
                p.line(&[(3., 14.5), (10., 18.), (17., 14.5)]);
            }
        }
        "waveform" | "music" | "audio-x-generic" => {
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
            p.line(&[(4., 6.5), (4., 4.), (16., 4.), (16., 6.5)]);
            p.line(&[(10., 4.), (10., 16.)]);
            p.line(&[(8., 16.), (12., 16.)]);
        }
        "subtitle" | "subtitles" | "font-select" => {
            p.panel(2.5, 4.5, 15., 11., 2.5);
            p.line(&[(6., 11.5), (10., 11.5)]);
            p.line(&[(12.5, 11.5), (14., 11.5)]);
            p.line(&[(6., 8.5), (14., 8.5)]);
        }
        "media" | "opening" | "video-x-generic" | "video" => {
            cr.move_to(5.8, 3.5);
            cr.line_to(15.7, 3.5);
            cr.arc(15.7, 5.5, 2., -FRAC_PI_2, 0.);
            cr.line_to(17.7, 12.5);
            p.outline();
            p.panel(2.4, 6., 12.4, 10.1, 2.);
            p.path(&[(7., 8.6), (11.2, 11.05), (7., 13.5)]);
            p.fill();
        }
        "image" | "photo" | "image-x-generic" => {
            p.panel(3., 4., 14., 12., 2.);
            p.dot(7., 8., 1.35);
            p.line(&[
                (3.5, 14.5),
                (7.5, 10.5),
                (10.5, 13.5),
                (12.5, 11.5),
                (16.5, 15.5),
            ]);
        }
        "mask" | "view-conceal" => {
            cr.arc_negative(10., 10., 6.5, -FRAC_PI_2, -PI - FRAC_PI_2);
            p.shape();
            for x in [11., 13.5, 16.] {
                for y in [5., 7.5, 10., 12.5, 15.] {
                    if (x - 10.) * (x - 10.) + (y - 10.) * (y - 10.) < 43. {
                        p.dot(x, y, 0.75);
                    }
                }
            }
        }
        "zoom-in" | "zoom-out" | "zoom" | "zoom-original" | "search" => {
            p.circle(8.5, 8.5, 5.3);
            p.shape();
            p.line(&[(12.3, 12.3), (16.5, 16.5)]);
            if name != "search" {
                p.line(&[(6.3, 8.5), (10.7, 8.5)]);
            }
            if !matches!(name, "search" | "zoom-out") {
                p.line(&[(8.5, 6.3), (8.5, 10.7)]);
            }
        }
        "view-list" | "panel-left" | "panel-right" | "view-dual" | "sidebar" => {
            let left = matches!(name, "view-list" | "panel-left" | "sidebar");
            let edge = if left { 6.85 } else { 13.15 };
            p.rect(if left { 1.65 } else { edge }, 3.4, 5.2, 13.2, 1.9);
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
        "pip" | "layout" | "aspect" => {
            p.rect(2.4, 4., 15.2, 12., 2.5);
            p.outline();
            if name == "aspect" {
                p.line(&[(5.2, 9.), (5.2, 6.9), (8.5, 6.9)]);
                p.line(&[(11.5, 13.1), (14.8, 13.1), (14.8, 11.)]);
            } else {
                p.panel(6.5, 7.2, 7., 5.6, 1.1);
            }
        }
        "view-fullscreen" | "fullscreen" | "expand" => {
            p.line(&[(11.5, 4.), (16., 4.), (16., 8.5)]);
            p.line(&[(16., 4.), (11., 9.)]);
            p.line(&[(8.5, 16.), (4., 16.), (4., 11.5)]);
            p.line(&[(4., 16.), (9., 11.)]);
        }
        "fit" | "zoom-fit-best" => {
            for x in [3.5, 16.5] {
                p.line(&[(x, 5.), (x, 15.)]);
            }
            p.line(&[(6.5, 10.), (13.5, 10.)]);
            p.line(&[(8.5, 8.), (6.5, 10.), (8.5, 12.)]);
            p.line(&[(11.5, 8.), (13.5, 10.), (11.5, 12.)]);
        }
        "crop" => {
            p.line(&[(4.95, 1.5), (4.95, 15.05), (18.5, 15.05)]);
            p.line(&[(1.5, 4.95), (2., 4.95)]);
            p.line(&[(8., 4.95), (15.05, 4.95), (15.05, 12.)]);
            p.line(&[(15.05, 18.), (15.05, 18.5)]);
        }
        "media-playlist-repeat" | "repeat" => {
            for _ in 0..2 {
                cr.move_to(2.35, 9.);
                cr.curve_to(2.35, 6., 3., 5.1, 5.5, 5.1);
                cr.line_to(16.4, 5.1);
                p.outline();
                p.line(&[(13.4, 2.1), (16.4, 5.1), (13.4, 8.1)]);
                cr.translate(20., 20.);
                cr.rotate(PI);
            }
        }
        "magnet" => {
            cr.move_to(3.5, 4.5);
            cr.arc(4.5, 4.5, 1., PI, PI + FRAC_PI_2);
            cr.arc(7.5, 4.5, 1., -FRAC_PI_2, 0.);
            cr.arc_negative(10., 10.5, 1.5, PI, 0.);
            cr.arc(12.5, 4.5, 1., PI, PI + FRAC_PI_2);
            cr.arc(15.5, 4.5, 1., -FRAC_PI_2, 0.);
            cr.arc(10., 10.5, 6.5, 0., PI);
            cr.close_path();
            p.shape();
            p.line(&[(3.5, 7.), (8.5, 7.)]);
            p.line(&[(11.5, 7.), (16.5, 7.)]);
        }
        "eye" | "eye-off" => {
            cr.move_to(2.5, 10.);
            cr.curve_to(7.5, 3.5, 12.5, 3.5, 17.5, 10.);
            cr.curve_to(12.5, 16.5, 7.5, 16.5, 2.5, 10.);
            cr.close_path();
            p.shape();
            if name == "eye" {
                p.dot(10., 10., 2.2);
            } else {
                p.line(&[(4., 16.), (16., 4.)]);
            }
        }
        "lock" | "unlock" => {
            let x = if name == "unlock" { 10.6 } else { 7. };
            cr.move_to(x, 9.2);
            cr.arc(x + 3., 6.5, 3., PI, TAU);
            if name == "lock" {
                cr.line_to(13., 9.2);
            }
            p.outline();
            p.panel(4.5, 9.2, 11., 7.8, 1.8);
        }
        "cursor" | "select" => {
            p.path(&[(5., 3.5), (15.5, 9.), (10.9, 10.2), (8.8, 15.)]);
            cr.close_path();
            p.shape();
        }
        "hand" => {
            cr.move_to(5.6, 10.1);
            cr.line_to(5.6, 6.);
            for (x, top, next) in [
                (6.9, 5.3, 7.4),
                (9.5, 3.6, 7.1),
                (12.1, 4.6, 8.2),
                (14.7, 6.6, 10.5),
            ] {
                cr.arc(x, top, 1.3, PI, TAU);
                cr.line_to(x + 1.3, next);
            }
            cr.curve_to(16., 15.5, 13.8, 17., 10.5, 17.);
            cr.curve_to(7., 17., 5.6, 15.2, 3., 11.);
            cr.curve_to(1.4, 8.4, 3.1, 7.6, 5.6, 10.1);
            cr.close_path();
            p.shape();
        }
        "split" => {
            p.line(&[(10., 2.), (10., 18.)]);
            p.line(&[(6.5, 5.), (3., 5.), (3., 15.), (6.5, 15.)]);
            p.line(&[(13.5, 5.), (17., 5.), (17., 15.), (13.5, 15.)]);
        }
        "edit-cut" | "scissors" => {
            p.circle(6., 14.5, 2.5);
            p.shape();
            p.circle(14., 14.5, 2.5);
            p.shape();
            p.line(&[(7.6, 12.6), (14., 3.5)]);
            p.line(&[(12.4, 12.6), (6., 3.5)]);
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
        "edit-undo" | "edit-redo" | "undo" | "redo" => {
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
        "edit-copy" | "copy" | "duplicate" => {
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
            p.panel(7.5, 3., 5., 3., 1.);
            p.line(&[(7.5, 10.), (12.5, 10.)]);
            p.line(&[(7.5, 13.), (11., 13.)]);
        }
        "input-keyboard" | "keyboard" => {
            p.panel(2.5, 5., 15., 10., 2.);
            for x in [5.5, 8.5, 11.5, 14.5] {
                p.dot(x, 8.4, 0.85);
            }
            p.line(&[(6.5, 11.6), (13.5, 11.6)]);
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
