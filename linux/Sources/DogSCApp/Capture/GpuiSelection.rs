//! X11 uses physical pixels, GPUI uses logical coordinates. The area picker
//! keeps only an in-memory snapshot, released as soon as the drag finishes.
use super::*;
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConfigureWindowAux, ConnectionExt, ImageFormat},
};

// GPUI falls back to server decorations when X11 has no compositor. Keep
// the recorder frameless in both paths and let the WM move the grip.
pub(super) fn initialize(w: &Window) {
    use x11rb::protocol::xproto::{ClientMessageEvent, EventMask, PropMode};
    use x11rb::wrapper::ConnectionExt as _;
    let Some(id) = xid(w) else { return };
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return;
    };
    let atom = |name: &[u8]| {
        conn.intern_atom(false, name)
            .ok()?
            .reply()
            .ok()
            .map(|reply| reply.atom)
    };
    if let Some(hint) = atom(b"_MOTIF_WM_HINTS") {
        let _ = conn
            .change_property32(PropMode::REPLACE, id, hint, hint, &[2, 0, 0, 0, 0])
            .map(|reply| reply.check());
    }
    if let (Some(state), Some(above)) = (atom(b"_NET_WM_STATE"), atom(b"_NET_WM_STATE_ABOVE")) {
        let event = ClientMessageEvent::new(32, id, state, [1, above, 0, 1, 0]);
        let _ = conn
            .send_event(
                false,
                conn.setup().roots[screen].root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            )
            .map(|v| v.check());
    }
}

// Shape the actual X window as well as the GPUI cards. This leaves all
// space between the strip and its detached controls visible and clickable.
pub(super) fn shape(w: &Window, state: &Recorder, dims: Size<Pixels>) {
    use x11rb::protocol::{
        shape::{self, SK, SO},
        xproto::{ClipOrdering, Rectangle},
    };
    let Some(id) = xid(w) else { return };
    let Ok((conn, _)) = x11rb::connect(None) else {
        return;
    };
    let scale = w.scale_factor();
    let width = f32::from(dims.width);
    let height = f32::from(dims.height) - if state.status.is_empty() { 0. } else { 54. };
    let mut rects = Vec::new();
    let mut card = |y: f32, cw: f32, ch: f32, radius: f32| {
        // Snap the same edges GPUI paints. Rounding each length separately
        // loses a row at some fractional scales, especially below a gap.
        let (left, span) = pixel_span((width - cw) * 0.5, cw, scale);
        let (top, h) = pixel_span(y, ch, scale);
        let r = radius * scale;
        if r == 0. {
            rects.push(Rectangle {
                x: left,
                y: top,
                width: span,
                height: h,
            });
            return;
        }
        for n in 0..h {
            let dy = (r - f32::from(n.min(h - 1 - n)) - 0.5).max(0.);
            let inset = (r - (r * r - dy * dy).sqrt()).round() as u16;
            rects.push(Rectangle {
                x: left + inset as i16,
                y: top + n as i16,
                width: span.saturating_sub(2 * inset),
                height: 1,
            });
        }
    };
    match state.page {
        Page::Setup => {
            card(0., 358., 56., 14.);
            card(66., state.shortcut().2, 36., 13.);
        }
        Page::Mic | Page::Camera | Page::Audio | Page::Targets | Page::Menu | Page::Quality => {
            card(0., 358., 56., 14.);
            card(
                66.,
                if state.page == Page::Mic { 290. } else { 312. },
                height - 66.,
                14.,
            );
        }
        Page::Memo => {
            card(0., 300., 48., 14.);
            card(56., 336., 120., 14.);
        }
        Page::Script if state.session.is_some() => {
            card(0., 300., 48., 14.);
            card(56., 390., height - 56., 14.);
        }
        Page::Area | Page::Freeze => card(0., width, height, 0.),
        Page::Review => card(0., width, height, 18.),
        _ => card(0., width, height, 14.),
    }
    if !state.status.is_empty() {
        card(height + 4., width, 50., 10.)
    }
    let _ = shape::rectangles(
        &conn,
        SO::SET,
        SK::BOUNDING,
        ClipOrdering::UNSORTED,
        id,
        0,
        0,
        &rects,
    )
    .map(|v| v.check());
}

