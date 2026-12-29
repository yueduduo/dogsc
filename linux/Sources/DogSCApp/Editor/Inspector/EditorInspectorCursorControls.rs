//! Mac-parity GPUI controls for the non-destructive pointer layer.
//! Mirrors EditorInspectorMediaControls.swift: animated preview card, 5×2 theme
//! grid with ink-measured framing, rounded-arrow tint row, motion feel + spring
//! disclosure, hover-animated click effect tiles, preset/custom click color,
//! opacity/scale sliders, and pointer timing alignment.
use super::*;
use crate::cursor::{
    click_geometry, evaluate_track, illustrations, is_rounded_arrow, preview_art,
    CursorMotionStyle, CursorStyle, MotionStyle, PreviewArt, Sample, SELECTABLE_THEMES,
};
use cairo::{Context as CairoContext, Format, ImageSurface, RadialGradient};
use std::f64::consts::TAU;
use std::sync::OnceLock;

const EFFECTS: [(&str, &str, &str); 5] = [
    ("ripple", "涟漪", "涟漪扩散"),
    ("glow", "光晕", "柔和光晕"),
    ("pulse", "双环", "弹性双环"),
    ("burst", "微闪", "聚焦微闪"),
    ("none", "无", "无效果"),
];

const CLICK_PRESETS: [(&str, &str); 6] = [
    ("紫色", "#7C5CFC"),
    ("蓝色", "#38BDF8"),
    ("绿色", "#10B981"),
    ("橙色", "#F97316"),
    ("粉色", "#EC4899"),
    ("白色", "#FFFFFF"),
];

const MOTION_STYLES: [CursorMotionStyle; 3] = [
    CursorMotionStyle::Smooth,
    CursorMotionStyle::Medium,
    CursorMotionStyle::Rapid,
];

const DEMO_CLICK_TIME: f64 = 0.72;
const DEMO_DURATION: f64 = 1.45;
const EFFECT_HOVER_DURATION: f64 = 0.56;

pub(super) struct CursorUiState {
    last_arrow: &'static str,
    advanced_motion_open: bool,
    timing_open: bool,
    preview_started: Option<Instant>,
    preview_loop_active: bool,
    hovered_effect: Option<(&'static str, Instant)>,
    effect_loop_active: bool,
    cached_preview: Option<(u64, Arc<RenderImage>)>,
}

impl Default for CursorUiState {
    fn default() -> Self {
        Self {
            last_arrow: "dogsc.rounded-arrow",
            advanced_motion_open: false,
            timing_open: false,
            preview_started: None,
            preview_loop_active: false,
            hovered_effect: None,
            effect_loop_active: false,
            cached_preview: None,
        }
    }
}

struct TileArt {
    image: Arc<RenderImage>,
    metrics: crate::cursor::AssetMetrics,
}

fn tile_art(asset_id: &str) -> Option<&'static TileArt> {
    static CACHE: OnceLock<HashMap<&'static str, Option<TileArt>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        let mut map = HashMap::new();
        for &(id, _) in &SELECTABLE_THEMES {
            map.insert(id, build_tile_art(id));
        }
        map.insert(
            "dogsc.rounded-arrow.white",
            build_tile_art("dogsc.rounded-arrow.white"),
        );
        map
    });
    cache.get(asset_id).and_then(|v| v.as_ref())
}

fn build_tile_art(id: &str) -> Option<TileArt> {
    let PreviewArt {
        bytes,
        size,
        metrics,
    } = preview_art(id, 96)?;
    let image = image::RgbaImage::from_raw(size, size, bytes)?;
    Some(TileArt {
        image: Arc::new(RenderImage::new([image::Frame::new(image)])),
        metrics,
    })
}

fn unpremultiply(bytes: &[u8], w: usize, h: usize, stride: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = &bytes[y * stride..];
        for x in 0..w {
            let [b, g, r, a] = [row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]];
            if a == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else if a == 255 {
                out.extend_from_slice(&[b, g, r, 255]);
            } else {
                let u =
                    |c: u8| ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8;
                out.extend_from_slice(&[u(b), u(g), u(r), a]);
            }
        }
    }
    out
}

