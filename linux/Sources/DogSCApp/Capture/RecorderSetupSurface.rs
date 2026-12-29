//! The floating setup strip follows RecorderSetupSurface.swift. A separate
//! live strip keeps the stop control available even if a shortcut is occupied.
use dogsc::{
    capture::{self, Capture, Rect},
    editor,
    hotkeys::{Hotkey, Hotkeys},
    project::{Project, Result},
    session::Session,
    studio,
};
use glib::{clone, ControlFlow, Propagation};
use gtk::{
    prelude::*,
    Orientation::{Horizontal, Vertical},
    ResponseType as Response,
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

#[path = "RecorderSurface.rs"]
mod surface;
use surface::{card, set_icon, tool};
const CSS: &str = include_str!("RecorderSurface.css");

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Settings {
    #[serde(default)]
    language: u32,
    source_mode: u32,
    directory: PathBuf,
    fps: u32,
    delay: u32,
    cursor: bool,
    clicks: bool,
    minimize: bool,
    mic: Option<String>,
    system: Option<String>,
    camera: Option<String>,
}

impl Settings {
    fn path() -> PathBuf {
        glib::user_config_dir().join("dogsc/recorder.json")
    }

    fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|data| serde_json::from_slice::<Settings>(&data).ok())
            .filter(|s| {
                matches!(s.delay, 0 | 3 | 5)
                    && matches!(s.fps, 30 | 60)
                    && s.directory.is_absolute()
            })
            .unwrap_or_default()
    }

    fn save(&self) -> Result<()> {
        let path = Self::path();
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&file, self).map_err(|e| e.to_string())?;
        file.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            directory: super::folder(),
            language: 0,
            source_mode: 0,
            fps: 30,
            delay: 3,
            cursor: true,
            clicks: true,
            minimize: true,
            mic: None,
            system: None,
            camera: None,
        }
    }
}

fn error(parent: &gtk::Window, message: &str) {
    let dialog = gtk::MessageDialog::new(
        Some(parent),
        gtk::DialogFlags::MODAL,
        gtk::MessageType::Error,
        gtk::ButtonsType::Close,
        message,
    );
    dialog.run();
    dialog.close();
}

fn combo(items: &[&str], index: u32) -> gtk::ComboBoxText {
    let c = gtk::ComboBoxText::new();
    for label in items {
        c.append_text(label);
    }
    c.set_active(Some(index));
    c
}

fn dialog(window: &gtk::Window, title: &str, action: &str) -> gtk::Dialog {
    let d = gtk::Dialog::with_buttons(
        Some(title),
        Some(window),
        gtk::DialogFlags::MODAL,
        &[("取消", Response::Cancel), (action, Response::Ok)],
    );
    d.set_default_response(Response::Ok);
    surface::floating(d.upcast_ref());
    card(&d);
    d.set_default_size(312, -1);
    d.set_border_width(12);
    if let Some(ok) = d.widget_for_response(Response::Ok) {
        ok.style_context().add_class("primary");
    }
    d.set_position(gtk::WindowPosition::CenterOnParent);
    let content = d.content_area();
    content.set_border_width(6);
    content.set_spacing(8);
    let head = gtk::Box::new(Horizontal, 8);
    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.);
    label.style_context().add_class("card-title");
    head.pack_start(&label, true, true, 0);
    let close = tool("close", 12, "关闭", 24, 24);
    close.style_context().add_class("dismiss");
    close.connect_clicked(clone!(@weak d=>move|_|d.response(Response::Cancel)));
    head.add(&close);
    content.add(&head);
    content.add(&gtk::Separator::new(Horizontal));
    d
}

fn select_device(
    window: &gtk::Window,
    title: &str,
    devices: &[String],
    current: &Option<String>,
    default: bool,
) -> Option<Option<String>> {
    let d = dialog(window, title, "完成");
    let options = gtk::ComboBoxText::new();
    options.append(Some("off"), "关闭");
    if default && !devices.is_empty() {
        options.append(Some("default"), "跟随系统默认设备");
    }
    for id in devices {
        options.append(Some(id), id);
    }
    if !options.set_active_id(Some(current.as_deref().unwrap_or("off"))) {
        options.set_active(Some(0));
    }
    d.content_area().add(&options);
    if devices.is_empty() {
        d.content_area()
            .add(&gtk::Label::new(Some("未检测到可用设备，请连接后重试。")));
    }
    d.show_all();
    let result = (d.run() == Response::Ok).then(|| {
        options
            .active_id()
            .filter(|s| s != "off")
            .map(|s| s.to_string())
    });
    d.close();
    result
}

fn choose_file(window: &gtk::Window, title: &str, folder: &Path, dir: bool) -> Option<PathBuf> {
    let mode = if dir {
        gtk::FileChooserAction::SelectFolder
    } else {
        gtk::FileChooserAction::Open
    };
    let d = gtk::FileChooserDialog::with_buttons(
        Some(title),
        Some(window),
        mode,
        &[("取消", Response::Cancel), ("打开", Response::Ok)],
    );
    if folder.is_dir() {
        d.set_current_folder(folder);
    }
    let result = (d.run() == Response::Ok).then(|| d.filename()).flatten();
    d.close();
    result
}

