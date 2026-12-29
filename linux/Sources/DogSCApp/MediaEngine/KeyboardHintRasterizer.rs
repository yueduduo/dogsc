//! The only label source is the closed, anonymous activity alphabet in
//! RecorderCore. The monitor and encoder share shapes, typography and motion.
use super::{optics, subtitle};
use crate::{
    keyboard::{Activity, Clip, Frame},
    project::{Project, Result},
    scene::{rounded, Rect},
};
use cairo::{Context, Format, ImageSurface};
use gtk::pango;
use std::{cell::RefCell, collections::VecDeque, f64::consts::TAU};

#[path = "../Export/KeyboardHintOverlay.rs"]
mod overlay;
pub(super) use overlay::render;

pub(super) fn windows(p: &Project) -> Vec<Clip> {
    if p.show_keyboard && p.keyboard_style.opacity > 0. {
        p.keyboard_windows()
    } else {
        Vec::new()
    }
}
pub(crate) fn title(activity: Activity) -> String {
    activity
        .shortcut()
        .map(str::to_owned)
        .unwrap_or_else(|| crate::localization::text("正在输入"))
}
fn height(frame: Frame, (_, _, w, h): Rect) -> f64 {
    (f64::min(h * 0.074, w * 0.094) * frame.style.scale)
        .round()
        .clamp(10., 480.)
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    activity: Activity,
    text: String,
    height: i32,
    pose: u8,
    fill: u8,
}
#[derive(Clone)]
struct Plate {
    image: ImageSurface,
    width: f64,
    height: f64,
    pad: f64,
}
impl Plate {
    fn bytes(&self) -> usize {
        self.image.stride() as usize * self.image.height() as usize
    }
}
// Cairo surfaces must not cross renderer threads. Each active compositor
// retains at most one second of typing poses and a few shortcut variants.
thread_local! {static CACHE:RefCell<VecDeque<(Key,Plate)>>=const {RefCell::new(VecDeque::new())};}

fn plate(frame: Frame, canvas: Rect) -> Result<Plate> {
    let key = Key {
        activity: frame.activity,
        text: title(frame.activity),
        height: height(frame, canvas) as i32,
        pose: pose(frame),
        fill: (frame.style.background_opacity * 255.).round() as u8,
    };
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(index) = cache.iter().position(|(k, _)| k == &key) {
            let pair = cache.remove(index).unwrap();
            let image = pair.1.clone();
            cache.push_back(pair);
            return Ok(image);
        }
        let image = raster(&key)?;
        let mut cost = image.bytes() + cache.iter().map(|(_, p)| p.bytes()).sum::<usize>();
        while cache.len() >= 64 || cost > 48 * 1024 * 1024 {
            let Some((_, old)) = cache.pop_front() else {
                break;
            };
            cost -= old.bytes();
        }
        cache.push_back((key, image.clone()));
        Ok(image)
    })
}
fn pose(frame: Frame) -> u8 {
    if frame.activity == Activity::Typing {
        ((frame.typing_phase * 30. + 1e-7).floor() as u8).min(29)
    } else {
        0
    }
}
fn typing_icon(cr: &Context, x: f64, h: f64, pose: u8) -> Result<()> {
    let draw = || -> std::result::Result<(), cairo::Error> {
        cr.save()?;
        cr.translate(x + 0.33 * h, h * 0.5);
        cr.scale(h / 24., -h / 24.);
        cr.translate(9., 0.);
        cr.set_source_rgb(1., 1., 1.);
        cr.set_line_width(1.6);
        cr.set_line_cap(cairo::LineCap::Round);
        rounded(cr, (-17., -5.5, 16., 11.), 2.3);
        cr.stroke()?;
        let wave = |i: i32| {
            ((f64::from(pose) / 30. - f64::from(i) / 5.) * TAU)
                .cos()
                .max(0.)
                .powi(2)
        };
        for i in 0..4 {
            let press = wave(i);
            cr.set_source_rgba(1., 1., 1., 0.59 + 0.41 * press);
            cr.arc(
                -14.1 + f64::from(i) * 3.4,
                2.18 - 1.45 * press,
                0.92 + 0.24 * press,
                0.,
                TAU,
            );
            cr.fill()?;
        }
        let y = -1.9 - 0.76 * wave(4);
        cr.set_source_rgb(1., 1., 1.);
        cr.move_to(-13., y);
        cr.line_to(-5., y);
        cr.stroke()?;
        cr.restore()
    };
    draw().map_err(|e| e.to_string())
}