fn draw_click_glyph(
    cr: &CairoContext,
    style: &str,
    phase: f64,
    base_height: f64,
    opacity: f64,
    scale_mul: f64,
    color_rgb: u32,
) {
    let Some(g) = click_geometry(style, phase, base_height, opacity, scale_mul) else {
        return;
    };
    let r = f64::from((color_rgb >> 16) & 255) / 255.0;
    let gr = f64::from((color_rgb >> 8) & 255) / 255.0;
    let b = f64::from(color_rgb & 255) / 255.0;
    if style == "glow" {
        let radius = g.primary_diameter * 0.5;
        if radius > 0.0 && g.primary_opacity > 0.001 {
            let grad = RadialGradient::new(0.0, 0.0, 0.0, 0.0, 0.0, radius);
            grad.add_color_stop_rgba(0.0, r, gr, b, g.primary_opacity);
            grad.add_color_stop_rgba(1.0, r, gr, b, 0.0);
            let _ = cr.set_source(&grad);
            cr.new_path();
            cr.arc(0.0, 0.0, radius, 0.0, TAU);
            let _ = cr.fill();
        }
        return;
    }
    let paint_circle = |diameter: f64, line_width: f64, filled: bool, alpha: f64| {
        if diameter <= 0.0 || alpha <= 0.001 {
            return;
        }
        cr.set_source_rgba(r, gr, b, alpha);
        cr.new_path();
        if filled || diameter <= 2.0 * line_width {
            cr.arc(0.0, 0.0, diameter * 0.5, 0.0, TAU);
            let _ = cr.fill();
        } else {
            cr.arc(0.0, 0.0, (diameter - line_width) * 0.5, 0.0, TAU);
            cr.set_line_width(line_width);
            let _ = cr.stroke();
        }
    };
    paint_circle(
        g.secondary_diameter,
        g.secondary_line_width,
        g.secondary_is_filled,
        g.secondary_opacity,
    );
    if g.accent_size > 0.0 && g.accent_opacity > 0.001 && g.accent_offset > 0.0 {
        cr.set_source_rgba(r, gr, b, g.accent_opacity);
        let rad = g.accent_size * 0.5;
        for (ax, ay) in [
            (0.0, -g.accent_offset),
            (0.0, g.accent_offset),
            (-g.accent_offset, 0.0),
            (g.accent_offset, 0.0),
        ] {
            cr.new_path();
            cr.arc(ax, ay, rad, 0.0, TAU);
            let _ = cr.fill();
        }
    }
    paint_circle(
        g.primary_diameter,
        g.primary_line_width,
        g.primary_is_filled,
        g.primary_opacity,
    );
}

fn effect_tile_image(
    style: &str,
    phase: f64,
    color_rgb: u32,
    muted: u32,
) -> Option<Arc<RenderImage>> {
    let (w, h) = (56i32, 48i32);
    let mut surface = ImageSurface::create(Format::ARgb32, w, h).ok()?;
    let cr = CairoContext::new(&surface).ok()?;
    cr.scale(2.0, 2.0);
    cr.translate(14.0, 12.0);
    if style == "none" {
        let r = f64::from((muted >> 16) & 255) / 255.0;
        let g = f64::from((muted >> 8) & 255) / 255.0;
        let b = f64::from(muted & 255) / 255.0;
        cr.set_source_rgb(r, g, b);
        cr.set_line_width(1.6);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.arc(0.0, 0.0, 7.2, 0.0, TAU);
        let _ = cr.stroke();
        cr.move_to(-5.0, 5.0);
        cr.line_to(5.0, -5.0);
        let _ = cr.stroke();
    } else {
        draw_click_glyph(&cr, style, phase, 16.0, 1.0, 1.0, color_rgb);
    }
    drop(cr);
    surface.flush();
    let stride = surface.stride() as usize;
    let bytes = surface
        .data()
        .ok()
        .map(|d| unpremultiply(&d, w as usize, h as usize, stride))?;
    let image = image::RgbaImage::from_raw(w as u32, h as u32, bytes)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(image)])))
}

fn rainbow_ring_image() -> Arc<RenderImage> {
    static RING: OnceLock<Arc<RenderImage>> = OnceLock::new();
    RING.get_or_init(|| {
        let size = 40usize;
        let mut buf = vec![0u8; size * size * 4];
        let c = (size as f64 - 1.0) * 0.5;
        let outer = 19.0;
        let inner = 13.0;
        for y in 0..size {
            for x in 0..size {
                let dx = x as f64 - c;
                let dy = y as f64 - c;
                let dist = dx.hypot(dy);
                if dist <= outer + 1.0 && dist >= inner - 1.0 {
                    let a_out = (outer + 0.5 - dist).clamp(0.0, 1.0);
                    let a_in = (dist - (inner - 0.5)).clamp(0.0, 1.0);
                    let alpha = (a_out.min(a_in) * 255.0).round() as u8;
                    if alpha > 0 {
                        let hue = (dy.atan2(dx) + std::f64::consts::PI) / TAU * 6.0;
                        let hi = hue.floor() as i32 % 6;
                        let f = hue - hue.floor();
                        let (r, g, b) = match hi {
                            0 => (1.0, f, 0.0),
                            1 => (1.0 - f, 1.0, 0.0),
                            2 => (0.0, 1.0, f),
                            3 => (0.0, 1.0 - f, 1.0),
                            4 => (f, 0.0, 1.0),
                            _ => (1.0, 0.0, 1.0 - f),
                        };
                        let idx = (y * size + x) * 4;
                        buf[idx] = (b * 255.0) as u8;
                        buf[idx + 1] = (g * 255.0) as u8;
                        buf[idx + 2] = (r * 255.0) as u8;
                        buf[idx + 3] = alpha;
                    }
                }
            }
        }
        let img = image::RgbaImage::from_raw(size as u32, size as u32, buf).unwrap();
        Arc::new(RenderImage::new([image::Frame::new(img)]))
    })
    .clone()
}

fn demo_track() -> &'static [Sample] {
    static TRACK: OnceLock<Vec<Sample>> = OnceLock::new();
    TRACK.get_or_init(|| {
        (0..=36)
            .map(|i| {
                let t = f64::from(i) / 36.0;
                let u = t * t * t * (10.0 + t * (6.0 * t - 15.0));
                let x = 0.14 + 0.36 * u;
                let y = 0.62 - 0.12 * u - 0.15 * u * (1.0 - u);
                if i == 36 {
                    Sample::click_at(DEMO_CLICK_TIME * t, x, y)
                } else {
                    Sample::move_at(DEMO_CLICK_TIME * t, x, y)
                }
            })
            .collect()
    })
}

