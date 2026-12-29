//! Read-only source-clock pointer samples, shared between all cuts of a source.
//! Preview and output share geometry, animation timing and cursor drawing.
use crate::project::{Result, Segment, Source};
use cairo::{Context, Format, ImageSurface, LineCap, LineJoin, RadialGradient};
use serde::{Deserialize, Serialize};
use std::{
    f64::consts::{PI, TAU},
    fs::File,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CursorStyle {
    #[serde(rename = "assetID")]
    pub asset_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden_style: Option<String>,
    pub size: f64,
    pub hide_when_idle: bool,
    pub idle_delay: f64,
    pub click_effect_style: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub click_color: Option<String>,
    pub click_opacity: f64,
    pub click_scale: f64,
    pub motion_tilt_strength: f64,
    pub presses_on_click: bool,
}

impl Default for CursorStyle {
    fn default() -> Self {
        Self {
            asset_id: "system.automatic".into(),
            hidden_style: None,
            size: 1.3,
            hide_when_idle: false,
            idle_delay: 1.2,
            click_effect_style: "ripple".into(),
            click_color: None,
            click_opacity: 0.8,
            click_scale: 1.,
            motion_tilt_strength: 2.,
            presses_on_click: true,
        }
    }
}

impl CursorStyle {
    pub fn validate(&self) -> Result<()> {
        if self.asset_id.is_empty()
            || !(0.25..=6.).contains(&self.size)
            || !(0.2..=8.).contains(&self.idle_delay)
            || !(0.05..=1.).contains(&self.click_opacity)
            || !(0.4..=3.).contains(&self.click_scale)
            || !(2.0..=4.).contains(&self.motion_tilt_strength)
            || !matches!(
                self.click_effect_style.as_str(),
                "none" | "ripple" | "glow" | "pulse" | "burst"
            )
            || self
                .click_color
                .as_ref()
                .is_some_and(|c| color(c).is_none())
        {
            return Err("鼠标大小、静止延迟、摆动或点击效果参数无效。".into());
        }
        Ok(())
    }
}

fn color(input: &str) -> Option<u32> {
    let hex = input.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Hidden,
    Inherit,
    Arrow,
    Rounded,
    Hand,
    Text,
    Crosshair,
    Dot,
    Forbidden,
    Open,
    Closed,
}

fn shape(asset: &str) -> Shape {
    match asset {
        "system.hidden" => Shape::Hidden,
        "dogsc.rounded-arrow" | "dogsc.rounded-arrow.white" => Shape::Rounded,
        "system.pointing-hand" => Shape::Hand,
        "system.ibeam" => Shape::Text,
        "system.crosshair" => Shape::Crosshair,
        "system.touch-dot" => Shape::Dot,
        "system.not-allowed" => Shape::Forbidden,
        "system.open-hand" => Shape::Open,
        "system.closed-hand" => Shape::Closed,
        _ => Shape::Arrow,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub time: f64,
    pub x: f64,
    pub y: f64,
    pub click: bool,
    shape: Shape,
}

pub fn read(path: &Path) -> Result<Arc<[Sample]>> {
    Ok(read_tracks(path)?.pointer)
}

pub(crate) struct Tracks {
    pub pointer: Arc<[Sample]>,
    pub keyboard: Arc<[crate::keyboard::Event]>,
}
pub(crate) fn read_tracks(path: &Path) -> Result<Tracks> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ActivityField {
        Known(crate::keyboard::Activity),
        Other(serde::de::IgnoredAny),
    }
    #[derive(Deserialize)]
    struct Location {
        x: f64,
        y: f64,
    }
    #[derive(Deserialize)]
    struct Record {
        time: f64,
        location: Option<Location>,
        #[serde(rename = "keyboardActivity")]
        activity: Option<ActivityField>,
        kind: Option<String>,
        #[serde(rename = "cursorAssetID")]
        asset: Option<String>,
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut samples = vec![];
    let mut keyboard = Vec::new();
    let mut tracked = false;
    for line in BufReader::new(file).lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let data: Record = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if let Some(field) = data.activity {
            // The Mac pointer stream also contains anonymous activity records.
            // Never let them move the cursor or generate pointer clicks.
            if let ActivityField::Known(activity) = field {
                if data.time >= 0. && data.time.is_finite() {
                    keyboard.push(crate::keyboard::Event {
                        time: data.time,
                        activity,
                    });
                }
            }
            continue;
        }
        let Location { x, y } = data.location.ok_or("鼠标事件缺少坐标")?;
        let kind = data.kind.as_deref().ok_or("鼠标事件缺少类型")?;
        if !matches!(kind, "leftClick" | "rightClick" | "move")
            || data.time < 0.
            || !(0.0..=1.).contains(&x)
            || !(0.0..=1.).contains(&y)
        {
            continue;
        }
        let click = kind != "move";
        tracked |= !click;
        samples.push(Sample {
            time: data.time,
            x,
            y,
            click,
            shape: match data.asset.as_deref() {
                Some(asset) => shape(asset),
                None if click => Shape::Inherit,
                None => Shape::Arrow,
            },
        });
    }
    samples.sort_by(|a, b| a.time.total_cmp(&b.time));
    let mut previous = Shape::Arrow;
    for s in &mut samples {
        if !tracked {
            // Old Linux recordings contain a baked cursor and only the clicks.
            s.shape = Shape::Hidden
        } else if s.shape == Shape::Inherit {
            s.shape = previous;
        } else {
            previous = s.shape;
        }
    }
    keyboard.sort_by(|a, b| a.time.total_cmp(&b.time));
    Ok(Tracks {
        pointer: samples.into(),
        keyboard: keyboard.into(),
    })
}

pub fn enabled(source: &Source, style: &CursorStyle) -> bool {
    style.asset_id != "system.hidden" && source.pointer.iter().any(|s| s.shape != Shape::Hidden)
}

#[derive(Clone, Copy)]
struct Pose {
    x: f64,
    y: f64,
    shape: Shape,
    tilt: f64,
}

fn pose(track: &[Sample], time: f64, style: &CursorStyle) -> Option<Pose> {
    let i = track.partition_point(|s| s.time <= time).checked_sub(1)?;
    let p = track[i];
    if p.shape == Shape::Hidden
        || style.asset_id == "system.hidden"
        || (style.hide_when_idle && time - p.time >= style.idle_delay)
    {
        return None;
    }
    let mut x = p.x;
    let mut y = p.y;
    // Interpolate only over a short interval. A stationary cursor must not
    // slowly approach a destination seconds before the user starts moving.
    if let Some(next) = track
        .get(i + 1)
        .filter(|v| v.shape != Shape::Hidden && v.time - p.time <= 0.1)
    {
        let progress = (time - p.time) / (next.time - p.time);
        x += (next.x - x) * progress;
        y += (next.y - y) * progress;
    }
    let mut tilt = 0.;
    if i > 0 && time - p.time < 0.12 {
        let prev = track[i - 1];
        let dt = p.time - prev.time;
        if prev.shape != Shape::Hidden && dt > 0. && dt < 0.12 {
            tilt = ((p.x - prev.x) / dt).clamp(-2., 2.)
                * 0.035
                * style.motion_tilt_strength
                * (1. - (time - p.time) / 0.12);
        }
    }
    let shape = match style.asset_id.as_str() {
        "system.automatic" => p.shape,
        s if s.starts_with("dogsc.") && p.shape != Shape::Arrow => p.shape,
        other => shape(other),
    };
    Some(Pose { x, y, shape, tilt })
}

fn press(elapsed: f64) -> f64 {
    match elapsed {
        t if !(0.0..0.26).contains(&t) => 1.,
        t if t < 0.08 => 0.82 + 0.18 * (1. - t / 0.08).powi(2),
        t => {
            let q = (t - 0.08) / 0.18 - 1.;
            1. + 0.18 * (2.2 * q.powi(3) + 1.2 * q.powi(2))
        }
    }
}

fn effect(cr: &Context, style: &CursorStyle, height: f64, elapsed: f64) {
    let duration = match style.click_effect_style.as_str() {
        "ripple" => 0.36,
        "glow" => 0.32,
        "pulse" => 0.38,
        "burst" => 0.22,
        _ => return,
    };
    if !(0.0..duration).contains(&elapsed) {
        return;
    }
    let t = elapsed / duration;
    let hue = style
        .click_color
        .as_deref()
        .and_then(color)
        .unwrap_or(0x4a90ff);
    let rgb = |shift| f64::from((hue >> shift) & 255u32) / 255.;
    let (r, g, b) = (rgb(16), rgb(8), rgb(0));
    let h = height * style.click_scale;
    let a = style.click_opacity;
    let disc = |diameter: f64, width: f64, opacity: f64| {
        cr.new_path();
        cr.arc(0., 0., diameter / 2., 0., TAU);
        cr.set_source_rgba(r, g, b, opacity);
        if width > 0. {
            cr.set_line_width(width);
            let _ = cr.stroke();
        } else {
            let _ = cr.fill();
        }
    };
    match style.click_effect_style.as_str() {
        "ripple" => {
            let ease = 1. - (1. - t).powi(3);
            disc(
                h * (0.45 + 1.45 * ease),
                (h * (0.075 - 0.04 * t)).max(1.2),
                a * 0.95 * (1. - t.powf(1.3)),
            );
            if t < 0.35 {
                let f = 1. - t / 0.35;
                disc(h * 0.28 * f, 0., a * 0.85 * f);
            }
        }
        "glow" => {
            let (d, o) = if t < 0.18 {
                let p = t / 0.18;
                (0.75 + 0.5 * (1. - (1. - p).powi(2)), p)
            } else {
                let p = (t - 0.18) / 0.82;
                (1.25 + 0.55 * p, 1. - p.powf(1.4))
            };
            let glow = RadialGradient::new(0., 0., 0., 0., 0., h * d * 0.68);
            glow.add_color_stop_rgba(0., r, g, b, a * o);
            glow.add_color_stop_rgba(0.6, r, g, b, a * o * 0.70);
            glow.add_color_stop_rgba(1., r, g, b, 0.);
            let _ = cr.set_source(&glow);
            cr.arc(0., 0., h * d, 0., TAU);
            let _ = cr.fill();
        }
        "pulse" => {
            let ease = 1. - (1. - t).powf(2.5);
            disc(
                h * (0.5 + 1.25 * ease),
                (h * 0.065).max(1.2),
                a * 0.90 * (1. - t),
            );
            if t < 0.55 {
                let f = t / 0.55;
                disc(h * (0.25 + 0.45 * (PI * f).sin()), 0., a * 0.55 * (1. - f));
            }
        }
        _ => {
            disc((h * (0.35 - 0.18 * t)).max(1.), 0., a * 0.95 * (1. - t * t));
            disc(
                h * (0.45 + 0.55 * t),
                (h * 0.035).max(1.),
                a * 0.55 * (1. - t),
            );
            let offset = h * (0.28 + 0.38 * (1. - (1. - t).powi(2)));
            for i in 0..8 {
                let angle = i as f64 * PI / 4.;
                cr.arc(
                    offset * angle.cos(),
                    offset * angle.sin(),
                    (h * 0.075 * (1. - t)).max(1.2) / 2.,
                    0.,
                    TAU,
                );
                cr.set_source_rgba(r, g, b, a * 0.85 * (1. - t));
                let _ = cr.fill();
            }
        }
    }
}

// Vector cursors use the same hot spot on headless exports and GTK.
fn glyph(cr: &Context, shape: Shape, white: bool) {
    cr.set_line_join(LineJoin::Round);
    cr.set_line_cap(LineCap::Round);
    let mut filled = true;
    let mut light = white;
    match shape {
        Shape::Hidden | Shape::Inherit => return,
        Shape::Rounded => {
            cr.move_to(0., 3.);
            cr.curve_to(0., 0., 2., 0., 4., 2.);
            cr.line_to(29., 21.);
            cr.curve_to(32., 24., 30., 26., 27., 26.);
            cr.line_to(17., 26.);
            cr.line_to(22., 37.);
            cr.curve_to(24., 42., 17., 45., 15., 41.);
            cr.line_to(9., 29.);
            cr.line_to(4., 34.);
            cr.curve_to(1., 37., 0., 36., 0., 32.);
            cr.close_path();
        }
        Shape::Arrow => {
            cr.move_to(0., 0.);
            for (x, y) in [
                (0., 35.),
                (9., 27.),
                (16., 43.),
                (23., 40.),
                (16., 24.),
                (29., 24.),
            ] {
                cr.line_to(x, y);
            }
            cr.close_path();
        }
        Shape::Dot => {
            cr.arc(0., 0., 16., 0., TAU);
            light = true;
        }
        Shape::Crosshair => {
            filled = false;
            for (x, y) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)] {
                cr.move_to(x * 4., y * 4.);
                cr.line_to(x * 21., y * 21.);
            }
        }
        Shape::Text => {
            filled = false;
            cr.move_to(0., -20.);
            cr.line_to(0., 20.);
            for y in [-20., 20.] {
                cr.move_to(-6., y);
                cr.line_to(6., y);
            }
        }
        Shape::Forbidden => {
            filled = false;
            cr.arc(0., 0., 19., 0., TAU);
            cr.move_to(-13., -13.);
            cr.line_to(13., 13.);
        }
        Shape::Hand | Shape::Open | Shape::Closed => {
            light = true;
            let open = shape == Shape::Open;
            let closed = shape == Shape::Closed;
            if open || closed {
                cr.translate(-6., -23.);
            }
            cr.move_to(-4., 24.);
            let top = if closed { 12. } else { 4. };
            cr.line_to(-4., top);
            cr.curve_to(-4., top - 5., 4., top - 5., 4., top);
            for (x, y) in [
                (4., if open { 3. } else { 14. }),
                (11., if open { 6. } else { 16. }),
                (18., if open { 10. } else { 19. }),
            ] {
                cr.line_to(x, y);
                cr.curve_to(x, y - 4., x + 7., y - 4., x + 7., y);
            }
            cr.line_to(25., 28.);
            cr.curve_to(25., 36., 20., 39., 20., 43.);
            cr.line_to(1., 43.);
            cr.curve_to(0., 37., -20., 24., -15., 20.);
            cr.curve_to(-11., 16., -6., 23., -4., 24.);
            cr.close_path();
        }
    }
    let (inside, edge) = if light { (1., 0.) } else { (0.055, 1.) };
    cr.set_source_rgb(edge, edge, edge);
    if filled {
        cr.set_line_width(4.);
        let _ = cr.stroke_preserve();
        cr.set_source_rgb(inside, inside, inside);
        let _ = cr.fill();
    } else {
        cr.set_line_width(6.);
        let _ = cr.stroke_preserve();
        cr.set_line_width(3.);
        cr.set_source_rgb(inside, inside, inside);
        let _ = cr.stroke();
    }
}

