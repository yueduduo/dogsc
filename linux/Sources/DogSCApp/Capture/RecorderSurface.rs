//! Geometry from RecorderIslandLayout, RecorderSetupSurface and RecorderViews.
//! All dimensions use GTK logical pixels, including on scaled X11 displays.
use super::*;
use cairo::{Context, LineCap, LineJoin};
use std::f64::consts::PI;

pub(super) fn dark() -> bool {
    if let Ok(theme) = std::env::var("GTK_THEME") {
        return theme.to_ascii_lowercase().contains("dark");
    }
    gtk::Settings::default().is_some_and(|settings| {
        settings.is_gtk_application_prefer_dark_theme()
            || settings
                .gtk_theme_name()
                .is_some_and(|s| s.to_lowercase().contains("dark"))
    })
}

pub(super) fn card(widget: &impl IsA<gtk::Widget>) {
    widget.style_context().add_class("recorder-card");
    if dark() {
        widget.style_context().add_class("night")
    }
}

pub(super) fn floating(window: &gtk::Window) {
    window.set_decorated(false);
    window.set_resizable(false);
    window.set_keep_above(true);
    if dark() {
        window.style_context().add_class("night")
    }
    if let Some(screen) = gdk::Screen::default() {
        if let Some(visual) = screen.rgba_visual().filter(|_| screen.is_composited()) {
            window.set_visual(Some(&visual));
            return;
        }
    }
    // Xvfb and desktops without a compositor have no alpha channel.
    window.connect_size_allocate(|window, rect| {
        let (w, h) = (rect.width(), rect.height());
        let radius: f64 = match window.widget_name().as_str() {
            "recording-complete" | "recording-saved" => 18.,
            "recorder-shortcut" => 13.,
            _ => 14.,
        };
        let r = radius.min(h as f64 * 0.5);
        let mut spans = vec![];
        for y in 0..h {
            let dy = (r - y.min(h - 1 - y) as f64 - 0.5).max(0.);
            let dx = (r - (r * r - dy * dy).sqrt()).round() as i32;
            if w > 2 * dx {
                spans.push(cairo::RectangleInt::new(dx, y, w - 2 * dx, 1));
            }
        }
        window.shape_combine_region(Some(&cairo::Region::create_rectangles(&spans)));
    });
}

pub(super) fn tint(cr: &Context, color: u32, alpha: f64) {
    let c = |n| ((color >> n) & 255u32) as f64 / 255.;
    cr.set_source_rgba(c(16), c(8), c(0), alpha);
}

fn box_path(cr: &Context, w: f64, left: f64, right: f64) {
    let half = w / 2.;
    cr.new_path();
    cr.arc(half - right, -half + right, right, -PI / 2., 0.);
    cr.arc(half - right, half - right, right, 0., PI / 2.);
    cr.arc(-half + left, half - left, left, PI / 2., PI);
    cr.arc(-half + left, -half + left, left, PI, PI * 1.5);
    cr.close_path();
}

pub(super) fn button(tip: &str, w: i32, h: i32) -> gtk::Button {
    let btn = gtk::Button::new();
    btn.set_hexpand(false);
    btn.set_focus_on_click(false);
    btn.set_valign(gtk::Align::Center);
    btn.set_size_request(w, h);
    btn.set_tooltip_text(Some(tip));
    btn
}

pub(super) fn set_icon(btn: &gtk::Button, name: &str, size: i32) {
    btn.set_always_show_image(true);
    btn.set_image(Some(&dogsc::icons::icon(name, size)));
}

pub(super) fn tool(name: &str, size: i32, tip: &str, w: i32, h: i32) -> gtk::Button {
    let btn = button(tip, w, h);
    set_icon(&btn, name, size);
    btn
}