fn settings(window: &gtk::Window, s: &Settings) -> Option<Settings> {
    let d = dialog(window, "文件与画质", "完成");
    let content = d.content_area();
    let language = combo(&["跟随系统", "简体中文", "English"], s.language.min(2));
    let fps = combo(&["30 帧 / 秒", "60 帧 / 秒"], u32::from(s.fps == 60));
    let delay = combo(
        &["无倒计时", "3 秒", "5 秒"],
        match s.delay {
            0 => 0,
            3 => 1,
            _ => 2,
        },
    );
    let folder = gtk::FileChooserButton::new("保存工程到", gtk::FileChooserAction::SelectFolder);
    if !folder.set_filename(&s.directory) {
        folder.set_tooltip_text(Some(&s.directory.display().to_string()));
    }
    let grid = gtk::Grid::new();
    grid.set_row_spacing(12);
    grid.set_column_spacing(24);
    for (i, (label, widget)) in [
        ("录制帧率", fps.upcast_ref::<gtk::Widget>()),
        ("倒计时", delay.upcast_ref()),
        ("语言 · Language", language.upcast_ref()),
        ("工程目录", folder.upcast_ref()),
    ]
    .into_iter()
    .enumerate()
    {
        let text = gtk::Label::new(Some(label));
        text.set_xalign(0.);
        grid.attach(&text, 0, i as i32, 1, 1);
        grid.attach(widget, 1, i as i32, 1, 1);
    }
    content.add(&grid);
    let check = |label: &str, value: bool| {
        let c = gtk::CheckButton::with_label(label);
        c.set_active(value);
        content.add(&c);
        c
    };
    let cursor = check("记录鼠标轨迹，剪辑时可调整指针", s.cursor);
    let clicks = check("记录区域内的鼠标点击并自动运镜", s.clicks);
    let minimize = check("开始时最小化录制条（避免录入画面）", s.minimize);
    content.add(&gtk::Separator::new(Horizontal));
    let hints = gtk::Label::new(Some(
        "Ctrl + Alt + S   停止录制       Ctrl + Alt + M   添加标记",
    ));
    hints.style_context().add_class("key-hint");
    hints.style_context().add_class("muted");
    content.add(&hints);
    d.show_all();
    let result = (d.run() == Response::Ok).then(|| Settings {
        fps: if fps.active() == Some(1) { 60 } else { 30 },
        delay: [0, 3, 5][delay.active().unwrap_or(1) as usize],
        language: language.active().unwrap_or(0),
        source_mode: s.source_mode,
        directory: folder.filename().unwrap_or_else(|| s.directory.clone()),
        cursor: cursor.is_active(),
        clicks: clicks.is_active(),
        minimize: minimize.is_active(),
        ..s.clone()
    });
    d.close();
    result
}

fn select_rect(
    window: &gtk::Window,
    items: Vec<(String, Rect)>,
    is_window: bool,
) -> Result<Option<(String, Rect)>> {
    if items.is_empty() {
        return Err("未找到可录制的目标，请先打开窗口再重试".into());
    }
    if !is_window && items.len() == 1 {
        return Ok(items.into_iter().next());
    }
    let d = dialog(
        window,
        if is_window {
            "选择窗口"
        } else {
            "选择显示器"
        },
        "继续",
    );
    let targets = gtk::ComboBoxText::new();
    for (name, (_, _, w, h)) in &items {
        targets.append_text(&format!(
            "{}    {} × {}",
            name.chars().take(50).collect::<String>(),
            w,
            h
        ));
    }
    targets.set_active(Some(0));
    d.content_area().add(&targets);
    if is_window {
        d.content_area().add(&gtk::Label::new(Some(
            "仅采集所选窗口的内容。录制时请保持窗口打开。",
        )));
    }
    d.show_all();
    let result = (d.run() == Response::Ok)
        .then(|| targets.active().map(|i| items[i as usize].clone()))
        .flatten();
    d.close();
    Ok(result)
}

struct Live {
    session: Session,
    keys: Option<Hotkeys>,
    prompter: Option<gtk::Window>,
}

struct Bar {
    window: gtk::Window,
    stack: gtk::Stack,
    mode: gtk::ComboBoxText,
    prefs: RefCell<Settings>,
    clock: gtk::Label,
    clock_button: gtk::Button,
    face: gtk::Box,
    live: gtk::Box,
    tools: gtk::Box,
    signal: gtk::Box,
    more: gtk::Button,
    grip: gtk::EventBox,
    progress: gtk::Label,
    cancel: gtk::Button,
    compact: Cell<bool>,
    paused: Cell<bool>,
    mark: gtk::Button,
    pause: gtk::Button,
    active: RefCell<Option<Live>>,
    deadline: Cell<Option<Instant>>,
    finishing: Cell<bool>,
}