fn render_preview_card(
    style: &CursorStyle,
    motion: &MotionStyle,
    time: f64,
    p: Palette,
) -> Option<Arc<RenderImage>> {
    // 2× backing resolution for sharp rendering inside the 217×96 inspector card.
    let (lw, lh) = (217.0, 96.0);
    let scale = 2.0;
    let (pw, ph) = ((lw * scale) as i32, (lh * scale) as i32);
    let mut surface = ImageSurface::create(Format::ARgb32, pw, ph).ok()?;
    let cr = CairoContext::new(&surface).ok()?;
    cr.scale(scale, scale);

    // Subtle soft diagonal gradient wash matching Mac EditorCursorStylePreview.
    let grad = cairo::LinearGradient::new(0.0, 0.0, lw, lh);
    let rgb_f = |c: u32| {
        (
            f64::from((c >> 16) & 255) / 255.0,
            f64::from((c >> 8) & 255) / 255.0,
            f64::from(c & 255) / 255.0,
        )
    };
    let (wr, wg, wb) = rgb_f(p.wash);
    let (br, bg, bb) = rgb_f(p.blue);
    grad.add_color_stop_rgba(0.0, wr, wg, wb, 0.95);
    grad.add_color_stop_rgba(1.0, br, bg, bb, 0.05);
    let _ = cr.set_source(&grad);
    let _ = cr.paint();

    let mut demo_style = style.clone();
    demo_style.hide_when_idle = false;
    let pose = evaluate_track(
        demo_track(),
        time.min(DEMO_CLICK_TIME + 1.0),
        motion,
        &demo_style,
        None,
    );
    if let Some(pose) = pose {
        let metrics = crate::cursor::asset_metrics(&pose.asset_id);
        let extent = (29.0 * style.size).clamp(22.0, 48.0);
        let vb = metrics.visible_bounds;
        let box_w = (metrics.intrinsic_size[0] * (vb[2] - vb[0])).max(1.0);
        let box_h = (metrics.intrinsic_size[1] * (vb[3] - vb[1])).max(1.0);
        let fit = extent / box_w.max(box_h);
        let draw_w = metrics.intrinsic_size[0] * fit;
        let draw_h = metrics.intrinsic_size[1] * fit;
        let off_x = draw_w * (0.5 - (vb[0] + vb[2]) * 0.5);
        let off_y = draw_h * (0.5 - (vb[1] + vb[3]) * 0.5);
        let tip_x = off_x + (metrics.hotspot[0] - 0.5) * draw_w;
        let tip_y = off_y + (metrics.hotspot[1] - 0.5) * draw_h;

        let click_height = (extent * 0.65 * style.click_scale).min(38.0);
        let limit = lh * 0.5 - 3.0 - click_height;
        let shift = if style.click_effect_style == "none" {
            0.0
        } else {
            tip_y.clamp(-limit, limit) - tip_y
        };
        let cx = lw * 0.5 + (pose.x - 0.5) * lw.min(280.0);
        let cy = lh * 0.5 + (pose.y - 0.5) * 80.0 + shift;

        if let Some(phase) = pose.click_progress {
            let _ = cr.save();
            cr.translate(cx + tip_x, cy + tip_y);
            draw_click_glyph(
                &cr,
                &style.click_effect_style,
                phase,
                click_height,
                style.click_opacity,
                1.0,
                style.effective_click_color(),
            );
            let _ = cr.restore();
        }
        let _ = cr.save();
        cr.translate(cx + tip_x, cy + tip_y);
        if pose.rotation_radians.abs() > 0.000_1 {
            cr.rotate(-pose.rotation_radians);
        }
        let sw = draw_w * pose.press_scale;
        let sh = draw_h * pose.press_scale;
        cr.translate(-metrics.hotspot[0] * sw, -metrics.hotspot[1] * sh);
        illustrations::paint_asset(&cr, &pose.asset_id, sw, sh, 1.0);
        let _ = cr.restore();
    }
    drop(cr);
    surface.flush();
    let stride = surface.stride() as usize;
    let bytes = surface
        .data()
        .ok()
        .map(|d| unpremultiply(&d, pw as usize, ph as usize, stride))?;
    let image = image::RgbaImage::from_raw(pw as u32, ph as u32, bytes)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(image)])))
}

fn preview_hash(style: &CursorStyle, motion: &MotionStyle, bucket_ms: u32, dark: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    style.asset_id.hash(&mut h);
    style.size.to_bits().hash(&mut h);
    style.click_effect_style.hash(&mut h);
    style.click_color.hash(&mut h);
    style.click_opacity.to_bits().hash(&mut h);
    style.click_scale.to_bits().hash(&mut h);
    style.presses_on_click.hash(&mut h);
    motion.cursor.label().hash(&mut h);
    motion.cursor_spring_mass.to_bits().hash(&mut h);
    motion.cursor_spring_stiffness.to_bits().hash(&mut h);
    motion.cursor_spring_damping.to_bits().hash(&mut h);
    bucket_ms.hash(&mut h);
    dark.hash(&mut h);
    h.finish()
}

