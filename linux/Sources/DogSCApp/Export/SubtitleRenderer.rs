//! Shared GTK preview and burn-in typography. Text and installed font names
//! stay out of FFmpeg's filter language, including when subtitles are animated.
use super::{Batch, Graph};
use crate::project::{Result, SubtitleStyle};
use crate::scene::{rounded, Rect};
use cairo::{Context, Format, ImageSurface};
use gtk::pango;
use std::{fs::File, sync::atomic::Ordering};

const TRANSITION: f64 = 0.28;

fn typing_fraction(elapsed: f64, characters: usize) -> f64 {
    (elapsed / (characters as f64 * 0.045).clamp(0.01, 1.2)).clamp(0., 1.)
}

fn appearance(style: &SubtitleStyle, elapsed: f64, duration: f64) -> (f64, f64, f64) {
    let enter = (elapsed / TRANSITION).clamp(0., 1.);
    let exit = ((duration - elapsed) / TRANSITION).clamp(0., 1.);
    let eased = 1. - (1. - enter.min(exit)).powi(3);
    match style.entrance.as_str() {
        "fade" => (eased, 1., 0.),
        "rise" => (eased, 1., (1. - eased) * 0.35),
        "pop" => (eased, 0.86 + eased * 0.14, 0.),
        "typewriter" => (exit, 1., 0.),
        _ => (1., 1., 0.),
    }
}

pub fn paint(
    cr: &Context,
    style: &SubtitleStyle,
    text: &str,
    canvas: Rect,
    elapsed: f64,
    duration: f64,
) {
    layout(cr, style, text, canvas, elapsed, duration, true);
}

// Measure the resting caption with exactly the same glyphs, size reductions
// and secondary lines as the renderer. An animated entrance must not make
// the nearby keyboard badge jump back and forth.
pub(super) fn bounds(
    cr: &Context,
    style: &SubtitleStyle,
    text: &str,
    canvas: Rect,
) -> Option<Rect> {
    layout(cr, style, text, canvas, 1., 2., false)
}

