//! Drag on a frozen desktop. GTK uses logical coordinates, x11grab physical pixels.
use dogsc::{
    capture::{desktop, Rect},
    project::Result,
};
use gdk::prelude::*;
use glib::Propagation;
use gtk::prelude::*;
use std::{cell::Cell, rc::Rc};

pub fn select() -> Result<Option<Rect>> {
    let (_, _, w, h) = desktop()?;
    let root = gdk::Screen::default()
        .and_then(|s| s.root_window())
        .ok_or("找不到 X11 桌面")?;
    let scale = root.scale_factor().max(1);
    let (width, height) = (w as i32 / scale, h as i32 / scale);
    let shot = root
        .pixbuf(0, 0, width, height)
        .ok_or("无法读取桌面，请确认当前为 Xorg 会话")?;
    let window = gtk::Window::new(gtk::WindowType::Popup);
    window.set_default_size(width, height);
    window.move_(0, 0);
    window.set_keep_above(true);
    let canvas = gtk::DrawingArea::new();
    canvas.set_size_request(width, height);
    window.add(&canvas);
    let drag = gtk::GestureDrag::new(&canvas);
    let first = Rc::new(Cell::new((0., 0.)));
    let rect = Rc::new(Cell::new(None::<Rect>));
    let begin = first.clone();
    drag.connect_drag_begin(move |_, x, y| begin.set((x, y)));
    let update = rect.clone();
    let area = canvas.downgrade();
    drag.connect_drag_update(move |_, dx, dy| {
        let (x, y) = first.get();
        let x2 = (x + dx).clamp(0., f64::from(width));
        let y2 = (y + dy).clamp(0., f64::from(height));
        update.set(Some((
            x.min(x2) as i32,
            y.min(y2) as i32,
            (x2 - x).abs() as u32,
            (y2 - y).abs() as u32,
        )));
        if let Some(widget) = area.upgrade() {
            widget.queue_draw();
        }
    });
    let visible = rect.clone();
    canvas.connect_draw(move |_, ctx| {
        let _ = ctx.save();
        ctx.scale(1. / f64::from(scale), 1. / f64::from(scale));
        ctx.set_source_pixbuf(&shot, 0., 0.);
        let _ = ctx.paint();
        let _ = ctx.restore();
        ctx.set_fill_rule(cairo::FillRule::EvenOdd);
        ctx.rectangle(0., 0., f64::from(width), f64::from(height));
        if let Some((x, y, w, h)) = visible.get() {
            ctx.rectangle(x.into(), y.into(), w.into(), h.into());
        }
        ctx.set_source_rgba(0.025, 0.065, 0.125, 0.45);
        let _ = ctx.fill();
        let label = if let Some((x, y, w, h)) = visible.get() {
            ctx.set_source_rgb(0.3, 0.7, 1.);
            ctx.set_line_width(2.);
            ctx.rectangle(x.into(), y.into(), w.into(), h.into());
            let _ = ctx.stroke();
            format!(
                "{} × {} px     ·     Esc 取消",
                w * scale as u32,
                h * scale as u32
            )
        } else {
            "拖动选择录制区域     ·     Esc 取消".into()
        };
        let layout = canvas_layout(ctx, &label);
        let (tw, th) = layout.pixel_size();
        let left = f64::from(width - tw) / 2.;
        ctx.set_source_rgba(0.06, 0.10, 0.18, 0.92);
        ctx.rectangle(left - 16., 22., f64::from(tw + 32), f64::from(th + 18));
        let _ = ctx.fill();
        ctx.set_source_rgb(1., 1., 1.);
        ctx.move_to(left, 31.);
        pangocairo::functions::show_layout(ctx, &layout);
        Propagation::Stop
    });
    let loop_ = glib::MainLoop::new(None, false);
    let done = loop_.clone();
    drag.connect_drag_end(move |_, _, _| done.quit());
    let done = loop_.clone();
    let cancel = rect.clone();
    window.connect_key_press_event(move |_, event| {
        if event.keyval() == gdk::keys::constants::Escape {
            cancel.set(None);
            done.quit();
        }
        Propagation::Stop
    });
    window.show_all();
    let seat = root.display().default_seat().ok_or("无法获取鼠标")?;
    let cursor = gdk::Cursor::from_name(&root.display(), "crosshair");
    let status = seat.grab(
        &canvas.window().ok_or("无法创建选区")?,
        gdk::SeatCapabilities::ALL,
        true,
        cursor.as_ref(),
        None,
        None,
    );
    if status == gdk::GrabStatus::Success {
        loop_.run();
        seat.ungrab();
    }
    window.hide();
    window.close();
    if status != gdk::GrabStatus::Success {
        return Err("无法独占鼠标，请关闭弹出菜单后重试".into());
    }
    Ok(rect
        .get()
        .filter(|r| r.2 >= 2 && r.3 >= 2)
        .map(|(x, y, w, h)| (x * scale, y * scale, w * scale as u32, h * scale as u32)))
}

fn canvas_layout(ctx: &cairo::Context, text: &str) -> gtk::pango::Layout {
    let layout = pangocairo::functions::create_layout(ctx);
    layout.set_font_description(Some(&gtk::pango::FontDescription::from_string(
        "Sans Bold 12",
    )));
    layout.set_text(text);
    layout
}