fn trigger_preview(e: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    e.inspector.cursor_ui.preview_started = Some(Instant::now());
    e.inspector.cursor_ui.cached_preview = None;
    if e.inspector.cursor_ui.preview_loop_active {
        cx.notify();
        return;
    }
    e.inspector.cursor_ui.preview_loop_active = true;
    cx.spawn_in(window, async move |weak, cx| loop {
        Timer::after(Duration::from_millis(16)).await;
        let keep = weak
            .update(cx, |e, cx| {
                let Some(started) = e.inspector.cursor_ui.preview_started else {
                    e.inspector.cursor_ui.preview_loop_active = false;
                    return false;
                };
                if started.elapsed().as_secs_f64() >= DEMO_DURATION {
                    e.inspector.cursor_ui.preview_started = None;
                    e.inspector.cursor_ui.preview_loop_active = false;
                }
                cx.notify();
                e.inspector.cursor_ui.preview_loop_active
            })
            .unwrap_or(false);
        if !keep {
            break;
        }
    })
    .detach();
}

fn start_effect_hover(
    e: &mut Workspace,
    id: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    e.inspector.cursor_ui.hovered_effect = Some((id, Instant::now()));
    if id == "none" {
        cx.notify();
        return;
    }
    if e.inspector.cursor_ui.effect_loop_active {
        cx.notify();
        return;
    }
    e.inspector.cursor_ui.effect_loop_active = true;
    cx.spawn_in(window, async move |weak, cx| loop {
        Timer::after(Duration::from_millis(16)).await;
        let keep = weak
            .update(cx, |e, cx| {
                let Some((_, started)) = e.inspector.cursor_ui.hovered_effect else {
                    e.inspector.cursor_ui.effect_loop_active = false;
                    return false;
                };
                if started.elapsed().as_secs_f64() >= EFFECT_HOVER_DURATION {
                    e.inspector.cursor_ui.hovered_effect = None;
                    e.inspector.cursor_ui.effect_loop_active = false;
                }
                cx.notify();
                e.inspector.cursor_ui.effect_loop_active
            })
            .unwrap_or(false);
        if !keep {
            break;
        }
    })
    .detach();
}

#[derive(Clone, Copy)]
enum ValueFormat {
    Multiplier,
    Seconds,
    Percent,
    Decimal1,
    Points,
}

impl ValueFormat {
    fn format(self, v: f64) -> String {
        match self {
            Self::Multiplier => format!("{v:.1}×"),
            Self::Seconds => format!("{v:.1} s"),
            Self::Percent => format!("{:.0}%", v * 100.0),
            Self::Decimal1 => format!("{v:.1}"),
            Self::Points => format!("{v:.0}"),
        }
    }
    fn parse(self, s: &str) -> Option<f64> {
        let trimmed = s
            .trim()
            .trim_end_matches(['%', '×', 'x', 'X', 's', 'S', '秒'])
            .trim();
        let v = trimmed.parse::<f64>().ok().filter(|v| v.is_finite())?;
        Some(match self {
            Self::Percent => v / 100.0,
            _ => v,
        })
    }
}

impl Ui<'_, '_> {
    fn formatted_slider(
        &self,
        key: &'static str,
        name: &'static str,
        value: f64,
        range: (f64, f64),
        fmt: ValueFormat,
        set: impl Fn(&mut Project, f64) + 'static + Copy,
    ) -> Div {
        let (min, max) = range;
        let interpolate = move |t: f32| min + f64::from(t) * (max - min);
        let current = self
            .state
            .drag
            .filter(|(k, _, _)| *k == key)
            .map_or(value, |(_, _, t)| interpolate(t));
        let t = ((current - min) / (max - min)).clamp(0., 1.) as f32;
        let track = self.track(key, t, move |e, v, released| {
            if released {
                e.edit(|p| {
                    set(p, interpolate(v));
                    Ok(())
                });
            }
        });
        let label = fmt.format(current);
        let initial = match fmt {
            ValueFormat::Percent => format!("{:.0}", current * 100.0),
            ValueFormat::Points => format!("{current:.0}"),
            _ => format!("{current:.2}"),
        };
        let number = self
            .button((key, 1usize), move |e, w, cx| {
                e.prompt_text(name, &initial, w, cx, move |e, input| {
                    if let Some(v) = fmt.parse(&input) {
                        e.edit(|p| {
                            set(p, v.clamp(min, max));
                            Ok(())
                        });
                    } else {
                        e.status = "请输入有效数值".into();
                    }
                })
            })
            .w(ui(38.))
            .h(ui(20.))
            .ml(ui(8.))
            .bg(rgb(self.p.well))
            .text_size(ui(9.5))
            .child(label);
        self.property(name).child(track).child(number)
    }

