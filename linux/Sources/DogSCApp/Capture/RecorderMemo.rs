//! The floating teleprompter stores a local draft, separate from the project.
//! Only the dedicated marker field can write text into the recording.
use super::*;
#[path = "RecorderScript.rs"]
mod script;
use script::{Draft, SPEEDS};

pub(super) struct Memo {
    pub window: gtk::Window,
    pub entry: gtk::Entry,
    pub buffer: gtk::TextBuffer,
    pub clock: gtk::Label,
    pub status: gtk::Label,
    markers: gtk::Box,
    play: gtk::Button,
    speed: gtk::ComboBoxText,
    font_size: Cell<i32>,
    opacity: gtk::Scale,
    style: gtk::CssProvider,
    playing: Cell<Option<Instant>>,
    revision: Cell<u64>,
    dirty: Cell<bool>,
}

impl Memo {
    pub fn new() -> Rc<Self> {
        let draft = Draft::load();
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        surface::floating(&window);
        card(&window);
        window.set_widget_name("recorder-memo");
        window.set_title("DogSC · 提词器");
        window.set_resizable(true);
        window.set_default_size(390, 420);
        window.set_position(gtk::WindowPosition::Center);
        let body = gtk::Box::new(Vertical, 0);
        window.add(&body);
        let head = gtk::Box::new(Horizontal, 4);
        head.set_margin_start(10);
        head.set_margin_end(10);
        head.set_size_request(-1, 44);
        let play = tool("recorder-play", 14, "开始滚动", 26, 26);
        play.style_context().add_class("play");
        head.add(&play);
        let speed = gtk::ComboBoxText::new();
        for s in SPEEDS {
            speed.append_text(&format!("{s}×"))
        }
        speed.set_active(Some(
            SPEEDS.iter().position(|s| *s == draft.speed).unwrap_or(3) as u32,
        ));
        speed.set_tooltip_text(Some("滚动速度"));
        speed.set_valign(gtk::Align::Center);
        head.add(&speed);
        let drag = gtk::EventBox::new();
        drag.set_visible_window(false);
        drag.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
        drag.add(&gtk::Label::new(None));
        drag.connect_button_press_event(
            clone!(@weak window=>@default-return Propagation::Proceed,move|_,e|{
                let (x,y)=e.root();
                window.begin_move_drag(e.button()as i32,x as i32,y as i32,e.time());
                Propagation::Stop
            }),
        );
        head.pack_start(&drag, true, true, 0);
        let smaller = tool("minus", 14, "缩小提词器字号", 30, 30);
        let larger = tool("plus", 14, "放大提词器字号", 30, 30);
        head.add(&smaller);
        head.add(&larger);
        let opacity = gtk::Scale::with_range(Horizontal, 0.55, 1., 0.01);
        opacity.set_draw_value(false);
        opacity.set_value(draft.opacity.clamp(0.55, 1.));
        opacity.set_size_request(74, 24);
        opacity.set_tooltip_text(Some("提词器背景不透明度"));
        head.add(&opacity);
        let close = tool("close", 12, "收起提词器", 24, 24);
        close.style_context().add_class("dismiss");
        head.add(&close);
        body.add(&head);
        body.add(&gtk::Separator::new(Horizontal));
        let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        let text = gtk::TextView::new();
        text.set_wrap_mode(gtk::WrapMode::WordChar);
        text.set_left_margin(16);
        text.set_right_margin(16);
        text.set_top_margin(14);
        text.set_bottom_margin(14);
        let style = gtk::CssProvider::new();
        for context in [text.style_context(), window.style_context()] {
            context.add_provider(&style, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        }
        let buffer = text.buffer().unwrap();
        buffer.set_text(&draft.text);
        scroll.add(&text);
        let overlay = gtk::Overlay::new();
        overlay.add(&scroll);
        let hint = gtk::Label::new(Some("写下或粘贴要讲的内容…"));
        hint.set_halign(gtk::Align::Start);
        hint.set_valign(gtk::Align::Start);
        hint.set_margin_start(16);
        hint.set_margin_top(14);
        hint.set_no_show_all(true);
        hint.style_context().add_class("muted");
        hint.set_visible(draft.text.is_empty());
        overlay.add_overlay(&hint);
        overlay.set_overlay_pass_through(&hint, true);
        body.pack_start(&overlay, true, true, 0);
        let markers = gtk::Box::new(Vertical, 6);
        markers.set_margin_start(12);
        markers.set_margin_end(12);
        markers.set_margin_bottom(10);
        let row = gtk::Box::new(Horizontal, 8);
        let clock = gtk::Label::new(Some("00:00"));
        clock.style_context().add_class("accent");
        row.add(&clock);
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some("标记名称（可选）"));
        entry.set_max_length(160);
        row.pack_start(&entry, true, true, 0);
        let submit = tool("bookmark", 16, "在当前时间添加标记 · Enter", 30, 30);
        row.add(&submit);
        let status = gtk::Label::new(Some("提词草稿仅保存在本机，标记会写入工程。"));
        status.style_context().add_class("muted");
        status.style_context().add_class("key-hint");
        status.set_xalign(0.);
        status.set_ellipsize(gtk::pango::EllipsizeMode::End);
        markers.add(&gtk::Separator::new(Horizontal));
        markers.add(&row);
        markers.add(&status);
        body.add(&markers);
        let grip = gtk::EventBox::new();
        grip.set_visible_window(false);
        grip.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
        grip.set_size_request(18, 18);
        grip.set_halign(gtk::Align::End);
        grip.set_valign(gtk::Align::End);
        grip.connect_button_press_event(clone!(@weak window=>@default-return Propagation::Proceed,move|_,e|{
            let (x,y)=e.root();
            window.begin_resize_drag(gdk::WindowEdge::SouthEast,e.button()as i32,x as i32,y as i32,e.time());
            Propagation::Stop
        }));
        overlay.add_overlay(&grip);
        let memo = Rc::new(Memo {
            window,
            entry,
            clock,
            markers,
            status,
            play,
            speed,
            font_size: Cell::new(draft.font_size.clamp(16, 40)),
            opacity,
            buffer,
            style,
            playing: Cell::new(None),
            revision: Cell::new(0),
            dirty: Cell::new(false),
        });
        memo.render();
        memo.play.set_sensitive(!draft.text.is_empty());
        memo.buffer.connect_changed(clone!(@weak memo=>move|b|{
            memo.pause();
            hint.set_visible(b.char_count()==0);
            memo.play.set_sensitive(b.char_count()>0);
            memo.schedule_save();
        }));
        for (btn, step) in [(smaller, -2), (larger, 2)] {
            btn.connect_clicked(clone!(@weak memo=>move|_|{
                memo.font_size.set((memo.font_size.get()+step).clamp(16,40));
                memo.render();
                memo.schedule_save();
            }));
        }
        memo.opacity.connect_value_changed(
            clone!(@weak memo=>move|_|{memo.render();memo.schedule_save();}),
        );
        memo.speed
            .connect_changed(clone!(@weak memo=>move|_|memo.schedule_save()));
        let adjustment = scroll.vadjustment();
        memo.play.connect_clicked(clone!(@weak memo=>move|_|{
            if memo.playing.get().is_some(){memo.pause()}else{memo.scroll(&adjustment)}
        }));
        scroll.connect_scroll_event(
            clone!(@weak memo=>@default-return Propagation::Proceed,move|_,_|{
                memo.pause();Propagation::Proceed
            }),
        );
        close.connect_clicked(clone!(@weak memo=>move|_|memo.window.hide()));
        memo.window.connect_delete_event(|w, _| {
            w.hide();
            Propagation::Stop
        });
        memo.window
            .connect_hide(clone!(@weak memo=>move|_|{memo.pause();memo.save();}));
        submit.connect_clicked(clone!(@weak memo=>move|_|memo.entry.emit_activate()));
        memo.entry
            .bind_property("sensitive", &submit, "sensitive")
            .sync_create()
            .build();
        memo
    }