pub(super) fn take(stopping: bool, bar: &Rc<Bar>) -> gtk::Button {
    let side = if stopping { 36 } else { 44 };
    let btn = button(
        if stopping {
            "停止录制 · Ctrl+Alt+S"
        } else {
            "开始录制 · Ctrl+R"
        },
        side,
        side,
    );
    btn.style_context().add_class("take");
    let plate = gtk::DrawingArea::new();
    plate.set_hexpand(true);
    plate.set_vexpand(true);
    let weak = Rc::downgrade(bar);
    let hover = btn.downgrade();
    plate.connect_draw(move |area, cr| {
        let Some(bar) = weak.upgrade() else {
            return Propagation::Proceed;
        };
        let w = area.allocated_width() as f64;
        let h = area.allocated_height() as f64;
        let hovered = hover
            .upgrade()
            .is_some_and(|b| b.state_flags().contains(gtk::StateFlags::PRELIGHT));
        let night = dark();
        let _ = cr.save();
        cr.translate(w / 2., h / 2.);
        if stopping {
            let f = w.min(h) / 36.;
            cr.scale(f, f);
        }
        let side = if stopping { 36. } else { 38. };
        box_path(
            cr,
            side,
            side * 0.28,
            side * if stopping { 0.28 } else { 0.49 },
        );
        tint(
            cr,
            match (night, hovered) {
                (true, true) => 0x98cfff,
                (true, false) => 0x88c3ff,
                (false, true) => 0x226cd2,
                (false, false) => 0x155fc5,
            },
            1.,
        );
        let _ = cr.fill();
        tint(cr, if night { 0x09182f } else { 0xffffff }, 1.);
        if stopping {
            box_path(cr, 12., 2.7, 2.7);
            let _ = cr.fill();
        } else if bar.mode.active() == Some(4) {
            dogsc::icons::draw(cr, "arrow-right", -9., -9., 18.);
        } else {
            cr.set_line_width(1.55);
            cr.arc(0., 0., (19. - 1.55) / 2., 0., 2. * PI);
            let _ = cr.stroke();
            cr.arc(0., 0., 5., 0., 2. * PI);
            let _ = cr.fill();
        }
        let _ = cr.restore();
        Propagation::Stop
    });
    btn.add(&plate);
    btn
}

pub(super) fn indicator(bar: &Rc<Bar>) -> gtk::DrawingArea {
    let mark = gtk::DrawingArea::new();
    mark.set_size_request(18, 18);
    let weak = Rc::downgrade(bar);
    mark.connect_draw(move |area, cr| {
        let paused = weak.upgrade().is_some_and(|b| b.paused.get());
        let rgb = match (dark(), paused) {
            (false, false) => 0x155fc5,
            (false, true) => 0x3c424b,
            (true, false) => 0x88c3ff,
            (true, true) => 0xcfd4db,
        };
        let _ = cr.save();
        let w = area.allocated_width() as f64;
        cr.translate(w / 2., area.allocated_height() as f64 / 2.);
        cr.scale(w / 18., w / 18.);
        tint(cr, rgb, 0.13);
        cr.arc(0., 0., 9., 0., 2. * PI);
        let _ = cr.fill();
        tint(cr, rgb, 1.);
        if paused {
            cr.set_line_width(2.5);
            cr.set_line_cap(LineCap::Round);
            for x in [-2.25, 2.25] {
                cr.move_to(x, -3.25);
                cr.line_to(x, 3.25);
            }
            let _ = cr.stroke();
        } else {
            cr.arc(0., 0., 4., 0., 2. * PI);
            let _ = cr.fill();
        }
        let _ = cr.restore();
        Propagation::Stop
    });
    mark
}

pub(super) fn grip(window: &gtk::Window) -> gtk::EventBox {
    let grip = gtk::EventBox::new();
    grip.set_visible_window(false);
    grip.set_size_request(22, -1);
    grip.set_margin_end(4);
    grip.set_tooltip_text(Some("拖动录制条"));
    let drawing = gtk::DrawingArea::new();
    drawing.set_size_request(22, 30);
    let hovered = Rc::new(Cell::new(false));
    let active = hovered.clone();
    drawing.connect_draw(move |a, cr| {
        let mid = a.allocated_height() as f64 / 2.;
        let event = active.get();
        let color = match (dark(), event) {
            (false, false) => 0x68717d,
            (false, true) => 0x155fc5,
            (true, false) => 0x939daa,
            (true, true) => 0x88c3ff,
        };
        tint(cr, color, if event { 1. } else { 0.72 });
        cr.set_line_width(1.6);
        cr.set_line_cap(LineCap::Round);
        for (x, h) in [(9., 13.), (13., 9.)] {
            let r = (h - 1.6) / 2. + if event { 1.5 } else { 0. };
            cr.move_to(x, mid - r);
            cr.line_to(x, mid + r);
        }
        let _ = cr.stroke();
        Propagation::Stop
    });
    grip.add(&drawing);
    grip.set_above_child(true);
    grip.add_events(gdk::EventMask::ENTER_NOTIFY_MASK | gdk::EventMask::LEAVE_NOTIFY_MASK);
    let on = hovered.clone();
    grip.connect_enter_notify_event(move |g, _| {
        on.set(true);
        g.queue_draw();
        Propagation::Proceed
    });
    grip.connect_leave_notify_event(move |g, _| {
        hovered.set(false);
        g.queue_draw();
        Propagation::Proceed
    });
    grip.connect_button_press_event(
        clone!(@weak window => @default-return Propagation::Proceed,move|_,e|{
            let (x,y)=e.root();
            window.begin_move_drag(e.button()as i32,x as i32,y as i32,e.time());
            Propagation::Stop
        }),
    );
    grip
}