    fn subheading(&self, title: &'static str, detail: Option<String>) -> Div {
        row()
            .mt(ui(5.))
            .mb(ui(1.))
            .child(
                text(title)
                    .text_size(ui(9.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(self.p.text)),
            )
            .child(gap())
            .children(detail.map(|d| text(d).text_size(ui(9.)).text_color(rgb(self.p.muted))))
    }

    pub(super) fn cursor_controls(&self, e: &Workspace) -> Div {
        let p = &e.project;
        let style = &p.cursor;
        let motion = &p.motion;
        let cui = &self.state.cursor_ui;
        let visible = style.asset_id != "system.hidden";
        let current_asset = style.hidden_style.as_deref().unwrap_or(&style.asset_id);
        let source_idx = p.segments.get(e.index()).map_or(0, |s| s.source);
        let has_track = p
            .sources
            .iter()
            .any(|s| s.pointer.iter().any(|sample| !sample.click));
        let has_events = p
            .sources
            .get(source_idx)
            .is_some_and(|s| s.events.is_some());

        let mut fields = column()
            .gap(ui(6.))
            .child(self.switch("显示光标", visible, |p| {
                if p.cursor.asset_id == "system.hidden" {
                    p.cursor.asset_id = p
                        .cursor
                        .hidden_style
                        .take()
                        .unwrap_or_else(|| "system.automatic".into());
                } else {
                    let prev = std::mem::replace(&mut p.cursor.asset_id, "system.hidden".into());
                    p.cursor.hidden_style = Some(prev);
                }
            }));

        if !visible {
            return fields.child(
                div()
                    .text_size(ui(9.5))
                    .text_color(rgb(self.p.muted))
                    .child("预览和导出都不显示光标。"),
            );
        }

        // Animated demo preview card (100pt optical card with replay button).
        let elapsed = cui
            .preview_started
            .map_or(1.75, |s| s.elapsed().as_secs_f64());
        let bucket_ms = (elapsed * 1000.0 / 16.0).round() as u32;
        let key = preview_hash(style, motion, bucket_ms, self.dark);
        let preview_img = cui
            .cached_preview
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, im)| im.clone())
            .or_else(|| render_preview_card(style, motion, elapsed, self.p));
        let card = div()
            .id("cursor-preview-card")
            .relative()
            .w_full()
            .h(ui(96.))
            .rounded(ui(13.))
            .overflow_hidden()
            .border_1()
            .border_color(rgba(if self.dark { 0xffffff14 } else { 0x0000000f }))
            .cursor_pointer()
            .on_click(self.cx.listener(|e, _, window, cx| {
                cx.stop_propagation();
                trigger_preview(e, window, cx);
            }))
            .children(preview_img.map(|im| img(im).size_full().object_fit(ObjectFit::Cover)))
            .child(
                row()
                    .absolute()
                    .right(ui(8.))
                    .bottom(ui(8.))
                    .size(ui(24.))
                    .rounded_full()
                    .justify_center()
                    .bg(rgb(self.p.panel))
                    .border_1()
                    .border_color(rgb(self.p.line))
                    .shadow_sm()
                    .child(glyph("refresh", 12., self.p.blue)),
            );
        fields = fields.child(card);

        if !has_track {
            fields = fields.child(
                div()
                    .text_size(ui(9.))
                    .text_color(rgb(self.p.muted))
                    .child("此项目没有独立鼠标轨迹，设置仍会随工程保存。"),
            );
        }