fn pixel_span(start: f32, length: f32, scale: f32) -> (i16, u16) {
    let first = (start * scale).round();
    (
        first as i16,
        (((start + length) * scale).round() - first) as u16,
    )
}

/// Select the RandR output that contains the strip, then respect the
/// desktop panel/dock insets reported by the X11 window manager.
pub(super) fn work_area(
    fallback: Bounds<Pixels>,
    anchor: Point<Pixels>,
    scale: f32,
) -> Bounds<Pixels> {
    use x11rb::protocol::randr;
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return fallback;
    };
    let root = conn.setup().roots[screen].root;
    let logical = |x: i32, y: i32, w: u32, h: u32| {
        Bounds::new(
            point(px(x as f32 / scale), px(y as f32 / scale)),
            size(px(w as f32 / scale), px(h as f32 / scale)),
        )
    };
    let mut area = fallback;
    let focus = anchor + point(px(150.), px(24.));
    if let Some(outputs) = randr::get_monitors(&conn, root, true)
        .ok()
        .and_then(|c| c.reply().ok())
    {
        if let Some(monitor) = outputs
            .monitors
            .into_iter()
            .map(|m| logical(m.x.into(), m.y.into(), m.width.into(), m.height.into()))
            .find(|b| b.contains(&focus))
        {
            area = monitor
        }
    }
    let property = |name: &[u8], first: u32, count: u32| {
        let key = conn.intern_atom(true, name).ok()?.reply().ok()?.atom;
        if key == 0 {
            return None;
        }
        let r = conn
            .get_property(false, root, key, AtomEnum::CARDINAL, first, count)
            .ok()?
            .reply()
            .ok()?;
        r.value32().map(|v| v.collect::<Vec<u32>>())
    };
    let desk = property(b"_NET_CURRENT_DESKTOP", 0, 1)
        .and_then(|v| v.first().copied())
        .unwrap_or(0);
    if let Some(values) = property(b"_NET_WORKAREA", desk.saturating_mul(4), 4) {
        if let [x, y, w, h] = values[..] {
            let usable = area.intersect(&logical(x as i32, y as i32, w, h));
            if usable.size.width > px(0.) && usable.size.height > px(0.) {
                return usable;
            }
        }
    }
    area
}

/// Round the window and its margin independently, as GPUI's X11 resize
/// does. All four completion states keep the same physical bottom-right.
pub(super) fn position(
    area: Bounds<Pixels>,
    origin: Point<Pixels>,
    dims: Size<Pixels>,
    scale: f32,
    corner: bool,
) -> Point<Pixels> {
    let axis = |start: Pixels, end: Pixels, value: Pixels, length: Pixels| {
        let snap = |n: Pixels| (f32::from(n) * scale).round();
        let min = snap(start);
        let max = (snap(end) - snap(length)).max(min);
        let pos = if corner {
            max - snap(px(28.))
        } else {
            snap(value)
        };
        px(pos.clamp(min, max) / scale)
    };
    point(
        axis(area.left(), area.right(), origin.x, dims.width),
        axis(area.top(), area.bottom(), origin.y, dims.height),
    )
}