impl Bar {
    fn set_paused(&self, paused: bool) {
        self.paused.set(paused);
        set_icon(
            &self.pause,
            if paused {
                "recorder-play"
            } else {
                "recorder-pause"
            },
            14,
        );
        self.pause
            .set_tooltip_text(Some(if paused { "继续" } else { "暂停" }));
        self.mark.set_sensitive(!paused);
        self.face.queue_draw();
    }
    fn layout_live(&self, compact: bool) {
        let changed = self.compact.replace(compact) != compact;
        // Keep the clock centre under the pointer across a double click.
        let offset = changed && self.stack.visible_child_name().as_deref() == Some("live");
        let (x, y) = self.window.position();
        let size = |small, full| if compact { small } else { full };
        if compact {
            self.live.style_context().add_class("compact")
        } else {
            self.live.style_context().remove_class("compact")
        }
        self.tools.set_visible(!compact);
        self.more.set_visible(!compact);
        self.live.set_size_request(size(136, 272), size(40, 48));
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
        self.stack.set_visible_child_name("live");
        self.window.resize(1, 1);
        if offset {
            self.window.move_(x + size(14, -14), y + size(4, -4));
        }
    }
    fn show(&self, page: &str) {
        self.grip.set_margin_end(4);
        self.stack.set_visible_child_name(page);
        self.window.resize(1, 1);
        self.window.deiconify();
        self.window.present();
    }
    fn edit(&self, p: Project) {
        let editor = match editor::try_open(p) {
            Ok(w) => w,
            Err(e) => {
                self.show("setup");
                error(&self.window, &e);
                return;
            }
        };
        self.window.hide();
        let bar = self.window.clone();
        editor.connect_destroy(move |_| {
            bar.deiconify();
            bar.present();
        });
        editor.show_all();
    }
    fn choose(&self, directory: bool) {
        let dir = self.prefs.borrow().directory.clone();
        let Some(path) = choose_file(
            &self.window,
            if directory {
                "打开 .dogscproject 工程目录"
            } else {
                "导入视频或打开 project.json"
            },
            &dir,
            directory,
        ) else {
            return;
        };
        match load(&path, &dir) {
            Ok(p) => self.edit(p),
            Err(e) => error(&self.window, &e),
        }
    }
    fn prepare(self: &Rc<Self>) -> Result<()> {
        let s = self.prefs.borrow().clone();
        let mut cfg = Capture {
            fps: s.fps,
            cursor: s.cursor,
            clicks: s.clicks,
            mic: s.mic.clone(),
            system: s.system.clone(),
            camera: s.camera.clone(),
            camera_mirror: studio::mirror_enabled(),
            beauty: studio::beauty(),
            ..Default::default()
        };
        let mode = self.mode.active().unwrap_or(0);
        let kind = ["整块屏幕", "单个窗口", "自选区域", "iOS 设备", "仅摄像头"][mode as usize];
        match mode {
            0 => {
                let Some((_, r)) = select_rect(&self.window, capture::monitors()?, false)? else {
                    return Ok(());
                };
                cfg.rect = Some(r);
            }
            1 => {
                let items = capture::windows()?
                    .into_iter()
                    .filter(|(n, _)| {
                        !n.starts_with("DogSC · 录制条  [") && !n.starts_with("DogSC · Recorder  [")
                    })
                    .collect();
                let Some((label, r)) = select_rect(&self.window, items, true)? else {
                    return Ok(());
                };
                cfg.rect = Some(r);
                cfg.window = Some(capture::window_id(&label).ok_or("无法识别窗口 ID")?);
            }
            2 => {
                self.window.hide();
                let bar = self.clone();
                glib::timeout_add_local_once(Duration::from_millis(170), move || {
                    match crate::area::select() {
                        Ok(Some(r)) => {
                            cfg.rect = Some(r);
                            bar.countdown(cfg, kind, s);
                        }
                        Ok(None) => bar.show("setup"),
                        Err(e) => {
                            bar.show("setup");
                            error(&bar.window, &e);
                        }
                    }
                });
                return Ok(());
            }
            _ => {
                let title = if mode == 3 {
                    "视频采集设备 · V4L2"
                } else {
                    "摄像头"
                };
                let Some(Some(device)) =
                    select_device(&self.window, title, &super::cameras(), &cfg.camera, false)
                else {
                    return Ok(());
                };
                if !studio::preview(&self.window, &device)? {
                    return Ok(());
                }
                cfg.camera = Some(device);
                cfg.camera_only = true;
                cfg.camera_mirror = studio::mirror_enabled();
                cfg.beauty = studio::beauty();
            }
        }
        self.countdown(cfg, kind, s);
        Ok(())
    }
    fn countdown(self: &Rc<Self>, cfg: Capture, kind: &'static str, s: Settings) {
        let end = Instant::now() + Duration::from_secs(s.delay.into());
        self.deadline.set(Some(end));
        self.progress.set_text(&format!("准备   {}", s.delay));
        self.cancel.show();
        self.show("progress");
        let bar = self.clone();
        glib::timeout_add_local(Duration::from_millis(75), move || {
            if bar.deadline.get() != Some(end) {
                return ControlFlow::Break;
            }
            let left = end.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                bar.progress
                    .set_text(&format!("准备   {}", left.as_secs() + 1));
                return ControlFlow::Continue;
            }
            let keys = Hotkeys::new();
            let minimize = s.minimize && keys.is_ok() && !cfg.camera_only;
            bar.progress.set_text("启动中…");
            if minimize {
                bar.window.iconify();
            }
            let (b, conf, prefs) = (bar.clone(), cfg.clone(), s.clone());
            glib::timeout_add_local_once(
                Duration::from_millis(if minimize { 220 } else { 1 }),
                move || {
                    if b.deadline.get() != Some(end) {
                        return;
                    }
                    b.deadline.set(None);
                    let start = Session::create(conf.clone(), &prefs.directory, None, kind)
                        .map(|(_, session)| session.with_desktop_style());
                    match start {
                        Err(e) => {
                            b.show("setup");
                            error(&b.window, &e);
                        }
                        Ok(session) => {
                            let prompter = if conf.camera_only {
                                studio::prompter()
                            } else {
                                None
                            };
                            let available = keys.is_ok();
                            *b.active.borrow_mut() = Some(Live {
                                session,
                                keys: keys.ok(),
                                prompter,
                            });
                            b.clock.set_text("00:00");
                            b.set_paused(false);
                            b.mark.set_tooltip_text(Some("添加标记 · Ctrl+Alt+M"));
                            for item in b.signal.children() {
                                b.signal.remove(&item);
                            }
                            let icon = dogsc::icons::icon(
                                if conf.mic.is_some() {
                                    "mic"
                                } else {
                                    "mic-muted"
                                },
                                14,
                            );
                            icon.style_context().add_class(if conf.mic.is_some() {
                                "accent"
                            } else {
                                "off"
                            });
                            b.signal.set_tooltip_text(Some(if conf.mic.is_some() {
                                "麦克风已启用"
                            } else {
                                "麦克风关闭"
                            }));
                            b.signal.set_center_widget(Some(&icon));
                            b.signal.show_all();
                            b.layout_live(false);
                            b.clock.set_tooltip_text(Some(if available {
                                "Ctrl+Alt+S 停止 · Ctrl+Alt+M 标记"
                            } else {
                                "全局快捷键已被占用，请用录制条操作"
                            }));
                            b.tick();
                        }
                    }
                },
            );
            ControlFlow::Break
        });
    }
    fn tick(self: &Rc<Self>) {
        let bar = self.clone();
        let mut marks = 0;
        let mut second = None;
        glib::timeout_add_local(Duration::from_millis(90), move || {
            let mut state = bar.active.borrow_mut();
            let Some(live) = state.as_mut() else {
                return ControlFlow::Break;
            };
            let mut stop = !live.session.running();
            if let Some(keys) = &mut live.keys {
                for key in keys.poll() {
                    match key {
                        Hotkey::Stop => stop = true,
                        Hotkey::Mark => live.session.mark(),
                    }
                }
            }
            if stop {
                drop(state);
                bar.stop();
                return ControlFlow::Break;
            }
            let seconds = live.session.elapsed() as u64;
            if second != Some(seconds) {
                second = Some(seconds);
                let time = format!("{:02}:{:02}", seconds / 60, seconds % 60);
                bar.clock.set_text(&time);
                bar.window.set_title(&format!("DogSC · {time}"));
            }
            if live.session.marks() != marks {
                marks = live.session.marks();
                bar.mark
                    .set_tooltip_text(Some(&format!("标记 {marks} · Ctrl+Alt+M")));
            }
            ControlFlow::Continue
        });
    }
    fn stop(self: &Rc<Self>) {
        if self.deadline.take().is_some() {
            self.show("setup");
            return;
        }
        let Some(live) = self.active.borrow_mut().take() else {
            return;
        };
        self.finishing.set(true);
        drop(live.keys);
        if let Some(p) = live.prompter {
            p.close();
        }
        self.window.set_title("DogSC · 录制条");
        self.progress.set_text("正在保存…");
        self.grip.set_margin_end(4);
        self.cancel.hide();
        self.stack.set_visible_child_name("progress");
        self.window.resize(1, 1);
        self.stack.set_sensitive(false);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(live.session.stop());
        });
        let bar = self.clone();
        glib::timeout_add_local(Duration::from_millis(50), move || {
            let result = match rx.try_recv() {
                Ok(v) => v,
                Err(std::sync::mpsc::TryRecvError::Empty) => return ControlFlow::Continue,
                Err(_) => Err("录制进程异常结束".into()),
            };
            bar.stack.set_sensitive(true);
            bar.finishing.set(false);
            bar.stack.set_visible_child_name("setup");
            bar.window.resize(1, 1);
            match result {
                Ok(p) => bar.edit(p),
                Err(e) => {
                    bar.show("setup");
                    error(&bar.window, &e);
                }
            }
            ControlFlow::Break
        });
    }
}