/// Render a centered preview bitmap (BGRA for GPUI RenderImage) using the
/// exact vector cursor geometry shared with preview and video export.
pub fn preview_image(asset_id: &str, size: i32) -> Option<Vec<u8>> {
    if size <= 0 {
        return None;
    }
    let kind = match asset_id {
        "system.automatic" | "dogsc.rounded-arrow" | "dogsc.rounded-arrow.white" => Shape::Rounded,
        other => shape(other),
    };
    let mut surface = ImageSurface::create(Format::ARgb32, size, size).ok()?;
    let cr = Context::new(&surface).ok()?;
    let s = f64::from(size);
    let scale = s / 64.;
    match kind {
        Shape::Hidden | Shape::Inherit => return None,
        Shape::Rounded | Shape::Arrow => cr.translate(s * 0.31, s * 0.16),
        Shape::Hand => cr.translate(s * 0.45, s * 0.17),
        _ => cr.translate(s * 0.5, s * 0.5),
    }
    cr.scale(scale, scale);
    glyph(&cr, kind, asset_id == "dogsc.rounded-arrow.white");
    drop(cr);
    surface.flush();
    let stride = surface.stride() as usize;
    let width = size as usize;
    let data = surface.data().ok()?;
    let mut out = Vec::with_capacity(width * width * 4);
    for y in 0..width {
        let row = &data[y * stride..y * stride + width * 4];
        out.extend_from_slice(row);
    }
    Some(out)
}