fn layout(
    cr: &Context,
    style: &SubtitleStyle,
    text: &str,
    (x, y, w, h): Rect,
    elapsed: f64,
    duration: f64,
    draw: bool,
) -> Option<Rect> {
    if text.is_empty() || w <= 0. || h <= 0. || elapsed < 0. || elapsed >= duration {
        return None;
    }
    let (opacity, scale, rise) = appearance(style, elapsed, duration);
    if opacity <= 0. {
        return None;
    }
    let size = (h * style.font_scale).max(8.);
    let pad = size * 0.45;
    let mut lines = Vec::new();
    let mut widest = 0_f64;
    let mut height = pad * 1.1;
    let family = if style.font_family.is_empty() {
        "Noto Sans CJK SC"
    } else {
        &style.font_family
    };
    for (i, line) in text.lines().enumerate() {
        if i > 0 && !style.show_secondary {
            break;
        }
        let line = line.replace('\0', "");
        let mut font = pango::FontDescription::new();
        font.set_family(family);
        if style.bold {
            font.set_weight(pango::Weight::Bold);
        }
        let mut em = size * if i == 0 { 1. } else { 0.72 };
        let layout = pangocairo::functions::create_layout(cr);
        layout.set_text(&line);
        font.set_absolute_size(em * f64::from(pango::SCALE));
        layout.set_font_description(Some(&font));
        let measured = f64::from(layout.pixel_size().0);
        if measured > w * 0.9 {
            em *= w * 0.9 / measured;
            font.set_absolute_size(em * f64::from(pango::SCALE));
            layout.set_font_description(Some(&font));
        }
        let (tw, th) = layout.pixel_size();
        let (tw, th) = (f64::from(tw), f64::from(th));
        if i == 0 && style.entrance == "typewriter" {
            let count = line.chars().count();
            let n = (count as f64 * typing_fraction(elapsed, count)) as usize;
            layout.set_text(&line.chars().take(n).collect::<String>());
        }
        let gap = if i == 0 { 0. } else { size * 0.12 };
        let advance = if i == 0 { em * 1.25 } else { em * 1.3 };
        lines.push((layout, tw, th, gap, advance));
        widest = widest.max(tw);
        height += gap + advance;
    }
    let width = (widest + 2. * pad).ceil();
    let height = height.ceil();
    let rest = (
        x + 0.5 * (w - width),
        y + h * (1. - style.bottom_margin) - height,
        width,
        height,
    );
    if !draw {
        return Some(rest);
    }
    let _ = cr.save();
    cr.rectangle(x, y, w, h);
    cr.clip();
    cr.translate(
        x + 0.5 * w,
        y + h * (1. - style.bottom_margin) + (rise - 0.5) * height,
    );
    cr.scale(scale, scale);
    cr.translate(-0.5 * width, -0.5 * height);
    if opacity < 1. {
        cr.push_group();
    }
    rounded(cr, (0., 0., width, height), size * 0.3);
    cr.set_source_rgba(0., 0., 0., style.background_opacity);
    let _ = cr.fill();
    let color = u32::from_str_radix(style.color.trim_start_matches('#'), 16).unwrap_or(0xffffff);
    let channel = |n: u32| f64::from((color >> n) & 255) / 255.;
    cr.set_source_rgb(channel(16), channel(8), channel(0));
    let mut top = 0.55 * pad;
    for (layout, tw, th, gap, advance) in lines {
        top += gap;
        cr.move_to(0.5 * (width - tw), top + 0.5 * (advance - th));
        pangocairo::functions::show_layout(cr, &layout);
        top += advance;
    }
    if opacity < 1. {
        let _ = cr.pop_group_to_source();
        let _ = cr.paint_with_alpha(opacity);
    }
    let _ = cr.restore();
    Some(rest)
}

// Each changed frame is written only once. The overlay holds it until the
// next PTS, including a transparent frame at the end of each subtitle.
// Balance the tree to avoid deep parser recursion in long recordings.
pub(super) fn lookup(events: &[(usize, u64)]) -> String {
    if events.len() == 1 {
        return events[0].1.to_string();
    }
    let (a, b) = events.split_at(events.len() / 2);
    format!("if(lt(N,{}),{},{})", b[0].0, lookup(a), lookup(b))
}

