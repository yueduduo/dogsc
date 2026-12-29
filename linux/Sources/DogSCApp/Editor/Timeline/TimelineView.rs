//! A normalized viewport keeps horizontal scrolling independent of project duration.
use super::*;
#[path = "EditorKeyboardLane.rs"]
mod keyboard_lane;
#[path = "EditorTimelineOverview.rs"]
pub(crate) mod overview;
#[path = "TimelinePreview.rs"]
pub(crate) mod prerender;
#[path = "TimelinePrimaryEditing.rs"]
pub(crate) mod primary_editing;
#[path = "EditorTimelineRulerSelection.rs"]
mod ruler_selection;
#[path = "EditorTimelineMultiSelection.rs"]
pub(crate) mod selection;

// EditorTimelineLabelMetrics, at the same 0.75 scale as the editor chrome.
pub(crate) const UNIT: f64 = 0.75;
pub(crate) const INSET: f64 = 12. * UNIT;
const ICON: f64 = 15. * UNIT;
pub(crate) const ACTION: f64 = 20. * UNIT;
const LEFT: f64 = 106. * UNIT + INSET;
pub(crate) const EYE: f64 = LEFT - INSET - 5. * UNIT - ACTION / 2.;
pub(crate) const LOCK: f64 = EYE - ACTION;
pub(crate) const RULER_HEIGHT: f64 = 25.5;
pub(crate) const MAIN_HEIGHT: f64 = 73.;
const ACCENT: u32 = 0x155fc3;
pub(crate) const ROWS: [(Tab, f64, &str); 9] = [
    (Tab::Keyboard, 34. * UNIT, "按键"),
    (Tab::Subtitle, 32., "字幕"),
    (Tab::Clip, MAIN_HEIGHT, "画面"),
    (Tab::Zoom, 29., "运镜"),
    (Tab::Motion, 28.5, "3D"),
    (Tab::Mask, 28.5, "遮罩"),
    (Tab::Sticker, 31., "贴图"),
    (Tab::Video, 31., "叠加"),
    (Tab::Sound, 31., "配乐"),
];

#[derive(Clone, Copy)]
pub(crate) struct Lane {
    pub(crate) tab: Tab,
    pub(crate) top: f64,
    pub(crate) height: f64,
    pub(crate) name: &'static str,
    pub(crate) icon: &'static str,
}

impl Lane {
    fn middle(self) -> f64 {
        self.top + self.height / 2.
    }

    pub(crate) fn contains(self, y: f64) -> bool {
        (self.top..self.top + self.height).contains(&y)
    }
}

pub(crate) fn sticker_kind(stickers: &[Sticker]) -> (&'static str, &'static str) {
    if !stickers.is_empty() && stickers.iter().all(Sticker::is_html_motion) {
        ("动效", "timeline-spark")
    } else if !stickers.is_empty()
        && stickers
            .iter()
            .all(|s| s.title.is_some() && !s.is_html_motion())
    {
        ("标题", "timeline-title")
    } else {
        ("贴图", "timeline-picture")
    }
}

fn sticker_label(sticker: &Sticker, index: usize) -> String {
    if let Some(html) = &sticker.html {
        return Path::new(&html.name)
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or(&html.name)
            .to_owned();
    }
    if let Some(card) = &sticker.title {
        return card.text.clone();
    }
    format!("{} {}", crate::localization::text("贴图"), index + 1)
}