    fn render(&self) {
        let background = if surface::dark() {
            "20,20,20"
        } else {
            "255,255,255"
        };
        let css=format!("#recorder-memo {{background:rgba({background},{});}} #recorder-memo textview {{font-size:{}px;}}",self.opacity.value(),self.font_size.get());
        let _ = self.style.load_from_data(css.as_bytes());
    }

    fn pause(&self) {
        if self.playing.take().is_some() {
            set_icon(&self.play, "recorder-play", 14);
            self.play.set_tooltip_text(Some("开始滚动"));
        }
    }
    fn scroll(self: &Rc<Self>, adjustment: &gtk::Adjustment) {
        let start = Instant::now();
        self.playing.set(Some(start));
        set_icon(&self.play, "recorder-pause", 14);
        self.play.set_tooltip_text(Some("暂停滚动"));
        let a = adjustment.clone();
        let last = Cell::new(start);
        let mut position = a.value();
        if position >= a.upper() - a.page_size() - 0.5 {
            position = 0.;
        }
        let weak = Rc::downgrade(self);
        let offset = Cell::new(position);
        self.window.add_tick_callback(move |window, _| {
            let Some(m) = weak.upgrade() else {
                return ControlFlow::Break;
            };
            if m.playing.get() != Some(start) || !window.is_visible() {
                return ControlFlow::Break;
            }
            let dt = last
                .replace(Instant::now())
                .elapsed()
                .as_secs_f64()
                .min(0.08);
            let end = (a.upper() - a.page_size()).max(0.);
            let position =
                (offset.get() + dt * m.rate() * m.font_size.get() as f64 * 0.85).min(end);
            offset.set(position);
            a.set_value(position);
            if position >= end {
                m.pause();
                ControlFlow::Break
            } else {
                ControlFlow::Continue
            }
        });
    }