pub(super) fn render(graph: &mut Graph<'_>, batch: &Batch<'_>, chain: &mut String) -> Result<()> {
    let style = &graph.project.subtitle;
    let fps = graph.fps;
    let rate = f64::from(fps);
    let first = (batch.start * rate).round() as u64;
    let last = (batch.end * rate).round() as u64;
    let frame = |t: f64| (t * rate - 1e-8).ceil() as u64;
    let mut cues: Vec<_> = graph
        .project
        .cues
        .iter()
        .filter(|c| frame(c.end) > first && frame(c.start) < last)
        .collect();
    if cues.is_empty() {
        return Ok(());
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut events = vec![first];
    let mut ends = Vec::new();
    let mut line_count = 0;
    let mut max_lines = 1;
    for cue in &cues {
        let start = frame(cue.start).max(first);
        let end = frame(cue.end).min(last);
        if end <= start {
            continue;
        }
        ends.retain(|&(until, count)| {
            if until <= start {
                line_count -= count;
            }
            until > start
        });
        let count = cue.text.lines().count();
        ends.push((end, count));
        line_count += count;
        max_lines = max_lines.max(line_count);
        events.push(start);
        if end < last {
            events.push(end);
        }
        if style.entrance != "none" {
            let entering = if style.entrance == "typewriter" {
                1.2
            } else {
                TRANSITION
            };
            events.extend(start..frame(cue.start + entering).min(end));
            let hold = frame(cue.start + entering);
            if start < hold && hold < end {
                events.push(hold);
            }
            events.extend(frame(cue.end - TRANSITION).max(start)..end);
        }
    }
    events.sort_unstable();
    events.dedup();
    let (w, h) = (f64::from(graph.width), f64::from(graph.height));
    let bottom = h * (1. - style.bottom_margin);
    let extent = (h * style.font_scale).max(8.) * (1.8 + 1.1 * (max_lines - 1) as f64) + 8.;
    let y = ((bottom - extent).max(0.) / 2.).floor() * 2.;
    let patch_h = ((bottom + extent * 0.35).ceil().min(h) - y).max(1.) as i32;
    let mut offsets = vec![];
    let mut active = Vec::new();
    let mut next = 0;
    for (i, n) in events.into_iter().enumerate() {
        if graph.cancel.load(Ordering::Relaxed) {
            return Err("已取消导出。".into());
        }
        let offset = n - first - i as u64;
        if offsets.last().is_none_or(|&(_, old)| old != offset) {
            offsets.push((i, offset));
        }
        let at = n as f64 / rate;
        while next < cues.len() && frame(cues[next].start) <= n {
            active.push(cues[next]);
            next += 1;
        }
        active.retain(|c| frame(c.end) > n);
        let patch =
            ImageSurface::create(Format::ARgb32, w as i32, patch_h).map_err(|e| e.to_string())?;
        let cr = Context::new(&patch).map_err(|e| e.to_string())?;
        if let Some(cue) = active.first() {
            let text = active
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            paint(
                &cr,
                style,
                &text,
                (0., -y, w, h),
                (at - cue.start).max(0.),
                cue.end - cue.start,
            );
        }
        cr.status().map_err(|e| e.to_string())?;
        let mut file = File::create(graph.layers.join(format!("caption-{i}.png")))
            .map_err(|e| e.to_string())?;
        patch
            .write_to_png(&mut file)
            .map_err(|e| format!("生成字幕图层 · {e}"))?;
    }
    let input = graph.input_count;
    graph.input_count += 1;
    graph
        .ffmpeg
        .args([
            "-threads",
            "1",
            "-protocol_whitelist",
            "file",
            "-f",
            "image2",
            "-framerate",
            &fps.to_string(),
            "-start_number",
            "0",
            "-i",
        ])
        .arg(
            graph
                .layers
                .strip_prefix(graph.work)
                .map_err(|e| e.to_string())?
                .join("caption-%d.png"),
        );
    graph.entries.push(format!(
        "[{input}:v:0]settb=1/{fps},setpts='N+{}',setsar=1[caption]",
        lookup(&offsets)
    ));
    graph.entries.push(format!("{chain}[beforecaption]"));
    *chain = format!("[beforecaption][caption]overlay=x=0:y={y:.0}:repeatlast=1");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entrance_and_exit_match_mac_timing() {
        let mut s = SubtitleStyle::default();
        assert_eq!(appearance(&s, 0., 2.), (1., 1., 0.));
        for entrance in ["fade", "rise", "pop"] {
            s.entrance = entrance.into();
            let (alpha, scale, rise) = appearance(&s, 0.14, 2.);
            assert!((alpha - 0.875).abs() < 1e-7);
            assert_eq!(scale < 1., entrance == "pop");
            assert_eq!(rise > 0., entrance == "rise");
            assert_eq!(appearance(&s, 0.8, 2.), (1., 1., 0.));
            assert!((appearance(&s, 1.86, 2.).0 - alpha).abs() < 1e-7);
        }
        s.entrance = "typewriter".into();
        assert_eq!(appearance(&s, 0., 2.).0, 1.);
        assert!((typing_fraction(0.225, 10) - 0.5).abs() < 1e-7);
        assert_eq!(typing_fraction(1.2, 80), 1.);
        assert!((appearance(&s, 1.86, 2.).0 - 0.5).abs() < 1e-7);
    }
}