fn load(path: &Path, directory: &Path) -> Result<Project> {
    if path.is_dir()
        || matches!(
            path.file_name().and_then(|s| s.to_str()),
            Some("project.json" | "linux.json")
        )
    {
        Project::load(path)
    } else {
        let mut p = super::import_video(path, directory)?;
        dogsc::scene::apply_mac_defaults(&mut p);
        p.save()?;
        Ok(p)
    }
}

fn refresh_input(bar: &Bar, button: &gtk::Button, key: &str) {
    let p = bar.prefs.borrow();
    let camera_mode = bar.mode.active() == Some(4);
    let (glyph, label, enabled) = match (key, camera_mode) {
        ("mic", _) => ("mic", "麦克风", p.mic.is_some()),
        ("camera", true) => ("mirror", "镜像", studio::mirror_enabled()),
        ("camera", false) => ("camera", "摄像头画中画", p.camera.is_some()),
        (_, true) => (
            "sparkle",
            "美颜",
            studio::beauty() != studio::Beauty::default(),
        ),
        (_, false) => ("speaker", "系统声音", p.system.is_some()),
    };
    let name = if enabled || matches!(glyph, "mirror" | "sparkle") {
        glyph.to_owned()
    } else {
        format!("{glyph}-muted")
    };
    set_icon(button, &name, 16);
    button.set_tooltip_text(Some(&format!(
        "{label} · {}",
        if enabled { "开启" } else { "关闭" }
    )));
    button
        .style_context()
        .remove_class(if enabled { "off" } else { "accent" });
    button
        .style_context()
        .add_class(if enabled { "accent" } else { "off" });
}