    fn rate(&self) -> f64 {
        SPEEDS[self.speed.active().unwrap_or(3) as usize]
    }

    fn schedule_save(self: &Rc<Self>) {
        self.dirty.set(true);
        let revision = self.revision.get().wrapping_add(1);
        self.revision.set(revision);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(300), move || {
            if let Some(m) = weak.upgrade().filter(|m| m.revision.get() == revision) {
                m.save();
            }
        });
    }

    fn save(&self) {
        if !self.dirty.get() {
            return;
        }
        let (a, b) = self.buffer.bounds();
        let draft = Draft {
            text: self
                .buffer
                .text(&a, &b, false)
                .unwrap_or_default()
                .to_string(),
            font_size: self.font_size.get(),
            opacity: self.opacity.value(),
            speed: self.rate(),
        };
        match draft.save() {
            Ok(()) => self.dirty.set(false),
            Err(e) => eprintln!("保存提词草稿失败 · {e}"),
        }
    }

    pub fn toggle(&self, recording: bool) {
        if self.window.is_visible() {
            self.window.hide();
            return;
        }
        self.window.show_all();
        self.markers.set_visible(recording);
        self.window.present();
    }

    pub fn connect(&self, bar: &Rc<Bar>) {
        let entry = self.entry.clone();
        self.entry.connect_activate(clone!(@weak bar=>move|entry|{
            let mut state=bar.active.borrow_mut();
            let Some(live)=state.as_mut() else{return};
            if live.session.mark_named(&entry.text()){
                let name=entry.text();
                let label=if name.trim().is_empty(){format!("标记 {}",live.session.marks())}else{name.to_string()};
                bar.memo.status.set_text(&format!("{}  ·  {label}",bar.clock.text()));
                entry.set_text("");
            }else{bar.memo.status.set_text("标记相隔需至少 0.3 秒。");}
        }));
        bar.mark
            .bind_property("sensitive", &entry, "sensitive")
            .sync_create()
            .build();
        bar.clock
            .bind_property("label", &self.clock, "label")
            .sync_create()
            .build();
        self.window
            .connect_show(clone!(@weak bar=>move|_|bar.note.style_context().add_class("accent")));
        self.window.connect_hide(
            clone!(@weak bar=>move|_|bar.note.style_context().remove_class("accent")),
        );
        bar.note
            .connect_clicked(clone!(@weak bar=>move|_|bar.memo.toggle(true)));
        bar.window
            .connect_destroy(clone!(@weak bar=>move|_|bar.memo.window.hide()));
    }

    pub fn recording(&self, active: bool) {
        self.entry.set_text("");
        self.markers.set_visible(active);
        if !active {
            self.window.hide();
        }
        self.status
            .set_text("提词草稿仅保存在本机，标记会写入工程。");
    }
}
