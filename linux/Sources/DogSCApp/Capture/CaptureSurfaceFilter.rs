//! X11 capture filtering for an entire display or selected rectangle.
//!
//! Read only the physical, visible root framebuffer. Unlike isolated window
//! capture, naming a Composite pixmap here could expose content behind an
//! excluded panel or on a different workspace. Resolve the EWMH client of
//! each frame, then paint the excluded regions in physical stacking order.
//! No client is moved, minimized, redirected or made transparent.
use super::{display, window::Worker, Fallible, Rect};
use cairo::{Context, Format, ImageSurface, RectangleInt, Region};
use std::{collections::HashMap, io::Write};
use x11rb::{
    connection::Connection,
    errors::ReplyError,
    protocol::{
        shape::{ConnectionExt as _, SK},
        xproto::{
            self, AtomEnum, ConnectionExt as _, EventMask, ImageFormat, ImageOrder, MapState,
            WindowClass,
        },
        ErrorKind, Event,
    },
    rust_connection::RustConnection,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureSurfaceFilter {
    pub hide_desktop: bool,
    pub hide_dock: bool,
    /// Recorder XID, not the PID: an editor of the same process stays visible.
    pub recorder: Option<u32>,
}
impl CaptureSurfaceFilter {
    pub(super) fn enabled(self) -> bool {
        self.hide_desktop || self.hide_dock || self.recorder.is_some()
    }
}

struct Atoms {
    stacking: u32,
    clients: u32,
    workspace: u32,
    current: u32,
    state: u32,
    hidden: u32,
    sticky: u32,
    kind: u32,
    dock: u32,
    desktop: u32,
    wm_state: u32,
    workarea: u32,
}

impl Atoms {
    fn new(conn: &RustConnection) -> Fallible<Self> {
        let atom =
            |name: &[u8]| -> Fallible<u32> { Ok(conn.intern_atom(false, name)?.reply()?.atom) };
        Ok(Self {
            stacking: atom(b"_NET_CLIENT_LIST_STACKING")?,
            clients: atom(b"_NET_CLIENT_LIST")?,
            workspace: atom(b"_NET_WM_DESKTOP")?,
            current: atom(b"_NET_CURRENT_DESKTOP")?,
            state: atom(b"_NET_WM_STATE")?,
            hidden: atom(b"_NET_WM_STATE_HIDDEN")?,
            sticky: atom(b"_NET_WM_STATE_STICKY")?,
            kind: atom(b"_NET_WM_WINDOW_TYPE")?,
            dock: atom(b"_NET_WM_WINDOW_TYPE_DOCK")?,
            desktop: atom(b"_NET_WM_WINDOW_TYPE_DESKTOP")?,
            wm_state: atom(b"WM_STATE")?,
            workarea: atom(b"_NET_WORKAREA")?,
        })
    }
    fn affects_mask(&self, atom: u32) -> bool {
        [
            self.stacking,
            self.clients,
            self.workspace,
            self.current,
            self.state,
            self.kind,
            self.wm_state,
            self.workarea,
            AtomEnum::WM_CLASS.into(),
        ]
        .contains(&atom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layer {
    App,
    Dock,
    Desktop,
    Excluded,
    Unknown,
}

struct Surface {
    kind: Layer,
    shape: Region,
}

fn mask(
    bounds: RectangleInt,
    filter: CaptureSurfaceFilter,
    workarea: Option<RectangleInt>,
    stack: &[Surface],
) -> Fallible<Vec<RectangleInt>> {
    let region = Region::create();
    if filter.hide_desktop {
        region.union_rectangle(&bounds)?;
    } else if filter.hide_dock && !stack.iter().any(|s| s.kind == Layer::Dock) {
        // GNOME Shell may render its panel in-process. Only use margins
        // advertised by the shell; never guess from window dimensions.
        if let Some(area) = workarea {
            region.union_rectangle(&bounds)?;
            region.subtract_rectangle(&area)?;
        }
    }
    for surface in stack {
        let cover = match surface.kind {
            Layer::App => false,
            Layer::Desktop if !filter.hide_desktop => continue,
            Layer::Desktop | Layer::Excluded => true,
            Layer::Dock => filter.hide_dock,
            Layer::Unknown => continue,
        };
        if cover {
            region.union(&surface.shape)?;
        } else {
            region.subtract(&surface.shape)?;
        }
    }
    region.intersect_rectangle(&bounds)?;
    region.translate(-bounds.x(), -bounds.y());
    Ok((0..region.num_rectangles())
        .map(|i| region.rectangle(i))
        .collect())
}

pub(super) struct Desktop {
    conn: RustConnection,
    root: u32,
    bounds: RectangleInt,
    filter: CaptureSurfaceFilter,
    atoms: Atoms,
    shape: bool,
    mask: Option<Vec<RectangleInt>>,
}

impl Desktop {
    pub(super) fn open((x, y, w, h): Rect, filter: CaptureSurfaceFilter) -> Fallible<Self> {
        let (conn, root) = display()?;
        let g = conn.get_geometry(root)?.reply()?;
        let setup = conn.setup();
        let visual = setup
            .roots
            .iter()
            .find(|s| s.root == root)
            .ok_or("X11 根窗口无效")?
            .root_visual;
        if x < 0
            || y < 0
            || i16::try_from(x).is_err()
            || i16::try_from(y).is_err()
            || w < 2
            || h < 2
            || (x as u32).saturating_add(w) > u32::from(g.width)
            || (y as u32).saturating_add(h) > u32::from(g.height)
            || w.saturating_mul(h) > 64 * 1024 * 1024
        {
            return Err("X11 过滤录制区域超出范围".into());
        }
        if setup.image_byte_order != ImageOrder::LSB_FIRST
            || !setup
                .pixmap_formats
                .iter()
                .any(|f| f.depth == g.depth && f.bits_per_pixel == 32)
            || !setup
                .roots
                .iter()
                .flat_map(|s| &s.allowed_depths)
                .flat_map(|d| &d.visuals)
                .any(|v| {
                    v.visual_id == visual
                        && (v.red_mask, v.green_mask, v.blue_mask) == (0xff0000, 0xff00, 0xff)
                })
        {
            return Err("需要 24 或 32 位 X11 真彩色显示".into());
        }
        let atoms = Atoms::new(&conn)?;
        let shape = conn.shape_query_version().is_ok_and(|c| c.reply().is_ok());
        // Event selections belong to this connection. They do not change
        // the WM's subscriptions and disappear automatically on disconnect.
        conn.change_window_attributes(
            root,
            &xproto::ChangeWindowAttributesAux::new()
                .event_mask(EventMask::SUBSTRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE),
        )?
        .check()?;
        Ok(Self {
            conn,
            root,
            bounds: RectangleInt::new(x, y, w as i32, h as i32),
            filter,
            atoms,
            shape,
            mask: None,
        })
    }

    fn property(&self, id: u32, atom: u32) -> Fallible<Vec<u32>> {
        let p = self
            .conn
            .get_property(false, id, atom, AtomEnum::ANY, 0, 16384)?
            .reply()?;
        if p.bytes_after > 0 {
            return Err("X11 窗口属性超过可处理长度".into());
        }
        Ok(p.value32().into_iter().flatten().collect())
    }

    fn frame_for(&self, id: u32) -> Fallible<u32> {
        let mut current = id;
        for _ in 0..32 {
            let parent = self.conn.query_tree(current)?.reply()?.parent;
            if parent == self.root {
                return Ok(current);
            }
            if parent == 0 {
                break;
            }
            current = parent;
        }
        Err("X11 窗口层次无效".into())
    }

    fn classify(&self, id: u32, managed: bool, current: Option<u32>) -> Fallible<Layer> {
        if Some(id) == self.filter.recorder {
            return Ok(Layer::Excluded);
        }
        let a = &self.atoms;
        let state = self.property(id, a.state)?;
        let own = self.property(id, a.workspace)?.first().copied();
        if state.contains(&a.hidden)
            || self.property(id, a.wm_state)?.first() == Some(&3)
            || (own.is_some_and(|n| n != u32::MAX)
                && current.is_some()
                && own != current
                && !state.contains(&a.sticky))
        {
            return Ok(Layer::Excluded);
        }
        let tags = self.property(id, a.kind)?;
        let class = self
            .conn
            .get_property(false, id, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 128)?
            .reply()?
            .value;
        let is_class = |classes: &[&str]| {
            class.split(|b| *b == 0).any(|name| {
                classes
                    .iter()
                    .any(|s| name.eq_ignore_ascii_case(s.as_bytes()))
            })
        };
        Ok(
            if tags.contains(&a.desktop)
                || is_class(&[
                    "xfdesktop",
                    "nemo-desktop",
                    "desktop-icons-ng",
                    "org.gnome.shell.extensions.ding",
                ])
            {
                Layer::Desktop
            } else if tags.contains(&a.dock)
                || is_class(&["plank", "docky", "cairo-dock", "latte-dock"])
            {
                Layer::Dock
            } else if managed || !tags.is_empty() || !class.is_empty() {
                Layer::App
            } else {
                Layer::Unknown
            },
        )
    }

    fn surface(
        &self,
        frame: u32,
        owner: Option<u32>,
        current: Option<u32>,
    ) -> Fallible<Option<Surface>> {
        let client = owner.unwrap_or(frame);
        let attrs = self.conn.get_window_attributes(frame)?.reply()?;
        if attrs.class != WindowClass::INPUT_OUTPUT || attrs.map_state != MapState::VIEWABLE {
            return Ok(None);
        }
        let g = self.conn.get_geometry(frame)?.reply()?;
        let border = i32::from(g.border_width);
        let outer = RectangleInt::new(
            g.x.into(),
            g.y.into(),
            i32::from(g.width) + 2 * border,
            i32::from(g.height) + 2 * border,
        );
        let shape = Region::create_rectangle(&outer);
        shape.intersect_rectangle(&self.bounds)?;
        if shape.is_empty() {
            return Ok(None);
        }
        for id in std::iter::once(frame).chain((client != frame).then_some(client)) {
            self.conn
                .change_window_attributes(
                    id,
                    &xproto::ChangeWindowAttributesAux::new()
                        .event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY),
                )?
                .check()?;
        }
        let kind = if Some(frame) == self.filter.recorder
            || (frame != client
                && self.conn.get_window_attributes(client)?.reply()?.map_state
                    != MapState::VIEWABLE)
        {
            Layer::Excluded
        } else {
            self.classify(client, owner.is_some(), current)?
        };
        // Shaped recorder controls may have large transparent gaps. Retain
        // the application pixels that are actually visible through those gaps.
        if self.shape && matches!(kind, Layer::App | Layer::Dock | Layer::Excluded) {
            self.conn.shape_select_input(frame, true)?.check()?;
            let rects = self
                .conn
                .shape_get_rectangles(frame, SK::BOUNDING)?
                .reply()?
                .rectangles;
            let parts: Vec<_> = rects
                .into_iter()
                .map(|r| {
                    RectangleInt::new(
                        i32::from(g.x) + border + i32::from(r.x),
                        i32::from(g.y) + border + i32::from(r.y),
                        r.width.into(),
                        r.height.into(),
                    )
                })
                .collect();
            shape.intersect(&Region::create_rectangles(&parts))?;
        }
        Ok(Some(Surface { kind, shape }))
    }

    fn plan(&self) -> Fallible<Vec<RectangleInt>> {
        let a = &self.atoms;
        let current = self.property(self.root, a.current)?.first().copied();
        let mut clients = self.property(self.root, a.stacking)?;
        if clients.is_empty() {
            clients = self.property(self.root, a.clients)?;
        }
        let unmanaged = clients.is_empty();
        let mut frames = HashMap::new();
        for id in clients.into_iter().chain(self.filter.recorder) {
            // The optional recorder may already have been dismissed.
            match self.frame_for(id) {
                Ok(frame) => {
                    frames.insert(frame, id);
                }
                Err(e) if vanished(e.as_ref()) => continue,
                Err(e) => return Err(e),
            }
        }
        let mut stack = Vec::new();
        // QueryTree describes the actual bottom-to-top frame order, including
        // override-redirect panels absent from _NET_CLIENT_LIST_STACKING.
        for frame in self.conn.query_tree(self.root)?.reply()?.children {
            let owner = frames.get(&frame).copied().or(unmanaged.then_some(frame));
            if let Some(surface) = self.surface(frame, owner, current)? {
                stack.push(surface)
            }
        }
        let area = self.property(self.root, a.workarea)?;
        let workarea = area
            .as_chunks::<4>()
            .0
            .get(current.unwrap_or(0) as usize)
            .filter(|r| r[2] > 0 && r[3] > 0 && r.iter().all(|v| *v <= u32::from(u16::MAX)))
            .map(|r| RectangleInt::new(r[0] as i32, r[1] as i32, r[2] as i32, r[3] as i32));
        mask(self.bounds, self.filter, workarea, &stack)
    }

    fn invalidated(&self) -> Fallible<bool> {
        let mut dirty = false;
        while let Some(ev) = self.conn.poll_for_event()? {
            dirty |= match ev {
                Event::PropertyNotify(p) => self.atoms.affects_mask(p.atom),
                Event::MapNotify(_)
                | Event::UnmapNotify(_)
                | Event::CreateNotify(_)
                | Event::DestroyNotify(_)
                | Event::ReparentNotify(_)
                | Event::ConfigureNotify(_)
                | Event::CirculateNotify(_)
                | Event::ShapeNotify(_) => true,
                _ => false,
            }
        }
        Ok(dirty)
    }

    fn frame(&mut self, out: &mut dyn Write) -> Fallible<bool> {
        let b = self.bounds;
        // A map, resize or workspace switch can race a framebuffer read.
        // Discard the inconsistent frame; never fall back to an unmasked one.
        for _ in 0..2 {
            if self.invalidated()? {
                self.mask = None
            }
            if self.mask.is_none() {
                self.mask = match self.plan() {
                    Ok(mask) => Some(mask),
                    Err(e) if vanished(e.as_ref()) => continue,
                    Err(e) => return Err(e),
                }
            }
            let data = self
                .conn
                .get_image(
                    ImageFormat::Z_PIXMAP,
                    self.root,
                    b.x() as i16,
                    b.y() as i16,
                    b.width() as u16,
                    b.height() as u16,
                    u32::MAX,
                )?
                .reply()?
                .data;
            if self.invalidated()? {
                self.mask = None;
                continue;
            }
            if data.len() != b.width() as usize * b.height() as usize * 4 {
                return Err("X11 画面长度异常".into());
            }
            let Some(mask) = self.mask.as_ref() else {
                continue;
            };
            if mask.is_empty() {
                out.write_all(&data)?;
            } else {
                let image = ImageSurface::create_for_data(
                    data,
                    Format::Rgb24,
                    b.width(),
                    b.height(),
                    b.width() * 4,
                )?;
                let cr = Context::new(&image)?;
                cr.set_source_rgb(32. / 255., 36. / 255., 44. / 255.);
                for r in mask {
                    cr.rectangle(
                        r.x().into(),
                        r.y().into(),
                        r.width().into(),
                        r.height().into(),
                    );
                }
                cr.fill()?;
                drop(cr);
                let mut result = Ok(());
                image.with_data(|pixels| result = out.write_all(pixels))?;
                result?;
            }
            return Ok(true);
        }
        Ok(true)
    }

    pub(super) fn stream(mut self, out: impl Write + Send + 'static, fps: u32) -> Worker {
        Worker::spawn(out, fps, move |out| self.frame(out))
    }
}

fn vanished(error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    matches!(
        error.downcast_ref::<ReplyError>(),
        Some(ReplyError::X11Error(e)) if matches!(e.error_kind, ErrorKind::Window | ErrorKind::Drawable)
    )
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/CaptureSurfaceFilterTests.rs"]
mod tests;