fn input_menu(bar: &Rc<Bar>, button: &gtk::Button, key: &'static str, title: &str) {
    let (popover, list) = surface::popover(button, title, 290);
    button.connect_clicked(clone!(@weak bar=>move|anchor|{
        if bar.mode.active()==Some(4) && key!="mic" {
            if key=="camera" {studio::toggle_mirror()} else {studio::toggle_beauty()}
            refresh_input(&bar,anchor,key);
            return;
        }
        let prefs=bar.prefs.borrow().clone();
        let (current,devices)=match key {
            "mic"=>(prefs.mic,capture::audio_sources().0),
            "camera"=>(prefs.camera,super::cameras()),
            _=>(prefs.system,capture::audio_sources().1),
        };
        // Refresh on open, so a newly plugged device appears immediately.
        for row in list.children().into_iter().skip(1){list.remove(&row)}
        let mut choices=vec![("关闭".to_owned(),None)];
        if key!="camera"&&!devices.is_empty() {
            choices.push(("跟随系统默认设备".to_owned(),Some("default".to_owned())));
        }
        let empty=devices.is_empty();
        choices.extend(devices.into_iter().map(|name|(name.clone(),Some(name))));
        let alternatives=gtk::Box::new(Vertical,2);
        let scroll=gtk::ScrolledWindow::new(gtk::Adjustment::NONE,gtk::Adjustment::NONE);
        scroll.set_policy(gtk::PolicyType::Never,gtk::PolicyType::Automatic);
        scroll.set_propagate_natural_height(true);
        scroll.set_max_content_height(216);
        scroll.add(&alternatives);
        list.add(&scroll);
        for (label,value) in choices{
            let selected=value==current;
            let symbol=if selected{"check"}else if value.is_none(){"close"}else if key=="system"{"speaker"}else{key};
            let row=surface::row(symbol,&label,"");
            if selected{row.style_context().add_class("selected")}
            row.connect_clicked(clone!(@weak popover,@weak anchor,@weak bar=>move|_|{
                popover.hide();
                if let ("camera", Some(device))=(key,value.as_deref()){
                    match studio::picture_in_picture(&bar.window,device){
                        Ok(true)=>(),
                        Ok(false)=>return,
                        Err(e)=>{error(&bar.window,&e);return}
                    }
                }
                let mut prefs=bar.prefs.borrow_mut();
                match key{
                    "mic"=>prefs.mic=value.clone(),
                    "camera"=>prefs.camera=value.clone(),
                    _=>prefs.system=value.clone(),
                }
                let saved=prefs.save();
                drop(prefs);
                refresh_input(&bar,&anchor,key);
                if let Err(e)=saved{error(&bar.window,&e);}
            }));
            alternatives.add(&row);
        }
        if empty{
            let hint=gtk::Label::new(Some("未检测到可用设备，请连接后重试。"));
            hint.style_context().add_class("muted");
            hint.set_margin_top(6);
            hint.set_line_wrap(true);
            hint.set_max_width_chars(23);
            list.add(&hint);
        }
        if key=="camera"{
            list.add(&gtk::Separator::new(Horizontal));
            let camera_mode=surface::row("camera","单独录制摄像头…","");
            camera_mode.connect_clicked(clone!(@weak popover,@weak bar=>move|_|{
                popover.hide();
                bar.mode.set_active(Some(4));
            }));
            list.add(&camera_mode);
        }
        list.show_all();
        surface::popup(&popover,anchor);
    }));
}
fn build() -> Rc<Bar> {
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_widget_name("recorder");
    window.set_title("DogSC · 录制条");
    window.set_position(gtk::WindowPosition::Center);
    surface::floating(&window);
    let stack = gtk::Stack::new();
    stack.set_homogeneous(false);
    let setup = gtk::Box::new(Horizontal, 0);
    setup.set_size_request(332, 56);
    let live = gtk::Box::new(Horizontal, 0);
    let progress = gtk::Box::new(Horizontal, 8);
    progress.set_size_request(198, 48);
    stack.add_named(&setup, "setup");
    stack.add_named(&live, "live");
    stack.add_named(&progress, "progress");
    let prefs = Settings::load();
    let bar = Rc::new(Bar {
        window: window.clone(),
        stack,
        mode: combo(
            &["屏幕", "窗口", "区域", "设备", "相机"],
            prefs.source_mode.min(4),
        ),
        prefs: RefCell::new(prefs),
        live: live.clone(),
        tools: gtk::Box::new(Horizontal, 0),
        signal: gtk::Box::new(Horizontal, 0),
        face: gtk::Box::new(Horizontal, 9),
        clock_button: surface::button("收起或展开录制条", 90, 36),
        clock: gtk::Label::new(Some("00:00")),
        mark: tool("note", 16, "添加标记 · Ctrl+Alt+M", 36, 36),
        pause: tool("recorder-pause", 14, "暂停", 36, 36),
        more: tool("more", 15, "更多录制选项", 32, 36),
        grip: surface::grip(&window),
        progress: gtk::Label::new(None),
        cancel: tool("close", 14, "取消 · Esc", 32, 32),
        paused: Cell::new(false),
        compact: Cell::new(false),
        active: RefCell::new(None),
        deadline: Cell::new(None),
        finishing: Cell::new(false),
    });
    let outer = gtk::Box::new(Horizontal, 0);
    window.add(&outer);
    outer.add(&bar.stack);
    outer.add(&bar.grip);
    setup.add(&surface::mode_wheel(&bar));
    let divider = gtk::Separator::new(Vertical);
    divider.set_size_request(1, 20);
    divider.set_valign(gtk::Align::Center);
    divider.set_margin_start(5);
    setup.add(&divider);
    for (key, title) in [
        ("mic", "麦克风"),
        ("camera", "摄像头"),
        ("system", "系统声音"),
    ] {
        let b = surface::button("", 44, 44);
        refresh_input(&bar, &b, key);
        bar.mode
            .connect_changed(clone!(@weak bar, @weak b =>move |_|refresh_input(&bar,&b,key)));
        input_menu(&bar, &b, key, title);
        setup.add(&b);
    }
    let more = tool("more", 15, "录制设置、打开工程和导入视频", 44, 44);
    more.style_context().add_class("muted");
    let (popover, menu) = surface::popover(&more, "录制设置", 312);
    for (i, (symbol, name, shortcut)) in [
        ("settings", "文件与画质", "›"),
        ("folder-open", "打开工程", "Ctrl+O"),
        ("import", "导入视频", "Ctrl+I"),
        ("folder", "打开工程目录", ""),
        ("undo", "恢复中断的录制", ""),
        ("bolt", "新手引导", ""),
        ("close", "退出 DogSC", ""),
    ]
    .into_iter()
    .enumerate()
    {
        if matches!(i, 1 | 5 | 6) {
            menu.add(&gtk::Separator::new(Horizontal));
        }
        let b = surface::row(symbol, name, shortcut);
        b.connect_clicked(clone!(@weak bar, @weak popover => move |_|{
            popover.hide();
            match i {
                0=>{
                    let old=bar.prefs.borrow().clone();
                    if let Some(s)=settings(&bar.window,&old){
                        if let Err(e)=s.save(){error(&bar.window,&e);}
                        dogsc::localization::apply(s.language);
                        *bar.prefs.borrow_mut()=s;
                    }
                }
                1|2=>bar.choose(i==1),
                3=>{
                    let dir=&bar.prefs.borrow().directory;
                    if let Err(e)=std::fs::create_dir_all(dir).and_then(|_|std::process::Command::new("xdg-open").arg(dir).spawn()) {
                        error(&bar.window,&e.to_string());
                    }
                }
                4=>{
                    let directory=bar.prefs.borrow().directory.clone();
                    if let Some(path)=choose_file(&bar.window,"恢复 .dogscproject 录制",&directory,true){
                        match dogsc::recovery::recover(&path){
                            Ok(p)=>bar.edit(p),
                            Err(e)=>error(&bar.window,&e),
                        }
                    }
                }
                5=>crate::onboarding::show(&bar.window),
                _=>bar.window.close()
            }
        }));
        menu.add(&b);
    }
    menu.show_all();
    more.connect_clicked(move |btn| surface::popup(&popover, btn));
    setup.add(&more);

    let start = surface::take(false, &bar);
    start.set_margin_start(8);
    bar.mode.connect_changed(clone!(@weak bar,@weak start=>move|mode|{
        start.queue_draw();
        start.set_tooltip_text(Some(if mode.active()==Some(4){"预览摄像头 · Ctrl+R"}else{"开始录制 · Ctrl+R"}));
        let mut prefs=bar.prefs.borrow_mut();
        prefs.source_mode=mode.active().unwrap_or(0);
        if let Err(e)=prefs.save(){drop(prefs);error(&bar.window,&e);}
    }));
    start.connect_clicked(clone!(@weak bar=>move|_|{
        if let Err(e)=bar.prepare(){error(&bar.window,&e);}
    }));
    setup.add(&start);
    let spinner = gtk::Spinner::new();
    spinner.set_margin_start(16);
    spinner.set_size_request(18, 18);
    spinner.start();
    progress.add(&spinner);
    bar.progress.style_context().add_class("progress");
    progress.pack_start(&bar.progress, true, true, 0);
    bar.cancel
        .connect_clicked(clone!(@weak bar=>move|_|bar.stop()));
    progress.add(&bar.cancel);
    bar.clock.style_context().add_class("clock");
    bar.face.set_halign(gtk::Align::Center);
    bar.face.add(&surface::indicator(&bar));
    bar.face.add(&bar.clock);
    bar.clock_button.add(&bar.face);
    bar.clock_button
        .connect_clicked(clone!(@weak bar=>move|_|bar.layout_live(!bar.compact.get())));
    live.add(&bar.clock_button);
    bar.signal.set_size_request(28, 36);
    bar.tools.add(&bar.signal);
    bar.mark.connect_clicked(clone!(@weak bar=>move|_|{
        if let Some(rec)=bar.active.borrow_mut().as_mut(){rec.session.mark();};
    }));
    bar.tools.add(&bar.mark);
    live.add(&bar.tools);
    bar.pause.connect_clicked(clone!(@weak bar=>move|_|{
        let result=bar.active.borrow_mut().as_mut().map(|rec|{
            rec.session.toggle_pause().map(|_|rec.session.paused())
        });
        match result {
            Some(Ok(paused))=>bar.set_paused(paused),
            Some(Err(e))=>error(&bar.window,&e),
            None=>()
        }
    }));
    live.add(&bar.pause);
    bar.more.style_context().add_class("muted");
    let (menu_pop, menu) = surface::popover(&bar.more, "录制操作", 248);
    let mark = surface::row("bookmark", "添加录制标记", "Ctrl+Alt+M");
    bar.mark
        .bind_property("sensitive", &mark, "sensitive")
        .sync_create()
        .build();
    mark.connect_clicked(clone!(@weak bar,@weak menu_pop=>move|_|{
        menu_pop.hide();
        bar.mark.emit_clicked();
    }));
    menu.add(&mark);
    menu.add(&gtk::Separator::new(Horizontal));
    let compact = surface::row("fit", "收起录制条", "");
    compact.connect_clicked(clone!(@weak bar,@weak menu_pop=>move|_|{
        menu_pop.hide();
        bar.layout_live(true);
    }));
    let minimize = surface::row("arrow-down", "最小化录制条", "");
    minimize.connect_clicked(clone!(@weak window,@weak menu_pop=>move|_|{
        menu_pop.hide();
        window.iconify();
    }));
    menu.add(&compact);
    menu.add(&minimize);
    menu.show_all();
    bar.more
        .connect_clicked(move |btn| surface::popup(&menu_pop, btn));
    live.add(&bar.more);
    let stop = surface::take(true, &bar);
    stop.connect_clicked(clone!(@weak bar=>move|_|bar.stop()));
    live.add(&stop);

    window.connect_key_press_event(clone!(@weak bar=> @default-return Propagation::Proceed, move|_,e|{
        if bar.stack.visible_child_name().as_deref()==Some("setup") && e.state().contains(gdk::ModifierType::CONTROL_MASK) {
            match e.keyval(){
                gdk::keys::constants::o=>bar.choose(true),
                gdk::keys::constants::i=>bar.choose(false),
                gdk::keys::constants::r=>start.emit_clicked(),
                _=>return Propagation::Proceed
            }
            return Propagation::Stop;
        }
        if e.keyval()==gdk::keys::constants::Escape && bar.deadline.get().is_some(){
            bar.stop();return Propagation::Stop;
        }
        Propagation::Proceed
    }));
    window.connect_delete_event(
        clone!(@weak bar=> @default-return Propagation::Proceed, move|_,_|{
            if bar.finishing.get(){return Propagation::Stop;}
            if bar.active.borrow().is_some() || bar.deadline.get().is_some() {
                bar.stop(); return Propagation::Stop;
            }
            Propagation::Proceed
        }),
    );
    window.connect_destroy(|_| gtk::main_quit());
    bar
}

