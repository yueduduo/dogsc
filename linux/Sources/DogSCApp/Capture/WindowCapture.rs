//! Isolated X11 window capture. The only drawable read here is a named
//! Composite pixmap. Occlusion, minimization and resize never trigger a
//! fallback to reading the root window.
use super::{display, Fallible, Rect};
use std::{
    io::{ErrorKind, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        composite::{ConnectionExt as _, Redirect},
        xproto::{self, ConnectionExt as _, EventMask, ImageFormat, ImageOrder, MapState},
        Event,
    },
    rust_connection::RustConnection,
};

type Size = (u16, u16);

pub(super) struct Window {
    conn: RustConnection,
    id: u32,
    pixmap: u32,
    canvas: Size,
    size: Size,
    border: u16,
    mapped: bool,
}

impl Window {
    pub(super) fn open(id: u32) -> Fallible<Self> {
        let (conn, root) = display()?;
        if id == root {
            return Err("请选择应用窗口。".into());
        }
        let composite = conn.composite_query_version(0, 4)?.reply()?;
        if composite.major_version == 0 && composite.minor_version < 2 {
            return Err("需要 XComposite 0.2 或更高版本。".into());
        }
        conn.change_window_attributes(
            id,
            &xproto::ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
        )?
        .check()?;
        let attrs = conn.get_window_attributes(id)?.reply()?;
        if attrs.map_state != MapState::VIEWABLE {
            return Err("请先显示目标窗口。".into());
        }
        let geometry = conn.get_geometry(id)?.reply()?;
        let canvas = (geometry.width, geometry.height);
        check_size(canvas)?;
        let setup = conn.setup();
        let rgb = setup
            .roots
            .iter()
            .flat_map(|s| &s.allowed_depths)
            .flat_map(|d| &d.visuals)
            .any(|v| {
                v.visual_id == attrs.visual
                    && (v.red_mask, v.green_mask, v.blue_mask) == (0xff0000, 0xff00, 0xff)
            });
        if !rgb
            || setup.image_byte_order != ImageOrder::LSB_FIRST
            || !setup
                .pixmap_formats
                .iter()
                .any(|fmt| fmt.depth == geometry.depth && fmt.bits_per_pixel == 32)
        {
            return Err("窗口像素格式不兼容，请使用 24 或 32 位真彩色显示。".into());
        }
        conn.composite_redirect_window(id, Redirect::AUTOMATIC)?
            .check()?;
        let pixmap = conn.generate_id()?;
        conn.composite_name_window_pixmap(id, pixmap)?.check()?;
        Ok(Self {
            conn,
            id,
            pixmap,
            canvas,
            size: canvas,
            border: geometry.border_width,
            mapped: true,
        })
    }

    pub(super) fn rect(&self) -> Rect {
        (0, 0, self.canvas.0.into(), self.canvas.1.into())
    }

    // A named pixmap survives an unmap but is not updated when a new
    // backing store is allocated. Rebind on resize/remap, not on moves.
    fn events(&mut self) -> Fallible<bool> {
        let mut refresh = false;
        while let Some(event) = self.conn.poll_for_event()? {
            match event {
                Event::DestroyNotify(_) => return Ok(false),
                Event::MapNotify(_) => {
                    self.mapped = true;
                    refresh = true;
                }
                Event::UnmapNotify(_) => self.mapped = false,
                Event::ConfigureNotify(e) => {
                    refresh |= (e.width, e.height) != self.size || e.border_width != self.border;
                }
                _ => (),
            }
        }
        if refresh && self.mapped {
            let geometry = self.conn.get_geometry(self.id)?.reply()?;
            let pixmap = self.conn.generate_id()?;
            self.conn
                .composite_name_window_pixmap(self.id, pixmap)?
                .check()?;
            self.conn.free_pixmap(self.pixmap)?;
            self.pixmap = pixmap;
            self.border = geometry.border_width;
            let extent = self.conn.get_geometry(pixmap)?.reply()?;
            self.size = (
                extent.width.saturating_sub(self.border * 2),
                extent.height.saturating_sub(self.border * 2),
            );
            check_size(self.size)?;
        }
        Ok(true)
    }