// Downsample only the small patch behind the plate. Three separable box
// passes approximate a Gaussian without radius-dependent CPU work.
fn softened(mut surface: ImageSurface, radius: f64, shadow: bool) -> Result<ImageSurface> {
    let (w, h) = (surface.width() as usize, surface.height() as usize);
    {
        let mut bytes = surface.data().map_err(|e| e.to_string())?;
        let pixels = bytes.as_chunks_mut::<4>().0;
        let r = radius.round().max(1.) as usize;
        let mut out = optics::blur(pixels, w, h, r);
        for _ in 1..3 {
            out = optics::blur(&out, w, h, r);
        }
        for (dst, [b, g, r, _]) in pixels.iter_mut().zip(out) {
            *dst = if shadow {
                let alpha = f64::from(b) * 0.14;
                [
                    (alpha * 0.21).round() as u8,
                    (alpha * 0.11).round() as u8,
                    (alpha * 0.04).round() as u8,
                    alpha.round() as u8,
                ]
            } else {
                [b, g, r, 255]
            };
        }
    }
    Ok(surface)
}

fn surface(w: i32, h: i32) -> Result<(ImageSurface, Context)> {
    let s = ImageSurface::create(Format::ARgb32, w, h).map_err(|e| e.to_string())?;
    let cr = Context::new(&s).map_err(|e| e.to_string())?;
    Ok((s, cr))
}

fn raster(key: &Key) -> Result<Plate> {
    let h = f64::from(key.height);
    let typing = key.activity == Activity::Typing;
    let (_, measure) = surface(1, 1)?;
    let mut font = pango::FontDescription::new();
    font.set_family("DejaVu Sans, Noto Sans CJK SC");
    font.set_weight(pango::Weight::Semibold);
    font.set_absolute_size(h * if typing { 0.39 } else { 0.51 } * f64::from(pango::SCALE));
    let mut labels = Vec::new();
    let (modifiers, last) = if typing {
        (None, key.text.as_str())
    } else {
        key.text
            .rsplit_once(' ')
            .map_or((None, key.text.as_str()), |(m, k)| (Some(m), k))
    };
    let gap = h * 0.38;
    let icon = if typing { h * 0.84 } else { 0. };
    let mut content = icon + if modifiers.is_some() { gap } else { 0. };
    for piece in modifiers.into_iter().chain([last]) {
        let l = pangocairo::functions::create_layout(&measure);
        l.set_font_description(Some(&font));
        l.set_text(piece);
        let (ink, _) = l.extents();
        let pt = |u: i32| f64::from(u) / f64::from(pango::SCALE);
        let w = pt(ink.width());
        content += w;
        labels.push((l, pt(ink.x()), pt(ink.y()) + pt(ink.height()) * 0.5, w));
    }
    let width = (content + h * 0.88).max(h * 1.52).ceil();
    let pad = (h * 0.5).ceil();
    let (w_px, h_px) = ((width + 2. * pad) as i32, (h + 2. * pad) as i32);
    let (card, cr) = surface(w_px, h_px)?;
    cr.translate(pad, pad);
    let stroke = (h / 38.).max(0.8);
    rounded(
        &cr,
        (stroke * 0.5, stroke * 0.5, width - stroke, h - stroke),
        h * 0.5,
    );
    let fill = f64::from(key.fill) / 255.;
    cr.set_source_rgba(20. / 255., 25. / 255., 34. / 255., fill);
    cr.fill_preserve().map_err(|e| e.to_string())?;
    cr.set_source_rgba(1., 1., 1., 0.48 * (fill / 0.81).min(1.));
    cr.set_line_width(stroke);
    cr.stroke().map_err(|e| e.to_string())?;
    let mut x = (width - content) * 0.5;
    if typing {
        typing_icon(&cr, x, h, key.pose)?;
        x += icon;
    }
    for (i, (line, dx, dy, w)) in labels.into_iter().enumerate() {
        if i > 0 {
            cr.set_source_rgba(1., 1., 1., 0.33);
            cr.rectangle(x + 0.5 * (gap - stroke), h * 0.225, stroke, h * 0.55);
            cr.fill().map_err(|e| e.to_string())?;
            x += gap;
        }
        cr.set_source_rgb(1., 1., 1.);
        cr.move_to(x - dx, 0.5 * h - dy);
        pangocairo::functions::show_layout(&cr, &line);
        x += w;
    }
    cr.status().map_err(|e| e.to_string())?;
    drop(cr);
    let factor = (44. / h).min(1.);
    let (mask, cr) = surface(
        (f64::from(w_px) * factor).ceil() as i32,
        (f64::from(h_px) * factor).ceil() as i32,
    )?;
    cr.scale(factor, factor);
    cr.set_source_rgb(1., 1., 1.);
    cr.mask_surface(&card, 0., h * 0.08)
        .map_err(|e| e.to_string())?;
    drop(cr);
    let shadow = softened(mask, h * 0.13 * factor, true)?;
    let (image, cr) = surface(w_px, h_px)?;
    cr.scale(1. / factor, 1. / factor);
    cr.set_source_surface(&shadow, 0., 0.)
        .map_err(|e| e.to_string())?;
    cr.paint().map_err(|e| e.to_string())?;
    cr.identity_matrix();
    cr.set_source_surface(&card, 0., 0.)
        .map_err(|e| e.to_string())?;
    cr.paint().map_err(|e| e.to_string())?;
    Ok(Plate {
        image,
        width,
        height: h,
        pad,
    })
}

