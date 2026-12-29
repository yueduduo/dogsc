//! Shared X11 placement, icon and shape handling for GPUI windows.
use super::*;
use std::{collections::HashSet, sync::OnceLock};
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConfigureWindowAux, ConnectionExt, PropMode},
    wrapper::ConnectionExt as _,
};

/// EWMH _NET_WM_ICON payload (ARGB32 per size) decoded once from the bundled
/// master icon so taskbars and Alt-Tab show it even without a .desktop launch.
fn wm_icon_data() -> Option<&'static [u32]> {
    static ICON: OnceLock<Option<Vec<u32>>> = OnceLock::new();
    ICON.get_or_init(|| {
        use gdk_pixbuf::{InterpType, Pixbuf};
        let src = Pixbuf::from_read(std::io::Cursor::new(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../Resources/AppIconMaster.png"
        ))))
        .ok()?;
        let mut data = Vec::new();
        for dim in [16i32, 24, 32, 48, 64, 128] {
            let scaled = src.scale_simple(dim, dim, InterpType::Bilinear)?;
            let w = scaled.width() as usize;
            let h = scaled.height() as usize;
            let stride = scaled.rowstride() as usize;
            let channels = scaled.n_channels() as usize;
            let pixels = scaled.read_pixel_bytes();
            let bytes = pixels.as_ref();
            data.push(w as u32);
            data.push(h as u32);
            for y in 0..h {
                for x in 0..w {
                    let i = y * stride + x * channels;
                    let r = u32::from(bytes[i]);
                    let g = u32::from(bytes[i + 1]);
                    let b = u32::from(bytes[i + 2]);
                    let a = if channels >= 4 {
                        u32::from(bytes[i + 3])
                    } else {
                        255
                    };
                    data.push((a << 24) | (r << 16) | (g << 8) | b);
                }
            }
        }
        Some(data)
    })
    .as_deref()
}

/// Set _NET_WM_ICON on this process's top-level X11 windows (optionally
/// restricted to those matching `title`). Skips windows already stamped.
pub(super) fn set_icon(title: Option<&str>) {
    let Some(data) = wm_icon_data() else { return };
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return;
    };
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| {
        conn.intern_atom(false, name)
            .ok()?
            .reply()
            .ok()
            .map(|v| v.atom)
    };
    let (Some(proc_atom), Some(icon_atom), Some(clients_atom)) = (
        atom(b"_NET_WM_PID"),
        atom(b"_NET_WM_ICON"),
        atom(b"_NET_CLIENT_LIST"),
    ) else {
        return;
    };
    let clients = conn
        .get_property(false, root, clients_atom, AtomEnum::WINDOW, 0, 65535)
        .ok()
        .and_then(|r| r.reply().ok())
        .map(|r| r.value32().into_iter().flatten().collect::<Vec<_>>())
        .unwrap_or_default();
    let children = conn
        .query_tree(root)
        .ok()
        .and_then(|r| r.reply().ok())
        .map(|r| r.children)
        .unwrap_or_default();
    let mut seen = HashSet::new();
    for id in clients.into_iter().chain(children) {
        if !seen.insert(id) {
            continue;
        }
        let own = conn
            .get_property(false, id, proc_atom, AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|r| r.reply().ok())
            .and_then(|r| r.value32()?.next());
        if own != Some(std::process::id()) {
            continue;
        }
        if let Some(expected) = title {
            let matches = conn
                .get_property(false, id, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 256)
                .ok()
                .and_then(|r| r.reply().ok())
                .is_some_and(|r| r.value == expected.as_bytes());
            if !matches {
                continue;
            }
        }
        let has_icon = conn
            .get_property(false, id, icon_atom, AtomEnum::CARDINAL, 0, 2)
            .ok()
            .and_then(|r| r.reply().ok())
            .is_some_and(|r| r.value_len >= 2);
        if has_icon {
            continue;
        }
        let _ = conn
            .change_property32(PropMode::REPLACE, id, icon_atom, AtomEnum::CARDINAL, data)
            .map(|c| c.check());
    }
    let _ = conn.flush();
}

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
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return;
    };
    let root = conn.setup().roots[screen].root;
    let scale = |p: Pixels| (f32::from(p) * w.scale_factor()).round() as i32;
    let (x, y) = (scale(origin.x), scale(origin.y));
    if let Some(pos) = conn
        .translate_coordinates(id, root, 0, 0)
        .ok()
        .and_then(|c| c.reply().ok())
    {
        if (i32::from(pos.dst_x) - x).abs() <= 2 && (i32::from(pos.dst_y) - y).abs() <= 2 {
            return;
        }
    }
    let _ = conn
        .configure_window(id, &ConfigureWindowAux::new().x(x).y(y))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wm_icon_encodes_expected_sizes() {
        let data = wm_icon_data().expect("bundled icon must decode");
        let mut offset = 0usize;
        let mut sizes = Vec::new();
        while offset + 2 <= data.len() {
            let w = data[offset] as usize;
            let h = data[offset + 1] as usize;
            assert_eq!(w, h);
            sizes.push(w);
            offset += 2 + w * h;
        }
        assert_eq!(offset, data.len());
        assert_eq!(sizes, vec![16, 24, 32, 48, 64, 128]);
        assert!(data.iter().any(|&px| (px >> 24) > 0));
    }
}
