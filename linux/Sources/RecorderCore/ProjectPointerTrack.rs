//! Read-only source-clock pointer samples, shared between all cuts of a source.
//! Preview, GPUI cursor studio, and video export share exact DogSC v0.4.3 artwork,
//! zero-phase spring physics, click geometry, and timing.
#[path = "../DogSCApp/MediaEngine/CursorIllustrations.rs"]
pub mod illustrations;

use crate::project::{Result, Segment, Source};
use cairo::{Context, Format, ImageSurface, RadialGradient};
pub use illustrations::{
    asset_metrics, display_name, is_illustrated, is_rounded_arrow, is_selectable_theme,
    preview_art, preview_image, resolve_asset_id, AssetMetrics, PreviewArt, DEFAULT_CLICK_COLOR,
    SELECTABLE_THEMES,
};
use serde::{Deserialize, Serialize};
use std::{
    f64::consts::{PI, TAU},
    fs::File,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

pub const CANONICAL_HEIGHT: f64 = 44.0;
pub const CANONICAL_SHORT_EDGE: f64 = 1_080.0;
pub const PRESS_IN_DURATION: f64 = 0.08;
pub const PRESS_RELEASE_DURATION: f64 = 0.18;
pub const PRESS_DURATION: f64 = PRESS_IN_DURATION + PRESS_RELEASE_DURATION;
pub const PRESSED_SCALE: f64 = 0.82;

const MAX_CONTINUOUS_INPUT_GAP: f64 = 0.12;
const MAX_SLOW_MOVE_GAP: f64 = 0.50;
const MAX_SLOW_MOVE_DISTANCE: f64 = 0.03;
const CLICK_ANCHOR_LEAD: f64 = 0.18;
const CLICK_ANCHOR_TRAIL: f64 = 0.18;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CursorMotionStyle {
    #[default]
    #[serde(rename = "平滑")]
    Smooth,
    #[serde(rename = "灵动")]
    Glide,
    #[serde(rename = "适中")]
    Medium,
    #[serde(rename = "快速")]
    Rapid,
    #[serde(rename = "无")]
    None,
}

impl CursorMotionStyle {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Smooth => "平滑",
            Self::Glide => "灵动",
            Self::Medium => "适中",
            Self::Rapid => "快速",
            Self::None => "线性",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MotionStyle {
    pub cursor: CursorMotionStyle,
    pub cursor_spring_mass: f64,
    pub cursor_spring_stiffness: f64,
    pub cursor_spring_damping: f64,
}

impl Default for MotionStyle {
    fn default() -> Self {
        Self {
            cursor: CursorMotionStyle::Smooth,
            cursor_spring_mass: 2.8,
            cursor_spring_stiffness: 450.0,
            cursor_spring_damping: 66.0,
        }
    }
}

impl MotionStyle {
    pub fn validate(&self) -> Result<()> {
        if !(0.2..=8.0).contains(&self.cursor_spring_mass)
            || !(40.0..=1_200.0).contains(&self.cursor_spring_stiffness)
            || !(4.0..=220.0).contains(&self.cursor_spring_damping)
        {
            return Err("光标弹簧参数超出有效范围。".into());
        }
        Ok(())
    }
}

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
                .is_some_and(|c| parse_hex_color(c).is_none())
        {
            return Err("鼠标大小、静止延迟、摆动或点击效果参数无效。".into());
        }
        Ok(())
    }

    pub fn effective_click_color(&self) -> u32 {
        self.click_color
            .as_deref()
            .and_then(parse_hex_color)
            .unwrap_or_else(|| asset_metrics(&self.asset_id).click_color)
    }
}