    fn frame(&self, output: &mut dyn Write) -> Fallible<()> {
        let (width, height) = self.size;
        let border = i16::try_from(self.border)?;
        let pixels = self.conn.get_image(
            ImageFormat::Z_PIXMAP,
            self.pixmap,
            border,
            border,
            width,
            height,
            u32::MAX,
        )?;
        let data = pixels.reply()?.data;
        if data.len() != width as usize * height as usize * 4 {
            return Err("窗口图像尺寸发生意外变化。".into());
        }
        if self.canvas == self.size {
            output.write_all(&data)?;
        } else {
            // Preserve aspect ratio and keep the encoder at its initial size.
            use cairo::{Context, Format, ImageSurface};
            let source = ImageSurface::create_for_data(
                data,
                Format::Rgb24,
                width.into(),
                height.into(),
                i32::from(width) * 4,
            )?;
            let destination =
                ImageSurface::create(Format::Rgb24, self.canvas.0.into(), self.canvas.1.into())?;
            let ctx = Context::new(&destination)?;
            let (x, y, s) = fit(self.size, self.canvas);
            ctx.translate(x, y);
            ctx.scale(s, s);
            ctx.set_source_surface(source, 0., 0.)?;
            ctx.paint()?;
            drop(ctx);
            let mut result = Ok(());
            destination.with_data(|pixels| result = output.write_all(pixels))?;
            result?;
        }
        Ok(())
    }

    pub(super) fn stream(mut self, output: impl Write + Send + 'static, fps: u32) -> Worker {
        Worker::spawn(output, fps, move |out| {
            if !self.events()? {
                return Ok(false);
            }
            self.frame(out)?;
            Ok(true)
        })
    }
}

impl Worker {
    pub(super) fn spawn(
        mut output: impl Write + Send + 'static,
        fps: u32,
        mut frame: impl FnMut(&mut dyn Write) -> Fallible<bool> + Send + 'static,
    ) -> Worker {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let thread = thread::spawn(move || -> Fallible<()> {
            let period = Duration::from_secs_f64(1. / f64::from(fps));
            let mut next = Instant::now();
            while !stopping.load(Ordering::Relaxed) {
                match frame(&mut output) {
                    Ok(true) => (),
                    Ok(false) => break,
                    Err(error) => {
                        // A successful FFmpeg quit may close the reader mid-frame.
                        if error
                            .downcast_ref::<std::io::Error>()
                            .is_some_and(|e| e.kind() == ErrorKind::BrokenPipe)
                        {
                            break;
                        }
                        return Err(error);
                    }
                }
                next += period;
                let now = Instant::now();
                if next < now {
                    next = now
                } else {
                    thread::sleep(next - now)
                }
            }
            Ok(())
        });
        Worker { stop, thread }
    }
}

pub(super) struct Worker {
    stop: Arc<AtomicBool>,
    thread: thread::JoinHandle<Fallible<()>>,
}

impl Worker {
    pub(super) fn running(&self) -> bool {
        !self.thread.is_finished()
    }
    pub(super) fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed)
    }
    pub(super) fn join(self) -> Fallible<()> {
        self.thread.join().map_err(|_| "画面录制线程意外退出。")?
    }
}

fn check_size((width, height): Size) -> Fallible<()> {
    if width < 2 || height < 2 || u32::from(width) * u32::from(height) > 64 * 1024 * 1024 {
        return Err("目标窗口尺寸超出可录制范围。".into());
    }
    Ok(())
}

fn fit((w, h): Size, (cw, ch): Size) -> (f64, f64, f64) {
    let (w, h, cw, ch) = (f64::from(w), f64::from(h), f64::from(cw), f64::from(ch));
    let s = (cw / w).min(ch / h);
    ((cw - w * s) / 2., (ch - h * s) / 2., s)
}

// Follow the visible window hierarchy. A click on a covering window must
// never create a zoom in the selected window behind it.
fn local_point(
    conn: &RustConnection,
    root: u32,
    id: u32,
    x: i16,
    y: i16,
) -> Fallible<Option<(i16, i16)>> {
    let mut current = root;
    for _ in 0..32 {
        let point = conn.translate_coordinates(root, current, x, y)?.reply()?;
        if current == id {
            return Ok(Some((point.dst_x, point.dst_y)));
        }
        if point.child == 0 {
            break;
        }
        current = point.child;
    }
    Ok(None)
}

pub(super) fn point(
    conn: &RustConnection,
    root: u32,
    id: u32,
    x: i16,
    y: i16,
    canvas: Rect,
) -> Fallible<Option<(f64, f64)>> {
    let Some((x, y)) = local_point(conn, root, id, x, y)? else {
        return Ok(None);
    };
    let bounds = conn.get_geometry(id)?.reply()?;
    if x < 0 || y < 0 || x as u16 >= bounds.width || y as u16 >= bounds.height {
        return Ok(None);
    }
    let (left, top, s) = fit(
        (bounds.width, bounds.height),
        (canvas.2 as u16, canvas.3 as u16),
    );
    Ok(Some((
        (left + f64::from(x) * s) / f64::from(canvas.2),
        (top + f64::from(y) * s) / f64::from(canvas.3),
    )))
}