pub fn run(path: Option<PathBuf>) -> Result<()> {
    crate::fonts::register();
    gtk::init().map_err(|e| format!("无法连接图形桌面 · {e}"))?;
    gstreamer::init().map_err(|e| e.to_string())?;
    dogsc::localization::install(Settings::load().language);
    glib::set_application_name("DogSC");
    if let Ok(icon) = gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Resources/AppIconMaster.png"
    )))) {
        gtk::Window::set_default_icon(&icon);
    }
    install_style()?;
    let bar = build();
    bar.window.show_all();
    bar.show("setup");
    if let Some(path) = path {
        bar.edit(load(&path, &super::folder())?);
    } else {
        crate::onboarding::first_launch(&bar.window);
    }
    gtk::main();
    Ok(())
}

fn install_style() -> Result<()> {
    let css = gtk::CssProvider::new();
    css.load_from_data(CSS.as_bytes())
        .map_err(|e| e.to_string())?;
    gtk::StyleContext::add_provider_for_screen(
        &gdk::Screen::default().ok_or("没有可用的桌面")?,
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Command, thread};
    use x11rb::{
        connection::Connection,
        protocol::{xproto, xtest::ConnectionExt},
    };

    fn wait_for(test: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(12);
        while !test() {
            assert!(
                Instant::now() < deadline,
                "GTK did not reach the requested state"
            );
            glib::MainContext::default().iteration(false);
            thread::sleep(Duration::from_millis(3));
        }
    }

    fn screenshot(window: &gtk::Window, name: &str) {
        if let Some(folder) = env::var_os("DOGSC_RECORDER_SCREENSHOTS") {
            window.check_resize();
            let (w, h) = window.size();
            let frame = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).unwrap();
            window.draw(&cairo::Context::new(&frame).unwrap());
            let mut file =
                std::fs::File::create(Path::new(&folder).join(format!("{name}.png"))).unwrap();
            frame.write_to_png(&mut file).unwrap();
        }
    }
    fn check_size(bar: &Bar, name: &str, expected: (i32, i32)) {
        let ready = Instant::now() + Duration::from_millis(220);
        wait_for(|| Instant::now() >= ready);
        screenshot(&bar.window, name);
        assert_eq!(
            bar.window.size(),
            expected,
            "Unexpected dimensions on {name}"
        );
    }
    fn visible_menu() -> Option<gtk::Window> {
        gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .find(|w| w.widget_name() == "recorder-menu" && w.is_visible())
    }

    #[test]
    fn area_to_editor() {
        let tmp = tempfile::tempdir().unwrap();
        if env::var_os("DOGSC_GUI_SANDBOX").is_none() {
            let status = Command::new("xvfb-run")
                .args(["-a", "-s", "-screen 0 1366x768x24 -nolisten tcp"])
                .arg(format!("/proc/{}/exe", std::process::id()))
                .arg("--exact")
                .arg("--nocapture")
                .arg(thread::current().name().unwrap())
                .env("DOGSC_GUI_SANDBOX", "1")
                .env("XDG_SESSION_TYPE", "x11")
                .env("XDG_CONFIG_HOME", tmp.path())
                .env("GSETTINGS_BACKEND", "memory")
                .env("PULSE_SERVER", "unix:/nonexistent")
                .env("GDK_SCALE", "1")
                .env("GDK_BACKEND", "x11")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        crate::fonts::register();
        gtk::init().unwrap();
        gstreamer::init().unwrap();
        install_style().unwrap();
        let bar = build();
        bar.window.show_all();
        bar.show("setup");
        let (conn, screen) = x11rb::connect(None).unwrap();
        conn.xtest_fake_input(
            xproto::MOTION_NOTIFY_EVENT,
            0,
            0,
            conn.setup().roots[screen].root,
            3,
            3,
            0,
        )
        .unwrap()
        .check()
        .unwrap();
        check_size(&bar, "setup", (358, 56));

        let setup = bar
            .stack
            .visible_child()
            .unwrap()
            .downcast::<gtk::Box>()
            .unwrap();
        for (index, name, width) in [(5, "settings", 312), (2, "mic", 290)] {
            let button = setup.children()[index]
                .clone()
                .downcast::<gtk::Button>()
                .unwrap();
            button.emit_clicked();
            let ready = Instant::now() + Duration::from_millis(150);
            wait_for(|| Instant::now() >= ready && visible_menu().is_some());
            let menu = visible_menu().unwrap();
            screenshot(&menu, name);
            assert_eq!(menu.size().0, width);
            assert!(menu.position().1 >= bar.window.position().1 + bar.window.size().1);
            // Outside click for the settings menu. Click the selected "off"
            // option for a microphone in a session without PulseAudio.
            let (x, y) = menu.position();
            if index == 2 {
                conn.xtest_fake_input(
                    xproto::MOTION_NOTIFY_EVENT,
                    0,
                    0,
                    conn.setup().roots[screen].root,
                    (x + 100) as i16,
                    (y + 64) as i16,
                    0,
                )
                .unwrap()
                .check()
                .unwrap();
            }
            for event in [xproto::BUTTON_PRESS_EVENT, xproto::BUTTON_RELEASE_EVENT] {
                conn.xtest_fake_input(event, 1, 0, 0, 0, 0, 0)
                    .unwrap()
                    .check()
                    .unwrap();
            }
            wait_for(|| visible_menu().is_none());
        }
        glib::timeout_add_local_once(Duration::from_millis(200), || {
            let d = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Dialog>().ok())
                .find(|w| w.is_visible())
                .unwrap();
            screenshot(d.upcast_ref(), "quality");
            d.response(Response::Cancel);
        });
        assert!(settings(&bar.window, &bar.prefs.borrow()).is_none());
        bar.mode.set_active(Some(4));
        check_size(&bar, "camera", (358, 56));
        bar.prefs.replace(Settings {
            directory: tmp.path().into(),
            delay: 0,
            minimize: false,
            ..Default::default()
        });
        bar.prefs.borrow().save().unwrap();
        assert_eq!(Settings::load().directory, tmp.path());
        bar.mode.set_active(Some(2));
        // Drive the actual pointer on a private virtual desktop. Drag from
        // bottom-right to top-left to exercise reverse selections.
        let inputs = thread::spawn(|| {
            let (conn, screen) = x11rb::connect(None).unwrap();
            let root = conn.setup().roots[screen].root;
            thread::sleep(Duration::from_millis(650));
            for (kind, button, x, y) in [
                (xproto::MOTION_NOTIFY_EVENT, 0, 360, 290),
                (xproto::BUTTON_PRESS_EVENT, 1, 0, 0),
                (xproto::MOTION_NOTIFY_EVENT, 0, 40, 50),
                (xproto::BUTTON_RELEASE_EVENT, 1, 0, 0),
            ] {
                conn.xtest_fake_input(kind, button, 0, root, x, y, 0)
                    .unwrap()
                    .check()
                    .unwrap();
                thread::sleep(Duration::from_millis(70));
            }
        });
        let watchdog = glib::timeout_add_local_once(Duration::from_secs(15), || {
            eprintln!("Timed out while selecting the area");
            std::process::exit(1);
        });
        bar.prepare().unwrap();
        wait_for(|| {
            bar.active
                .borrow()
                .as_ref()
                .is_some_and(|r| r.session.elapsed() > 0.7)
        });
        inputs.join().unwrap();
        watchdog.remove();
        check_size(&bar, "live", (300, 48));
        bar.mark.emit_clicked();
        bar.pause.emit_clicked();
        assert!(bar.active.borrow().as_ref().unwrap().session.paused());
        check_size(&bar, "paused", (300, 48));
        let (x, y) = bar.window.position();
        bar.clock_button.emit_clicked();
        check_size(&bar, "mini", (162, 40));
        assert_eq!(bar.window.position(), (x + 14, y + 4));
        bar.clock_button.emit_clicked();
        check_size(&bar, "expanded", (300, 48));
        assert_eq!(bar.window.position(), (x, y));
        bar.pause.emit_clicked();
        wait_for(|| {
            bar.active
                .borrow()
                .as_ref()
                .is_some_and(|r| r.session.elapsed() > 1.55)
        });
        bar.stop();
        wait_for(|| !bar.finishing.get());
        assert!(!bar.window.is_visible());
        let path = tmp
            .path()
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let p = Project::load(&path).unwrap();
        assert_eq!(p.segments.len(), 2);
        assert_eq!(p.markers.len(), 1);
        assert_eq!((p.sources[0].width, p.sources[0].height), (320, 240));
        let editor = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .find(|w| w.widget_name() == "dogsc-editor")
            .unwrap();
        editor.close();
        wait_for(|| bar.window.is_visible());
        bar.window.hide();
    }
}