        // 光标样式: 5-column × 2-row Mac theme grid.
        fields = fields.child(self.subheading("光标样式", None));
        let tile_idle_bg = rgba(if self.dark { 0xffffff0b } else { 0x00000009 });
        let mut grid = column().gap(ui(4.));
        for (row_idx, chunk) in SELECTABLE_THEMES.chunks(5).enumerate() {
            let mut line = row().gap(ui(3.)).w_full();
            for (col_idx, &(id, label)) in chunk.iter().enumerate() {
                let variant = if id == "dogsc.rounded-arrow" {
                    if is_rounded_arrow(current_asset) {
                        current_asset
                    } else {
                        cui.last_arrow
                    }
                } else {
                    id
                };
                let selected = current_asset == variant
                    || (current_asset == "system.arrow" && id == "system.automatic");
                let variant_owned: &'static str = if variant == "dogsc.rounded-arrow.white" {
                    "dogsc.rounded-arrow.white"
                } else {
                    id
                };
                let art_node = tile_art(variant_owned).map(|art| {
                    let vb = art.metrics.visible_bounds;
                    let nat = art.metrics.intrinsic_size;
                    let fit = 25.0
                        / (nat[0] * (vb[2] - vb[0]))
                            .max(nat[1] * (vb[3] - vb[1]))
                            .max(1.0);
                    let w = (nat[0] * fit) as f32;
                    let h = (nat[1] * fit) as f32;
                    let ox = w * (0.5 - (vb[0] + vb[2]) as f32 * 0.5);
                    let oy = h * (0.5 - (vb[1] + vb[3]) as f32 * 0.5);
                    div()
                        .relative()
                        .size(ui(27.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            img(art.image.clone())
                                .w(ui(w))
                                .h(ui(h))
                                .relative()
                                .left(ui(ox))
                                .top(ui(oy))
                                .object_fit(ObjectFit::Contain),
                        )
                });
                let fg = if selected { self.p.blue } else { self.p.muted };
                let mut tile = self
                    .button(
                        ("cursor-asset", row_idx * 5 + col_idx),
                        move |e, window, cx| {
                            if is_rounded_arrow(variant_owned) {
                                e.inspector.cursor_ui.last_arrow = variant_owned;
                            }
                            if e.edit(|p| {
                                p.cursor.asset_id = variant_owned.into();
                                p.cursor.hidden_style = None;
                                Ok(())
                            }) {
                                trigger_preview(e, window, cx);
                            }
                        },
                    )
                    .flex_1()
                    .min_w_0()
                    .h(ui(54.))
                    .flex_col()
                    .gap(ui(2.))
                    .px(ui(1.))
                    .py(ui(4.))
                    .rounded(ui(8.))
                    .border_1()
                    .children(art_node)
                    .child(
                        text(label)
                            .text_size(ui(8.4))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(fg)),
                    );
                tile = if selected {
                    tile.bg(rgb(self.p.wash)).border_color(rgb(self.p.blue))
                } else {
                    tile.bg(tile_idle_bg).border_color(rgba(0x00000000))
                };
                line = line.child(tile);
            }
            grid = grid.child(line);
        }
        fields = fields.child(grid);

        // 箭头颜色 row (only when 圆润箭头 is selected).
        if is_rounded_arrow(current_asset) {
            let mut swatches = row().gap(ui(6.)).justify_end();
            for &(id, fill, is_white) in &[
                ("dogsc.rounded-arrow", 0x0B_14_24, false),
                ("dogsc.rounded-arrow.white", 0xFF_FF_FF, true),
            ] {
                let selected = current_asset == id;
                let ring = if selected {
                    rgba((self.p.blue << 8) | 0xff)
                } else {
                    rgba(0x00000000)
                };
                swatches = swatches.child(
                    self.button(
                        ("cursor-tint", usize::from(is_white)),
                        move |e, window, cx| {
                            e.inspector.cursor_ui.last_arrow = id;
                            if e.edit(|p| {
                                p.cursor.asset_id = id.into();
                                p.cursor.hidden_style = None;
                                Ok(())
                            }) {
                                trigger_preview(e, window, cx);
                            }
                        },
                    )
                    .size(ui(26.))
                    .rounded_full()
                    .border_1()
                    .border_color(ring)
                    .child(
                        row()
                            .size(ui(19.))
                            .rounded_full()
                            .justify_center()
                            .bg(rgb(fill))
                            .border_1()
                            .border_color(rgba(0x88888855))
                            .when(selected, |d| {
                                d.child(glyph(
                                    "check",
                                    10.,
                                    if is_white { 0x111111 } else { 0xffffff },
                                ))
                            }),
                    ),
                );
            }
            fields = fields.child(self.property("箭头颜色").child(gap()).child(swatches));
        }

        fields = fields
            .child(self.formatted_slider(
                "pointer",
                "大小",
                style.size,
                (0.25, 6.0),
                ValueFormat::Multiplier,
                |p, v| p.cursor.size = v,
            ))
            .child(self.switch("静止后隐藏", style.hide_when_idle, |p| {
                p.cursor.hide_when_idle = !p.cursor.hide_when_idle
            }));
        if style.hide_when_idle {
            fields = fields.child(self.formatted_slider(
                "cursor-idle-delay",
                "静止隐藏延迟",
                style.idle_delay,
                (0.2, 8.0),
                ValueFormat::Seconds,
                |p, v| p.cursor.idle_delay = v,
            ));
        }

        // 移动手感 section.
        let motion_detail =
            (!MOTION_STYLES.contains(&motion.cursor)).then(|| motion.cursor.label().to_owned());
        let motion_active = MOTION_STYLES
            .iter()
            .position(|m| *m == motion.cursor)
            .unwrap_or(3);
        fields = fields
            .child(self.line())
            .child(self.subheading("移动手感", motion_detail))
            .child(self.segment(
                "cursor-motion",
                &["平滑", "适中", "快速"],
                motion_active,
                |e, idx| {
                    if let Some(&next) = MOTION_STYLES.get(idx) {
                        e.edit(|p| {
                            p.motion.cursor = next;
                            Ok(())
                        });
                        e.inspector.cursor_ui.preview_started = Some(Instant::now());
                    }
                },
            ));
        if motion.cursor == CursorMotionStyle::Smooth {
            let summary = format!(
                "质量 {:.1} · 刚度 {:.0} · 阻尼 {:.0}",
                motion.cursor_spring_mass,
                motion.cursor_spring_stiffness,
                motion.cursor_spring_damping
            );
            let open = cui.advanced_motion_open;
            fields = fields.child(
                self.button("cursor-spring-toggle", |e, _, _| {
                    e.inspector.cursor_ui.advanced_motion_open =
                        !e.inspector.cursor_ui.advanced_motion_open;
                })
                .h(ui(22.))
                .gap(ui(4.))
                .child(glyph(
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    8.5,
                    self.p.muted,
                ))
                .child(
                    text("高级平滑参数")
                        .text_size(ui(9.5))
                        .text_color(rgb(self.p.muted)),
                )
                .child(gap())
                .child(
                    text(summary)
                        .text_size(ui(8.5))
                        .text_color(rgb(self.p.muted)),
                ),
            );
            if open {
                fields = fields
                    .child(self.formatted_slider(
                        "cursor-spring-mass",
                        "光标质量",
                        motion.cursor_spring_mass,
                        (0.2, 8.0),
                        ValueFormat::Decimal1,
                        |p, v| p.motion.cursor_spring_mass = v,
                    ))
                    .child(self.formatted_slider(
                        "cursor-spring-stiffness",
                        "光标刚度",
                        motion.cursor_spring_stiffness,
                        (40.0, 1200.0),
                        ValueFormat::Points,
                        |p, v| p.motion.cursor_spring_stiffness = v,
                    ))
                    .child(self.formatted_slider(
                        "cursor-spring-damping",
                        "光标阻尼",
                        motion.cursor_spring_damping,
                        (4.0, 220.0),
                        ValueFormat::Points,
                        |p, v| p.motion.cursor_spring_damping = v,
                    ));
            }
        }

        // 点击反馈 section: 5 animated preview tiles matching Mac.
        let effective_rgb = style.effective_click_color();
        fields = fields
            .child(self.line())
            .child(self.subheading("点击反馈", None));
        let mut effects_row = row().gap(ui(4.)).w_full();
        for (idx, &(effect_id, short, _full)) in EFFECTS.iter().enumerate() {
            let selected = style.click_effect_style == effect_id;
            let phase = cui
                .hovered_effect
                .filter(|(id, _)| *id == effect_id && effect_id != "none")
                .map_or(0.25, |(_, started)| {
                    (started.elapsed().as_secs_f64() / 0.55).clamp(0.0, 1.0)
                });
            let tile_img = effect_tile_image(effect_id, phase, effective_rgb, self.p.muted)
                .map(|im| img(im).w(ui(28.)).h(ui(24.)).object_fit(ObjectFit::Contain));
            let fg = if selected { self.p.blue } else { self.p.muted };
            let mut tile = self
                .button(("cursor-effect", idx), move |e, window, cx| {
                    if e.edit(|p| {
                        p.cursor.click_effect_style = effect_id.into();
                        Ok(())
                    }) {
                        trigger_preview(e, window, cx);
                    }
                })
                .on_hover(self.cx.listener(move |e, inside: &bool, window, cx| {
                    if *inside {
                        start_effect_hover(e, effect_id, window, cx);
                    } else if e
                        .inspector
                        .cursor_ui
                        .hovered_effect
                        .is_some_and(|(id, _)| id == effect_id)
                    {
                        e.inspector.cursor_ui.hovered_effect = None;
                        cx.notify();
                    }
                }))
                .flex_1()
                .min_w_0()
                .h(ui(48.))
                .flex_col()
                .gap(ui(2.))
                .px(ui(1.))
                .py(ui(4.))
                .rounded(ui(8.))
                .border_1()
                .children(tile_img)
                .child(
                    text(short)
                        .text_size(ui(9.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(fg)),
                );
            tile = if selected {
                tile.bg(rgb(self.p.wash)).border_color(rgb(self.p.blue))
            } else {
                tile.bg(tile_idle_bg).border_color(rgba(0x00000000))
            };
            effects_row = effects_row.child(tile);
        }
        fields = fields.child(effects_row).child(self.switch(
            "按下缩放",
            style.presses_on_click,
            |p| p.cursor.presses_on_click = !p.cursor.presses_on_click,
        ));

        if style.click_effect_style != "none" {
            let undo_ink = if style.click_color.is_none() {
                rgba((self.p.muted << 8) | 0x66)
            } else {
                rgba((self.p.text << 8) | 0xcc)
            };
            let header = row()
                .h(ui(22.))
                .child(self.label("颜色"))
                .child(gap())
                .child(
                    self.button("cursor-color-reset", |e, window, cx| {
                        if e.edit(|p| {
                            p.cursor.click_color = None;
                            Ok(())
                        }) {
                            trigger_preview(e, window, cx);
                        }
                    })
                    .size(ui(22.))
                    .child(glyph("undo", 12., self.p.muted))
                    .text_color(undo_ink),
                );
            let is_preset = style.click_color.as_deref().is_some_and(|hex| {
                CLICK_PRESETS
                    .iter()
                    .any(|(_, preset)| preset.eq_ignore_ascii_case(hex))
            });
            let custom_hex = style.click_color.as_deref().filter(|_| !is_preset);
            let mut swatches = row().gap(ui(6.)).w_full();
            for (i, &(_name, hex)) in CLICK_PRESETS.iter().enumerate() {
                let ink = crate::cursor::parse_hex_color(hex).unwrap_or(0x7c5cfc);
                let chosen = style
                    .click_color
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(hex));
                let ring = if chosen {
                    rgba((self.p.blue << 8) | 0xf0)
                } else {
                    rgba(0x00000000)
                };
                swatches = swatches.child(
                    self.button(("cursor-color", i), move |e, window, cx| {
                        if e.edit(|p| {
                            p.cursor.click_color = Some(hex.into());
                            Ok(())
                        }) {
                            trigger_preview(e, window, cx);
                        }
                    })
                    .size(ui(23.))
                    .rounded_full()
                    .border_1()
                    .border_color(ring)
                    .child(
                        div()
                            .size(ui(17.))
                            .rounded_full()
                            .bg(rgb(ink))
                            .border_1()
                            .border_color(rgba(0x00000022)),
                    ),
                );
            }
            let default_hex = format!("#{:06X}", effective_rgb);
            swatches = swatches.child(
                self.button("cursor-color-custom", move |e, w, cx| {
                    e.prompt_text("点击颜色", &default_hex, w, cx, |e, input| {
                        let trimmed = input.trim();
                        if trimmed.is_empty() {
                            e.edit(|p| {
                                p.cursor.click_color = None;
                                Ok(())
                            });
                            return;
                        }
                        if let Ok(code) = color_code(trimmed) {
                            e.edit(|p| {
                                p.cursor.click_color = Some(code);
                                Ok(())
                            });
                        } else {
                            e.status = "请输入六位十六进制颜色，例如 #EDA647".into();
                        }
                    });
                })
                .size(ui(23.))
                .rounded_full()
                .relative()
                .child(img(rainbow_ring_image()).size(ui(20.)))
                .child(
                    row()
                        .absolute()
                        .size(ui(13.))
                        .rounded_full()
                        .justify_center()
                        .bg(rgb(custom_hex
                            .and_then(crate::cursor::parse_hex_color)
                            .unwrap_or(self.p.panel)))
                        .when(custom_hex.is_none(), |d| {
                            d.child(glyph("plus", 8.5, self.p.muted))
                        }),
                ),
            );
            fields = fields
                .child(header)
                .child(swatches)
                .child(self.formatted_slider(
                    "cursor-click-opacity",
                    "不透明度",
                    style.click_opacity,
                    (0.1, 1.0),
                    ValueFormat::Percent,
                    |p, v| p.cursor.click_opacity = v,
                ))
                .child(self.formatted_slider(
                    "cursor-click-scale",
                    "范围",
                    style.click_scale,
                    (0.5, 2.0),
                    ValueFormat::Multiplier,
                    |p, v| p.cursor.click_scale = v,
                ));
        }

        // 时间对齐 disclosure when the active clip's source has pointerEvents.
        if has_events {
            let advance = crate::media_timeline::pointer_timing_advance(&p.sources[source_idx]);
            let detail = if advance.abs() < 0.000_5 {
                "0 ms".to_owned()
            } else if advance > 0.0 {
                format!("提前 {:.0} ms", advance * 1000.0)
            } else {
                format!("延后 {:.0} ms", -advance * 1000.0)
            };
            let open = cui.timing_open;
            fields = fields.child(self.line()).child(
                self.button("cursor-timing-toggle", |e, _, _| {
                    e.inspector.cursor_ui.timing_open = !e.inspector.cursor_ui.timing_open;
                })
                .h(ui(22.))
                .gap(ui(4.))
                .child(glyph(
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    8.5,
                    self.p.muted,
                ))
                .child(
                    text("时间对齐")
                        .text_size(ui(9.5))
                        .text_color(rgb(self.p.muted)),
                )
                .child(gap())
                .child(text(detail).text_size(ui(9.)).text_color(rgb(self.p.muted))),
            );
            if open {
                let adjust = move |delta: f64, e: &mut Workspace| {
                    e.edit(|p| {
                        let s = &mut p.sources[source_idx];
                        let next = crate::media_timeline::pointer_timing_advance(s) + delta;
                        crate::media_timeline::set_pointer_timing_advance(s, next)
                    });
                };
                fields = fields
                    .child(
                        self.property("光标偏移")
                            .child(gap())
                            .child(
                                self.button("cursor-time-minus", move |e, _, _| adjust(-0.01, e))
                                    .size(ui(22.))
                                    .bg(rgb(self.p.well))
                                    .child(text("−").text_size(ui(11.))),
                            )
                            .child(row().min_w(ui(52.)).justify_center().child(
                                text(format!("{:+.0} ms", advance * 1000.0)).text_size(ui(9.5)),
                            ))
                            .child(
                                self.button("cursor-time-plus", move |e, _, _| adjust(0.01, e))
                                    .size(ui(22.))
                                    .bg(rgb(self.p.well))
                                    .child(text("+").text_size(ui(11.))),
                            ),
                    )
                    .child(
                        row()
                            .gap(ui(6.))
                            .child(
                                self.command(
                                    "cursor-time-early",
                                    "提前 0.1 秒",
                                    move |e, _, _| adjust(0.1, e),
                                )
                                .flex_1(),
                            )
                            .child(
                                self.command(
                                    "cursor-time-late",
                                    "延后 0.1 秒",
                                    move |e, _, _| adjust(-0.1, e),
                                )
                                .flex_1(),
                            ),
                    )
                    .child(
                        row()
                            .child(
                                text("光标比画面早出现时选延后")
                                    .text_size(ui(8.5))
                                    .text_color(rgb(self.p.muted)),
                            )
                            .child(gap())
                            .child(
                                self.button("cursor-time-zero", move |e, _, _| {
                                    if advance.abs() >= 0.000_5 {
                                        adjust(-advance, e);
                                    }
                                })
                                .px(ui(6.))
                                .text_size(ui(9.))
                                .text_color(rgb(if advance.abs() >= 0.000_5 {
                                    self.p.blue
                                } else {
                                    self.p.muted
                                }))
                                .child("归零"),
                            ),
                    );
            }
        }

        fields.child(row().justify_end().child(self.command(
            "cursor-reset",
            "还原默认指针",
            |e, window, cx| {
                if (e.project.cursor != CursorStyle::default()
                    || e.project.motion != MotionStyle::default())
                    && e.edit(|p| {
                        p.cursor = CursorStyle::default();
                        p.motion = MotionStyle::default();
                        Ok(())
                    })
                {
                    trigger_preview(e, window, cx);
                }
            },
        )))
    }
}