pub(crate) fn lanes(project: &Project, active: Tab, hidden: &[Tab]) -> Vec<Lane> {
    let sticker = sticker_kind(&project.stickers);
    let animations = sticker.1 == "timeline-spark";
    let mut rows = ROWS;
    if animations {
        // The Mac animation lane sits above the main recording.
        rows.sort_by_key(|(tab, _, _)| {
            !matches!(tab, Tab::Keyboard | Tab::Subtitle | Tab::Sticker)
        });
    }
    let mut top = RULER_HEIGHT;
    rows.into_iter()
        .filter_map(|(tab, height, name)| {
            let (icon, populated) = match tab {
                Tab::Clip => ("timeline-picture-track", true),
                Tab::Keyboard => ("keyboard", project.has_keyboard_activity()),
                Tab::Subtitle => ("timeline-caption", !animations || !project.cues.is_empty()),
                Tab::Zoom => ("timeline-zoom", true),
                Tab::Motion => ("timeline-cube", !project.screen_motions.is_empty()),
                Tab::Mask => ("timeline-focus", !project.masks.is_empty()),
                Tab::Video => ("timeline-layers", !project.video_clips.is_empty()),
                Tab::Sound => ("timeline-music", !project.audio_clips.is_empty()),
                Tab::Sticker => (sticker.1, !project.stickers.is_empty()),
                Tab::Style => return None,
            };
            if hidden.contains(&tab) || !(populated || (active == tab && tab != Tab::Keyboard)) {
                return None;
            }
            let name = if tab == Tab::Sticker { sticker.0 } else { name };
            let lane = Lane {
                tab,
                top,
                height,
                name,
                icon,
            };
            top += height;
            Some(lane)
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct View {
    pub(crate) start: f64,
    pub(crate) span: f64,
    pub(crate) collapsed: bool,
    pub(crate) folded_motion: bool,
    heights: [f64; ROWS.len()],
}

impl Default for View {
    fn default() -> Self {
        Self {
            start: 0.,
            span: 1.,
            collapsed: false,
            folded_motion: false,
            heights: ROWS.map(|row| row.1),
        }
    }
}
impl View {
    pub(crate) fn left(self) -> f64 {
        if self.collapsed {
            52. * UNIT + INSET
        } else {
            LEFT
        }
    }

    pub(crate) fn zoom(&mut self, level: f64, focus: f64) {
        let anchor = ((focus - self.start) / self.span).clamp(0., 1.);
        self.span = 2f64.powf(-level.clamp(0., Self::MAX_LEVEL));
        self.start = (focus - self.span * anchor).clamp(0., 1. - self.span);
    }

    pub(crate) fn time(self, x: f64, width: f64, duration: f64) -> f64 {
        (self.start + (x - self.left()) / width * self.span).clamp(0., 1.) * duration
    }

    pub(crate) fn pointer_time(self, p: &Project, x: f64, width: f64, snap: bool) -> f64 {
        let at = self.time(x, width, p.duration());
        if !snap {
            return at;
        }
        let (index, _) = p.locate(at);
        let clip = &p.segments[index];
        let fps = p.sources[clip.source].fps * clip.speed;
        let start: f64 = p.segments[..index].iter().map(|s| s.length()).sum();
        start + (((at - start) * fps).round() / fps).min(clip.length())
    }

    pub(crate) fn layout(self, p: &Project, active: Tab, hidden: &[Tab]) -> Vec<Lane> {
        let mut rows = lanes(p, active, hidden);
        let mut top = RULER_HEIGHT;
        for row in &mut rows {
            row.top = top;
            row.height = if self.folded_motion && row.icon == "timeline-spark" {
                22. * UNIT
            } else {
                self.height(row.tab)
            };
            top += row.height;
        }
        rows
    }

    pub(crate) fn height(self, tab: Tab) -> f64 {
        ROWS.iter()
            .position(|r| r.0 == tab)
            .map_or(0., |i| self.heights[i])
    }

    pub(crate) fn set_height(&mut self, tab: Tab, wanted: Option<f64>) {
        if let Some(i) = ROWS.iter().position(|r| r.0 == tab) {
            let (min, max) = if tab == Tab::Clip {
                (27., 320.)
            } else {
                (24., 150.)
            };
            self.heights[i] = wanted.unwrap_or(ROWS[i].1).clamp(min, max);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Action {
    In,
    Out,
    Speed(f64),
    Move,
    Reorder,
    Marker,
}

#[derive(Clone, Copy)]
pub(crate) struct Drag {
    pub(crate) index: usize,
    pub(crate) tab: Tab,
    pub(crate) action: Action,
    pub(crate) start: f64,
    pub(crate) end: f64,
    pub(crate) press_time: f64,
    pub(crate) delta: f64,
}

impl Drag {
    pub(crate) fn range(self, duration: f64) -> (f64, f64) {
        let (a, b) = (self.start, self.end);
        let min = (b - a).min(if self.tab == Tab::Keyboard {
            0.05
        } else {
            0.02
        });
        let trim_only = matches!(self.tab, Tab::Clip | Tab::Sound | Tab::Video);
        match self.action {
            Action::Speed(source_duration) => (
                a,
                a + (b - a + self.delta).clamp(source_duration / 100., source_duration),
            ),
            Action::In => (
                (a + self.delta).clamp(if trim_only { a } else { 0. }, (b - min).max(a)),
                b,
            ),
            Action::Out => (
                a,
                (b + self.delta).clamp(
                    (a + min).min(b),
                    if trim_only { b } else { duration.max(a + min) },
                ),
            ),
            Action::Move | Action::Marker => {
                let delta = self.delta.clamp(-a, (duration - b).max(0.));
                (a + delta, b + delta)
            }
            Action::Reorder => {
                let at = (self.press_time + self.delta).clamp(0., duration);
                (at, at)
            }
        }
    }

    pub(crate) fn apply(self, p: &mut Project) -> Result<(f64, Option<usize>)> {
        let (a, b) = self.range(p.duration());
        let i = self.index;
        if self.action == Action::Marker {
            let mut marker = p.markers[i].clone();
            marker.time = a;
            p.put_marker(marker);
            return Ok((a, None));
        }
        match self.tab {
            Tab::Clip => {
                if let Action::Speed(duration) = self.action {
                    p.speed(i, (duration / (b - a)).clamp(1., 100.))?;
                    return Ok((a + 1e-8, None));
                }
                if self.action == Action::Reorder {
                    let to = p.locate(a).0;
                    p.move_segment(i, to)?;
                    let at: f64 = p.segments[..to].iter().map(|s| s.length()).sum();
                    return Ok((at + 1e-8, None));
                }
                let clip = &p.segments[i];
                let source = |t: f64| clip.start + (t - self.start) * clip.speed;
                p.trim(i, source(a), source(b))?;
                return Ok((self.start + 1e-8, None));
            }
            Tab::Subtitle => {
                let mut cue = p.cues.remove(i);
                (cue.start, cue.end) = (a, b);
                let to = p.cues.partition_point(|c| c.start <= a);
                p.cues.insert(to, cue);
                return Ok(((a + b) * 0.5, Some(to)));
            }
            Tab::Motion => {
                let mut shot = p.screen_motions.remove(i);
                (shot.start, shot.end) = (a, b);
                shot.lead_in = shot.lead_in.min(b - a);
                let to = p.screen_motions.partition_point(|m| m.start <= a);
                p.screen_motions.insert(to, shot);
                return Ok(((a + b) * 0.5, Some(to)));
            }
            Tab::Zoom => {
                let mut z = p.zooms.remove(i);
                (z.start, z.end) = (a, b);
                let to = p.zooms.partition_point(|z| z.start <= a);
                p.zooms.insert(to, z);
                return Ok(((a + b) * 0.5, Some(to)));
            }
            Tab::Mask => (p.masks[i].start, p.masks[i].end) = (a, b),
            Tab::Sticker => (p.stickers[i].start, p.stickers[i].end) = (a, b),
            Tab::Video => {
                let v = &mut p.video_clips[i];
                if self.action == Action::In {
                    v.source_start += (a - v.start) * v.speed;
                }
                (v.start, v.end) = (a, b);
            }
            Tab::Sound => {
                let audio = &mut p.audio_clips[i];
                if self.action == Action::In {
                    audio.source_start += (a - audio.start) * audio.speed;
                }
                (audio.start, audio.end) = (a, b);
                audio.fade_in = audio.fade_in.min(b - a);
                audio.fade_out = audio.fade_out.min(b - a);
            }
            Tab::Style => return Err("请选择轨道片段".into()),
            Tab::Keyboard => {
                let selected = p.adjust_keyboard(i, a, b, None)?;
                return Ok((
                    if self.action == Action::In { a } else { b },
                    Some(selected),
                ));
            }
        }
        Ok(((a + b) * 0.5, Some(i)))
    }
}

pub(crate) fn at_time(p: &Project, tab: Tab, time: f64) -> Option<(usize, f64, f64)> {
    macro_rules! hit {
        ($items:expr) => {
            $items
                .iter()
                .enumerate()
                .rev()
                .find(|(_, c)| c.start <= time && time < c.end)
                .map(|(i, c)| (i, c.start, c.end))
        };
    }
    match tab {
        Tab::Clip => {
            let i = p.locate(time).0;
            let start: f64 = p.segments[..i].iter().map(|s| s.length()).sum();
            Some((i, start, start + p.segments[i].length()))
        }
        Tab::Subtitle => hit!(p.cues),
        Tab::Keyboard => hit!(p.keyboard_clips()),
        Tab::Zoom => hit!(p.zooms),
        Tab::Motion => hit!(p.screen_motions),
        Tab::Mask => hit!(p.masks),
        Tab::Sticker => hit!(p.stickers),
        Tab::Video => hit!(p.video_clips),
        Tab::Sound => hit!(p.audio_clips),
        Tab::Style => None,
    }
}

/// Text is positioned by its middle, independently of the font's ascender.
fn label(cr: &Context, value: &str, points: f64, strong: bool) -> pango::Layout {
    let layout = pangocairo::functions::create_layout(cr);
    let mut font = pango::FontDescription::from_string("Alibaba PuHuiTi 3.0, Noto Sans CJK SC");
    font.set_absolute_size(points * UNIT * pango::SCALE as f64);
    font.set_weight(if strong {
        pango::Weight::Semibold
    } else {
        pango::Weight::Medium
    });
    layout.set_font_description(Some(&font));
    layout.set_single_paragraph_mode(true);
    layout.set_text(value);
    layout
}

fn paint_label(cr: &Context, layout: &pango::Layout, x: f64, mid: f64, width: f64, color: u32) {
    if width < 4. {
        return;
    }
    layout.set_width((width * pango::SCALE as f64) as i32);
    layout.set_ellipsize(pango::EllipsizeMode::End);
    let (ink, _) = layout.pixel_extents();
    rgb(cr, color);
    cr.move_to(x, mid - ink.y() as f64 - ink.height() as f64 * 0.5);
    pangocairo::functions::show_layout(cr, layout);
}

fn glyph(cr: &Context, name: &str, cx: f64, cy: f64, size: f64, color: u32) {
    rgb(cr, color);
    let (_, scale) = cr.user_to_device_distance(0., 1.).unwrap_or((0., 1.));
    let scale = scale * cr.target().device_scale().1;
    let phase =
        if scale >= 1.5 && matches!(name, "timeline-left" | "timeline-caption" | "timeline-zoom") {
            0.25 / scale
        } else {
            0.
        };
    crate::icons::draw(cr, name, cx - size / 2., cy - size / 2. - phase, size);
}

fn duration_badge(seconds: f64) -> String {
    if seconds < 10. {
        format!("{seconds:.1}s")
    } else if seconds < 60. {
        format!("{}s", seconds.round() as u64)
    } else {
        let total = seconds.round() as u64;
        format!("{}:{:02}", total / 60, total % 60)
    }
}

/// Keep the magnification label in the visible part of a long clip.
/// Geometry follows TimelineZoomDiagram in Mac editor points.
fn zoom_diagram(
    cr: &Context,
    zooms: &[Zoom],
    index: usize,
    (left, y, width, h): Rect,
    selected: bool,
    ink: u32,
) {
    let z = &zooms[index];
    let show_label = width > 42. * UNIT;
    let show_icon = width > 68. * UNIT;
    let inset = if selected {
        11.
    } else if show_icon {
        9.
    } else {
        5.
    } * UNIT;
    let label_width = (width - 2. * inset).clamp(0., 57. * UNIT);
    let mid = y + h * 0.5;
    if show_label {
        let mut start = left + inset;
        if show_icon {
            glyph(cr, "timeline-zoom", start + 6. * UNIT, mid, 12. * UNIT, ink);
            start += 16. * UNIT;
        }
        let value = format!("{:.2}", z.scale);
        let compact = value.trim_end_matches('0').trim_end_matches('.');
        let name = label(cr, &format!("{compact}×"), 11.5, true);
        paint_label(
            cr,
            &name,
            start,
            mid,
            label_width - (start - left - inset),
            ink,
        );
    }
    let begin = if show_label {
        inset + label_width + 8. * UNIT
    } else {
        (5. * UNIT).min(width * 0.18)
    };
    let span = (width - begin - if show_label { 12. * UNIT } else { begin }).min(316. * UNIT);
    if span < (if show_label { 24. } else { 5. }) * UNIT {
        return;
    }
    let (enter, exit) = crate::motion::transitions(zooms, index);
    let leave = if exit > 0. {
        (23. * UNIT).min(span * 0.32)
    } else {
        0.
    };
    let ramp = ((span - leave) * enter / (z.end - z.start))
        .max((span * 0.28).min(16. * UNIT))
        .min(span - leave);
    let (low, high) = (y + h * 0.69, y + h * 0.31);
    let (start, end) = (left + begin, left + begin + span);
    let _ = cr.save();
    cr.set_line_width(1.25 * UNIT);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.move_to(start, low);
    cr.curve_to(
        start + 0.6 * ramp,
        low,
        start + 0.4 * ramp,
        high,
        start + ramp,
        high,
    );
    cr.line_to(end - leave, high);
    if leave > 0. {
        cr.curve_to(end - 0.4 * leave, high, end - 0.6 * leave, low, end, low);
    }
    cr.set_source_rgba(
        ((ink >> 16) & 255) as f64 / 255.,
        ((ink >> 8) & 255) as f64 / 255.,
        (ink & 255) as f64 / 255.,
        if selected { 0.88 } else { 0.55 },
    );
    let _ = cr.stroke();
    let _ = cr.restore();
}

fn film_badges(cr: &Context, start: f64, end: f64, index: usize, duration: f64) {
    let available = end - start;
    if available < 58. * UNIT {
        return;
    }
    let height = 18. * UNIT;
    let inset = 6. * UNIT;
    let padding = 5. * UNIT;
    let badge = |layout: &pango::Layout, x: f64, width: f64, pad: f64| {
        rounded(cr, (x, inset, width, height), 5. * UNIT);
        cr.set_source_rgba(0., 0., 0., 0.55);
        let _ = cr.fill();
        paint_label(
            cr,
            layout,
            x + pad,
            inset + height / 2.,
            width - 2. * pad,
            0xffffff,
        );
    };
    let time = label(cr, &duration_badge(duration), 11., true);
    let w = time.pixel_size().0 as f64 + 2. * padding;
    badge(&time, end - inset - w, w, padding);
    if available >= 116. * UNIT {
        let name = crate::localization::text(&format!("第 {} 段", index + 1));
        let title = label(cr, &name, 11., true);
        let room = available - inset - (64. * UNIT).max(w + 2. * inset);
        badge(
            &title,
            start + inset,
            (title.pixel_size().0 as f64 + 2. * inset).min(room),
            inset,
        );
    }
}

// Choose two adjacent 1/2/5 scales and blend their ticks, as in
// EditorTimelineRulerPresentation. Only the more opaque layer owns text.
fn ruler_levels(scale: f64) -> [(f64, f64); 2] {
    let target = (128. * UNIT / scale).max(0.0001);
    let order = 10f64.powf(target.log10().floor());
    let (coarse, fine) = match target / order {
        v if v <= 1. => (1., 0.5),
        v if v <= 2. => (2., 1.),
        v if v <= 5. => (5., 2.),
        _ => (10., 5.),
    };
    let (coarse, fine) = (coarse * order, fine * order);
    let blend = ((coarse / target).ln() / (coarse / fine).ln()).clamp(0., 1.);
    [(coarse, 1. - blend), (fine, blend)]
}

fn ruler_stamp(t: f64) -> String {
    clock(t).trim_end_matches(".00").to_owned()
}

// At 4096× the ends of a long clip can exceed Cairo's fixed-point range.
// Leave enough off-screen padding for corner radii and the two trim grips.
fn visible_face(x: f64, length: f64, viewport: f64) -> (f64, f64) {
    let left = x.clamp(-24., viewport + 24.);
    let right = (x + length).clamp(left, viewport + 24.);
    (left, right - left)
}

fn draw_ruler(cr: &Context, width: f64, ratio: f64, offset: f64, duration: f64, muted: u32) {
    let levels = ruler_levels(ratio);
    let primary = usize::from(levels[1].1 > levels[0].1);
    let end = duration * ratio - offset;
    for (i, (step, opacity)) in levels.into_iter().enumerate() {
        if opacity < 0.001 {
            continue;
        }
        let pitch = step * 0.5 * ratio;
        let first = (offset / pitch).floor() as usize;
        let last = ((offset + width) / pitch + 1e-8).floor() as usize;
        let mut next_label_x = 0.;
        for j in first..=last {
            let major = j % 2 == 0;
            let x = j as f64 * pitch - offset;
            let h = if major { 8. } else { 4. } * UNIT;
            cr.rectangle(x, RULER_HEIGHT - 2. * UNIT - h, UNIT, h);
            cr.set_source_rgba(0.5, 0.52, 0.58, opacity * if major { 0.52 } else { 0.36 });
            let _ = cr.fill();
            if major && i == primary {
                let time = j as f64 * step * 0.5;
                let value = if step < 0.01 {
                    let digits = if step < 0.001 { 4 } else { 3 };
                    let ticks = 10_u64.pow(digits);
                    let total = (time * ticks as f64).round() as u64;
                    let secs = total / ticks;
                    let part = total % ticks;
                    format!(
                        "{:02}:{:02}.{part:0width$}",
                        secs / 60,
                        secs % 60,
                        width = digits as usize
                    )
                } else {
                    ruler_stamp(time)
                };
                let stamp = label(cr, &value, 10.5, true);
                let clearance = 11. * UNIT;
                let text_width = f64::from(stamp.pixel_size().0);
                let right = end - clearance - text_width;
                let x = (x + clearance).min(right).max(-offset);
                if x < next_label_x || x + text_width > width {
                    continue;
                }
                next_label_x = x + text_width + clearance;
                paint_label(cr, &stamp, x, RULER_HEIGHT * 0.5 + 0.75, 90. * UNIT, muted);
            }
        }
    }
}

fn playhead_line(cr: &Context, x: f64, top: f64, bottom: f64) {
    cr.rectangle(x - 1.2, top, 2.4, bottom - top);
    cr.set_source_rgba(1., 1., 1., 0.6);
    let _ = cr.fill();
    fill(cr, (x - 0.55, top, 1.1, bottom - top), 0x0954b8, 0.);
}

pub(crate) fn playhead(cr: &Context, x: f64, bottom: f64) {
    playhead_line(cr, x, 21. * UNIT, bottom);
    // EditorPlaybackSurface's 14 × 19 point knob has a flipped y-axis in Cairo.
    let _ = cr.save();
    cr.translate(x - 7. * UNIT, RULER_HEIGHT - 6.);
    cr.scale(UNIT, -UNIT);
    cr.move_to(6.1, 0.5);
    cr.curve_to(6.7, -0.13, 7.3, -0.13, 7.9, 0.5);
    cr.line_to(13., 5.25);
    cr.curve_to(13.67, 5.88, 14., 6.8, 14., 8.);
    cr.line_to(14., 15.);
    cr.curve_to(14., 17.67, 12.67, 19., 10., 19.);
    cr.line_to(4., 19.);
    cr.curve_to(1.33, 19., 0., 17.67, 0., 15.);
    cr.line_to(0., 8.);
    cr.curve_to(0., 6.8, 0.33, 5.88, 1., 5.25);
    cr.close_path();
    rgb(cr, 0x0954b8);
    let _ = cr.fill_preserve();
    cr.set_line_width(UNIT);
    rgb(cr, 0xffffff);
    let _ = cr.stroke();
    fill(cr, (4.5, 9.5, 5., 5.), 0xffffff, 2.5);
    let _ = cr.restore();
}

fn grips(cr: &Context, x: f64, size: f64, mid: f64, height: f64, film: bool) {
    let w = 7. * UNIT;
    let outside = size < 36. * UNIT;
    let h = if outside {
        height * 0.75
    } else {
        height - 5. * UNIT
    }
    .min(30. * UNIT);
    let length = (h * 0.44).min(13. * UNIT);
    let inset = (if outside { -w } else { w }) / 2.;
    for cx in [x + inset, x + size - inset] {
        if film || outside {
            rounded(cr, (cx - w / 2., mid - h / 2., w, h), w / 2.);
            rgb(cr, ACCENT);
            let _ = cr.fill_preserve();
            cr.set_line_width(0.8 * UNIT);
            rgb(cr, 0xffffff);
            let _ = cr.stroke();
        }
        fill(
            cr,
            (cx - 0.6, mid - length / 2., 1.2, length),
            0xffffff,
            0.6,
        );
    }
}

impl Editor {
    fn ruler_width(&self) -> f64 {
        (self.timeline.allocated_width() as f64 - self.view.left() - INSET).max(1.)
    }
    fn pointer_time(&self, x: f64) -> f64 {
        self.view
            .pointer_time(&self.project, x, self.ruler_width(), self.snap)
    }
    fn scale(&self) -> f64 {
        self.ruler_width() / self.project.duration() / self.view.span
    }

    pub(super) fn follow_playhead(&mut self) {
        let at = self.position / self.project.duration();
        let view = &mut self.view;
        if at < view.start || at > view.start + view.span {
            view.start = (at - view.span * 0.15).clamp(0., 1. - view.span);
            self.timeline_scroll.set_value(view.start);
        }
    }
    pub(super) fn zoom_timeline(&mut self, delta: f64, focus: f64) {
        let level = (self.timeline_zoom.value() + delta).clamp(0., 7.);
        self.timeline_zoom.set_value(level);
        self.view.zoom(level, focus / self.project.duration());
        let s = self.view.span;
        self.timeline_scroll
            .configure(self.view.start, 0., 1., s / 20., s * 0.9, s);
        self.timeline.queue_draw();
    }

    fn layout(&self) -> Vec<Lane> {
        self.view
            .layout(&self.project, self.active, &self.hidden_tracks)
    }

    pub(super) fn size_tracks(&self) {
        let height = self
            .layout()
            .last()
            .map_or(RULER_HEIGHT, |row| row.top + row.height);
        self.timeline.set_size_request(-1, height.ceil() as i32);
        self.timeline.queue_draw();
    }

    pub(super) fn reset_tracks(&mut self) {
        self.hidden_tracks.clear();
        self.show_thumbnails = true;
        self.view.folded_motion = false;
        self.size_tracks();
        self.show_track(Tab::Clip);
    }

    pub(super) fn hide_track(&mut self, tab: Tab) {
        if tab == Tab::Clip {
            self.show_thumbnails = !self.show_thumbnails;
            self.timeline.queue_draw();
        } else if !self.hidden_tracks.contains(&tab) {
            self.hidden_tracks.push(tab);
            self.size_tracks();
            self.note("已隐藏轨道，成片内容保留。点击顶部眼睛图标显示全部。");
        }
    }

    pub(super) fn show_track(&mut self, tab: Tab) {
        if self.hidden_tracks.contains(&tab) {
            self.hidden_tracks.retain(|hidden| *hidden != tab);
            self.size_tracks();
        }
        if let Some(row) = self.layout().iter().find(|r| r.tab == tab) {
            let scroll = self.tracks.vadjustment();
            if tab == Tab::Subtitle || tab == Tab::Clip {
                scroll.set_value(0.);
            } else {
                scroll.clamp_page(row.top, row.top + row.height);
            }
        }
    }

    pub(super) fn build_timeline(&self, root: &gtk::Box) {
        self.size_tracks();
        self.timeline.set_can_focus(true);
        self.timeline.set_tooltip_text(Some("点击锁保护轨道，点击顶部锁全部解锁。拖动标尺定位，双击标记，右键移除标记。拖动片段两端修剪，Shift+拖动画面片段调整顺序。Ctrl+滚轮缩放。"));
        self.tracks
            .set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        self.tracks.set_size_request(-1, 100);
        self.tracks.add(&self.timeline);
        root.pack_start(&self.tracks, true, true, 0);
        let strip = gtk::Box::new(Horizontal, 0);
        strip.set_widget_name("overview");
        strip.set_size_request(-1, 23);
        self.overview
            .set_tooltip_text(Some("全览 · 拖动移动时间线视野，双击显示全部"));
        self.overview
            .add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON1_MOTION_MASK);
        let weak = self.handle.clone();
        self.overview.connect_draw(move |_, cr| {
            apply(&weak, |e| e.draw_overview(cr));
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.overview.connect_button_press_event(move |_, ev| {
            apply(&weak, |e| {
                if ev.event_type() == gdk::EventType::DoubleButtonPress {
                    e.zoom_timeline(-7., e.position);
                } else {
                    e.move_overview(ev.position().0);
                }
            });
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.overview.connect_motion_notify_event(move |_, ev| {
            if ev.state().contains(gdk::ModifierType::BUTTON1_MASK) {
                apply(&weak, |e| e.move_overview(ev.position().0));
            }
            Propagation::Stop
        });
        strip.pack_start(&self.overview, true, true, 0);
        root.add(&strip);

        let weak = self.handle.clone();
        self.timeline.connect_draw(move |_, cr| {
            apply(&weak, |e| e.draw_timeline(cr));
            Propagation::Stop
        });
        self.timeline.add_events(
            gdk::EventMask::BUTTON_PRESS_MASK
                | gdk::EventMask::POINTER_MOTION_MASK
                | gdk::EventMask::LEAVE_NOTIFY_MASK
                | gdk::EventMask::BUTTON_RELEASE_MASK
                | gdk::EventMask::BUTTON1_MOTION_MASK
                | gdk::EventMask::SCROLL_MASK
                | gdk::EventMask::SMOOTH_SCROLL_MASK,
        );
        let weak = self.handle.clone();
        self.timeline.connect_button_press_event(move |_, ev| {
            apply(&weak, |e| e.timeline_press(ev));
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.timeline.connect_motion_notify_event(move |_, ev| {
            if ev.state().contains(gdk::ModifierType::BUTTON1_MASK) {
                apply(&weak, |e| e.timeline_motion(ev.position().0));
            } else {
                let x = ev.position().0;
                apply(&weak, |e| {
                    e.skim((x >= e.view.left() && e.timeline_tool == 0).then(|| e.pointer_time(x)))
                });
            }
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.timeline.connect_leave_notify_event(move |_, _| {
            apply(&weak, |e| e.skim(None));
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.timeline.connect_button_release_event(move |_, ev| {
            if ev.button() == 1 {
                apply(&weak, |e| e.timeline_release(ev.position().0));
            }
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.timeline_zoom.connect_value_changed(move |_| {
            apply(&weak, |e| e.zoom_timeline(0., e.position));
        });
        let weak = self.handle.clone();
        self.timeline_scroll.connect_value_changed(move |scroll| {
            apply(&weak, |e| {
                e.view.start = scroll.value();
                e.timeline.queue_draw();
            });
        });
        let weak = self.handle.clone();
        self.timeline.connect_scroll_event(move |_, ev| {
            if !ev
                .state()
                .intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK)
                && !matches!(
                    ev.direction(),
                    gdk::ScrollDirection::Left | gdk::ScrollDirection::Right
                )
                && ev.delta().0.abs() < 0.01
            {
                return Propagation::Proceed;
            }
            let delta = match ev.direction() {
                gdk::ScrollDirection::Down | gdk::ScrollDirection::Right => 1.,
                gdk::ScrollDirection::Up | gdk::ScrollDirection::Left => -1.,
                _ => ev.delta().0 + ev.delta().1,
            };
            apply(&weak, |e| {
                if ev.state().contains(gdk::ModifierType::CONTROL_MASK) {
                    e.zoom_timeline(-delta * 0.4, e.pointer_time(ev.position().0));
                } else {
                    e.view.start =
                        (e.view.start + e.view.span * 0.12 * delta).clamp(0., 1. - e.view.span);
                    e.timeline_scroll.set_value(e.view.start);
                    e.timeline.queue_draw();
                }
            });
            Propagation::Stop
        });
    }

    fn timeline_dark(&self) -> bool {
        self.window
            .upgrade()
            .is_some_and(|w| w.style_context().has_class("dark"))
    }

    fn timeline_menu(&self) -> gtk::Menu {
        let menu = gtk::Menu::new();
        menu.set_widget_name("dogsc-timeline-menu");
        if self.timeline_dark() {
            menu.style_context().add_class("dark");
        }
        menu
    }

    fn track_menu(&self, event: &gdk::EventButton) {
        let menu = self.timeline_menu();
        for row in lanes(&self.project, self.active, &[]) {
            let tab = row.tab;
            let name = if tab == Tab::Clip {
                "画面缩略图"
            } else {
                row.name
            };
            let item = gtk::CheckMenuItem::with_label(&crate::localization::text(name));
            item.set_active(if tab == Tab::Clip {
                self.show_thumbnails
            } else {
                !self.hidden_tracks.contains(&tab)
            });
            let weak = self.handle.clone();
            item.connect_toggled(move |item| {
                apply(&weak, |editor| {
                    if tab == Tab::Clip || !item.is_active() {
                        editor.hide_track(tab);
                    } else {
                        editor.show_track(tab);
                    }
                })
            });
            menu.append(&item);
        }
        menu.append(&gtk::SeparatorMenuItem::new());
        let all = gtk::MenuItem::with_label(&crate::localization::text("全部显示"));
        let weak = self.handle.clone();
        all.connect_activate(move |_| apply(&weak, Self::reset_tracks));
        menu.append(&all);
        menu.show_all();
        menu.popup_at_pointer(Some(event));
    }

    fn timeline_press(&mut self, event: &gdk::EventButton) {
        self.skim(None);
        self.timeline_drag = None;
        let (x, y) = event.position();
        let row = self
            .layout()
            .into_iter()
            .find(|row| row.contains(y))
            .map(|r| r.tab);
        if x < self.view.left() {
            if event.button() != 1 {
                return;
            }
            let on_lock = !self.view.collapsed && (x - LOCK).abs() <= ACTION / 2.;
            let on_eye = !self.view.collapsed && (x - EYE).abs() <= ACTION / 2.;
            if let Some(tab) = row {
                if on_lock {
                    self.toggle_lock(tab);
                } else if on_eye {
                    self.hide_track(tab);
                } else if tab == Tab::Sticker
                    && x <= INSET
                    && !self.view.collapsed
                    && sticker_kind(&self.project.stickers).1 == "timeline-spark"
                {
                    self.view.folded_motion = !self.view.folded_motion;
                    self.size_tracks();
                } else {
                    self.tab(tab, None);
                }
            } else if y < RULER_HEIGHT {
                if on_lock && !self.locked_tracks.is_empty() {
                    self.locked_tracks.clear();
                    self.timeline.queue_draw();
                    self.note("已解锁全部轨道");
                } else if on_eye && (!self.hidden_tracks.is_empty() || !self.show_thumbnails) {
                    self.reset_tracks();
                    self.note("已显示全部轨道");
                } else if self.view.collapsed || on_eye {
                    self.view.collapsed = !self.view.collapsed;
                    self.timeline.queue_draw();
                } else {
                    self.track_menu(event);
                }
            }
            return;
        }
        if self.timeline_tool == 2 && event.button() == 1 {
            self.timeline_pan = Some((x, self.view.start));
            return;
        }
        let mut time = self.pointer_time(x);
        let scale = self.scale();
        if event.button() == 3
            && row == Some(Tab::Clip)
            && x <= self.view.left() + self.ruler_width()
        {
            self.pause();
            let at = self
                .view
                .time(x, self.ruler_width(), self.project.duration());
            let index = self.project.locate(at).0;
            self.primary_menu(index).popup_at_pointer(Some(event));
            return;
        }
        if y < RULER_HEIGHT {
            if let Some((i, m)) = self
                .project
                .markers
                .iter()
                .enumerate()
                .find(|(_, m)| (m.time - time).abs() * scale < 7.)
            {
                if event.button() == 3 {
                    self.edit(time, |p| {
                        p.remove_marker(i);
                        Ok(())
                    });
                    return;
                }
                time = m.time;
                if event.button() == 1 {
                    self.timeline_drag = Some(Drag {
                        tab: self.active,
                        index: i,
                        start: time,
                        end: time,
                        action: Action::Marker,
                        press_time: self.pointer_time(x),
                        delta: 0.,
                    });
                }
            }
        }
        if event.button() != 1 {
            return;
        }
        self.timeline.grab_focus();
        self.seek(time, false);
        if self.timeline_tool == 1 || event.state().contains(gdk::ModifierType::MOD1_MASK) {
            self.split();
            return;
        }
        let Some(tab) = row else {
            if y < RULER_HEIGHT
                && event.event_type() == gdk::EventType::DoubleButtonPress
                && self.timeline_drag.is_none()
            {
                self.mark();
            }
            return;
        };
        let Some((index, start, end)) = at_time(&self.project, tab, time) else {
            self.tab(tab, None);
            return;
        };
        self.tab(tab, (tab != Tab::Clip).then_some(index));
        let edge = (7. / scale).min((end - start) / 3.);
        let action = if time - start < edge {
            Action::In
        } else if tab == Tab::Clip
            && end - time < edge
            && event.state().contains(gdk::ModifierType::CONTROL_MASK)
        {
            Action::Speed(self.project.segments[index].duration)
        } else if end - time < edge {
            Action::Out
        } else if tab != Tab::Clip {
            Action::Move
        } else if event.state().contains(gdk::ModifierType::SHIFT_MASK) {
            Action::Reorder
        } else {
            return;
        };
        self.timeline_drag = Some(Drag {
            tab,
            index,
            action,
            start,
            end,
            press_time: time,
            delta: 0.,
        });
    }

    fn timeline_motion(&mut self, x: f64) {
        if let Some((origin, start)) = self.timeline_pan {
            self.view.start = (start + (origin - x) / self.ruler_width() * self.view.span)
                .clamp(0., 1. - self.view.span);
            self.timeline_scroll.set_value(self.view.start);
            self.timeline.queue_draw();
            return;
        }
        if self.timeline_tool != 0 {
            return;
        }
        let t = self.drag_time(x);
        if let Some(drag) = &mut self.timeline_drag {
            drag.delta = t - drag.press_time;
            let (a, b) = drag.range(self.project.duration());
            self.note(&format!(
                "{} – {}    {:.2} 秒 · 松开应用，Esc 取消",
                clock(a),
                clock(b),
                b - a
            ));
            self.timeline.queue_draw();
        } else {
            self.seek(t, false)
        }
    }

    fn drag_time(&self, x: f64) -> f64 {
        if self
            .timeline_drag
            .is_some_and(|d| matches!(d.action, Action::Speed(_)))
        {
            self.view.start * self.project.duration() + (x - self.view.left()) / self.scale()
        } else {
            self.pointer_time(x)
        }
    }

    fn timeline_release(&mut self, x: f64) {
        self.timeline_pan = None;
        let at = self.drag_time(x);
        let Some(mut drag) = self.timeline_drag.take() else {
            return;
        };
        drag.delta = at - drag.press_time;
        self.timeline.queue_draw();
        if drag.delta.abs() * self.scale() < 3. {
            return;
        }
        let mut candidate = self.project.as_ref().clone();
        match drag.apply(&mut candidate).and_then(|result| {
            candidate
                .validate()
                .and_then(|_| self.check_tracks(&candidate))
                .map(|_| result)
        }) {
            Ok((at, selection)) => {
                self.commit(candidate, at);
                if selection.is_some() {
                    self.tab(drag.tab, selection);
                }
            }
            Err(message) => self.note(&message),
        }
    }

    fn move_overview(&mut self, x: f64) {
        let center = ((x - self.view.left()) / self.ruler_width()).clamp(0., 1.);
        if self.view.span >= 1. {
            self.seek(center * self.project.duration(), false);
        } else {
            self.view.start = (center - self.view.span * 0.5).clamp(0., 1. - self.view.span);
            self.timeline_scroll.set_value(self.view.start);
            self.timeline.queue_draw();
        }
    }

    fn draw_overview(&self, cr: &Context) {
        TimelinePaint::from_editor(self, &self.project).draw_overview(
            cr,
            self.overview.allocated_height() as f64,
            true,
            false,
            false,
        );
    }

    fn draw_timeline(&mut self, cr: &Context) {
        self.overview.queue_draw();
        let project = self.project.clone();
        let scene = TimelinePaint::from_editor(self, &project);
        // Paint from the immutable project snapshot, keeping the tile cache mutable.
        scene.draw(cr, &mut self.thumbnails, true, None);
    }
}

/// The same geometry drives the GPUI and GTK event handlers. No window or
/// widget is needed to render a frame, so hit testing works at any DPI.
pub(crate) struct TimelinePaint<'a> {
    pub(crate) project: &'a Project,
    pub(crate) multiple: Option<&'a selection::MultiSelection>,
    pub(crate) active: Tab,
    pub(crate) selected: Option<usize>,
    pub(crate) position: f64,
    pub(crate) skim_time: Option<f64>,
    pub(crate) view: View,
    pub(crate) timeline_drag: Option<Drag>,
    pub(crate) hidden_tracks: Vec<Tab>,
    pub(crate) locked_tracks: Vec<Tab>,
    pub(crate) show_thumbnails: bool,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) scroll_y: f64,
    pub(crate) background: u32,
    pub(crate) dark: bool,
}

impl<'a> TimelinePaint<'a> {
    fn from_editor(e: &Editor, project: &'a Project) -> Self {
        Self {
            project,
            multiple: None,
            active: e.active,
            selected: e.selected,
            position: e.position,
            skim_time: e.skim_time,
            view: e.view,
            timeline_drag: e.timeline_drag,
            hidden_tracks: e.hidden_tracks.clone(),
            locked_tracks: e.locked_tracks.clone(),
            show_thumbnails: e.show_thumbnails,
            width: e.ruler_width(),
            height: e.timeline.allocated_height() as f64,
            scroll_y: 0.,
            background: if e.timeline_dark() {
                0x171717
            } else {
                0xfcfcfc
            },
            dark: e.timeline_dark(),
        }
    }

    pub(crate) fn draw_overview(
        &self,
        cr: &Context,
        h: f64,
        include_playhead: bool,
        hovered: bool,
        pressed: bool,
    ) {
        let width = self.width;
        let left = self.view.left();
        let ratio = width / self.project.duration();
        let dark = self.dark;
        let (base, accent) = if dark {
            (0x41434c, 0x9aa4b2)
        } else {
            (0xeeeeef, 0xa9abaf)
        };
        let band = 15. * UNIT;
        let y = (h - band) / 2.;
        fill(cr, (left, y, width, band), base, 3.);
        let mark = |a: f64, b: f64, dy: f64, height: f64| {
            fill(
                cr,
                (
                    left + a * ratio + 0.6,
                    y + dy,
                    ((b - a) * ratio - 1.2).max(0.5),
                    height,
                ),
                accent,
                0.45,
            );
        };
        let mut at = 0.;
        for clip in &self.project.segments {
            mark(at, at + clip.length(), 4., 2.8);
            at += clip.length();
        }
        for cue in &self.project.cues {
            mark(cue.start, cue.end, 0.75, 1.);
        }
        for s in &self.project.stickers {
            mark(s.start, s.end, 2.25, 1.);
        }
        for v in &self.project.video_clips {
            mark(v.start, v.end, 2.25, 1.);
        }
        for z in &self.project.zooms {
            mark(z.start, z.end, 7.5, 1.);
        }
        for motion in &self.project.screen_motions {
            mark(motion.start, motion.end, 7.5, 1.);
        }
        for region in &self.project.masks {
            mark(region.start, region.end, 7.5, 1.);
        }
        for sound in &self.project.audio_clips {
            mark(sound.start, sound.end, 9., 1.);
        }
        self.view
            .overview(width)
            .draw(cr, left, h, dark, hovered, pressed);
        if include_playhead {
            playhead_line(cr, left + self.position * ratio, 0., y + band + 2.);
        }
    }

    pub(crate) fn draw(
        &self,
        cr: &Context,
        thumbnails: &mut thumbnails::Thumbnails,
        include_playhead: bool,
        keyboard_hover: Option<usize>,
    ) {
        let p = self.project;
        let left = self.view.left();
        let width = self.width;
        let ratio = width / p.duration() / self.view.span;
        let offset = self.view.start * p.duration() * ratio;
        let dark = self.dark;
        let (ink, muted, faint, line, chip, track) = if dark {
            (0xf4f6f9, 0xcfd4db, 0xaab2bd, 0x393b40, 0x32353b, 0x2b2d32)
        } else {
            (0x191e27, 0x596273, 0x79818e, 0xedeef0, 0xededee, 0xf5f5f6)
        };
        rgb(cr, self.background);
        let _ = cr.paint();
        let translate = crate::localization::text;
        let mut rows = self.view.layout(p, self.active, &self.hidden_tracks);
        for row in &mut rows {
            row.top -= self.scroll_y;
        }
        let height = self.height;
        let middle = RULER_HEIGHT * 0.5 + 1.;
        let icon_x = INSET + ICON * 0.5 + 0.125;
        if self.view.collapsed {
            glyph(cr, "timeline-right", 26. * UNIT, middle, 14. * UNIT, muted);
        } else {
            glyph(cr, "timeline-stack", icon_x, middle, 14. * UNIT, muted);
            paint_label(
                cr,
                &label(cr, &translate("轨道"), 11.5, true),
                25.,
                middle,
                23.,
                muted,
            );
            if !self.locked_tracks.is_empty() {
                glyph(cr, "timeline-locked", LOCK, middle, 14. * UNIT, ACCENT);
            }
            if self.hidden_tracks.is_empty() && self.show_thumbnails {
                glyph(cr, "timeline-left", 66.75, middle, 14. * UNIT, muted);
            } else {
                glyph(cr, "timeline-eye-off", EYE, middle, ICON, ACCENT);
            }
        }
        let _ = cr.save();
        cr.rectangle(0., RULER_HEIGHT, left + width + INSET, height);
        cr.clip();
        for row in &rows {
            let center = row.middle();
            if self.active == row.tab {
                fill(cr, (left, row.top, width, row.height), track, 0.);
            }
            let locked = self.locked_tracks.contains(&row.tab);
            if self.view.collapsed {
                let (icon, tone) = if locked {
                    ("timeline-locked", ACCENT)
                } else {
                    (row.icon, ink)
                };
                glyph(cr, icon, 26. * UNIT, center, ICON, tone);
            } else {
                if row.icon == "timeline-spark" {
                    let arrow = if self.view.folded_motion {
                        "timeline-right"
                    } else {
                        "timeline-down"
                    };
                    glyph(cr, arrow, 5.25, center, 10. * UNIT, faint);
                }
                glyph(cr, row.icon, icon_x, center, ICON, ink);
                let name = label(cr, &translate(row.name), 11.5, row.tab == Tab::Clip);
                paint_label(cr, &name, 31. * UNIT, center, 28. * UNIT, ink);
                let (symbol, color) = if locked {
                    ("timeline-locked", ACCENT)
                } else {
                    ("timeline-unlocked", faint)
                };
                glyph(cr, symbol, LOCK, center, 14. * UNIT, color);
                let eye = if row.tab == Tab::Clip && !self.show_thumbnails {
                    "timeline-eye-off"
                } else {
                    "timeline-eye"
                };
                glyph(cr, eye, EYE, center, ICON, muted);
            }
            fill(
                cr,
                (0., row.top + row.height - 0.5, left + width + INSET, 0.5),
                line,
                0.,
            );
        }
        let _ = cr.restore();
        fill(cr, (0., RULER_HEIGHT, left + width + INSET, 0.5), line, 0.);
        fill(cr, (left - INSET, 0., 0.5, height), line, 0.);
        cr.translate(left, 0.);
        let _ = cr.save();
        cr.rectangle(0., 0., width, height);
        cr.clip();
        draw_ruler(cr, width, ratio, offset, p.duration(), muted);
        let _ = cr.save();
        cr.rectangle(0., RULER_HEIGHT - 1.25, width, height);
        cr.clip();
        if let Some(row) = rows.iter().find(|row| row.tab == Tab::Keyboard) {
            self.draw_keyboard_lane(cr, *row, ratio, offset, keyboard_hover);
        }
        let mut tag = |tab: Tab, i: usize, a: f64, b: f64, value: &str| {
            let Some(row) = rows.iter().find(|row| row.tab == tab) else {
                return;
            };
            let mid = row.middle();
            let h = row.height - 8.;
            let x = a * ratio - offset;
            let length = ((b - a) * ratio).max(3. * UNIT);
            if x > width || x + length < 0. {
                return;
            }
            let selected = self.picked(tab, i);
            let label_color = if selected { 0xffffff } else { ink };
            let gap = UNIT.min((length - UNIT) / 2.);
            let (start, size) = visible_face(x + gap, length - 2. * gap, width);
            let face = (start, mid - h / 2., size, h);
            fill(cr, face, if selected { ACCENT } else { chip }, 6. * UNIT);
            if row.icon == "timeline-spark" && self.view.folded_motion {
                return;
            }
            let left = x.max(0.);
            let visible = (x + length).min(width) - left;
            if selected && self.multiple.is_none_or(|s| s.len() == 1) {
                grips(cr, face.0, face.2, mid, h, false);
            }
            if tab == Tab::Zoom {
                zoom_diagram(
                    cr,
                    &p.zooms,
                    i,
                    (left, face.1, visible, h),
                    selected,
                    label_color,
                );
                return;
            }
            let mid = if tab == Tab::Sound && visible >= 14. * UNIT {
                let header = if visible >= 48. * UNIT {
                    16. * UNIT
                } else {
                    0.
                };
                let _ = cr.save();
                rounded(cr, face, 6. * UNIT);
                cr.clip();
                thumbnails.waves.sound_band(
                    cr,
                    &p.audio_clips[i],
                    (x, face.1 + header, length, h - header - 2. * UNIT),
                    width,
                    if selected { 0xddeafa } else { muted },
                );
                let _ = cr.restore();
                if header == 0. {
                    return;
                }
                face.1 + header * 0.5
            } else {
                mid
            };
            let icon = if tab == Tab::Sticker {
                sticker_kind(&p.stickers[i..=i]).1
            } else {
                row.icon
            };
            if visible >= 42. * UNIT {
                let mut indent = if selected { 11. } else { 10. } * UNIT;
                let threshold = if icon == "timeline-title" { 60. } else { 96. } * UNIT;
                if tab != Tab::Subtitle && visible >= threshold {
                    glyph(
                        cr,
                        icon,
                        left + indent + 6.5 * UNIT,
                        mid,
                        13. * UNIT,
                        label_color,
                    );
                    indent += 18. * UNIT;
                }
                let title = label(cr, value, 11.5, true);
                paint_label(
                    cr,
                    &title,
                    left + indent,
                    mid,
                    visible - indent - 10. * UNIT,
                    label_color,
                );
            } else if visible >= 16. * UNIT {
                let center = left + visible / 2.;
                if tab == Tab::Subtitle {
                    let c = value.chars().next().unwrap_or_default();
                    let title = label(cr, &c.to_string(), 11., false);
                    paint_label(
                        cr,
                        &title,
                        center - 5.5 * UNIT,
                        mid,
                        14. * UNIT,
                        label_color,
                    );
                } else {
                    glyph(cr, icon, center, mid, 12. * UNIT, label_color);
                }
            } else {
                fill(
                    cr,
                    (left + visible / 2. - 0.66, mid - 3.75, 1.32, 7.5),
                    label_color,
                    0.66,
                );
            }
        };
        for (i, c) in p.cues.iter().enumerate() {
            tag(
                Tab::Subtitle,
                i,
                c.start,
                c.end,
                c.text.lines().next().unwrap_or_default(),
            );
        }
        for (i, z) in p.zooms.iter().enumerate() {
            tag(Tab::Zoom, i, z.start, z.end, "");
        }
        for (i, m) in p.screen_motions.iter().enumerate() {
            tag(
                Tab::Motion,
                i,
                m.start,
                m.end,
                &format!("{:.1}×   {:.1}°", m.scale, m.rotation_y),
            );
        }
        for (i, m) in p.masks.iter().enumerate() {
            tag(
                Tab::Mask,
                i,
                m.start,
                m.end,
                &translate(if m.spotlight { "聚光" } else { "柔化" }),
            );
        }
        for (i, s) in p.stickers.iter().enumerate() {
            tag(Tab::Sticker, i, s.start, s.end, &sticker_label(s, i));
        }
        for (i, v) in p.video_clips.iter().enumerate() {
            tag(
                Tab::Video,
                i,
                v.start,
                v.end,
                &v.path.file_name().unwrap_or_default().to_string_lossy(),
            );
        }
        for (i, a) in p.audio_clips.iter().enumerate() {
            let name = if p.sources.iter().any(|s| s.video == a.path) {
                format!("{} · 原声", p.title)
            } else if a.kind == "voiceover" {
                format!("旁白 {}", i + 1)
            } else {
                a.path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            };
            tag(Tab::Sound, i, a.start, a.end, &name);
        }
        let _ = cr.save();
        let main_mid = rows
            .iter()
            .find(|r| r.tab == Tab::Clip)
            .map_or(RULER_HEIGHT, |r| r.middle());
        let band_height = (self.view.height(Tab::Clip) - 7.).max(1.);
        cr.translate(0., main_mid - band_height / 2.);
        let mut start = -offset;
        let current = p.locate(self.position).0;
        for (i, clip) in p.segments.iter().enumerate() {
            if start > width {
                break;
            }
            let duration = clip.length() * ratio;
            let gap = UNIT.min((duration - UNIT).max(0.) / 2.);
            let x = start + gap;
            let size = (duration - 2. * gap).max(UNIT);
            start += duration;
            if x + size < 0. {
                continue;
            }
            let active = self
                .multiple
                .map_or(i == current && self.active == Tab::Clip, |s| {
                    s.contains((Tab::Clip, i))
                });
            let radius = 6. * UNIT;
            let (face_x, face_size) = visible_face(x, size, width);
            let _ = cr.save();
            rounded(cr, (face_x, 0., face_size, band_height), radius);
            cr.clip();
            rgb(cr, if dark { 0x434b59 } else { 0xc8d1dd });
            let _ = cr.paint();
            let source = &p.sources[clip.source];
            let has_audio = thumbnails::waveform::channels(source)
                .iter()
                .any(Option::is_some);
            let film_height = if !self.show_thumbnails {
                0.
            } else if has_audio {
                (band_height * 0.68).round()
            } else {
                band_height
            };
            if self.show_thumbnails {
                let cell = film_height * 16. / 9.;
                let from = (-x / cell).floor().max(0.) as usize;
                let to = (size.min(width - x) / cell).ceil() as usize;
                for j in from..to {
                    let step = cell * j as f64;
                    let at =
                        clip.start + (step + (size - step).min(cell) * 0.5) / ratio * clip.speed;
                    let last = (clip.start + clip.duration - 1. / source.fps).max(clip.start);
                    if let Some(thumb) = thumbnails.request(&source.video, at.min(last)) {
                        thumbnails::paint_tile(
                            cr,
                            thumb,
                            (x + step, 0., cell, film_height),
                            source.width.max(1) as f64 / source.height.max(1) as f64,
                        );
                    }
                }
            }
            if has_audio {
                thumbnails.waves.draw(
                    cr,
                    p,
                    clip,
                    (
                        start - duration,
                        film_height,
                        duration,
                        band_height - film_height,
                    ),
                    width,
                    if active {
                        (ACCENT, 0xf2f8ff)
                    } else if dark {
                        (0x414754, 0xc2c8d4)
                    } else {
                        (0xebeced, 0x737987)
                    },
                );
            }
            film_badges(cr, x.max(0.), (x + size).min(width), i, clip.length());
            if active {
                for (rim, color) in [(2.1, 0xffffff), (1.2, ACCENT)] {
                    rounded(cr, (face_x, 0., face_size, band_height), radius);
                    cr.set_line_width(2. * rim * UNIT);
                    rgb(cr, color);
                    let _ = cr.stroke();
                }
            }
            let _ = cr.restore();
            if active && self.multiple.is_none_or(|s| s.len() == 1) {
                grips(cr, face_x, face_size, band_height / 2., band_height, true);
            }
        }
        let _ = cr.restore();
        let _ = cr.restore();
        self.ruler_selection(cr, ratio, offset);
        for m in p.markers.iter().filter(|_| include_playhead) {
            fill(
                cr,
                (m.time * ratio - offset - 4., 14., 8., 13.),
                0xfb9c22,
                2.,
            );
        }
        if let Some(drag) = self
            .timeline_drag
            .filter(|d| d.tab != Tab::Keyboard && d.delta.abs() * ratio >= 3.)
        {
            let (a, b) = drag.range(p.duration());
            let (top, bottom) = if drag.action == Action::Marker {
                (0., RULER_HEIGHT)
            } else {
                rows.iter()
                    .find(|r| r.tab == drag.tab)
                    .map_or((0., 0.), |r| (r.top.max(RULER_HEIGHT), r.top + r.height))
            };
            let (x, size) = visible_face(a * ratio - offset, ((b - a) * ratio).max(2.), width);
            cr.rectangle(x, top + 2., size, (bottom - top - 4.).max(0.));
            cr.set_source_rgba(0.1, 0.6, 0.96, 0.5);
            let _ = cr.fill_preserve();
            cr.set_line_width(2.);
            rgb(cr, 0x1461c5);
            let _ = cr.stroke();
        }
        if let Some(at) = self.skim_time {
            let x = at * ratio - offset;
            fill(cr, (x - 0.5, 5., 1., height), 0x798293, 0.);
        }
        let _ = cr.restore();
        let x = self.position * ratio - offset;
        if include_playhead && (0.0..=width).contains(&x) {
            playhead(cr, x, height);
        }
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/TimelineViewTests.rs"]
mod tests;