pub(super) fn mode_wheel(bar: &Rc<Bar>) -> gtk::Button {
    let wheel = button("选择录制范围 · 点击、滚轮或方向键切换", 90, 40);
    wheel.set_margin_start(8);
    wheel.set_focus_on_click(true);
    wheel.style_context().add_class("mode");
    let contents = gtk::Box::new(Horizontal, 0);
    contents.set_margin_start(10);
    let face = gtk::Stack::new();
    face.set_size_request(52, 34);
    face.set_transition_duration(170);
    for (i, (glyph, name)) in [
        ("display", "屏幕"),
        ("window", "窗口"),
        ("region", "区域"),
        ("device", "设备"),
        ("camera", "相机"),
    ]
    .iter()
    .enumerate()
    {
        let row = gtk::Box::new(Horizontal, 8);
        let icon = dogsc::icons::icon(glyph, 18);
        icon.style_context().add_class("accent");
        row.add(&icon);
        row.add(&gtk::Label::new(Some(name)));
        face.add_named(&row, &i.to_string());
    }
    contents.add(&face);
    let arrows = gtk::DrawingArea::new();
    arrows.set_size_request(28, 20);
    arrows.connect_draw(|a, cr| {
        let dy = a.allocated_height() as f64 / 2.;
        tint(cr, if dark() { 0xaab2bd } else { 0x5b626d }, 1.);
        cr.set_line_width(1.25);
        cr.set_line_cap(LineCap::Round);
        cr.set_line_join(LineJoin::Round);
        for s in [-1., 1.] {
            cr.move_to(11.5, dy + s * 4.);
            cr.line_to(14., dy + s * 6.5);
            cr.line_to(16.5, dy + s * 4.);
        }
        let _ = cr.stroke();
        Propagation::Stop
    });
    contents.add(&arrows);
    wheel.add(&contents);
    let mode = bar.mode.clone();
    let step = move |delta: i32| {
        let next = (mode.active().unwrap_or(0) as i32 + delta).rem_euclid(5) as u32;
        mode.set_active(Some(next));
    };
    let roll = step.clone();
    wheel.connect_button_press_event(move |b, e| {
        if e.button() != 1 {
            return Propagation::Proceed;
        }
        let (x, y) = e.position();
        b.grab_focus();
        roll(if x >= b.allocated_width() as f64 - 28. && y < 20. {
            -1
        } else {
            1
        });
        Propagation::Stop
    });
    let roll = step.clone();
    wheel.connect_clicked(move |_| roll(1));
    let roll = step.clone();
    wheel.add_events(gdk::EventMask::SCROLL_MASK | gdk::EventMask::SMOOTH_SCROLL_MASK);
    let distance = Cell::new(0.);
    wheel.connect_scroll_event(move |_, ev| {
        match ev.direction() {
            gdk::ScrollDirection::Up => roll(-1),
            gdk::ScrollDirection::Down => roll(1),
            gdk::ScrollDirection::Smooth => {
                let dy = distance.get() + ev.delta().1;
                if dy.abs() >= 1. {
                    roll(dy.signum() as i32);
                    distance.set(0.)
                } else {
                    distance.set(dy)
                }
            }
            _ => return Propagation::Proceed,
        }
        Propagation::Stop
    });
    wheel.connect_key_press_event(move |_, e| {
        use gdk::keys::constants as key;
        match e.keyval() {
            key::Left | key::Up => step(-1),
            key::Right | key::Down => step(1),
            _ => return Propagation::Proceed,
        }
        Propagation::Stop
    });
    let old = Cell::new(bar.mode.active().unwrap_or(0));
    face.show_all();
    face.set_visible_child_name(&old.get().to_string());
    bar.mode.connect_changed(move |mode| {
        let next = mode.active().unwrap_or(0);
        let previous = old.replace(next);
        face.set_transition_type(if (previous + 1) % 5 == next {
            gtk::StackTransitionType::SlideUp
        } else {
            gtk::StackTransitionType::SlideDown
        });
        face.set_visible_child_name(&next.to_string());
    });
    wheel
}