pub fn paint(
    cr: &Context,
    source: &Source,
    time: f64,
    style: &CursorStyle,
    (x, y, w, h): (f64, f64, f64, f64),
) {
    let Some(p) = pose(&source.pointer, time, style) else {
        return;
    };
    let height = (w.min(h) * 44. / 1080. * style.size).max(1.);
    let mut scale = 1.;
    let i = source.clicks.partition_point(|v| v.0 <= time);
    if i > 0 {
        let (at, cx, cy) = source.clicks[i - 1];
        let elapsed = time - at;
        if elapsed < 0.38 {
            let _ = cr.save();
            cr.translate(x + cx * w, y + cy * h);
            effect(cr, style, height, elapsed);
            let _ = cr.restore();
            if style.presses_on_click {
                scale = press(elapsed)
            }
        }
    }
    let _ = cr.save();
    cr.translate(x + p.x * w, y + p.y * h);
    cr.rotate(p.tilt);
    let z = height * scale / 44.;
    cr.scale(z, z);
    glyph(cr, p.shape, style.asset_id == "dogsc.rounded-arrow.white");
    let _ = cr.restore();
}

// Encode a transparent (premultiplied) overlay for FFmpeg 4.2. qtrle uses
// inter-frame deltas and preserves alpha without a per-frame PNG directory.
pub fn render(
    source: &Source,
    style: &CursorStyle,
    segment: &Segment,
    fps: u32,
    frames: u64,
    path: &Path,
    cancel: &AtomicBool,
) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消导出。".into());
    }
    let (w, h) = (source.width, source.height);
    if w == 0 || h == 0 || fps == 0 || frames == 0 {
        return Err("无效的指针视频尺寸或时长。".into());
    }
    let image =
        ImageSurface::create(Format::ARgb32, w as i32, h as i32).map_err(|e| e.to_string())?;
    let cr = Context::new(&image).map_err(|e| e.to_string())?;
    let mut child = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-n",
            "-f",
            "rawvideo",
            "-pixel_format",
            "bgra",
            "-video_size",
            &format!("{w}x{h}"),
            "-framerate",
            &fps.to_string(),
            "-i",
            "pipe:0",
            "-an",
            "-c:v",
            "qtrle",
            "-pix_fmt",
            "argb",
            "-threads",
            "1",
            "-f",
            "mov",
        ])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut send = || -> Result<()> {
        let mut pipe = child.stdin.take().ok_or("无法连接指针编码器。")?;
        for i in 0..frames {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消导出。".into());
            }
            cr.set_operator(cairo::Operator::Clear);
            cr.paint().map_err(|e| e.to_string())?;
            cr.set_operator(cairo::Operator::Over);
            let time = segment.start + i as f64 / fps as f64 * segment.speed;
            paint(&cr, source, time, style, (0., 0., w as f64, h as f64));
            let mut result = Ok(());
            image
                .with_data(|pixels| result = pipe.write_all(pixels))
                .map_err(|e| e.to_string())?;
            result.map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    let result = send();
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    result?;
    if status.success() {
        Ok(())
    } else {
        Err("指针轨道编码失败。".into())
    }
}

#[cfg(test)]
#[path = "../../Tests/RecorderCoreTests/ProjectPointerTrackTests.rs"]
mod tests;
