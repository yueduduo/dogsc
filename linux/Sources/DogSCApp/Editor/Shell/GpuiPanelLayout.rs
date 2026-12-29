//! Keep design sizes independent of X11's scale factor. GPUI receives actual
//! window coordinates and rasterizes text at the final size. Drag distances
//! are converted back to design units only once, at the input boundary.
use super::*;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
thread_local! {
    static RENDER_ZOOM: Cell<f32> = const { Cell::new(1.) };
}
pub(super) fn zoom() -> f32 {
    RENDER_ZOOM.get()
}
pub(super) fn ui(value: f32) -> Pixels {
    px(value * zoom())
}

/// Element builders run synchronously. Restore the old scale before another
/// editor or recorder can render, including on an early return.
pub(super) struct ScaleGuard(f32);
impl Drop for ScaleGuard {
    fn drop(&mut self) {
        RENDER_ZOOM.set(self.0)
    }
}

const MIN_CANVAS: f32 = 355.;
const MIN_WIDTH: f32 = 850.;
const MIN_HEIGHT: f32 = 555.;
const BAR: f32 = 39.;
const RAIL: f32 = 45.;
const TRANSPORT: f32 = 84.;
const TIMELINE: f32 = 240.;
const RIGHT: f32 = 241.;
const LEFT: f32 = 222.;
const AI: f32 = 286.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    Left,
    Right,
    Timeline,
}
#[derive(Clone, Copy)]
struct Resize {
    edge: Edge,
    start: f32,
    value: f32,
    other: f32,
}
impl Resize {
    fn begin(edge: Edge, start: f32, s: Sections) -> Self {
        let (value, other) = match edge {
            Edge::Left => (s.left, s.right),
            Edge::Right => (s.right, s.left),
            Edge::Timeline => (s.timeline, 0.),
        };
        Self {
            edge,
            start,
            value,
            other,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    left: f32,
    assistant: f32,
    right: f32,
    timeline: f32,
    requested: f32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            left: LEFT,
            assistant: AI,
            right: RIGHT,
            timeline: TIMELINE,
            requested: 1.,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Sections {
    left: f32,
    right: f32,
    monitor: f32,
    timeline: f32,
    preview: f32,
}

pub(super) struct Layout {
    prefs: Preferences,
    pub(super) zoom: f32,
    drag: Option<Resize>,
}
fn path() -> PathBuf {
    glib::user_config_dir().join("dogsc/editor-layout.json")
}

// GPUI 0.2.2 passes window_min_size straight through to WM_NORMAL_HINTS.
// The X server expects physical pixels even when the viewport uses points.
pub(super) fn x11_min_size(display: Size<Pixels>) -> Size<Pixels> {
    use x11rb::connection::Connection;
    let scale = x11rb::connect(None)
        .ok()
        .and_then(|(conn, index)| {
            let screen = conn.setup().roots.get(index)?;
            Some(f32::from(screen.width_in_pixels) / f32::from(display.width).max(1.))
        })
        .unwrap_or(1.);
    physical_minimum(display, scale)
}
fn physical_minimum(display: Size<Pixels>, scale: f32) -> Size<Pixels> {
    let limit = |value: f32, bound: Pixels| px((value.min(f32::from(bound)) * scale).round());
    size(limit(600., display.width), limit(390., display.height))
}
fn max_zoom(size: Size<Pixels>) -> f32 {
    (f32::from(size.width) / MIN_WIDTH)
        .min(f32::from(size.height) / MIN_HEIGHT)
        .clamp(0.25, 2.)
}

impl Layout {
    pub(super) fn load(display: Size<Pixels>) -> Self {
        let prefs = fs::read(path())
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_else(|| {
                // Desktop display bounds already include GPUI_X11_SCALE_FACTOR.
                let mut prefs = Preferences::default();
                if display.width >= px(3200.) && display.height >= px(1700.) {
                    prefs.requested = 1.75
                } else if display.width >= px(2400.) && display.height >= px(1300.) {
                    prefs.requested = 1.25
                }
                prefs
            });
        Self {
            prefs,
            zoom: prefs.requested.clamp(0.7, 2.),
            drag: None,
        }
    }
    pub(super) fn initial_size(&self, display: Size<Pixels>) -> Size<Pixels> {
        let w = f32::from(display.width);
        let h = f32::from(display.height);
        size(
            px((1170. * self.zoom).min((w - 36.).max(600.)).min(w).round()),
            px((765. * self.zoom).min((h - 56.).max(390.)).min(h).round()),
        )
    }
    fn save(&self) -> std::io::Result<()> {
        use std::io::Write;
        let file = path();
        let parent = file.parent().unwrap();
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(&serde_json::to_vec_pretty(&self.prefs)?)?;
        temp.persist(&file)?;
        Ok(())
    }
    fn step_zoom(&mut self, step: i32, max: f32) {
        self.drag = None;
        // A key press that cannot change the current viewport must not
        // replace the user's preferred zoom for a larger window.
        let current = self.zoom;
        if (step > 0 && current >= max) || (step < 0 && current <= 0.7) {
            return;
        }
        let requested = match step.cmp(&0) {
            std::cmp::Ordering::Equal => 1.,
            std::cmp::Ordering::Greater => ((current * 10. + 0.01).floor() + 1.) / 10.,
            std::cmp::Ordering::Less => ((current * 10. - 0.01).ceil() - 1.) / 10.,
        };
        self.prefs.requested = requested.clamp(0.7, 2.);
        self.zoom = self.prefs.requested.min(max);
    }
    pub(super) fn scale(&mut self, window: &Window) -> ScaleGuard {
        self.zoom = self
            .prefs
            .requested
            .max(0.7)
            .min(max_zoom(window.viewport_size()));
        ScaleGuard(RENDER_ZOOM.replace(self.zoom))
    }
    // Resize from the visible geometry, even if a smaller window has
    // compressed both panels. Never move the other edge on mouse-down.
    fn resize(&mut self, drag: Resize, pos: f32, size: Size<Pixels>, ai: bool) {
        let delta = (pos - drag.start) / self.zoom;
        let left = if ai {
            &mut self.prefs.assistant
        } else {
            &mut self.prefs.left
        };
        let right = &mut self.prefs.right;
        let (active, neighbour, requested, min) = match drag.edge {
            Edge::Left => (left, right, drag.value + delta, 200.),
            Edge::Right => (right, left, drag.value - delta, 218.),
            Edge::Timeline => {
                let max = f32::from(size.height) / self.zoom - BAR - TRANSPORT - 202.;
                self.prefs.timeline = (drag.value - delta).clamp(125., max.max(125.));
                return;
            }
        };
        let w = f32::from(size.width) / self.zoom;
        let max = (w - RAIL - MIN_CANVAS - drag.other).min(w * 0.43).max(min);
        *active = requested.clamp(min, max);
        if drag.other > 0. && *neighbour + *active > w - RAIL - MIN_CANVAS {
            *neighbour = drag.other;
        }
    }
    fn sections(&self, size: Size<Pixels>, ai: bool, left: bool, right: bool) -> Sections {
        let w = f32::from(size.width) / self.zoom;
        let h = f32::from(size.height) / self.zoom;
        let min_left = if left { 200. } else { 0. };
        let min_right = if right { 218. } else { 0. };
        let room = (w - RAIL - MIN_CANVAS).max(min_left + min_right);
        let mut l = if !left {
            0.
        } else if ai {
            self.prefs.assistant
        } else {
            self.prefs.left
        };
        let mut r = if right { self.prefs.right } else { 0. };
        l = l.clamp(min_left, (room - min_right).min(w * 0.43).max(min_left));
        r = r.clamp(min_right, (room - min_left).min(w * 0.43).max(min_right));
        if l + r > room {
            let share = (room - min_left - min_right) / (l + r - min_left - min_right).max(0.1);
            l = min_left + (l - min_left) * share;
            r = min_right + (r - min_right) * share;
        }
        let timeline = self
            .prefs
            .timeline
            .clamp(125., (h - BAR - TRANSPORT - 202.).max(125.));
        Sections {
            left: l,
            right: r,
            timeline,
            monitor: (w - RAIL - l - r).max(1.),
            preview: (h - BAR - TRANSPORT - timeline).max(1.),
        }
    }
}

impl Workspace {
    fn sections(&self, w: &Window) -> Sections {
        self.layout.sections(
            w.viewport_size(),
            self.active == Tab::Assistant,
            self.left,
            self.right,
        )
    }
    pub(super) fn panel_width(&self, w: &Window, right: bool) -> f32 {
        let s = self.sections(w);
        if right {
            s.right
        } else {
            s.left
        }
    }
    pub(super) fn monitor_size(&self, w: &Window) -> Size<Pixels> {
        let s = self.sections(w);
        if self.mode.focused {
            let viewport = w.viewport_size();
            return size(
                viewport.width / self.layout.zoom,
                viewport.height / self.layout.zoom - px(BAR + 54.),
            );
        }
        size(
            px(s.monitor + if self.mode.wide.is_some() { RAIL } else { 0. }),
            px(s.preview),
        )
    }
    pub(super) fn timeline_height(&self, w: &Window) -> f32 {
        self.sections(w).timeline
    }
    fn store_layout(&mut self) {
        if let Err(e) = self.layout.save() {
            self.status = format!("无法保存面板布局 · {e}")
        }
    }
    pub(super) fn ui_zoom(&mut self, step: i32, w: &mut Window, cx: &mut Context<Self>) {
        self.settings = false;
        let max = max_zoom(w.viewport_size());
        let current = self.layout.zoom;
        self.layout.step_zoom(step, max);
        let suffix = if step > 0 && current >= max && max < 2. {
            " · 放大窗口可继续放大"
        } else {
            ""
        };
        self.status = format!("界面缩放 {:.0}%{suffix}", self.layout.zoom * 100.);
        self.shown = None;
        self.store_layout();
        cx.notify();
    }
    pub(super) fn reset_panels(&mut self) {
        self.mode.wide = None;
        self.layout.drag = None;
        self.left = true;
        self.right = true;
        self.layout.prefs = Preferences {
            requested: self.layout.prefs.requested,
            ..Default::default()
        };
        self.store_layout();
    }
    fn set_panel(&mut self, edge: Edge, value: f32) {
        match edge {
            Edge::Left if self.active == Tab::Assistant => self.layout.prefs.assistant = value,
            Edge::Left => self.layout.prefs.left = value,
            Edge::Right => self.layout.prefs.right = value,
            Edge::Timeline => self.layout.prefs.timeline = value,
        }
    }
    fn resize_move(&mut self, ev: &MouseMoveEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.layout.drag else { return };
        if !ev.dragging() {
            self.finish_resize(cx);
            return;
        }
        let pos = if drag.edge == Edge::Timeline {
            ev.position.y
        } else {
            ev.position.x
        };
        self.layout.resize(
            drag,
            f32::from(pos),
            w.viewport_size(),
            self.active == Tab::Assistant,
        );
        cx.stop_propagation();
        cx.notify();
    }
    fn resize_release(&mut self, ev: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if ev.button != MouseButton::Left {
            return;
        }
        let Some(drag) = self.layout.drag else {
            return;
        };
        let pos = if drag.edge == Edge::Timeline {
            ev.position.y
        } else {
            ev.position.x
        };
        if (f32::from(pos) - drag.start).abs() > 0.01 {
            self.layout.resize(
                drag,
                f32::from(pos),
                w.viewport_size(),
                self.active == Tab::Assistant,
            );
        }
        cx.stop_propagation();
        self.finish_resize(cx);
    }
    fn finish_resize(&mut self, cx: &mut Context<Self>) {
        if self.layout.drag.take().is_some() {
            self.store_layout();
            cx.notify()
        }
    }
    pub(super) fn with_dividers(&self, mut root: Div, w: &Window, cx: &Context<Self>) -> Div {
        let c = palette(self.dark);
        let s = self.sections(w);
        for (index, (edge, value, default)) in [
            (
                Edge::Left,
                s.left,
                if self.active == Tab::Assistant {
                    AI
                } else {
                    LEFT
                },
            ),
            (Edge::Right, s.right, RIGHT),
            (Edge::Timeline, s.timeline, TIMELINE),
        ]
        .into_iter()
        .enumerate()
        {
            if value <= 0. {
                continue;
            }
            let horizontal = edge == Edge::Timeline;
            let mut handle = div()
                .id(("panel-divider", index))
                .absolute()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .cursor(if horizontal {
                    CursorStyle::ResizeUpDown
                } else {
                    CursorStyle::ResizeLeftRight
                });
            if horizontal {
                handle = handle
                    .left_0()
                    .right_0()
                    .h(ui(8.))
                    .bottom(ui(s.timeline - 4.));
            } else {
                handle = handle.top(ui(BAR)).bottom(ui(s.timeline + 4.)).w(ui(8.));
                handle = if edge == Edge::Left {
                    handle.left(ui(RAIL + s.left - 4.))
                } else {
                    handle.right(ui(s.right - 4.))
                };
            }
            let active = self.layout.drag.is_some_and(|d| d.edge == edge);
            let mut line = div().bg(rgb(c.blue)).rounded_full();
            line = if horizontal {
                line.w_full().h(ui(2.))
            } else {
                line.h_full().w(ui(2.))
            };
            let id = match edge {
                Edge::Left => "left-divider",
                Edge::Right => "right-divider",
                Edge::Timeline => "timeline-divider",
            };
            root = root.child(
                handle
                    .group(id)
                    .child(
                        line.opacity(if active { 1. } else { 0. })
                            .group_hover(id, |s| s.opacity(0.62)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, ev: &MouseDownEvent, _, cx| {
                            if ev.click_count == 2 {
                                view.layout.drag = None;
                                view.set_panel(edge, default);
                                view.store_layout();
                            } else {
                                let start = if horizontal {
                                    ev.position.y
                                } else {
                                    ev.position.x
                                };
                                view.layout.drag = Some(Resize::begin(edge, f32::from(start), s));
                                view.timeline.skim = None;
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            );
        }
        if self.layout.drag.is_some() {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor(
                        if self.layout.drag.is_some_and(|d| d.edge == Edge::Timeline) {
                            CursorStyle::ResizeUpDown
                        } else {
                            CursorStyle::ResizeLeftRight
                        },
                    )
                    .on_mouse_move(cx.listener(Self::resize_move)),
            );
        } else if !w.is_maximized() && !w.is_fullscreen() {
            root = resize_edges(root);
        }
        // A press, motion and release may all arrive before the drag
        // overlay has painted. Always listen for release on the root.
        root.capture_any_mouse_up(cx.listener(Self::resize_release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::resize_release))
    }
}

// A client-decorated GPUI window still needs native X11 resize requests.
pub(super) fn resize_edges(mut root: Div) -> Div {
    use ResizeEdge::*;
    for edge in [
        Top,
        Bottom,
        Left,
        Right,
        TopLeft,
        TopRight,
        BottomLeft,
        BottomRight,
    ] {
        let cursor = match edge {
            Top | Bottom => CursorStyle::ResizeUpDown,
            Left | Right => CursorStyle::ResizeLeftRight,
            TopLeft | BottomRight => CursorStyle::ResizeUpLeftDownRight,
            _ => CursorStyle::ResizeUpRightDownLeft,
        };
        let mut area = div().absolute().cursor(cursor);
        area = match edge {
            Top => area.top_0().left_0().right_0().h(px(3.)),
            Bottom => area.bottom_0().left_0().right_0().h(px(3.)),
            Left => area.left_0().top_0().bottom_0().w(px(3.)),
            Right => area.right_0().top_0().bottom_0().w(px(3.)),
            TopLeft => area.top_0().left_0().size(px(8.)),
            TopRight => area.top_0().right_0().size(px(8.)),
            BottomLeft => area.bottom_0().left_0().size(px(8.)),
            BottomRight => area.bottom_0().right_0().size(px(8.)),
        };
        root = root.child(area.on_mouse_down(MouseButton::Left, move |_, w, cx| {
            w.start_window_resize(edge);
            cx.stop_propagation()
        }));
    }
    root
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/GpuiLayoutTests.rs"]
mod tests;
