//! RecorderIslandLayout.swift and RecorderViews.swift. All widths are GTK
//! logical pixels so the same clock origin is used on HiDPI displays.
use super::*;
use dogsc::capture::RecordingHealth;

fn interpolate(phase: f64, a: i32, b: i32) -> i32 {
    (a as f64 + (b - a) as f64 * phase).round() as i32
}

pub(super) fn meter(bar: &Rc<Bar>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_size_request(28, 36);
    let weak = Rc::downgrade(bar);
    area.connect_draw(move |area, cr| {
        let Some(b) = weak.upgrade() else {
            return Propagation::Proceed;
        };
        let y = area.allocated_height() as f64 / 2.;
        let x = area.allocated_width() as f64 / 2.;
        let night = surface::dark();
        let level = b.meter.get();
        let muted = if night { 0x939daa } else { 0x68717d };
        let accent = if night { 0x88c3ff } else { 0x155fc5 };
        if !b.microphone.get() || b.interrupted.get() {
            surface::tint(cr, if b.interrupted.get() { 0xdc4646 } else { muted }, 1.);
            dogsc::icons::draw(cr, "mic-muted", x - 7., y - 7., 14.);
        } else {
            surface::tint(cr, if level > 0.02 { accent } else { muted }, 1.);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_line_width(2.5);
            for (i, response) in [0.62, 1., 0.8, 0.5].into_iter().enumerate() {
                let h = (0.5 + 11. * (level * 1.6 * response).min(1.)) * 0.5;
                let pos = x + (i as f64 - 1.5) * 4.5;
                cr.move_to(pos, y - h);
                cr.line_to(pos, y + h);
            }
            let _ = cr.stroke();
        }
        Propagation::Stop
    });
    area
}

pub(super) fn warning() -> gtk::Button {
    let btn = surface::button("录制警告", 24, 28);
    btn.set_no_show_all(true);
    let icon = gtk::DrawingArea::new();
    icon.set_size_request(14, 14);
    icon.set_halign(gtk::Align::Center);
    icon.set_valign(gtk::Align::Center);
    icon.connect_draw(|_, cr| {
        surface::tint(cr, if surface::dark() { 0xff8888 } else { 0xc72a35 }, 1.);
        cr.set_line_join(cairo::LineJoin::Round);
        cr.set_line_width(2.0);
        cr.move_to(7., 2.);
        cr.line_to(13., 12.);
        cr.line_to(1., 12.);
        cr.close_path();
        let _ = cr.fill_preserve();
        let _ = cr.stroke();
        surface::tint(cr, if surface::dark() { 0x141414 } else { 0xffffff }, 1.);
        cr.set_line_width(1.5);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.move_to(7., 5.);
        cr.line_to(7., 8.);
        cr.move_to(7., 10.5);
        cr.line_to(7., 10.5);
        let _ = cr.stroke();
        Propagation::Stop
    });
    btn.add(&icon);
    icon.show();
    btn
}

impl Bar {
    pub(super) fn monitor(&self, health: &RecordingHealth) {
        let interrupted = health.microphone_interrupted;
        let last = self.meter.get();
        let level = if self.paused.get() || interrupted {
            0.
        } else {
            health.microphone_level.max(last * 0.72)
        };
        if (last - level).abs() >= 0.002
            || (last > 0. && level < 0.002)
            || interrupted != self.interrupted.get()
        {
            self.meter.set(if level < 0.002 { 0. } else { level });
            self.interrupted.set(interrupted);
            self.signal.queue_draw();
        }
        let warning = if interrupted {
            Some("麦克风录音已中断\n请检查设备连接，或暂停后重新开始录制。")
        } else {
            health.warning.as_deref()
        };
        let text = warning.unwrap_or("");
        if self.warning_text.text() != text {
            self.warning_text.set_text(text);
            self.warning.set_tooltip_text(warning);
            self.warning.set_visible(warning.is_some());
            self.clock_button.set_sensitive(warning.is_none());
            self.layout_live(false);
        }
    }

    pub(super) fn layout_live(&self, compact: bool) {
        self.animating.set(self.animating.get().wrapping_add(1));
        self.compact.set(compact);
        self.apply_layout(if compact { 0. } else { 1. });
        self.stack.set_visible_child_name("live");
    }

    fn apply_layout(&self, phase: f64) {
        self.expansion.set(phase);
        let size = |a, b| interpolate(phase, a, b);
        if phase < 0.5 {
            self.live.style_context().add_class("compact")
        } else {
            self.live.style_context().remove_class("compact")
        }
        let fade = |threshold: f64| ((phase - threshold) * 9.).clamp(0., 1.);
        self.tools.set_visible(phase > 0.29);
        self.signal.set_opacity(fade(0.29));
        self.note.set_visible(phase > 0.63);
        self.note.set_opacity(fade(0.63));
        self.more.set_visible(phase > 0.95);
        self.more.set_opacity(((phase - 0.95) * 20.).clamp(0., 1.));
        let extra = if self.warning.is_visible() { 24 } else { 0 };
        self.live
            .set_size_request(size(136, 272) + extra, size(40, 48));
        self.clock_button
            .set_size_request(size(70, 90), size(30, 36));
        self.clock_button.set_margin_start(size(4, 8));
        self.face.set_spacing(size(5, 9));
        let side = size(14, 18);
        self.face.children()[0].set_size_request(side, side);
        self.pause.set_size_request(size(30, 36), size(30, 36));
        let stop = self.live.children().pop().unwrap();
        stop.set_size_request(size(28, 36), size(28, 36));
        stop.set_margin_start(size(4, 6));
        self.grip.set_margin_end(size(4, 6));
        self.window.resize(1, 1);
    }

    pub(super) fn animate(self: &Rc<Self>, compact: bool) {
        if self.warning.is_visible() {
            return;
        }
        let serial = self.animating.get().wrapping_add(1);
        self.animating.set(serial);
        self.compact.set(compact);
        let (x, y) = self.window.position();
        let from = self.expansion.get();
        let to = if compact { 0. } else { 1. };
        let start = Instant::now();
        let duration = if gtk::Settings::default().is_some_and(|s| s.is_gtk_enable_animations()) {
            0.16
        } else {
            0.
        };
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(12), move || {
            let Some(b) = weak.upgrade() else {
                return ControlFlow::Break;
            };
            if b.animating.get() != serial
                || b.stack.visible_child_name().as_deref() != Some("live")
            {
                return ControlFlow::Break;
            }
            let t = if duration > 0. {
                (start.elapsed().as_secs_f64() / duration).min(1.)
            } else {
                1.
            };
            let phase = from + (to - from) * (t * t * (3. - 2. * t));
            b.apply_layout(phase);
            // Offset the origin only by the change in the clock's centre.
            b.window.move_(
                x + interpolate(from, 0, 14) - interpolate(phase, 0, 14),
                y + interpolate(from, 0, 4) - interpolate(phase, 0, 4),
            );
            if t >= 1. {
                ControlFlow::Break
            } else {
                ControlFlow::Continue
            }
        });
    }
}