/// GTK 3 popovers are clipped to the toplevel on X11. The island is only
/// 40–56 pixels tall, so present menus on their own native popup surface.
pub(super) fn popup(pop: &gtk::Window, anchor: &gtk::Button) {
    use gdk::prelude::*;
    let Some(parent) = anchor
        .toplevel()
        .and_then(|w| w.downcast::<gtk::Window>().ok())
    else {
        return;
    };
    let Some(root) = parent.window() else { return };
    let display = root.display();
    let Some(seat) = display.default_seat() else {
        return;
    };
    let Some(monitor) = display.monitor_at_window(&root) else {
        return;
    };
    let bounds = monitor.workarea();
    pop.set_transient_for(Some(&parent));
    let (x, y) = parent.position();
    let left = anchor
        .translate_coordinates(&parent, 0, 0)
        .map_or(0, |v| v.0);
    let (_, size) = pop.preferred_size();
    let x = (x + left + anchor.allocated_width() / 2 - size.width / 2).clamp(
        bounds.x(),
        bounds.x() + (bounds.width() - size.width).max(0),
    );
    let below = y + parent.allocated_height() + 8;
    let y = if below + size.height <= bounds.y() + bounds.height() {
        below
    } else {
        (y - size.height - 8).max(bounds.y())
    };
    pop.move_(x, y);
    pop.show_all();
    let Some(native) = pop.window() else { return };
    if seat.grab(&native, gdk::SeatCapabilities::ALL, true, None, None, None)
        == gdk::GrabStatus::Success
    {
        pop.grab_add();
    }
}

pub(super) fn popover(anchor: &gtk::Button, title: &str, width: i32) -> (gtk::Window, gtk::Box) {
    use gdk::prelude::*;
    let pop = gtk::Window::new(gtk::WindowType::Popup);
    floating(&pop);
    card(&pop);
    pop.set_title(title);
    pop.set_widget_name("recorder-menu");
    pop.set_type_hint(gdk::WindowTypeHint::PopupMenu);
    pop.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::KEY_PRESS_MASK);
    pop.connect_button_press_event(|p, e| {
        let (x, y) = e.root();
        let (l, t) = p.position();
        let (w, h) = p.size();
        if x < l as f64 || y < t as f64 || x >= (l + w) as f64 || y >= (t + h) as f64 {
            p.hide();
            return Propagation::Stop;
        }
        Propagation::Proceed
    });
    pop.connect_key_press_event(|p, e| {
        if e.keyval() == gdk::keys::constants::Escape {
            p.hide();
            return Propagation::Stop;
        }
        Propagation::Proceed
    });
    pop.connect_hide(|p| {
        if p.has_grab() {
            p.grab_remove();
            if let Some(seat) = gtk::prelude::WidgetExt::display(p).default_seat() {
                seat.ungrab();
            }
        }
    });
    anchor.connect_unmap(clone!(@weak pop=>move|_|pop.hide()));
    anchor.connect_destroy(clone!(@weak pop=>move|_|pop.close()));
    let menu = gtk::Box::new(Vertical, 4);
    menu.set_size_request(width - 24, -1);
    menu.set_margin_start(12);
    menu.set_margin_end(12);
    menu.set_margin_top(14);
    menu.set_margin_bottom(14);
    let head = gtk::Box::new(Horizontal, 6);
    let label = gtk::Label::new(Some(title));
    label.style_context().add_class("card-title");
    label.set_xalign(0.);
    head.pack_start(&label, true, true, 0);
    let close = tool("close", 12, "关闭", 24, 24);
    close.style_context().add_class("dismiss");
    close.connect_clicked(clone!(@weak pop=>move|_|pop.hide()));
    head.add(&close);
    head.set_margin_start(8);
    head.set_margin_end(8);
    head.set_size_request(-1, 30);
    menu.add(&head);
    pop.add(&menu);
    (pop, menu)
}

pub(super) fn row(symbol: &str, title: &str, shortcut: &str) -> gtk::Button {
    let btn = gtk::Button::new();
    btn.style_context().add_class("menu-row");
    let line = gtk::Box::new(Horizontal, 10);
    let label = gtk::Label::new(Some(title));
    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    label.set_max_width_chars(20);
    if title.chars().count() > 20 {
        btn.set_tooltip_text(Some(title));
    }
    label.set_xalign(0.);
    line.add(&dogsc::icons::icon(symbol, 16));
    line.pack_start(&label, true, true, 0);
    if !shortcut.is_empty() {
        let key = gtk::Label::new(Some(shortcut));
        key.style_context().add_class("muted");
        line.add(&key);
    }
    btn.add(&line);
    btn
}
