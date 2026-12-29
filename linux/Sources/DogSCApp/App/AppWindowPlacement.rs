//! Shared X11 placement and shape handling for GPUI utility windows.
use super::*;
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConfigureWindowAux, ConnectionExt},
};

// gpui 0.2.2's X11Window::window_handle is unimplemented. Resolve the
// named utility windows by their own PID and exact title, even if iconified.
pub(super) fn xid(title: &str) -> Option<u32> {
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
                .is_some_and(|r| r.value == title.as_bytes())
    });
    found
}
pub(super) fn place(title: &str, w: &Window, origin: Point<Pixels>) {
    let Some(id) = xid(title) else { return };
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
pub(super) fn shape_cards(
    title: &str,
    w: &Window,
    dims: Size<Pixels>,
    build: impl FnOnce(&mut dyn FnMut(f32, f32, f32, f32)),
) {
    use x11rb::protocol::{
        shape::{self, SK, SO},
        xproto::{ClipOrdering, Rectangle},
    };
    let Some(id) = xid(title) else { return };
    let Ok((conn, _)) = x11rb::connect(None) else {
        return;
    };
    let scale = w.scale_factor();
    let width = f32::from(dims.width);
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
    build(&mut card);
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

pub(super) fn pixel_span(start: f32, length: f32, scale: f32) -> (i16, u16) {
    let first = (start * scale).round();
    (
        first as i16,
        (((start + length) * scale).round() - first) as u16,
    )
}

/// EWMH uses the zero-based screen index. KWin advertises support for
/// _GTK_FRAME_EXTENTS even when its compositor has been temporarily stopped.
pub(super) fn composited() -> bool {
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return false;
    };
    let name = format!("_NET_WM_CM_S{screen}");
    let owner = || {
        let atom = conn
            .intern_atom(true, name.as_bytes())
            .ok()?
            .reply()
            .ok()?
            .atom;
        if atom == x11rb::NONE {
            return None;
        }
        Some(conn.get_selection_owner(atom).ok()?.reply().ok()?.owner)
    };
    owner().is_some_and(|id| id != x11rb::NONE)
}