// gpui 0.2.2's X11Window::window_handle is unimplemented. Resolve the
// single recorder window by its own PID and exact title, even if iconified.
pub(super) fn xid(_: &Window) -> Option<u32> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| {
        conn.intern_atom(false, name)
            .ok()?
            .reply()
            .ok()
            .map(|v| v.atom)
    };
    let proc = atom(b"_NET_WM_PID")?;
    let list = conn
        .get_property(
            false,
            root,
            atom(b"_NET_CLIENT_LIST")?,
            AtomEnum::WINDOW,
            0,
            65535,
        )
        .ok()?
        .reply()
        .ok()?;
    let windows = list
        .value32()
        .into_iter()
        .flatten()
        .chain(conn.query_tree(root).ok()?.reply().ok()?.children);
    let found = windows.into_iter().find(|&id| {
        let own = conn
            .get_property(false, id, proc, AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|r| r.reply().ok())
            .and_then(|r| r.value32()?.next());
        own == Some(std::process::id())
            && conn
                .get_property(false, id, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 64)
                .ok()
                .and_then(|r| r.reply().ok())
                .is_some_and(|r| r.value == "DogSC · 录制条".as_bytes())
    });
    found
}
pub(super) fn place(w: &Window, origin: Point<Pixels>) {
    let Some(id) = xid(w) else { return };
    let Ok((conn, _)) = x11rb::connect(None) else {
        return;
    };
    let scale = |p: Pixels| (f32::from(p) * w.scale_factor()).round() as i32;
    let _ = conn
        .configure_window(
            id,
            &ConfigureWindowAux::new()
                .x(scale(origin.x))
                .y(scale(origin.y)),
        )
        .map(|c| c.check());
}
pub(super) fn visible(w: &Window) -> Option<bool> {
    let id = xid(w)?;
    let (conn, _) = x11rb::connect(None).ok()?;
    let attrs = conn.get_window_attributes(id).ok()?.reply().ok()?;
    Some(attrs.map_state == x11rb::protocol::xproto::MapState::VIEWABLE)
}
pub(super) fn map(w: &Window, show: bool) {
    let Some(id) = xid(w) else { return };
    let Ok((conn, _)) = x11rb::connect(None) else {
        return;
    };
    let _ = if show {
        conn.map_window(id)
    } else {
        conn.unmap_window(id)
    }
    .map(|c| c.check());
    if show {
        w.activate_window();
    }
}
pub(super) fn managed() -> bool {
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return false;
    };
    let root = conn.setup().roots[screen].root;
    let atom = conn
        .intern_atom(true, b"_NET_SUPPORTING_WM_CHECK")
        .ok()
        .and_then(|c| c.reply().ok());
    atom.and_then(|a| {
        conn.get_property(false, root, a.atom, AtomEnum::WINDOW, 0, 1)
            .ok()
    })
    .and_then(|c| c.reply().ok())
    .is_some_and(|v| v.value_len == 1)
}
pub(super) struct Selection {
    pub image: Arc<RenderImage>,
    pub bounds: Size<Pixels>,
    scale: f32,
    start: Option<Point<Pixels>>,
    end: Point<Pixels>,
}
fn physical(start: Point<Pixels>, end: Point<Pixels>, bounds: Size<Pixels>, scale: f32) -> Rect {
    let axis = |a: Pixels, b: Pixels, limit: Pixels| {
        let value = |x: Pixels| (f32::from(x.clamp(px(0.), limit)) * scale).round() as i32;
        (value(a.min(b)), (value(a.max(b)) - value(a.min(b))) as u32)
    };
    let (x, w) = axis(start.x, end.x, bounds.width);
    let (y, h) = axis(start.y, end.y, bounds.height);
    (x, y, w, h)
}
impl Selection {
    pub fn new(w: &Window) -> Result<Self> {
        let (conn, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
        let root = conn.setup().roots[screen].root;
        let geom = conn
            .get_geometry(root)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        let mut data = conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                root,
                0,
                0,
                geom.width,
                geom.height,
                u32::MAX,
            )
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?
            .data;
        if data.len() != usize::from(geom.width) * usize::from(geom.height) * 4 {
            return Err("选区需要 24 或 32 位 X11 桌面".into());
        }
        for alpha in data.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        let pixels = image::RgbaImage::from_raw(geom.width.into(), geom.height.into(), data)
            .ok_or("桌面像素格式不支持")?;
        let image = Arc::new(RenderImage::new([image::Frame::new(pixels)]));
        let scale = w.scale_factor();
        let bounds = size(
            px(f32::from(geom.width) / scale),
            px(f32::from(geom.height) / scale),
        );
        Ok(Self {
            image,
            bounds,
            scale,
            start: None,
            end: point(px(0.), px(0.)),
        })
    }
    pub fn view(&self, cx: &mut Context<Recorder>) -> AnyElement {
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(img(self.image.clone()).size_full())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    if let Some(s) = this.selection.as_mut() {
                        s.start = Some(e.position);
                        s.end = e.position;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if let Some(s) = this.selection.as_mut().filter(|s| s.start.is_some()) {
                    s.end = e.position;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, w, cx| {
                    let Some(s) = &this.selection else { return };
                    let Some(a) = s.start else { return };
                    let r = physical(a, e.position, s.bounds, s.scale);
                    if r.2 < 2 || r.3 < 2 {
                        this.show(Page::Setup, w, cx);
                        return;
                    }
                    let mut cfg = this.capture();
                    cfg.rect = Some(r);
                    this.countdown(cfg, w, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, w, cx| this.show(Page::Setup, w, cx)),
            );
        let label = if let Some(a) = self.start {
            let b = self.end;
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            let (right, bottom) = (a.x.max(b.x), a.y.max(b.y));
            let (_, _, width, height) = physical(a, b, self.bounds, self.scale);
            let (sw, sh) = (self.bounds.width, self.bounds.height);
            for (l, t, w, h) in [
                (px(0.), px(0.), sw, y),
                (px(0.), bottom, sw, sh - bottom),
                (px(0.), y, x, bottom - y),
                (right, y, sw - right, bottom - y),
            ] {
                root = root.child(
                    div()
                        .absolute()
                        .left(l)
                        .top(t)
                        .w(w)
                        .h(h)
                        .bg(rgba(0x06112274)),
                );
            }
            root = root.child(
                div()
                    .absolute()
                    .left(x)
                    .top(y)
                    .w(right - x)
                    .h(bottom - y)
                    .border_2()
                    .border_color(rgb(0x54b2ff)),
            );
            format!("{width} × {height} px     ·     Esc 取消")
        } else {
            root = root.child(div().absolute().inset_0().bg(rgba(0x06112274)));
            "拖动选择录制区域     ·     Esc 取消".into()
        };
        root.child(
            div()
                .absolute()
                .top(px(22.))
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .px(px(16.))
                        .py(px(9.))
                        .rounded(px(10.))
                        .text_color(rgb(0xffffff))
                        .bg(rgba(0x0f1a2eeb))
                        .child(label),
                ),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{physical, pixel_span, point, position, px, size, Bounds};
    #[test]
    fn fractional_drags_keep_physical_edges_and_odd_desktop_limits() {
        for scale in [1., 1.25, 1.5, 2.] {
            let logical = |n: f32| px(n / scale);
            let extent = size(logical(1366.), logical(769.));
            let from = point(logical(361.), logical(289.));
            let to = point(logical(41.), logical(49.));
            for (a, b) in [(from, to), (to, from)] {
                assert_eq!(physical(a, b, extent, scale), (41, 49, 320, 240));
            }
            assert_eq!(
                physical(
                    point(logical(1365.), logical(768.)),
                    point(logical(1370.), logical(780.)),
                    extent,
                    scale,
                ),
                (1365, 768, 1, 1),
            );
        }
    }
    #[test]
    fn fractional_card_edges_and_corner_insets_snap_once() {
        // The second card begins after the 10pt gap at y=66.
        assert_eq!(pixel_span(66., 307., 1.25), (83, 383));
        for scale in [1., 1.25, 1.5, 2.] {
            let logical = |n: f32| px(n / scale);
            let physical = |p| (f32::from(p) * scale).round() as i32;
            let area = Bounds::new(
                point(logical(1920.), logical(28.)),
                size(logical(1366.), logical(740.)),
            );
            for (width, height) in [(358., 324.), (336., 162.), (288., 60.)] {
                let dims = size(px(width), px(height));
                let at = position(area, area.origin, dims, scale, true);
                let margin = physical(px(28.));
                assert_eq!(physical(at.x) + physical(dims.width) + margin, 1920 + 1366);
                assert_eq!(physical(at.y) + physical(dims.height) + margin, 28 + 740);
            }
        }
    }
    #[test]
    fn reverse_drag_scaled_to_physical_desktop() {
        let extent = size(px(800.), px(600.));
        assert_eq!(
            physical(
                point(px(360.), px(290.)),
                point(px(40.), px(50.)),
                extent,
                2.
            ),
            (80, 100, 640, 480)
        );
        assert_eq!(
            physical(
                point(px(-3.), px(0.)),
                point(px(899.), px(700.)),
                extent,
                1.
            ),
            (0, 0, 800, 600)
        );
    }
}
