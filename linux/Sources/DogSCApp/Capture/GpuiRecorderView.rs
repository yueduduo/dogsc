use super::*;
#[path = "GpuiCamera.rs"]
pub(super) mod camera;
#[path = "RecorderConfigurationViews.rs"]
mod configuration;
#[path = "../Onboarding/GpuiFirstUseTour.rs"]
mod tour;

#[derive(Clone, Copy)]
enum Tap {
    Cycle(i32),
    Go(Page),
    Close,
    Record,
    Input(Page),
    ToggleMic,
    Choose(usize),
    Device(usize),
    Pick(Picker),
    Resume,
    Folder,
    Option(usize),
    Codec(CaptureCodec),
    ExpandResolution,
    Resolution(CaptureResolution),
    CompactWindow,
    Adjust(usize),
    AcceptCamera,
    Script(usize),
    Pause,
    Stop,
    Mark,
    Compact,
    Play,
    Edit,
    Keep,
    Theme,
    Preferences,
    Repeat,
    Confirm,
    Quit,
}
fn row() -> Div {
    div().flex().items_center()
}
fn stack() -> Div {
    div().flex().flex_col()
}
fn spacer() -> Div {
    div().flex_1()
}
fn secondary(text: impl Into<SharedString>, p: Palette) -> Div {
    div()
        .text_color(rgb(p.muted))
        .text_size(px(12.))
        .truncate()
        .child(text.into())
}
fn grip(p: Palette) -> Div {
    row()
        .w(px(22.))
        .h_full()
        .justify_center()
        .gap(px(3.))
        .cursor(CursorStyle::OpenHand)
        .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
        .children([13., 9.].map(|h| div().w(px(1.6)).h(px(h)).rounded_full().bg(rgb(p.muted))))
}
impl Recorder {
    fn dispatch(&mut self, tap: Tap, w: &mut Window, cx: &mut Context<Self>) {
        match tap {
            Tap::Cycle(d) => {
                self.cycle(d);
                if self.page == Page::Quality {
                    self.layout(w, cx);
                }
            }
            Tap::Adjust(index) => {
                if let Some(cam) = &mut self.camera {
                    cam.adjust(index)
                }
            }
            Tap::AcceptCamera => self.accept_camera(w, cx),
            Tap::Script(index) => self.script.adjust(index),
            Tap::Go(p) => {
                if p == Page::Confirm {
                    if let Some(r) = &mut self.review {
                        r.pause();
                    }
                }
                self.show(p, w, cx);
            }
            Tap::Close => self.escape(w, cx),
            Tap::Quit => w.remove_window(),
            Tap::Record | Tap::Repeat => {
                self.show(Page::Setup, w, cx);
                if let Err(e) = self.prepare(w, cx) {
                    self.error(e, w, cx)
                }
            }
            Tap::Input(p) => {
                if p == Page::Mic {
                    self.show(
                        if self.page == Page::Mic {
                            Page::Setup
                        } else {
                            Page::Mic
                        },
                        w,
                        cx,
                    );
                } else if self.prefs.source_mode == 4 {
                    if p == Page::Camera {
                        studio::toggle_mirror()
                    } else {
                        studio::toggle_beauty()
                    }
                } else {
                    self.options = match p {
                        Page::Audio => {
                            let mut devices = capture::audio_sources().1;
                            if !devices.is_empty() {
                                devices.insert(0, "default".to_owned());
                            }
                            devices
                        }
                        _ => Self::cameras(),
                    };
                    self.show(p, w, cx);
                }
            }
            Tap::ToggleMic => {
                let next = if self.prefs.mic.is_some() {
                    None
                } else {
                    let Some(device) = self
                        .prefs
                        .preferred_mic
                        .clone()
                        .or_else(|| self.meter.preferred())
                    else {
                        return;
                    };
                    Some(device)
                };
                self.select_microphone(next, w, cx);
            }
            Tap::Choose(i) => {
                if let Some(t) = self.targets.get(i).cloned() {
                    self.select(&t, w, cx)
                }
            }
            Tap::Device(i) => {
                let option = i.checked_sub(1).and_then(|n| self.options.get(n)).cloned();
                if self.page == Page::Camera {
                    if let Some(device) = option.clone() {
                        self.open_camera(device, false, w, cx);
                        return;
                    }
                }
                match self.page {
                    Page::Audio => self.prefs.system = option,
                    _ => self.prefs.camera = option,
                }
                self.show(Page::Setup, w, cx);
                self.persist();
            }
            Tap::Pick(kind) => self.pick(kind, w, cx),
            Tap::Resume if self.beside_editor => self.hide_beside_editor(w, cx),
            Tap::Resume => {
                if let Some(path) = self.recent() {
                    match Project::load(path) {
                        Ok(p) => self.edit(p, 0., w, cx),
                        Err(e) => self.error(e, w, cx),
                    }
                } else {
                    self.pick(Picker::Project, w, cx)
                }
            }
            Tap::Folder => {
                let path = &self.prefs.directory;
                if let Err(e) = std::fs::create_dir_all(path)
                    .and_then(|_| std::process::Command::new("xdg-open").arg(path).spawn())
                {
                    self.error(e.to_string(), w, cx)
                }
            }
            Tap::Codec(codec) => {
                if self.codec_support.is_none() {
                    return;
                }
                if let Err(message) = codec.encoder() {
                    self.error(message, w, cx);
                    return;
                }
                self.prefs.encoding.codec = codec;
                self.status.clear();
                self.persist();
                self.layout(w, cx);
            }
            Tap::ExpandResolution => {
                self.resolution_open = !self.resolution_open;
                self.layout(w, cx);
            }
            Tap::Resolution(limit) => {
                self.prefs.encoding.resolution = limit;
                self.resolution_open = false;
                self.persist();
                self.layout(w, cx);
            }
            Tap::CompactWindow => {
                self.prefs.encoding.compact_window = !self.prefs.encoding.compact_window;
                self.persist();
            }
            Tap::Option(i) => {
                let s = &mut self.prefs;
                match i {
                    0 => s.fps = if s.fps == 30 { 60 } else { 30 },
                    1 => {
                        s.delay = match s.delay {
                            0 => 3,
                            3 => 5,
                            _ => 0,
                        }
                    }
                    2 => s.cursor = !s.cursor,
                    3 => s.clicks = !s.clicks,
                    4 => s.minimize = !s.minimize,
                    _ => s.open_editor = !s.open_editor,
                }
                self.persist();
            }
            Tap::Pause => {
                if let Some(s) = &mut self.session {
                    match s.toggle_pause() {
                        Ok(()) => self.show(Page::Live, w, cx),
                        Err(e) => self.error(e, w, cx),
                    }
                }
            }
            Tap::Stop => self.stop(w, cx),
            Tap::Mark => {
                if let Some(s) = &mut self.session {
                    let text = if self.page == Page::Memo {
                        self.memo.text.as_str()
                    } else {
                        ""
                    };
                    if s.mark_named(text) {
                        self.memo = Default::default();
                        self.show(Page::Live, w, cx);
                    } else {
                        self.error("暂停时无法标记，两次标记请间隔 0.3 秒。".into(), w, cx)
                    }
                }
            }
            Tap::Compact => {
                self.remember_anchor(w);
                self.compact = !self.compact;
                if self.page == Page::Live {
                    self.layout(w, cx)
                } else {
                    self.show(Page::Live, w, cx)
                }
            }
            Tap::Play => {
                if let Some(r) = &mut self.review {
                    r.toggle()
                }
            }
            Tap::Edit => {
                if let Some(r) = &mut self.review {
                    r.pause();
                    self.edit_review(w, cx)
                }
            }
            Tap::Keep => self.keep(w, cx),
            Tap::Theme => {
                self.dark = !self.dark;
                let dark = self.dark;
                cx.defer(move |cx| settings::set_dark(dark, cx));
            }
            Tap::Preferences => {
                if self.page == Page::Menu {
                    self.show(Page::Setup, w, cx);
                }
                if let Err(error) = settings::open(settings::Section::Overview, cx) {
                    self.error(error, w, cx);
                }
            }
            Tap::Confirm => {
                if let Some(r) = &mut self.review {
                    r.pause()
                }
                self.deadline = Instant::now() + Duration::from_secs(5);
                self.show(Page::Undo, w, cx);
            }
        }
        cx.notify();
    }
    fn edit_review(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = &self.review {
            self.edit(r.project.clone(), r.position, w, cx)
        }
    }
    fn keys(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let ctrl = key.modifiers.control;
        let tap = match (self.page, key.key.as_str()) {
            (_, "escape") => Tap::Close,
            (Page::Setup | Page::Menu | Page::Quality, "," | "comma") if ctrl => Tap::Preferences,
            (Page::Tour(i), "enter" | "space" | "right") => Tap::Go(tour::page(i + 1)),
            (Page::Tour(i), "left") => Tap::Go(tour::page(i.saturating_sub(1))),
            (Page::Memo, "enter") if self.memo.marked.is_none() => Tap::Mark,
            (Page::Memo | Page::Script, _) => {
                self.edit_field(key, cx);
                return;
            }
            (Page::Setup, "up" | "left") => Tap::Cycle(-1),
            (Page::Setup, "down" | "right") => Tap::Cycle(1),
            (Page::Setup, "enter") => Tap::Record,
            (Page::Setup, "r") if ctrl => Tap::Record,
            (Page::Setup, "f1") => Tap::Go(Page::Tour(0)),
            (Page::Setup, "o") if ctrl => Tap::Pick(Picker::Project),
            (Page::Setup, "i") if ctrl => Tap::Pick(Picker::Video),
            (Page::Live, "space") => Tap::Pause,
            (Page::Live, "m") => Tap::Mark,
            (Page::Review, "space") => Tap::Play,
            (Page::Review, "enter") => Tap::Edit,
            (Page::Undo, "z") if ctrl => Tap::Go(Page::Review),
            _ => return,
        };
        if !event.is_held || matches!(tap, Tap::Cycle(_)) {
            self.dispatch(tap, w, cx);
        }
    }
    fn button(
        &self,
        id: impl Into<ElementId>,
        tip: &str,
        tap: Tap,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let wash = if matches!(
            tap,
            Tap::Record | Tap::Edit | Tap::Stop | Tap::Mark | Tap::Play
        ) {
            0x267be0
        } else {
            palette(self.dark).wash
        };
        row()
            .id(id)
            .flex_none()
            .h(px(32.))
            .rounded(px(9.))
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(wash)))
            .when(
                !matches!(
                    self.page,
                    Page::Live | Page::Memo | Page::Script | Page::Mic
                ),
                |button| button.tooltip(controls::tooltip(tip, self.dark)),
            )
            .on_click(cx.listener(move |s, _, w, cx| s.dispatch(tap, w, cx)))
    }
    fn card(&self, width: f32) -> Div {
        let p = palette(self.dark);
        stack()
            .w(px(width))
            .flex_none()
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.line))
            .rounded(px(14.))
            .overflow_hidden()
    }
    fn setup(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(self.dark);
        let (symbol, name, _) = MODES[self.prefs.source_mode as usize];
        let camera = self.prefs.source_mode == 4;
        let wheel = self
            .button(
                "source",
                "点击、滚轮或方向键切换录制来源",
                Tap::Cycle(1),
                cx,
            )
            .w(px(90.))
            .h(px(40.))
            .gap(px(8.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(glyph(symbol, 18., p.blue))
            .child(name)
            .child(
                stack()
                    .gap(px(2.))
                    .child(glyph("chevron-up", 9., p.muted))
                    .child(glyph("chevron-down", 9., p.muted)),
            )
            .on_scroll_wheel(cx.listener(|s, e: &ScrollWheelEvent, w, cx| {
                let dy = e.delta.pixel_delta(px(25.)).y;
                if dy != px(0.) {
                    s.dispatch(Tap::Cycle(if dy > px(0.) { -1 } else { 1 }), w, cx);
                }
            }));
        let mut toolbar = self
            .card(358.)
            .flex_row()
            .items_center()
            .h(px(56.))
            .pl(px(7.))
            .child(wheel)
            .child(div().w(px(1.)).h(px(20.)).ml(px(5.)).bg(rgb(p.line)));
        let (cam, beauty) = if camera {
            (
                ("mirror", "镜像", studio::mirror_enabled()),
                (
                    "sparkle",
                    "美颜",
                    studio::beauty() != studio::Beauty::default(),
                ),
            )
        } else {
            (
                ("camera", "摄像头画中画", self.prefs.camera.is_some()),
                ("speaker", "系统声音", self.prefs.system.is_some()),
            )
        };
        for (key, (base, name, on)) in [
            (Page::Mic, ("mic", "麦克风", self.prefs.mic.is_some())),
            (Page::Camera, cam),
            (Page::Audio, beauty),
        ] {
            let off = format!("{base}-muted");
            let icon = if on || matches!(base, "sparkle" | "mirror") {
                base
            } else {
                off.as_str()
            };
            toolbar = toolbar.child(
                self.button(base, name, Tap::Input(key), cx)
                    .size(px(44.))
                    .child(glyph(icon, 18., if on { p.blue } else { p.muted }))
                    .when(key == Page::Mic && self.meter.monitoring(), |b| {
                        b.gap(px(3.)).child(self.level_bars(12.))
                    }),
            );
        }
        toolbar = toolbar
            .child(
                self.button("more", "录制设置", Tap::Go(Page::Menu), cx)
                    .size(px(44.))
                    .child(glyph("more", 16., p.muted)),
            )
            .child(
                self.button("record", "开始录制", Tap::Record, cx)
                    .ml(px(8.))
                    .size(px(38.))
                    .rounded_tl(px(11.))
                    .rounded_bl(px(11.))
                    .rounded_tr(px(19.))
                    .rounded_br(px(19.))
                    .bg(rgb(p.blue))
                    .child(
                        row()
                            .size(px(19.))
                            .justify_center()
                            .rounded_full()
                            .border_2()
                            .border_color(rgb(0xffffff))
                            .child(div().size(px(10.)).rounded_full().bg(rgb(0xffffff))),
                    ),
            )
            .child(grip(p));
        let mut layout = stack().items_center().gap(px(10.)).child(toolbar);
        if self.page == Page::Setup {
            let (label, icon, width) = self.shortcut();
            let tip = if self.beside_editor {
                label
            } else {
                self.recent().and_then(Path::to_str).unwrap_or(label)
            };
            layout = layout.child(
                self.button("resume", tip, Tap::Resume, cx)
                    .w(px(width))
                    .h(px(36.))
                    .rounded(px(13.))
                    .bg(rgb(p.panel))
                    .border_1()
                    .border_color(rgb(p.line))
                    .text_size(px(12.))
                    .gap(px(6.))
                    .child(glyph(icon, 15., p.blue))
                    .child(label),
            );
        } else if self.page == Page::Mic {
            layout = layout.child(self.microphone_view(cx));
        } else {
            layout = layout.child(self.menu(cx));
        }
        layout.into_any_element()
    }
    fn menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(self.dark);
        let title = match self.page {
            Page::Menu => "录制设置",
            Page::Quality => "文件与画质",
            Page::Camera => "摄像头画中画",
            Page::Audio => "系统声音",
            _ => MODES[self.prefs.source_mode as usize].2,
        };
        let mut items: Vec<(&str, String, String, Tap)> = vec![];
        match self.page {
            Page::Menu => {
                for (icon, label, hint, tap) in [
                    ("settings", "文件与画质", "›", Tap::Go(Page::Quality)),
                    ("note", "提词器", "", Tap::Go(Page::Script)),
                    (
                        "folder-open",
                        "打开工程",
                        "Ctrl+O",
                        Tap::Pick(Picker::Project),
                    ),
                    ("import", "导入视频", "Ctrl+I", Tap::Pick(Picker::Video)),
                    ("folder", "打开工程目录", "", Tap::Folder),
                    ("undo", "恢复中断的录制", "", Tap::Pick(Picker::Recover)),
                    ("settings", "体验设置", "Ctrl+,", Tap::Preferences),
                    ("bolt", "新手引导", "F1", Tap::Go(Page::Tour(0))),
                    ("close", "退出 DogSC", "", Tap::Quit),
                ] {
                    items.push((icon, label.into(), hint.into(), tap))
                }
            }
            Page::Quality => {
                let s = &self.prefs;
                items.push((
                    "video",
                    "录制帧率".into(),
                    format!("{} 帧 / 秒", s.fps),
                    Tap::Option(0),
                ));
                items.push((
                    "clock",
                    "倒计时".into(),
                    if s.delay == 0 {
                        "关".into()
                    } else {
                        format!("{} 秒", s.delay)
                    },
                    Tap::Option(1),
                ));
                items.push((
                    "folder",
                    s.directory
                        .strip_prefix(glib::home_dir())
                        .map(|path| format!("~/{}", path.display()))
                        .unwrap_or_else(|_| s.directory.display().to_string()),
                    "选择目录".into(),
                    Tap::Pick(Picker::Folder),
                ));
                for (i, (label, enabled)) in [
                    ("记录鼠标轨迹", s.cursor),
                    ("记录区域内点击", s.clicks),
                    ("开始时最小化录制条", s.minimize),
                    ("录完直接进入剪辑台", s.open_editor),
                ]
                .into_iter()
                .enumerate()
                {
                    items.push((
                        if enabled { "check" } else { "" },
                        label.into(),
                        if enabled { "开" } else { "关" }.into(),
                        Tap::Option(i + 2),
                    ));
                }
            }
            Page::Targets => {
                for (i, target) in self.targets.iter().enumerate() {
                    let dims = target
                        .rect
                        .map(|r| format!("{} × {}", r.2, r.3))
                        .unwrap_or_default();
                    items.push((
                        MODES[self.prefs.source_mode as usize].0,
                        target.label.clone(),
                        dims,
                        Tap::Choose(i),
                    ));
                }
            }
            _ => {
                let picked = match self.page {
                    Page::Audio => &self.prefs.system,
                    _ => &self.prefs.camera,
                };
                items.push((
                    if picked.is_none() { "check" } else { "" },
                    "关闭".into(),
                    String::new(),
                    Tap::Device(0),
                ));
                for (i, device) in self.options.iter().enumerate() {
                    items.push((
                        if picked.as_ref() == Some(device) {
                            "check"
                        } else {
                            ""
                        },
                        if self.page == Page::Audio && device == "default" {
                            "系统默认输出".into()
                        } else {
                            device.clone()
                        },
                        String::new(),
                        Tap::Device(i + 1),
                    ));
                }
            }
        }
        let quality = self.page == Page::Quality;
        let extra = if quality { self.quality_extra() } else { 0. };
        let max_rows = if self.page == Page::Menu { 9 } else { 8 };
        let mut rows = stack()
            .id("options")
            .max_h(self.viewport(34. * items.len().clamp(1, max_rows) as f32 + extra))
            .overflow_y_scroll()
            .when(quality, |v| v.child(self.capture_quality(cx)));
        for (index, (icon, label, hint, tap)) in items.into_iter().enumerate() {
            let icon_view = div().size(px(16.)).flex_none().when(!icon.is_empty(), |v| {
                v.child(glyph(
                    icon,
                    16.,
                    if icon == "check" { p.blue } else { p.text },
                ))
            });
            rows = rows.child(
                self.button(("row", index), &label, tap, cx)
                    .h(px(34.))
                    .px(px(8.))
                    .gap(px(9.))
                    .child(icon_view)
                    .child(div().flex_1().truncate().child(label))
                    .child(secondary(hint, p)),
            );
        }
        self.card(312.)
            .p(px(9.))
            .child(
                row()
                    .h(px(30.))
                    .px(px(5.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title)
                    .child(spacer())
                    .when(self.page == Page::Menu, |v| {
                        v.child(
                            self.button("appearance", "切换录制条外观", Tap::Theme, cx)
                                .mr(px(8.))
                                .size(px(24.))
                                .child(glyph(if self.dark { "moon" } else { "sun" }, 16., p.text)),
                        )
                    })
                    .child(
                        self.button("dismiss", "关闭", Tap::Go(Page::Setup), cx)
                            .size(px(24.))
                            .rounded_full()
                            .bg(rgb(p.well))
                            .child(glyph("close", 12., p.text)),
                    ),
            )
            .child(rows)
            .when(self.page == Page::Quality, |v| {
                v.child(secondary(
                    "Ctrl + Alt + S  停止录制      Ctrl + Alt + M  添加标记",
                    p,
                ))
            })
            .into_any_element()
    }

    fn live(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = &self.session else {
            return Empty.into_any_element();
        };
        let p = palette(self.dark);
        let compact = self.compact && self.page == Page::Live;
        let h = s.health();
        let (width, height, signal, btn) = if compact {
            (162., 40., 14., 28.)
        } else {
            (300., 48., 18., 36.)
        };
        let mut bar = self
            .card(width)
            .flex_row()
            .items_center()
            .h(px(height))
            .pl(px(if compact { 6. } else { 12. }));
        let mut lamp = row()
            .size(px(signal))
            .justify_center()
            .rounded_full()
            .bg(rgb(p.wash));
        if s.paused() {
            lamp = lamp.child(glyph("recorder-pause", 12., p.muted))
        } else {
            lamp = lamp.child(div().size(px(8.)).rounded_full().bg(rgb(p.blue)))
        }
        bar = bar.child(
            self.button("elapsed", "收起或展开录制条", Tap::Compact, cx)
                .gap(px(if compact { 5. } else { 9. }))
                .w(px(if compact { 62. } else { 82. }))
                .text_size(px(if compact { 12. } else { 14. }))
                .font_weight(FontWeight::SEMIBOLD)
                .child(lamp)
                .child(elapsed_label(s.elapsed())),
        );
        if !compact {
            if self
                .take_preferences
                .as_ref()
                .is_some_and(|prefs| prefs.keyboard_hints && prefs.source_mode < 3)
            {
                bar = bar.child(
                    div()
                        .w(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(glyph("keyboard", 14., p.muted)),
                );
            }
            let mut meter = row().w(px(28.)).justify_center();
            if self.prefs.mic.is_some() && !h.microphone_interrupted {
                meter = meter.child(self.level_bars(14.));
            } else {
                meter = meter.child(glyph(
                    "mic-muted",
                    14.,
                    if h.microphone_interrupted {
                        0xd64848
                    } else {
                        p.muted
                    },
                ))
            }
            bar = bar.child(meter).child(
                self.button(
                    "memo",
                    "文字标记",
                    Tap::Go(if self.page == Page::Memo {
                        Page::Live
                    } else {
                        Page::Memo
                    }),
                    cx,
                )
                .size(px(36.))
                .child(glyph("note", 16., p.text)),
            );
        }
        bar = bar.child(
            self.button(
                "pause",
                if s.paused() { "继续" } else { "暂停" },
                Tap::Pause,
                cx,
            )
            .size(px(34.))
            .child(glyph(
                if s.paused() {
                    "recorder-play"
                } else {
                    "recorder-pause"
                },
                14.,
                p.text,
            )),
        );
        if !compact {
            bar = bar.child(
                self.button("mark", "添加标记 · Ctrl + Alt + M", Tap::Mark, cx)
                    .w(px(32.))
                    .child(glyph("bookmark", 15., p.text)),
            );
        }
        bar = bar
            .child(spacer())
            .child(
                self.button("stop", "结束录制 · Ctrl + Alt + S", Tap::Stop, cx)
                    .size(px(btn))
                    .rounded(px(10.))
                    .bg(rgb(p.blue))
                    .child(
                        div()
                            .size(px(if compact { 10. } else { 12. }))
                            .rounded(px(3.))
                            .bg(rgb(0xffffff)),
                    ),
            )
            .child(grip(p));
        stack()
            .items_center()
            .gap(px(8.))
            .child(bar)
            .when(self.page == Page::Memo, |v| {
                v.child(
                    self.card(336.)
                        .p(px(10.))
                        .gap(px(7.))
                        .child(
                            row()
                                .child("添加录制标记")
                                .child(
                                    self.button("script", "打开提词器", Tap::Go(Page::Script), cx)
                                        .ml(px(8.))
                                        .px(px(6.))
                                        .h(px(22.))
                                        .text_size(px(12.))
                                        .text_color(rgb(p.blue))
                                        .child("提词器"),
                                )
                                .child(spacer())
                                .child(secondary(format!("已标记 {} 次", s.marks()), p)),
                        )
                        .child(self.marker_view(cx))
                        .child(
                            row()
                                .justify_end()
                                .gap(px(6.))
                                .child(
                                    self.button("cancel", "关闭", Tap::Go(Page::Live), cx)
                                        .px(px(10.))
                                        .child("取消"),
                                )
                                .child(
                                    self.button("add", "添加标记", Tap::Mark, cx)
                                        .px(px(12.))
                                        .text_color(rgb(0xffffff))
                                        .bg(rgb(p.blue))
                                        .child("标记"),
                                ),
                        ),
                )
            })
            .into_any_element()
    }
    fn prompter(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(self.dark);
        let script = &self.script;
        let controls = row()
            .h(px(44.))
            .px(px(10.))
            .gap(px(5.))
            .child(
                self.button("scroll", "开始或暂停滚动", Tap::Script(0), cx)
                    .size(px(26.))
                    .rounded_full()
                    .bg(rgb(p.blue))
                    .child(glyph(
                        if script.running.is_some() {
                            "recorder-pause"
                        } else {
                            "recorder-play"
                        },
                        14.,
                        p.panel,
                    )),
            )
            .child(
                self.button("rate", "滚动速度", Tap::Script(1), cx)
                    .w(px(50.))
                    .bg(rgb(p.well))
                    .child(format!("{}×", script.style.speed)),
            )
            .child(
                row()
                    .flex_1()
                    .h_full()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
                    .child("提词器"),
            )
            .child(
                self.button("minus", "缩小字号", Tap::Script(2), cx)
                    .w(px(30.))
                    .child(glyph("minus", 14., p.text)),
            )
            .child(
                self.button("plus", "放大字号", Tap::Script(3), cx)
                    .w(px(30.))
                    .child(glyph("plus", 14., p.text)),
            )
            .child(
                self.button("alpha", "不透明度", Tap::Script(4), cx)
                    .w(px(52.))
                    .child(format!("{:.0}%", script.style.opacity * 100.)),
            )
            .child(
                self.button("done", "收起提词器", Tap::Close, cx)
                    .w(px(24.))
                    .child(glyph("close", 12., p.text)),
            );
        stack()
            .items_center()
            .gap(px(8.))
            .when(self.session.is_some(), |v| v.child(self.live(cx)))
            .child(
                self.card(390.)
                    .h(self.viewport(420.))
                    .bg(rgba((p.panel << 8) | (script.style.opacity * 255.) as u32))
                    .child(controls)
                    .child(div().h(px(1.)).bg(rgb(p.line)))
                    .child(self.script_view(cx)),
            )
            .into_any_element()
    }
    fn review(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = self.review.as_ref() else {
            return Empty.into_any_element();
        };
        let p = palette(self.dark);
        let play = if r.playing() {
            "recorder-pause"
        } else {
            "recorder-play"
        };
        let duration = r.project.duration();
        let source = &r.project.sources[r.project.segments[0].source];
        let name = r.project.title.clone();
        let poster = |w: f32, h: f32| {
            row()
                .w(px(w))
                .h(px(h))
                .flex_none()
                .rounded(px(8.))
                .overflow_hidden()
                .bg(rgb(p.well))
                .when_some(r.image.clone(), |v, f| {
                    v.child(img(f).size_full().object_fit(ObjectFit::Contain))
                })
        };
        if self.page == Page::Confirm {
            return self
                .card(336.)
                .p(px(16.))
                .gap(px(14.))
                .child("将本次录制移到回收站？")
                .child(secondary(name, p))
                .child(secondary("确认后有 5 秒可以撤销。", p))
                .child(
                    row()
                        .justify_end()
                        .gap(px(12.))
                        .child(
                            self.button("cancel", "取消", Tap::Go(Page::Review), cx)
                                .w(px(60.))
                                .bg(rgb(p.well))
                                .child("取消"),
                        )
                        .child(
                            self.button("trash-confirm", "移到回收站", Tap::Confirm, cx)
                                .w(px(88.))
                                .text_color(rgb(0xd64848))
                                .child("移到回收站"),
                        ),
                )
                .into_any_element();
        }
        if matches!(self.page, Page::Saved | Page::Undo) {
            let undo = self.page == Page::Undo;
            let (title, action, tap, seconds) = if undo {
                ("即将移到回收站", "撤销", Tap::Go(Page::Review), 5.)
            } else {
                ("已保存", "打开", Tap::Edit, 3.)
            };
            let fraction = self
                .deadline
                .saturating_duration_since(Instant::now())
                .as_secs_f32()
                / seconds;
            return self
                .card(288.)
                .child(
                    row()
                        .h(px(56.))
                        .px(px(9.))
                        .gap(px(10.))
                        .child(poster(52., 29.))
                        .child(
                            stack()
                                .flex_1()
                                .overflow_hidden()
                                .child(title)
                                .child(secondary(name, p)),
                        )
                        .child(
                            self.button("strip", action, tap, cx)
                                .w(px(50.))
                                .bg(rgb(p.well))
                                .child(action),
                        ),
                )
                .child(div().w(px(286. * fraction)).h(px(2.)).bg(rgb(p.blue)))
                .into_any_element();
        }
        let mut playback = row().h(px(40.)).gap(px(10.)).child(
            self.button("play", "播放 / 暂停 · 空格", Tap::Play, cx)
                .size(px(30.))
                .rounded_full()
                .bg(rgb(p.text))
                .child(glyph(play, 15., p.panel)),
        );
        if r.active {
            let frac = (r.position / duration).clamp(0., 1.) as f32;
            let hit = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
            let layout = hit.clone();
            playback = playback
                .child(secondary(elapsed_label(r.position), p))
                .child(
                    row()
                        .relative()
                        .flex_1()
                        .h(px(22.))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                if let Some(t) = this.review.as_mut() {
                                    let rect = hit.get();
                                    let frac = (f32::from(e.position.x - rect.left())
                                        / f32::from(rect.size.width).max(1.))
                                    .clamp(0., 1.);
                                    t.go(frac as f64 * t.project.duration(), t.playing());
                                    cx.notify();
                                }
                            }),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(4.))
                                .bg(rgb(p.line))
                                .rounded_full()
                                .child(
                                    div()
                                        .w(relative(frac))
                                        .h(px(4.))
                                        .rounded_full()
                                        .bg(rgb(p.blue)),
                                ),
                        )
                        .child(
                            canvas(move |r, _, _| layout.set(r), |_, _, _, _| {})
                                .absolute()
                                .size_full(),
                        ),
                )
                .child(secondary(elapsed_label(duration), p));
        } else {
            playback = playback.child(secondary(
                format!(
                    "{} · {} × {}",
                    elapsed_label(duration),
                    source.width,
                    source.height
                ),
                p,
            ));
        }
        self.card(358.)
            .rounded(px(18.))
            .p(px(9.))
            .child(
                row()
                    .h(px(27.))
                    .mb(px(6.))
                    .gap(px(6.))
                    .child(glyph("dog-mark", 16., p.text))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("回看"))
                    .child(div().w(px(1.)).h(px(13.)).bg(rgb(p.line)))
                    .child(secondary(name, p).flex_1())
                    .child(
                        self.button("theme", "切换外观", Tap::Theme, cx)
                            .size(px(27.))
                            .child(glyph(if self.dark { "moon" } else { "sun" }, 17., p.text)),
                    )
                    .child(
                        self.button("close", "保存并关闭", Tap::Keep, cx)
                            .size(px(27.))
                            .child(glyph("close", 13., p.text)),
                    ),
            )
            .child(
                self.button("poster", "播放 / 暂停", Tap::Play, cx)
                    .h(self.viewport(190.))
                    .child(poster(338., f32::from(self.viewport(190.)))),
            )
            .child(playback)
            .child(div().h(px(1.)).bg(rgb(p.line)))
            .child(
                row()
                    .mt(px(8.))
                    .h(px(32.))
                    .gap(px(4.))
                    .child(
                        self.button("trash", "移到回收站…", Tap::Go(Page::Confirm), cx)
                            .size(px(32.))
                            .child(glyph("trash", 15., p.muted)),
                    )
                    .child(
                        self.button("again", "保留录制，再录一段", Tap::Repeat, cx)
                            .gap(px(6.))
                            .text_size(px(12.))
                            .child(glyph("redo", 15., p.text))
                            .child("再录一段"),
                    )
                    .child(spacer())
                    .child(
                        self.button("save", "保存项目", Tap::Keep, cx)
                            .w(px(70.))
                            .bg(rgb(p.well))
                            .child("保存项目"),
                    )
                    .child(
                        self.button("edit", "进入剪辑台", Tap::Edit, cx)
                            .w(px(102.))
                            .gap(px(6.))
                            .bg(rgb(p.blue))
                            .text_color(rgb(0xffffff))
                            .child("进入剪辑台")
                            .child(glyph("arrow-right", 12., 0xffffff)),
                    ),
            )
            .into_any_element()
    }
}
impl Render for Recorder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(self.dark);
        let content = match self.page {
            Page::Setup
            | Page::Mic
            | Page::Audio
            | Page::Camera
            | Page::Menu
            | Page::Quality
            | Page::Targets => self.setup(cx),
            Page::Live | Page::Memo => self.live(cx),
            Page::Tour(i) => self.walkthrough(i, cx),
            Page::Script => self.prompter(cx),
            Page::Preview => self.camera_view(cx),
            Page::Review | Page::Confirm | Page::Undo | Page::Saved => self.review(cx),
            Page::Area => self
                .selection
                .as_ref()
                .map(|s| s.view(cx))
                .unwrap_or_else(|| Empty.into_any_element()),
            Page::Freeze => Empty.into_any_element(),
            _ => {
                let label = match self.page {
                    Page::Countdown => format!(
                        "准备   {}",
                        self.deadline
                            .saturating_duration_since(Instant::now())
                            .as_secs_f32()
                            .ceil()
                    ),
                    Page::Saving => "正在保存…".into(),
                    _ => "正在启动…".into(),
                };
                self.card(220.)
                    .flex_row()
                    .h(px(48.))
                    .items_center()
                    .justify_center()
                    .gap(px(14.))
                    .child(label)
                    .when(self.page == Page::Countdown, |v| {
                        v.child(self.button("cancel", "取消", Tap::Close, cx).child("取消"))
                    })
                    .into_any_element()
            }
        };
        stack()
            .size_full()
            .track_focus(&self.focus)
            .font_family("Alibaba PuHuiTi 3.0")
            .text_size(px(13.))
            .text_color(rgb(p.text))
            .items_center()
            .line_height(px(19.))
            .on_key_down(cx.listener(Self::keys))
            .child(content)
            .when(!self.status.is_empty(), |v| {
                v.child(
                    row()
                        .w_full()
                        .mt(px(4.))
                        .bg(rgb(p.panel))
                        .rounded(px(10.))
                        .p(px(6.))
                        .text_size(px(12.))
                        .text_color(rgb(if self.dark { 0xff8888 } else { 0xb23e38 }))
                        .child(self.status.clone()),
                )
            })
    }
}