pub fn parse_hex_color(input: &str) -> Option<u32> {
    let hex = input.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

pub fn click_effect_duration(style: &str) -> f64 {
    match style {
        "ripple" => 0.36,
        "glow" => 0.32,
        "pulse" => 0.38,
        "burst" => 0.22,
        _ => 0.0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Hidden,
    Inherit,
    Arrow,
    Rounded,
    RoundedWhite,
    Hand,
    Text,
    Crosshair,
    Dot,
    Forbidden,
    Open,
    Closed,
}

impl Shape {
    fn asset_id(self) -> Option<&'static str> {
        match self {
            Self::Hidden => Some("system.hidden"),
            Self::Inherit => None,
            Self::Arrow => Some("system.arrow"),
            Self::Rounded => Some("dogsc.rounded-arrow"),
            Self::RoundedWhite => Some("dogsc.rounded-arrow.white"),
            Self::Hand => Some("system.pointing-hand"),
            Self::Text => Some("system.ibeam"),
            Self::Crosshair => Some("system.crosshair"),
            Self::Dot => Some("system.touch-dot"),
            Self::Forbidden => Some("system.not-allowed"),
            Self::Open => Some("system.open-hand"),
            Self::Closed => Some("system.closed-hand"),
        }
    }
}

fn shape(asset: &str) -> Shape {
    match asset {
        "system.hidden" => Shape::Hidden,
        "dogsc.rounded-arrow" => Shape::Rounded,
        "dogsc.rounded-arrow.white" => Shape::RoundedWhite,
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
    pub dragging: bool,
    shape: Shape,
}

impl Sample {
    pub fn move_at(time: f64, x: f64, y: f64) -> Self {
        Self {
            time,
            x,
            y,
            click: false,
            dragging: false,
            shape: Shape::Arrow,
        }
    }
    pub fn click_at(time: f64, x: f64, y: f64) -> Self {
        Self {
            time,
            x,
            y,
            click: true,
            dragging: false,
            shape: Shape::Arrow,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SpringSample {
    time: f64,
    x: f64,
    y: f64,
}

#[derive(Clone, Copy, Debug)]
struct GlideStroke {
    start: usize,
    end: usize,
    bend: f64,
}

#[derive(Clone, Copy)]
struct BezierCurve {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl BezierCurve {
    const POINTER_REACH: Self = Self {
        x1: 0.595,
        y1: 0.0,
        x2: 0.003,
        y2: 1.0,
    };
    const POINTER_POINT: Self = Self {
        x1: 0.61,
        y1: 0.0,
        x2: 0.124,
        y2: 1.0,
    };

    fn point(self, t: f64) -> (f64, f64) {
        let t = t.clamp(0.0, 1.0);
        let inv = 1.0 - t;
        let x = 3.0 * inv * inv * t * self.x1 + 3.0 * inv * t * t * self.x2 + t * t * t;
        let y = 3.0 * inv * inv * t * self.y1 + 3.0 * inv * t * t * self.y2 + t * t * t;
        (x, y)
    }

    fn x_deriv(self, t: f64) -> f64 {
        let inv = 1.0 - t;
        3.0 * inv * inv * self.x1
            + 6.0 * inv * t * (self.x2 - self.x1)
            + 3.0 * t * t * (1.0 - self.x2)
    }

    fn value(self, target_x: f64) -> f64 {
        let target_x = target_x.clamp(0.0, 1.0);
        if target_x <= 0.0 || target_x >= 1.0 {
            return target_x;
        }
        let mut p = target_x;
        for _ in 0..7 {
            let (x, y) = self.point(p);
            if (x - target_x).abs() < 0.000_01 {
                return y;
            }
            let d = self.x_deriv(p);
            if d.abs() < 0.000_01 {
                break;
            }
            let next = p - (x - target_x) / d;
            if !(0.0..=1.0).contains(&next) {
                break;
            }
            p = next;
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        p = target_x;
        for _ in 0..18 {
            let (x, y) = self.point(p);
            if (x - target_x).abs() < 0.000_01 {
                return y;
            }
            if x < target_x {
                lo = p;
            } else {
                hi = p;
            }
            p = (lo + hi) * 0.5;
        }
        self.point(p).1
    }
}

type SpringCacheEntry = ((u64, u64, u64), Arc<[SpringSample]>);

#[derive(Default)]
struct MotionCacheInner {
    spring: Vec<SpringCacheEntry>,
    glide: Option<Arc<[GlideStroke]>>,
}

#[derive(Clone, Default)]
pub struct SpringCache {
    inner: Arc<Mutex<MotionCacheInner>>,
}

impl std::fmt::Debug for SpringCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SpringCache")
    }
}

impl SpringCache {
    fn spring(&self, track: &[Sample], motion: &MotionStyle) -> Arc<[SpringSample]> {
        let key = (
            motion.cursor_spring_mass.to_bits(),
            motion.cursor_spring_stiffness.to_bits(),
            motion.cursor_spring_damping.to_bits(),
        );
        if let Ok(guard) = self.inner.lock() {
            if let Some((_, samples)) = guard.spring.iter().find(|(k, _)| *k == key) {
                return samples.clone();
            }
        }
        let built: Arc<[SpringSample]> = make_spring_samples(track, motion).into();
        if let Ok(mut guard) = self.inner.lock() {
            if !guard.spring.iter().any(|(k, _)| *k == key) {
                if guard.spring.len() >= 2 {
                    guard.spring.remove(0);
                }
                guard.spring.push((key, built.clone()));
            }
        }
        built
    }

    fn glide(&self, track: &[Sample]) -> Arc<[GlideStroke]> {
        if let Ok(guard) = self.inner.lock() {
            if let Some(strokes) = &guard.glide {
                return strokes.clone();
            }
        }
        let built: Arc<[GlideStroke]> = build_glide_strokes(track).into();
        if let Ok(mut guard) = self.inner.lock() {
            guard.glide = Some(built.clone());
        }
        built
    }
}

fn is_continuous_movement(a: Sample, b: Sample) -> bool {
    let duration = b.time - a.time;
    if duration <= 0.0 || a.shape == Shape::Hidden || b.shape == Shape::Hidden {
        return false;
    }
    if duration <= MAX_CONTINUOUS_INPUT_GAP {
        return true;
    }
    if duration > MAX_SLOW_MOVE_GAP {
        return false;
    }
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    dx * dx + dy * dy <= MAX_SLOW_MOVE_DISTANCE * MAX_SLOW_MOVE_DISTANCE
}

fn smoother_step(value: f64) -> f64 {
    let t = value.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn monotone_tangent(prev: Sample, curr: Sample, next: Sample) -> (f64, f64) {
    let d0 = curr.time - prev.time;
    let d1 = next.time - curr.time;
    if d0 <= 0.0 || d1 <= 0.0 {
        return (0.0, 0.0);
    }
    let axis = |p: f64, v: f64, n: f64| {
        let s0 = (v - p) / d0;
        let s1 = (n - v) / d1;
        if !s0.is_finite() || !s1.is_finite() || s0 * s1 <= 0.0 {
            return 0.0;
        }
        let w0 = 2.0 * d1 + d0;
        let w1 = d1 + 2.0 * d0;
        let denom = w0 / s0 + w1 / s1;
        if !denom.is_finite() || denom.abs() <= f64::MIN_POSITIVE {
            return 0.0;
        }
        (w0 + w1) / denom
    };
    (axis(prev.x, curr.x, next.x), axis(prev.y, curr.y, next.y))
}

fn sample_tangent(events: &[Sample], index: usize) -> (f64, f64) {
    let current = events[index];
    let mut prev = index.checked_sub(1);
    while let Some(i) = prev {
        if events[i].time < current.time {
            break;
        }
        prev = i.checked_sub(1);
    }
    let mut next = index + 1;
    while next < events.len() && events[next].time <= current.time {
        next += 1;
    }
    if let (Some(p), true) = (prev, next < events.len()) {
        return monotone_tangent(events[p], current, events[next]);
    }
    if next < events.len() {
        let dt = events[next].time - current.time;
        if dt > 0.0 {
            return (
                (events[next].x - current.x) / dt,
                (events[next].y - current.y) / dt,
            );
        }
    }
    if let Some(p) = prev {
        let dt = current.time - events[p].time;
        if dt > 0.0 {
            return (
                (current.x - events[p].x) / dt,
                (current.y - events[p].y) / dt,
            );
        }
    }
    (0.0, 0.0)
}

fn interpolated_location(
    events: &[Sample],
    lower_index: usize,
    upper_index: usize,
    time: f64,
    motion: &MotionStyle,
) -> (f64, f64) {
    let lower = events[lower_index];
    let upper = events[upper_index];
    let duration = upper.time - lower.time;
    if duration <= 0.0 || !is_continuous_movement(lower, upper) {
        return (lower.x, lower.y);
    }
    let progress = ((time - lower.time) / duration).clamp(0.0, 1.0);
    if motion.cursor == CursorMotionStyle::None {
        return (
            lower.x + (upper.x - lower.x) * progress,
            lower.y + (upper.y - lower.y) * progress,
        );
    }
    let tangent_scale = match motion.cursor {
        CursorMotionStyle::Smooth => {
            let mass = motion.cursor_spring_mass.max(0.01);
            let stiffness = motion.cursor_spring_stiffness.max(0.01);
            let damping = motion.cursor_spring_damping.max(0.01);
            let wn = (stiffness / mass).sqrt();
            let decay = damping / (2.0 * mass);
            let resp = wn / (wn + decay);
            (0.25 + 1.1 * resp).clamp(0.25, 1.2)
        }
        CursorMotionStyle::Medium => 0.78,
        CursorMotionStyle::Rapid | CursorMotionStyle::None | CursorMotionStyle::Glide => 1.0,
    };
    let (lt_x, lt_y) = sample_tangent(events, lower_index);
    let (ut_x, ut_y) = sample_tangent(events, upper_index);
    let t2 = progress * progress;
    let t3 = t2 * progress;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + progress;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    (
        (h00 * lower.x
            + h10 * duration * lt_x * tangent_scale
            + h01 * upper.x
            + h11 * duration * ut_x * tangent_scale)
            .clamp(0.0, 1.0),
        (h00 * lower.y
            + h10 * duration * lt_y * tangent_scale
            + h01 * upper.y
            + h11 * duration * ut_y * tangent_scale)
            .clamp(0.0, 1.0),
    )
}

fn make_spring_samples(events: &[Sample], motion: &MotionStyle) -> Vec<SpringSample> {
    let (Some(&first), Some(&last)) = (events.first(), events.last()) else {
        return Vec::new();
    };
    let interval = 1.0 / 240.0;
    let mass = motion.cursor_spring_mass.max(0.01);
    let stiffness = motion.cursor_spring_stiffness.max(0.01);
    let damping = motion.cursor_spring_damping.max(0.01);
    let pass_stiffness = stiffness * 4.0;
    let pass_damping = damping * 2.0;
    let settle_duration = (6.0 * (mass / stiffness).sqrt()).max(0.65);
    let end_time = last.time.max(first.time) + settle_duration;
    let jitter_sq = 0.000_35 * 0.000_35;

    let (mut px, mut py) = (first.x, first.y);
    let (mut vx, mut vy) = (0.0, 0.0);
    let (mut sx, mut sy) = (first.x, first.y);
    let mut event_index = 1usize;
    let mut sample_time = first.time;
    let cap = (((end_time - first.time) / interval) as usize + 2).max(1);
    let mut forward = Vec::with_capacity(cap);
    forward.push(SpringSample {
        time: sample_time,
        x: px,
        y: py,
    });

    while sample_time < end_time {
        let next_time = (sample_time + interval).min(end_time);
        while event_index < events.len() && events[event_index].time <= next_time {
            event_index += 1;
        }
        let lower_index = event_index.saturating_sub(1);
        let (tx, ty) = if event_index < events.len() {
            let lower = events[lower_index];
            let upper = events[event_index];
            if is_continuous_movement(lower, upper) {
                let dur = (upper.time - lower.time).max(f64::MIN_POSITIVE);
                let p = ((next_time - lower.time) / dur).clamp(0.0, 1.0);
                (
                    lower.x + (upper.x - lower.x) * p,
                    lower.y + (upper.y - lower.y) * p,
                )
            } else {
                (lower.x, lower.y)
            }
        } else {
            (last.x, last.y)
        };
        let dx = tx - sx;
        let dy = ty - sy;
        if dx * dx + dy * dy >= jitter_sq {
            sx = tx;
            sy = ty;
        }
        let dt = (next_time - sample_time).max(0.0);
        let ax = (pass_stiffness * (sx - px) - pass_damping * vx) / mass;
        let ay = (pass_stiffness * (sy - py) - pass_damping * vy) / mass;
        vx += ax * dt;
        vy += ay * dt;
        px = (px + vx * dt).clamp(0.0, 1.0);
        py = (py + vy * dt).clamp(0.0, 1.0);
        sample_time = next_time;
        forward.push(SpringSample {
            time: sample_time,
            x: px,
            y: py,
        });
    }

    // Zero-phase backward pass cancels forward spring lag while preserving smoothness.
    let mut output = forward;
    if output.len() > 2 {
        let last_idx = output.len() - 1;
        let (mut rx, mut ry) = (output[last_idx].x, output[last_idx].y);
        let (mut rvx, mut rvy) = (0.0, 0.0);
        for index in (1..=last_idx).rev() {
            let prev = index - 1;
            let dt = (output[index].time - output[prev].time).max(0.0);
            let target = output[prev];
            let ax = (pass_stiffness * (target.x - rx) - pass_damping * rvx) / mass;
            let ay = (pass_stiffness * (target.y - ry) - pass_damping * rvy) / mass;
            rvx += ax * dt;
            rvy += ay * dt;
            rx = (rx + rvx * dt).clamp(0.0, 1.0);
            ry = (ry + rvy * dt).clamp(0.0, 1.0);
            output[prev] = SpringSample {
                time: target.time,
                x: rx,
                y: ry,
            };
        }
    }

    anchor_clicks(events, output)
}

fn anchor_clicks(events: &[Sample], base: Vec<SpringSample>) -> Vec<SpringSample> {
    let clicks: Vec<Sample> = events.iter().copied().filter(|e| e.click).collect();
    if base.len() < 2 || clicks.is_empty() {
        return base;
    }
    let t_start = base[0].time;
    let t_end = base[base.len() - 1].time;
    let mut samples = Vec::with_capacity(base.len() + clicks.len());
    let mut bi = 0usize;
    for click in &clicks {
        if click.time < t_start || click.time > t_end {
            continue;
        }
        while bi < base.len() && base[bi].time < click.time - 0.000_000_1 {
            samples.push(base[bi]);
            bi += 1;
        }
        if bi < base.len() && (base[bi].time - click.time).abs() <= 0.000_000_1 {
            if samples.last().is_none_or(|s| s.time != base[bi].time) {
                samples.push(base[bi]);
            }
            bi += 1;
            continue;
        }
        if let (Some(&before), Some(&after)) = (samples.last(), base.get(bi)) {
            if (before.time - click.time).abs() <= 0.000_000_1 {
                continue;
            }
            let dur = (after.time - before.time).max(f64::MIN_POSITIVE);
            let p = ((click.time - before.time) / dur).clamp(0.0, 1.0);
            samples.push(SpringSample {
                time: click.time,
                x: before.x + (after.x - before.x) * p,
                y: before.y + (after.y - before.y) * p,
            });
        }
    }
    samples.extend_from_slice(&base[bi..]);

    let first_time = samples[0].time;
    let last_time = samples[samples.len() - 1].time;
    for (ci, click) in clicks.iter().enumerate() {
        let idx = samples.partition_point(|s| s.time < click.time);
        if idx >= samples.len() || (samples[idx].time - click.time).abs() > 0.000_000_1 {
            continue;
        }
        let prev_click = ci.checked_sub(1).map(|i| clicks[i].time);
        let next_click = clicks.get(ci + 1).map(|c| c.time);
        let support_start = first_time.max(
            (click.time - CLICK_ANCHOR_LEAD)
                .max(prev_click.map_or(f64::NEG_INFINITY, |pt| (pt + click.time) * 0.5)),
        );
        let support_end = last_time.min(
            (click.time + CLICK_ANCHOR_TRAIL)
                .min(next_click.map_or(f64::INFINITY, |nt| (click.time + nt) * 0.5)),
        );
        let corr_x = click.x - samples[idx].x;
        let corr_y = click.y - samples[idx].y;
        let s0 = samples.partition_point(|s| s.time < support_start);
        let s1 = samples.partition_point(|s| s.time <= support_end);
        for s in &mut samples[s0..s1] {
            let weight = if s.time <= click.time {
                let dur = click.time - support_start;
                smoother_step(if dur > 0.0 {
                    (s.time - support_start) / dur
                } else {
                    1.0
                })
            } else {
                let dur = support_end - click.time;
                1.0 - smoother_step(if dur > 0.0 {
                    (s.time - click.time) / dur
                } else {
                    1.0
                })
            };
            s.x = (s.x + corr_x * weight).clamp(0.0, 1.0);
            s.y = (s.y + corr_y * weight).clamp(0.0, 1.0);
        }
        samples[idx] = SpringSample {
            time: click.time,
            x: click.x,
            y: click.y,
        };
    }
    samples
}

fn sample_spring(samples: &[SpringSample], time: f64) -> Option<(f64, f64)> {
    let first = samples.first()?;
    if time <= first.time {
        return Some((first.x, first.y));
    }
    let last = samples.last()?;
    if time >= last.time {
        return Some((last.x, last.y));
    }
    let upper = samples
        .partition_point(|s| s.time <= time)
        .min(samples.len() - 1);
    let lower = upper.saturating_sub(1);
    let (a, b) = (samples[lower], samples[upper]);
    let dur = (b.time - a.time).max(f64::MIN_POSITIVE);
    let p = ((time - a.time) / dur).clamp(0.0, 1.0);
    Some((a.x + (b.x - a.x) * p, a.y + (b.y - a.y) * p))
}

fn build_glide_strokes(events: &[Sample]) -> Vec<GlideStroke> {
    if events.len() <= 1 {
        return Vec::new();
    }
    let mut strokes = Vec::new();
    let mut start = 0usize;
    for i in 1..events.len() {
        let (a, b) = (events[i - 1], events[i]);
        let dt = b.time - a.time;
        let hold = a.x == b.x && a.y == b.y && dt >= 0.045;
        let drag = a.dragging || b.dragging || a.shape == Shape::Closed;
        let skip = dt <= 0.0 || dt > 0.12 || hold || drag;
        if !(skip || b.click || a.shape != b.shape || i == events.len() - 1) {
            continue;
        }
        let end = if skip { i - 1 } else { i };
        if let Some(stroke) = fit_glide_stroke(events, start, end) {
            strokes.push(stroke);
        }
        start = i;
    }
    strokes
}

fn fit_glide_stroke(events: &[Sample], start: usize, end: usize) -> Option<GlideStroke> {
    if end.saturating_sub(start) < 2 {
        return None;
    }
    let (a, b) = (events[start], events[end]);
    let dur = b.time - a.time;
    if a.click || !(0.10..=1.6).contains(&dur) {
        return None;
    }
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let stops = end == events.len() - 1 || events[end + 1].time - b.time > 0.12;
    let aims = b.click
        || events.get(end + 1).is_some_and(|next| {
            next.click && next.time - b.time < 0.18 && (next.x - b.x).hypot(next.y - b.y) < 0.012
        });
    if len2 < 0.14 * 0.14 || !(aims || stops) || dur < 0.18 {
        return None;
    }
    let (mut furthest, mut num, mut den) = (0.0, 0.0, 0.0);
    for e in &events[(start + 1)..end] {
        let (x, y) = (e.x - a.x, e.y - a.y);
        let along = (x * dx + y * dy) / len2;
        let across = (y * dx - x * dy) / len2;
        if along < furthest - 0.055 || along > 1.055 || across.abs() > 0.18 {
            return None;
        }
        furthest = furthest.max(along);
        let weight = 4.0 * along * (1.0 - along);
        num += across * weight;
        den += weight * weight;
    }
    Some(GlideStroke {
        start,
        end,
        bend: (num / den.max(0.001)).clamp(-0.10, 0.10),
    })
}

fn glide_pose(
    strokes: &[GlideStroke],
    events: &[Sample],
    index: usize,
    time: f64,
) -> Option<((f64, f64), f64)> {
    let pos = strokes.partition_point(|s| s.end <= index);
    let stroke = *strokes.get(pos)?;
    if stroke.start > index {
        return None;
    }
    let (a, b) = (events[stroke.start], events[stroke.end]);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let dist = dx.hypot(dy);
    let curve = if dist > 0.2 {
        BezierCurve::POINTER_REACH
    } else {
        BezierCurve::POINTER_POINT
    };
    let k = curve.value((time - a.time) / (b.time - a.time));
    let lean = 4.0 * k * (1.0 - k);
    let bend = lean * stroke.bend;
    let point = (
        (a.x + dx * k - dy * bend).clamp(0.0, 1.0),
        (a.y + dy * k + dx * bend).clamp(0.0, 1.0),
    );
    let mut heading = dx.atan2(-dy) + 34.0 * PI / 180.0;
    if heading > PI {
        heading -= TAU;
    }
    let rotation = -heading.tanh() * 0.235 * lean * (dist / 0.26).min(1.0);
    Some((point, rotation))
}

fn resolved_location(
    events: &[Sample],
    time: f64,
    motion: &MotionStyle,
    spring: Option<&[SpringSample]>,
    glide: Option<&[GlideStroke]>,
) -> Option<(f64, f64)> {
    let first = events.first()?;
    if time < first.time {
        return None;
    }
    if motion.cursor == CursorMotionStyle::Smooth {
        if let Some(samples) = spring {
            if let Some(pt) = sample_spring(samples, time) {
                return Some(pt);
            }
        }
    }
    let upper_index = events.partition_point(|e| e.time <= time);
    let lower_index = upper_index.saturating_sub(1);
    let lower = events[lower_index];
    if motion.cursor == CursorMotionStyle::Glide {
        if let Some(strokes) = glide {
            if let Some((pt, _)) = glide_pose(strokes, events, lower_index, time) {
                return Some(pt);
            }
        }
    }
    if motion.cursor == CursorMotionStyle::Smooth {
        return Some((lower.x, lower.y));
    }
    if upper_index < events.len() && events[upper_index].time > lower.time {
        return Some(interpolated_location(
            events,
            lower_index,
            upper_index,
            time,
            motion,
        ));
    }
    Some((lower.x, lower.y))
}

#[derive(Clone, Copy)]
struct MotionPaths<'a> {
    spring: Option<&'a [SpringSample]>,
    glide: Option<&'a [GlideStroke]>,
}

fn cursor_rotation_radians(
    events: &[Sample],
    time: f64,
    current: (f64, f64),
    lower_event_time: f64,
    motion: &MotionStyle,
    strength: f64,
    paths: MotionPaths<'_>,
) -> f64 {
    let bounded = strength.clamp(2.0, 4.0);
    let (sample_window, max_degrees, prev_weight, response_span) = match motion.cursor {
        CursorMotionStyle::Smooth => (0.08, 9.0, 0.38, 0.18),
        CursorMotionStyle::Medium => (0.065, 8.0, 0.24, 0.22),
        CursorMotionStyle::Rapid => (0.05, 7.0, 0.12, 0.28),
        CursorMotionStyle::None | CursorMotionStyle::Glide => return 0.0,
    };
    let (Some(previous), Some(older)) = (
        resolved_location(
            events,
            time - sample_window,
            motion,
            paths.spring,
            paths.glide,
        ),
        resolved_location(
            events,
            time - sample_window * 2.0,
            motion,
            paths.spring,
            paths.glide,
        ),
    ) else {
        return 0.0;
    };
    let rvx = (current.0 - previous.0) / sample_window;
    let rvy = (current.1 - previous.1) / sample_window;
    let pvx = (previous.0 - older.0) / sample_window;
    let pvy = (previous.1 - older.1) / sample_window;
    let vx = rvx * (1.0 - prev_weight) + pvx * prev_weight;
    let vy = rvy * (1.0 - prev_weight) + pvy * prev_weight;
    let speed = vx.hypot(vy);
    let distance = (current.0 - older.0).hypot(current.1 - older.1);
    let range = ((distance - 0.018) / 0.095).clamp(0.0, 1.0);
    let reach = range * range * (3.0 - 2.0 * range);
    let threshold = 0.075;
    if reach <= 0.0 || !speed.is_finite() || speed <= threshold {
        return 0.0;
    }
    let inv = 1.0 / speed.max(0.000_001);
    let torque = ((vx - vy) * inv / 2.0_f64.sqrt()).clamp(-1.0, 1.0);
    let response = ((speed - threshold) / (response_span * 2.0)).clamp(0.0, 1.0);
    let smooth_response = response * response * (3.0 - 2.0 * response);
    let idle_decay = (1.0 - (time - lower_event_time).max(0.0) / 0.18).clamp(0.0, 1.0);
    let amp = reach * (0.66 + 0.22 * (bounded - 2.0));
    (-max_degrees * amp * smooth_response * torque * idle_decay) * PI / 180.0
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
        #[serde(rename = "isDragging")]
        is_dragging: Option<bool>,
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
            dragging: data.is_dragging.unwrap_or(false),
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
            s.shape = Shape::Hidden;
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

#[derive(Clone, Debug, PartialEq)]
pub struct EvaluatedPose {
    pub x: f64,
    pub y: f64,
    pub asset_id: String,
    pub rotation_radians: f64,
    pub press_scale: f64,
    pub click_progress: Option<f64>,
    pub velocity: (f64, f64),
}

pub fn evaluate_track(
    track: &[Sample],
    time: f64,
    motion: &MotionStyle,
    style: &CursorStyle,
    cache: Option<&SpringCache>,
) -> Option<EvaluatedPose> {
    let first = track.first()?;
    if time < first.time || style.asset_id == "system.hidden" {
        return None;
    }
    let upper_index = track.partition_point(|s| s.time <= time);
    let lower_index = upper_index.saturating_sub(1);
    let lower = track[lower_index];
    if lower.shape == Shape::Hidden
        || (style.hide_when_idle && time - lower.time > style.idle_delay)
    {
        return None;
    }

    let owned_spring: Option<Arc<[SpringSample]>> = if motion.cursor == CursorMotionStyle::Smooth {
        Some(match cache {
            Some(c) => c.spring(track, motion),
            None => make_spring_samples(track, motion).into(),
        })
    } else {
        None
    };
    let owned_glide: Option<Arc<[GlideStroke]>> = if motion.cursor == CursorMotionStyle::Glide {
        Some(match cache {
            Some(c) => c.glide(track),
            None => build_glide_strokes(track).into(),
        })
    } else {
        None
    };
    let spring = owned_spring.as_deref();
    let glide = owned_glide.as_deref();

    let glide_hit = glide.and_then(|strokes| glide_pose(strokes, track, lower_index, time));
    let (x, y) = if let Some((pt, _)) = glide_hit {
        pt
    } else if let Some(samples) = spring {
        sample_spring(samples, time).unwrap_or((lower.x, lower.y))
    } else if upper_index < track.len() && track[upper_index].time > lower.time {
        interpolated_location(track, lower_index, upper_index, time, motion)
    } else {
        (lower.x, lower.y)
    };

    let duration = click_effect_duration(&style.click_effect_style);
    let click_progress = if duration > 0.0 {
        track[..=lower_index]
            .iter()
            .rev()
            .take_while(|e| time - e.time <= duration)
            .find(|e| e.click)
            .map(|e| ((time - e.time).max(0.0) / duration).clamp(0.0, 1.0))
    } else {
        None
    };

    let press_scale = if style.presses_on_click {
        track[..=lower_index]
            .iter()
            .rev()
            .take_while(|e| time - e.time <= PRESS_DURATION)
            .find(|e| e.click)
            .map_or(1.0, |e| press_scale(time - e.time))
    } else {
        1.0
    };

    let is_arrow = matches!(lower.shape, Shape::Arrow | Shape::Inherit);
    let rotation_radians = if !is_arrow || lower.dragging {
        0.0
    } else if motion.cursor == CursorMotionStyle::Glide {
        glide_hit.map_or(0.0, |(_, rot)| rot) * style.motion_tilt_strength / 2.5
    } else {
        cursor_rotation_radians(
            track,
            time,
            (x, y),
            lower.time,
            motion,
            style.motion_tilt_strength,
            MotionPaths { spring, glide },
        )
    };

    let dt = 1.0 / 120.0;
    let mut velocity = (0.0, 0.0);
    if time - lower.time < 0.12 && !lower.click {
        if let (Some(before), Some(after)) = (
            resolved_location(track, time - dt, motion, spring, glide),
            resolved_location(track, time + dt, motion, spring, glide),
        ) {
            let (vx, vy) = (after.0 - before.0, after.1 - before.1);
            if vx.hypot(vy) < 0.14 {
                velocity = (vx / (2.0 * dt), vy / (2.0 * dt));
            }
        }
    }

    let asset_id = resolve_asset_id(&style.asset_id, lower.shape.asset_id());
    Some(EvaluatedPose {
        x,
        y,
        asset_id,
        rotation_radians,
        press_scale,
        click_progress,
        velocity,
    })
}

pub fn press_scale(elapsed: f64) -> f64 {
    if !elapsed.is_finite() || elapsed < 0.0 || elapsed >= PRESS_DURATION {
        return 1.0;
    }
    let depth = 1.0 - PRESSED_SCALE;
    if elapsed < PRESS_IN_DURATION {
        let p = elapsed / PRESS_IN_DURATION;
        let eased = 1.0 - (1.0 - p) * (1.0 - p);
        return 1.0 - depth * eased;
    }
    let p = (elapsed - PRESS_IN_DURATION) / PRESS_RELEASE_DURATION;
    let overshoot = 1.2;
    let q = p - 1.0;
    let back = 1.0 + (overshoot + 1.0) * q * q * q + overshoot * q * q;
    PRESSED_SCALE + depth * back
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClickGeometryFrame {
    pub primary_diameter: f64,
    pub primary_line_width: f64,
    pub primary_opacity: f64,
    pub primary_is_filled: bool,
    pub primary_glow_radius: f64,
    pub secondary_diameter: f64,
    pub secondary_line_width: f64,
    pub secondary_opacity: f64,
    pub secondary_is_filled: bool,
    pub secondary_glow_radius: f64,
    pub accent_offset: f64,
    pub accent_size: f64,
    pub accent_opacity: f64,
}

pub fn click_geometry(
    style: &str,
    progress: f64,
    base_height: f64,
    opacity_multiplier: f64,
    scale_multiplier: f64,
) -> Option<ClickGeometryFrame> {
    if style == "none" || !(0.0..=1.0).contains(&progress) || base_height <= 0.0 {
        return None;
    }
    let user_scale = scale_multiplier.clamp(0.4, 3.0);
    let user_opacity = opacity_multiplier.clamp(0.05, 1.0);
    let scaled_height = base_height * user_scale;
    match style {
        "ripple" => {
            let e = 1.0 - (1.0 - progress).powi(3);
            let primary_diameter = scaled_height * (0.45 + 1.45 * e);
            let primary_line_width = (scaled_height * (0.075 - 0.04 * progress)).max(1.2);
            let primary_opacity = (user_opacity * 0.95 * (1.0 - progress.powf(1.3))).max(0.0);
            let primary_glow_radius = scaled_height * 0.10 * (1.0 - progress);
            let (secondary_diameter, secondary_opacity, secondary_is_filled, secondary_glow_radius) =
                if progress < 0.35 {
                    let dot_p = progress / 0.35;
                    (
                        scaled_height * 0.28 * (1.0 - dot_p),
                        (user_opacity * 0.85 * (1.0 - dot_p)).max(0.0),
                        true,
                        scaled_height * 0.08 * (1.0 - dot_p),
                    )
                } else {
                    (0.0, 0.0, false, 0.0)
                };
            Some(ClickGeometryFrame {
                primary_diameter,
                primary_line_width,
                primary_opacity,
                primary_is_filled: false,
                primary_glow_radius,
                secondary_diameter,
                secondary_line_width: 0.0,
                secondary_opacity,
                secondary_is_filled,
                secondary_glow_radius,
                accent_offset: 0.0,
                accent_size: 0.0,
                accent_opacity: 0.0,
            })
        }
        "glow" => {
            let (primary_diameter, primary_opacity) = if progress < 0.18 {
                let p_bloom = progress / 0.18;
                (
                    scaled_height * (0.75 + 0.50 * (1.0 - (1.0 - p_bloom).powi(2))),
                    (user_opacity * 0.78 * p_bloom).max(0.0),
                )
            } else {
                let p_fade = (progress - 0.18) / 0.82;
                (
                    scaled_height * (1.25 + 0.55 * p_fade),
                    (user_opacity * 0.78 * (1.0 - p_fade.powf(1.4))).max(0.0),
                )
            };
            Some(ClickGeometryFrame {
                primary_diameter,
                primary_line_width: 0.0,
                primary_opacity,
                primary_is_filled: true,
                primary_glow_radius: scaled_height * 0.30,
                secondary_diameter: primary_diameter * 0.50,
                secondary_line_width: 0.0,
                secondary_opacity: primary_opacity * 0.75,
                secondary_is_filled: true,
                secondary_glow_radius: scaled_height * 0.18,
                accent_offset: 0.0,
                accent_size: 0.0,
                accent_opacity: 0.0,
            })
        }
        "pulse" => {
            let e = 1.0 - (1.0 - progress).powf(2.5);
            let primary_diameter = scaled_height * (0.50 + 1.25 * e);
            let primary_line_width = (scaled_height * 0.065).max(1.2);
            let primary_opacity = (user_opacity * 0.90 * (1.0 - progress)).max(0.0);
            let primary_glow_radius = scaled_height * 0.10 * (1.0 - progress);
            let (secondary_diameter, secondary_opacity, secondary_is_filled, secondary_glow_radius) =
                if progress <= 0.55 {
                    let inner_p = progress / 0.55;
                    let inner_e = (inner_p * PI).sin();
                    (
                        scaled_height * (0.25 + 0.45 * inner_e),
                        (user_opacity * 0.55 * (1.0 - inner_p)).max(0.0),
                        true,
                        scaled_height * 0.12 * (1.0 - inner_p),
                    )
                } else {
                    (0.0, 0.0, false, 0.0)
                };
            Some(ClickGeometryFrame {
                primary_diameter,
                primary_line_width,
                primary_opacity,
                primary_is_filled: false,
                primary_glow_radius,
                secondary_diameter,
                secondary_line_width: 0.0,
                secondary_opacity,
                secondary_is_filled,
                secondary_glow_radius,
                accent_offset: 0.0,
                accent_size: 0.0,
                accent_opacity: 0.0,
            })
        }
        "burst" => {
            let primary_diameter = (scaled_height * (0.35 - 0.18 * progress)).max(1.0);
            let primary_opacity = (user_opacity * 0.95 * (1.0 - progress * progress)).max(0.0);
            let secondary_diameter = scaled_height * (0.45 + 0.55 * progress);
            let secondary_line_width = (scaled_height * 0.035).max(1.0);
            let secondary_opacity = (user_opacity * 0.55 * (1.0 - progress)).max(0.0);
            let burst_e = 1.0 - (1.0 - progress).powi(2);
            let accent_offset = scaled_height * (0.28 + 0.38 * burst_e);
            let accent_size = (scaled_height * 0.075 * (1.0 - progress)).max(1.2);
            let accent_opacity = (user_opacity * 0.85 * (1.0 - progress)).max(0.0);
            Some(ClickGeometryFrame {
                primary_diameter,
                primary_line_width: 0.0,
                primary_opacity,
                primary_is_filled: true,
                primary_glow_radius: scaled_height * 0.14 * (1.0 - progress),
                secondary_diameter,
                secondary_line_width,
                secondary_opacity,
                secondary_is_filled: false,
                secondary_glow_radius: scaled_height * 0.08 * (1.0 - progress),
                accent_offset,
                accent_size,
                accent_opacity,
            })
        }
        _ => None,
    }
}

fn draw_click_effect(cr: &Context, style: &CursorStyle, base_height: f64, progress: f64) {
    let Some(g) = click_geometry(
        &style.click_effect_style,
        progress,
        base_height,
        style.click_opacity,
        style.click_scale,
    ) else {
        return;
    };
    let hue = style.effective_click_color();
    let r = f64::from((hue >> 16) & 255) / 255.0;
    let gr = f64::from((hue >> 8) & 255) / 255.0;
    let b = f64::from(hue & 255) / 255.0;

    if style.click_effect_style == "glow" {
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

    let draw_shape = |diameter: f64, line_width: f64, filled: bool, opacity: f64| {
        if diameter <= 0.0 || opacity <= 0.001 {
            return;
        }
        cr.set_source_rgba(r, gr, b, opacity);
        cr.new_path();
        if filled || diameter <= 2.0 * line_width {
            cr.arc(0.0, 0.0, diameter * 0.5, 0.0, TAU);
            let _ = cr.fill();
        } else {
            // Match CoreImage ringMask: stroke sits strictly inside outer diameter.
            cr.arc(0.0, 0.0, (diameter - line_width) * 0.5, 0.0, TAU);
            cr.set_line_width(line_width);
            let _ = cr.stroke();
        }
    };

    // Match SharedFrameCursorRenderer order: secondary, 4 cardinal accents, primary.
    draw_shape(
        g.secondary_diameter,
        g.secondary_line_width,
        g.secondary_is_filled,
        g.secondary_opacity,
    );
    if g.accent_size > 0.0 && g.accent_opacity > 0.001 && g.accent_offset > 0.0 {
        cr.set_source_rgba(r, gr, b, g.accent_opacity);
        let radius = g.accent_size * 0.5;
        for (ax, ay) in [
            (0.0, -g.accent_offset),
            (0.0, g.accent_offset),
            (-g.accent_offset, 0.0),
            (g.accent_offset, 0.0),
        ] {
            cr.new_path();
            cr.arc(ax, ay, radius, 0.0, TAU);
            let _ = cr.fill();
        }
    }
    draw_shape(
        g.primary_diameter,
        g.primary_line_width,
        g.primary_is_filled,
        g.primary_opacity,
    );
}

fn paint_pose(
    cr: &Context,
    pose: &EvaluatedPose,
    style: &CursorStyle,
    (x, y, w, h): (f64, f64, f64, f64),
    fps: f64,
) {
    let metrics = asset_metrics(&pose.asset_id);
    let short_edge = w.min(h);
    let reference_height = (short_edge * CANONICAL_HEIGHT / CANONICAL_SHORT_EDGE
        * style.size.clamp(0.25, 6.0))
    .max(1.0);
    let image_scale = reference_height / metrics.scale_reference_height;
    let width = metrics.intrinsic_size[0] * image_scale;
    let height = metrics.intrinsic_size[1] * image_scale;
    let px = x + pose.x * w;
    let py = y + pose.y * h;

    if let Some(progress) = pose.click_progress {
        let _ = cr.save();
        cr.translate(px, py);
        draw_click_effect(cr, style, reference_height, progress);
        let _ = cr.restore();
    }

    let vx = pose.velocity.0 * w;
    let vy = pose.velocity.1 * h;
    let dist = vx.hypot(vy) / fps.max(24.0);
    let blur_radius = (height * 0.20).min((dist * 0.22 - 0.45).max(0.0));
    let draw_sprite = |dx: f64, dy: f64, alpha: f64| {
        let _ = cr.save();
        cr.translate(px + dx, py + dy);
        // CoreImage rotates Y-up by +rotation_radians; Cairo Y-down uses -rotation_radians.
        if pose.rotation_radians.abs() > 0.000_1 {
            cr.rotate(-pose.rotation_radians);
        }
        let sprite_w = width * pose.press_scale;
        let sprite_h = height * pose.press_scale;
        cr.translate(
            -sprite_w * metrics.hotspot[0],
            -sprite_h * metrics.hotspot[1],
        );
        illustrations::paint_asset(cr, &pose.asset_id, sprite_w, sprite_h, alpha);
        let _ = cr.restore();
    };
    if blur_radius > 0.35 && vx.hypot(vy) > 1.0 {
        let speed = vx.hypot(vy);
        let (ux, uy) = (vx / speed, vy / speed);
        for (offset, weight) in [
            (-1.0, 0.14),
            (-0.5, 0.20),
            (0.0, 0.28),
            (0.5, 0.20),
            (1.0, 0.14),
        ] {
            draw_sprite(
                ux * blur_radius * offset,
                uy * blur_radius * offset,
                weight * 0.72,
            );
        }
        draw_sprite(0.0, 0.0, 0.34);
    } else {
        draw_sprite(0.0, 0.0, 1.0);
    }
}

pub fn paint(
    cr: &Context,
    source: &Source,
    time: f64,
    style: &CursorStyle,
    motion: &MotionStyle,
    rect: (f64, f64, f64, f64),
) {
    let Some(pose) = evaluate_track(
        &source.pointer,
        time,
        motion,
        style,
        Some(&source.pointer_cache),
    ) else {
        return;
    };
    paint_pose(cr, &pose, style, rect, source.fps.max(24.0));
}

// Encode a transparent (premultiplied) overlay for FFmpeg 4.2. qtrle uses
// inter-frame deltas and preserves alpha without a per-frame PNG directory.
#[allow(clippy::too_many_arguments)]
pub fn render(
    source: &Source,
    style: &CursorStyle,
    motion: &MotionStyle,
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
            if let Some(pose) = evaluate_track(
                &source.pointer,
                time,
                motion,
                style,
                Some(&source.pointer_cache),
            ) {
                paint_pose(&cr, &pose, style, (0., 0., w as f64, h as f64), fps as f64);
            }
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
