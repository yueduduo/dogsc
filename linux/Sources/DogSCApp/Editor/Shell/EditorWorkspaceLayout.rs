//! GPUI on X11 exposes the combined root framebuffer. Choose a RandR
//! monitor before sizing either window, keeping EWMH panel reservations
//! and the GPUI logical-to-physical scale separate from editor zoom.
use super::*;
use x11rb::{
    connection::Connection,
    protocol::{
        randr,
        xproto::{AtomEnum, ConnectionExt},
    },
    rust_connection::RustConnection,
};

pub(super) struct Desktop {
    pub bounds: Bounds<Pixels>,
    pub scale: f32,
}

pub(super) fn current(cx: &App) -> Desktop {
    let fallback = cx
        .primary_display()
        .map(|d| d.bounds())
        .unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.))));
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return Desktop {
            bounds: fallback,
            scale: 1.,
        };
    };
    let screen = &conn.setup().roots[screen];
    let scale = f32::from(screen.width_in_pixels) / f32::from(fallback.size.width).max(1.);
    let focus = conn
        .query_pointer(screen.root)
        .ok()
        .and_then(|c| c.reply().ok())
        .filter(|p| p.same_screen)
        .map(|p| {
            point(
                px(f32::from(p.root_x) / scale),
                px(f32::from(p.root_y) / scale),
            )
        });
    Desktop {
        bounds: work_area(&conn, screen.root, fallback, focus, scale),
        scale,
    }
}

/// Once the recorder has been dragged, keep its menus on that display,
/// even if the pointer is now over a different output.
pub(super) fn for_strip(
    fallback: Bounds<Pixels>,
    anchor: Point<Pixels>,
    scale: f32,
) -> Bounds<Pixels> {
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return fallback;
    };
    let root = conn.setup().roots[screen].root;
    work_area(
        &conn,
        root,
        fallback,
        Some(anchor + point(px(150.), px(24.))),
        scale,
    )
}

fn work_area(
    conn: &RustConnection,
    root: u32,
    fallback: Bounds<Pixels>,
    focus: Option<Point<Pixels>>,
    scale: f32,
) -> Bounds<Pixels> {
    let logical = |x: i32, y: i32, w: u32, h: u32| {
        Bounds::new(
            point(px(x as f32 / scale), px(y as f32 / scale)),
            size(px(w as f32 / scale), px(h as f32 / scale)),
        )
    };
    let area = randr::get_monitors(conn, root, true)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|outputs| {
            outputs
                .monitors
                .into_iter()
                .filter(|m| m.width > 0 && m.height > 0)
                .map(|m| {
                    (
                        logical(m.x.into(), m.y.into(), m.width.into(), m.height.into()),
                        m.primary,
                    )
                })
                .max_by_key(|(b, primary)| {
                    // The shared edge belongs to the screen on the right/bottom.
                    let contains = focus
                        .is_some_and(|p| b.contains(&p) && p.x < b.right() && p.y < b.bottom());
                    (contains, *primary)
                })
                .map(|(bounds, _)| bounds)
        })
        .unwrap_or(fallback);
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

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/EditorWorkspaceLayoutTests.rs"]
mod tests;