struct Placement {
    plate: Plate,
    rect: Rect,
    opacity: f64,
    glass: f64,
}
impl Placement {
    fn new(frame: Frame, canvas: Rect, caption: Option<Rect>) -> Result<Self> {
        let plate = plate(frame, canvas)?;
        let (cx, cy, cw, ch) = canvas;
        let (w, h) = (plate.width, plate.height);
        let x = cx + 0.96 * cw - w;
        let mut top = cy + 0.05 * ch;
        if let Some((tx, ty, tw, th)) = caption {
            if tx - 0.22 * h < x + w
                && tx + tw + 0.22 * h > x
                && ty - 0.3 * h < top + h
                && ty + th + 0.3 * h > top
            {
                top = (ty + th + 0.3 * h).min(cy + ch - 1.1 * h);
            }
        }
        let offset = 1. - frame.visibility.clamp(0., 1.);
        let scale = 1. - 0.06 * offset;
        let rect = (
            x.round() + offset * (0.44 * h + 0.03 * w),
            top.round() + 0.03 * h * offset,
            w * scale,
            h * scale,
        );
        let opacity = (1. - offset) * frame.style.opacity.clamp(0., 1.);
        let fill = frame.style.background_opacity;
        let glass = if fill > 0. && fill < 1. {
            opacity * (fill / 0.81).min(1.)
        } else {
            0.
        };
        Ok(Self {
            plate,
            rect,
            opacity,
            glass,
        })
    }
    fn paint(&self, cr: &Context) -> Result<()> {
        let (x, y, _, h) = self.rect;
        let scale = h / self.plate.height;
        cr.save().map_err(|e| e.to_string())?;
        cr.translate(x, y);
        cr.scale(scale, scale);
        cr.set_source_surface(&self.plate.image, -self.plate.pad, -self.plate.pad)
            .map_err(|e| e.to_string())?;
        cr.paint_with_alpha(self.opacity)
            .map_err(|e| e.to_string())?;
        cr.restore().map_err(|e| e.to_string())
    }
    fn frost(&self, cr: &Context) -> Result<()> {
        if self.glass <= 0. {
            return Ok(());
        }
        let (x, y, w, h) = self.rect;
        let r = 0.18 * h;
        let fit = (36. / h).min(1.);
        let (left, top) = (x - 2. * r, y - 2. * r);
        let (s, sc) = surface(
            ((w + 4. * r) * fit).ceil() as i32,
            ((h + 4. * r) * fit).ceil() as i32,
        )?;
        sc.scale(fit, fit);
        sc.set_source_surface(cr.target(), -left, -top)
            .map_err(|e| e.to_string())?;
        sc.source().set_extend(cairo::Extend::Pad);
        sc.paint().map_err(|e| e.to_string())?;
        drop(sc);
        let image = softened(s, r * fit, false)?;
        cr.save().map_err(|e| e.to_string())?;
        rounded(cr, self.rect, h * 0.5);
        cr.clip();
        cr.translate(left, top);
        cr.scale(1. / fit, 1. / fit);
        cr.set_source_surface(&image, 0., 0.)
            .map_err(|e| e.to_string())?;
        cr.paint_with_alpha(self.glass).map_err(|e| e.to_string())?;
        cr.restore().map_err(|e| e.to_string())
    }
}

pub(crate) fn preview(
    cr: &Context,
    p: &Project,
    time: f64,
    canvas: Rect,
) -> Option<(Rect, Activity)> {
    let frame = p.keyboard_hint(time)?;
    if frame.visibility * frame.style.opacity <= 0. {
        return None;
    }
    let mut cues: Vec<_> = p
        .cues
        .iter()
        .filter(|c| c.start <= time && time < c.end)
        .collect();
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    let caption = if cues.is_empty() {
        None
    } else {
        let text = cues
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        subtitle::bounds(cr, &p.subtitle, &text, canvas)
    };
    let pos = Placement::new(frame, canvas, caption).ok()?;
    pos.frost(cr).ok()?;
    pos.paint(cr).ok()?;
    Some((pos.rect, frame.activity))
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/KeyboardHintRasterizerTests.rs"]
mod tests;
