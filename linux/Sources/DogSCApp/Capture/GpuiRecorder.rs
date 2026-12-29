//! GPUI recorder window. Media ownership stays in Session, including pause
//! boundaries, XComposite targets, event capture and the recovery journal.
use super::*;
use crate::{
    capture::{self, Capture, CaptureCodec, CaptureResolution, Rect},
    hotkeys::{Hotkey, Hotkeys},
    project::Result,
    session::Session,
    studio,
};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Instant,
};
#[path = "GpuiCameraBubble.rs"]
mod camera_bubble;
#[path = "GpuiRecorderInput.rs"]
mod editing;
#[path = "MicrophoneRecorder.rs"]
mod microphone;
#[path = "RecorderSettings.rs"]
mod preferences;
#[path = "GpuiSelection.rs"]
mod selection;
#[path = "GpuiTake.rs"]
mod take;
#[path = "GpuiRecorderView.rs"]
mod view;
pub(in crate::workspace) use preferences::{PreviewShape, Settings};
use take::Take;

const MODES: [(&str, &str, &str); 5] = [
    ("display", "屏幕", "整块屏幕"),
    ("window", "窗口", "单个窗口"),
    ("region", "区域", "自选区域"),
    ("device", "设备", "视频采集设备"),
    ("camera", "相机", "仅摄像头"),
];
fn elapsed_label(seconds: f64) -> String {
    let n = seconds.max(0.) as u64;
    if n >= 3600 {
        format!("{:02}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
    } else {
        format!("{:02}:{:02}", n / 60, n % 60)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Setup,
    Menu,
    Tour(usize),
    Quality,
    Mic,
    Audio,
    Camera,
    Preview,
    Targets,
    Freeze,
    Area,
    Countdown,
    Starting,
    Live,
    Script,
    Memo,
    Saving,
    Review,
    Confirm,
    Undo,
    Saved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecorderAction {
    Show,
    Hide,
    Focus,
    Review,
    Selecting,
}

impl Page {
    fn action(self) -> RecorderAction {
        match self {
            Self::Setup | Self::Menu | Self::Quality | Self::Mic | Self::Camera | Self::Audio => {
                RecorderAction::Hide
            }
            Self::Freeze | Self::Area | Self::Targets => RecorderAction::Selecting,
            Self::Review | Self::Confirm | Self::Undo | Self::Saved => RecorderAction::Review,
            Self::Countdown
            | Self::Starting
            | Self::Live
            | Self::Memo
            | Self::Script
            | Self::Saving
            | Self::Preview
            | Self::Tour(_) => RecorderAction::Focus,
        }
    }
}
#[derive(Clone, Copy)]
enum Picker {
    Project,
    Video,
    Recover,
    Folder,
}
#[derive(Clone)]
struct Target {
    label: String,
    rect: Option<Rect>,
    id: Option<u32>,
    camera: Option<String>,
}
enum Transfer {
    Started(Box<Session>),
    Finished(Box<Project>),
}
struct Recorder {
    page: Page,
    prefs: Settings,
    codec_support: Option<[bool; 3]>,
    resolution_open: bool,
    meter: microphone::InputMeter,
    focus: FocusHandle,
    dark: bool,
    compact: bool,
    options: Vec<String>,
    targets: Vec<Target>,
    pending: Option<Capture>,
    take_preferences: Option<Settings>,
    transfer: Option<Receiver<Result<Transfer>>>,
    session: Option<Session>,
    keys: Option<Hotkeys>,
    review: Option<Take>,
    camera: Option<view::camera::Studio>,
    bubble: Option<WindowHandle<camera_bubble::Bubble>>,
    deadline: Instant,
    status: String,
    health_warning: Option<String>,
    selection: Option<selection::Selection>,
    anchor: Point<Pixels>,
    viewport_loss: f32,
    memo: input::Field,
    script: editing::Prompter,
    hidden: bool,
    waiting_for_editor: bool,
    beside_editor: bool,
    choosing_path: bool,
    below_preferences: bool,
    placed: bool,
}

fn recorder_window(cx: &App) -> Option<WindowHandle<Recorder>> {
    cx.windows()
        .into_iter()
        .find_map(|w| w.downcast::<Recorder>())
}

/// Only a focused editor from this process can annotate its own live take.
pub(super) fn editor_activity(action: crate::keyboard::Activity, window: &Window, cx: &mut App) {
    if !window.is_window_active() || window.window_handle().downcast::<Workspace>().is_none() {
        return;
    }
    let Some(handle) = recorder_window(cx) else {
        return;
    };
    let b = window.bounds();
    let scale = window.scale_factor();
    let bounds = (
        (f32::from(b.origin.x) * scale).round() as i32,
        (f32::from(b.origin.y) * scale).round() as i32,
        (f32::from(b.size.width) * scale).round() as u32,
        (f32::from(b.size.height) * scale).round() as u32,
    );
    let _ = handle.update(cx, |recorder, _, _| {
        if let Some(session) = &mut recorder.session {
            session.editor_activity(action, bounds, |target| {
                use x11rb::protocol::xproto::ConnectionExt as _;
                let focused = || {
                    x11rb::connect(None)
                        .ok()?
                        .0
                        .get_input_focus()
                        .ok()?
                        .reply()
                        .ok()
                        .map(|reply| reply.focus)
                };
                focused() == Some(target)
            });
        }
    });
}

pub(super) fn sync_preferences(cx: &mut App) {
    let Some(handle) = recorder_window(cx) else {
        return;
    };
    let _ = handle.update(cx, |recorder, window, cx| {
        let next = Settings::load();
        if next.mic != recorder.prefs.mic {
            recorder.meter.dismiss();
            if recorder.page == Page::Mic {
                recorder.meter.open();
            }
        }
        recorder.prefs = next;
        recorder.dark = settings::dark();
        if matches!(recorder.page, Page::Quality | Page::Mic) {
            recorder.layout(window, cx);
        }
        cx.notify();
    });
}

pub(super) fn replay_intro(cx: &mut App) -> ProjectResult<()> {
    if recorder_window(cx).is_none() {
        open_recorder(cx)?;
    }
    let handle = recorder_window(cx).ok_or("无法打开录制条")?;
    handle
        .update(cx, |recorder, window, cx| {
            if !matches!(
                recorder.action(),
                RecorderAction::Show | RecorderAction::Hide
            ) && !matches!(recorder.page, Page::Tour(_))
            {
                return Err("请先完成录制或关闭当前录制面板，再查看新手引导。".to_string());
            }
            recorder.restore(window, cx);
            recorder.show(Page::Tour(0), window, cx);
            window.activate_window();
            Ok(())
        })
        .map_err(|e| e.to_string())?
}

fn has_editor(cx: &App) -> bool {
    cx.windows()
        .iter()
        .any(|w| w.downcast::<Workspace>().is_some())
}

pub(super) fn recorder_title(cx: &App) -> &'static str {
    let action = recorder_window(cx)
        .and_then(|w| w.read(cx).ok())
        .map_or(RecorderAction::Show, Recorder::action);
    match action {
        RecorderAction::Show => "显示录制条",
        RecorderAction::Hide => "隐藏录制条",
        RecorderAction::Focus => "显示录制控件",
        RecorderAction::Review => "回看录制",
        RecorderAction::Selecting => "正在选择录制范围",
    }
}

/// The editor keeps its document, undo stack and playback graph. Only toggle
/// an idle recorder. A running session or pending take keeps its own window.
pub(super) fn toggle_recorder(cx: &mut App) -> ProjectResult<()> {
    let Some(handle) = recorder_window(cx) else {
        return open_recorder(cx);
    };
    handle
        .update(cx, |recorder, window, cx| match recorder.action() {
            // Window-manager minimization can race GPUI focus notifications.
            // A second hide would leave the strip inaccessible on this click.
            RecorderAction::Hide if selection::visible(window) == Some(false) => {
                recorder.restore(window, cx);
            }
            RecorderAction::Hide => recorder.hide_beside_editor(window, cx),
            RecorderAction::Selecting => (),
            RecorderAction::Show | RecorderAction::Focus | RecorderAction::Review => {
                recorder.restore(window, cx);
            }
        })
        .map_err(|e| e.to_string())
}

pub(super) fn open_recorder(cx: &mut App) -> Result<()> {
    let bounds = Bounds::centered_at(
        desktop::current(cx).bounds.center(),
        size(px(358.), px(102.)),
    );
    cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            kind: WindowKind::Floating,
            window_decorations: Some(WindowDecorations::Client),
            window_background: WindowBackgroundAppearance::Transparent,
            app_id: Some("dogsc".into()),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| Recorder::new(bounds.origin, window, cx)),
    )
    .map_err(|e| e.to_string())?;
    cx.refresh_windows();
    Ok(())
}
impl Recorder {
    fn action(&self) -> RecorderAction {
        if self.choosing_path {
            return RecorderAction::Selecting;
        }
        match self.page.action() {
            RecorderAction::Hide
                if self.pending.is_some()
                    || self.transfer.is_some()
                    || self.session.is_some()
                    || self.camera.is_some()
                    || self.review.is_some() =>
            {
                RecorderAction::Focus
            }
            RecorderAction::Hide if self.waiting_for_editor => RecorderAction::Show,
            other => other,
        }
    }
    fn hide_beside_editor(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !has_editor(cx) || self.action() != RecorderAction::Hide {
            return;
        }
        if self.page != Page::Setup {
            self.show(Page::Setup, w, cx);
        }
        self.waiting_for_editor = true;
        self.meter.dismiss();
        w.minimize_window();
        cx.refresh_windows();
    }
    fn restore(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.waiting_for_editor = false;
        self.hidden = false;
        selection::map(w, true);
        cx.refresh_windows();
    }
    fn shortcut(&self) -> (&'static str, &'static str, f32) {
        if self.beside_editor {
            ("隐藏录制条", "chevron-down", 106.)
        } else if self.recent().is_some() {
            ("继续剪辑", "panel-left", 94.)
        } else {
            ("打开项目…", "folder", 107.)
        }
    }
    fn new(anchor: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_window_title("DogSC · 录制条");
        selection::initialize(window);
        selection::place(window, anchor);
        cx.defer_in(window, |this, w, cx| {
            selection::initialize(w);
            this.layout(w, cx);
        });
        let focus = cx.focus_handle();
        window.focus(&focus);
        cx.observe_window_activation(window, |this, w, cx| {
            // The window manager can also restore the strip via the taskbar.
            if w.is_window_active()
                && this.waiting_for_editor
                && selection::visible(w) == Some(true)
            {
                this.waiting_for_editor = false;
                cx.refresh_windows();
            }
        })
        .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| {
                if this.page == Page::Setup {
                    return true;
                }
                this.escape(window, cx);
                false
            })
            .unwrap_or(true)
        });
        cx.spawn_in(window, async move |this, cx| {
            let mut ms = 45;
            loop {
                Timer::after(Duration::from_millis(ms)).await;
                match this.update_in(cx, |this, window, cx| this.tick(window, cx)) {
                    Ok(next) => ms = next,
                    Err(_) => break,
                }
            }
        })
        .detach();
        let mut prefs = Settings::load();
        prefs.source_mode = prefs.source_mode.min(4);
        Self {
            page: Page::Setup,
            prefs,
            codec_support: None,
            resolution_open: false,
            meter: microphone::InputMeter::default(),
            focus,
            dark: settings::dark(),
            compact: false,
            options: vec![],
            targets: vec![],
            pending: None,
            take_preferences: None,
            transfer: None,
            session: None,
            keys: None,
            review: None,
            camera: None,
            bubble: None,
            deadline: Instant::now(),
            status: String::new(),
            health_warning: None,
            selection: None,
            anchor,
            viewport_loss: 0.,
            memo: input::Field::default(),
            script: editing::Prompter::new(),
            hidden: false,
            waiting_for_editor: false,
            beside_editor: has_editor(cx),
            choosing_path: false,
            below_preferences: false,
            placed: false,
        }
    }
    fn recent(&self) -> Option<&Path> {
        self.prefs.recent_project.as_deref().filter(|p| p.is_dir())
    }
    fn remember(&mut self, path: &Path) {
        self.prefs.recent_project = Some(path.to_owned());
        self.persist();
    }
    fn persist(&mut self) {
        if let Err(e) = self.prefs.save() {
            self.status = format!("无法保存设置 · {e}")
        }
    }
    fn cycle(&mut self, step: i32) {
        self.prefs.source_mode = (self.prefs.source_mode as i32 + step).rem_euclid(5) as u32;
        self.persist();
    }
    fn offset(&self, scale: f32) -> Point<Pixels> {
        // RecorderIslandLayout keeps the clock fixed when collapsing, and
        // the recording controls do not move when a wider card opens below.
        let (dx, dy) = match self.page {
            Page::Live if self.compact => (14., 4.),
            Page::Memo => (-18., 0.),
            Page::Script if self.session.is_some() => (-45., 0.),
            _ => (0., 0.),
        };
        point(
            px((dx * scale).round() / scale),
            px((dy * scale).round() / scale),
        )
    }
    fn remember_anchor(&mut self, w: &Window) {
        if matches!(self.page, Page::Setup | Page::Live) && !self.hidden {
            self.anchor = w.bounds().origin - self.offset(w.scale_factor());
        }
    }
    fn show(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        self.resolution_open = false;
        if page == Page::Quality && self.codec_support.is_none() {
            let probe = cx
                .background_executor()
                .spawn(async { CaptureCodec::ALL.map(|codec| codec.encoder().is_ok()) });
            cx.spawn(async move |this, cx| {
                let available = probe.await;
                let _ = this.update(cx, |this, cx| {
                    this.codec_support = Some(available);
                    cx.notify();
                });
            })
            .detach();
        }
        if page == Page::Mic {
            self.meter.open();
        } else if page != Page::Setup || self.page != Page::Mic {
            self.meter.dismiss();
        }
        if page != Page::Preview {
            if let Some(camera) = self.camera.take() {
                if let Some(image) = camera.image {
                    crate::workspace::release_image(w, image);
                }
            }
        }
        if self.page == Page::Script && page != Page::Script {
            self.script.running = None;
            self.script.save();
        }
        self.remember_anchor(w);
        if self.page == Page::Area && page != Page::Area {
            selection::set_fullscreen(w, false);
        }
        if page != Page::Area {
            if let Some(area) = self.selection.take() {
                crate::workspace::release_image(w, area.image);
            }
        }
        if page == Page::Setup {
            self.pending = None;
            self.take_preferences = None;
            if let Some(take) = self.review.take() {
                take.unload(w)
            }
        }
        self.page = page;
        self.status.clear();
        if self.hidden {
            selection::map(w, true);
            self.hidden = false;
        }
        self.layout(w, cx);
        if self.beside_editor {
            cx.refresh_windows();
        }
        cx.notify();
    }
    fn viewport(&self, height: f32) -> Pixels {
        px(height - self.viewport_loss)
    }
    fn layout(&mut self, w: &mut Window, cx: &App) {
        self.viewport_loss = 0.;
        let menu_height = |n: usize| 116. + 34. * n.clamp(1, 8) as f32;
        let (width, height) = match self.page {
            Page::Setup => (358., 102.),
            Page::Menu => (358., 422.),
            Page::Tour(_) => (490., 304.),
            Page::Quality => (358., 373. + self.quality_extra()),
            Page::Preview => (502., 424.),
            Page::Targets => (358., menu_height(self.targets.len())),
            Page::Mic => (358., self.microphone_height()),
            Page::Camera | Page::Audio => (358., menu_height(self.options.len() + 1)),
            Page::Freeze => (1., 1.),
            Page::Area => {
                if let Some(a) = &self.selection {
                    selection::set_fullscreen(w, true);
                    w.resize(a.bounds);
                    selection::shape(w, self, a.bounds);
                    selection::place(w, point(px(0.), px(0.)));
                }
                return;
            }
            Page::Live if self.compact => (162., 40.),
            Page::Live => (300., 48.),
            Page::Memo => (336., 176.),
            Page::Script => (390., if self.session.is_some() { 476. } else { 420. }),
            Page::Review => (358., 324.),
            Page::Confirm => (336., 162.),
            Page::Undo | Page::Saved => (288., 60.),
            _ => (220., 48.),
        };
        let extra = if self.status.is_empty() { 0. } else { 54. };
        let mut dims = size(px(width), px(height + extra));
        let area = w
            .display(cx)
            .or_else(|| cx.primary_display())
            .map(|d| d.bounds());
        let scale = w.scale_factor();
        let mut origin = self.anchor + self.offset(scale);
        if let Some(b) = area {
            let corner = matches!(
                self.page,
                Page::Review | Page::Confirm | Page::Undo | Page::Saved
            );
            let work = desktop::for_strip(b, self.anchor, scale);
            // Keep the buttons at their normal size on short displays.
            // Only the scrollable list, script or video viewport contracts.
            let fixed = match self.page {
                Page::Mic => 164. + self.wave_height(),
                Page::Menu | Page::Targets | Page::Audio | Page::Camera => 150.,
                Page::Quality => 169.,
                Page::Review => 168.,
                Page::Preview | Page::Script => 194.,
                _ => height,
            };
            self.viewport_loss =
                (height + extra - f32::from(work.size.height)).clamp(0., (height - fixed).max(0.));
            dims.height = self.viewport(height + extra);
            origin = selection::position(work, origin, dims, scale, corner);
        }
        w.resize(dims);
        selection::shape(w, self, dims);
        selection::place(w, origin);
    }
    fn error(&mut self, m: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.hidden {
            selection::map(w, true);
            self.hidden = false;
        }
        if matches!(
            self.page,
            Page::Freeze
                | Page::Starting
                | Page::Saving
                | Page::Area
                | Page::Countdown
                | Page::Preview
        ) {
            self.show(Page::Setup, w, cx);
        }
        self.status = m;
        self.layout(w, cx);
        cx.notify();
    }
    fn escape(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match self.page {
            Page::Confirm | Page::Undo => self.show(Page::Review, w, cx),
            Page::Review => self.keep(w, cx),
            Page::Live => self.stop(w, cx),
            Page::Memo => self.show(Page::Live, w, cx),
            Page::Script if self.session.is_some() => self.show(Page::Live, w, cx),
            Page::Starting | Page::Saving => (),
            Page::Setup => w.remove_window(),
            _ => self.show(Page::Setup, w, cx),
        }
    }
    fn capture(&self) -> Capture {
        Capture {
            fps: self.prefs.fps,
            encoding: self.prefs.encoding.for_target(self.prefs.source_mode == 1),
            cursor: self.prefs.cursor,
            clicks: self.prefs.clicks,
            mic: self.prefs.mic.clone(),
            system: self.prefs.system.clone(),
            camera: self.prefs.camera.clone(),
            camera_mirror: studio::mirror_enabled(),
            beauty: studio::beauty(),
            ..Default::default()
        }
    }
    fn cameras() -> Vec<String> {
        (0..64)
            .map(|i| format!("/dev/video{i}"))
            .filter(|s| Path::new(s).exists())
            .collect()
    }
    fn prepare(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let mode = self.prefs.source_mode;
        if mode == 2 {
            self.show(Page::Freeze, w, cx);
            self.deadline = Instant::now() + Duration::from_millis(140);
            return Ok(());
        }
        self.targets = if mode <= 1 {
            let own = selection::xid(w);
            let entries = if mode == 0 {
                capture::monitors()?
            } else {
                capture::windows()?
            };
            entries
                .into_iter()
                .filter_map(|(label, r)| {
                    let id = if mode == 1 {
                        Some(capture::window_id(&label)?)
                    } else {
                        None
                    };
                    if id.is_some() && id == own {
                        return None;
                    }
                    Some(Target {
                        label,
                        rect: Some(r),
                        id,
                        camera: None,
                    })
                })
                .collect()
        } else {
            Self::cameras()
                .into_iter()
                .map(|label| Target {
                    camera: Some(label.clone()),
                    rect: None,
                    id: None,
                    label,
                })
                .collect()
        };
        if self.targets.is_empty() {
            return Err(format!("未找到可录制的{}", MODES[mode as usize].1));
        }
        self.show(Page::Targets, w, cx);
        Ok(())
    }
    fn select(&mut self, t: &Target, w: &mut Window, cx: &mut Context<Self>) {
        let mut cfg = self.capture();
        cfg.rect = t.rect;
        cfg.window = t.id;
        if let Some(camera) = t.camera.clone() {
            self.open_camera(camera, true, w, cx);
            return;
        }
        self.countdown(cfg, w, cx);
    }
    fn countdown(&mut self, mut cfg: Capture, w: &mut Window, cx: &mut Context<Self>) {
        if cfg.window.is_none() && !cfg.camera_only {
            let filter_desktop = self.prefs.hide_desktop || self.prefs.hide_dock;
            cfg.surface_filter = capture::CaptureSurfaceFilter {
                hide_desktop: self.prefs.hide_desktop,
                hide_dock: self.prefs.hide_dock,
                recorder: filter_desktop.then(|| selection::xid(w)).flatten(),
            };
        }
        // Settings may change from the editor while this take is in progress.
        // Keep its location, minimization, appearance and completion action.
        self.take_preferences = Some(self.prefs.clone());
        self.pending = Some(cfg);
        self.deadline = Instant::now() + Duration::from_secs(self.prefs.delay.into());
        self.show(Page::Countdown, w, cx);
    }
    fn worker(&mut self, job: impl FnOnce() -> Result<Transfer> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.transfer = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
    }
    fn begin(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.show(Page::Starting, w, cx);
        self.keys = Hotkeys::new().ok();
        // Hiding is only safe when both the shortcut and a real WM are
        // available. Restoring the bar is always possible via its task entry.
        let minimize = self
            .take_preferences
            .as_ref()
            .unwrap_or(&self.prefs)
            .minimize
            && self.keys.is_some()
            && selection::managed();
        if minimize {
            w.minimize_window();
            self.hidden = true;
        }
        self.deadline = Instant::now() + Duration::from_millis(if minimize { 220 } else { 1 });
    }
    fn stop(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.close_bubble(cx);
        let Some(session) = self.session.take() else {
            return;
        };
        self.keys = None;
        self.show(Page::Saving, w, cx);
        self.worker(move || session.stop().map(|p| Transfer::Finished(Box::new(p))));
    }
    fn transition(&mut self, done: Result<Transfer>, w: &mut Window, cx: &mut Context<Self>) {
        match done {
            Ok(Transfer::Started(s)) => {
                self.session = Some(*s);
                self.compact = false;
                // A minimized recorder keeps polling the hotkeys.
                let hidden = self.hidden;
                self.hidden = false;
                self.show(Page::Live, w, cx);
                self.hidden = hidden;
                if self.keys.is_none() {
                    self.error("快捷键已被占用，请使用录制条。".into(), w, cx)
                }
            }
            Ok(Transfer::Finished(p)) => {
                self.remember(&p.root);
                if self
                    .take_preferences
                    .take()
                    .unwrap_or_else(|| self.prefs.clone())
                    .open_editor
                {
                    self.edit(*p, 0., w, cx)
                } else {
                    self.review = Some(Take::new(*p));
                    self.show(Page::Review, w, cx);
                }
            }
            Err(e) => {
                self.keys = None;
                self.error(e, w, cx)
            }
        }
    }
    fn tick(&mut self, w: &mut Window, cx: &mut Context<Self>) -> u64 {
        if !self.placed && self.page == Page::Setup {
            selection::initialize(w);
            self.layout(w, cx);
            self.placed = true;
        }
        // The idle strip and the settings window both start centred. Restore
        // its normal always-on-top level as soon as settings loses focus.
        let below = self.page.action() == RecorderAction::Hide
            && cx
                .active_window()
                .is_some_and(|h| h.downcast::<settings::SettingsView>().is_some());
        if below != self.below_preferences {
            self.below_preferences = below;
            selection::set_above(w, !below);
        }
        if self.beside_editor && !has_editor(cx) {
            self.beside_editor = false;
            if self.waiting_for_editor {
                self.restore(w, cx);
            }
            self.layout(w, cx);
            cx.notify();
        }
        let now = Instant::now();
        if self.page == Page::Mic || (self.page == Page::Setup && self.meter.monitoring()) {
            return self.tick_microphone(now, w, cx);
        }
        if let Some(rx) = &self.transfer {
            let result = match rx.try_recv() {
                Ok(done) => done,
                Err(TryRecvError::Disconnected) => Err("录制线程已结束，请检查恢复日志。".into()),
                Err(TryRecvError::Empty) => return 32,
            };
            self.transfer = None;
            self.transition(result, w, cx);
            return 32;
        }
        match self.page {
            Page::Freeze if now >= self.deadline => match selection::Selection::new(w) {
                Ok(s) => {
                    self.selection = Some(s);
                    self.show(Page::Area, w, cx)
                }
                Err(e) => self.error(e, w, cx),
            },
            Page::Countdown if now >= self.deadline => self.begin(w, cx),
            Page::Starting if now >= self.deadline => {
                // FFmpeg's parent-death signal is scoped to its spawning
                // thread. Launch on GPUI's long-lived foreground executor.
                let Some(config) = self.pending.take() else {
                    return 32;
                };
                let prefs = self.take_preferences.as_ref().unwrap_or(&self.prefs);
                let kind = MODES[prefs.source_mode as usize].2;
                let result = Session::create_with_preview(
                    config,
                    &prefs.directory,
                    None,
                    kind,
                    prefs.camera_preview,
                )
                .map(|(_, s)| {
                    Transfer::Started(Box::new(
                        s.with_desktop_style()
                            .show_pointer(prefs.show_pointer)
                            .with_keyboard(prefs.keyboard_hints),
                    ))
                });
                self.transition(result, w, cx);
            }
            Page::Live | Page::Memo | Page::Script => {
                self.update_bubble(w, cx);
                if self.page == Page::Script {
                    self.script.tick();
                }
                if let Some(s) = self.session.as_mut() {
                    let mut done = !s.running();
                    if let Some(keys) = self.keys.as_mut() {
                        for key in keys.poll() {
                            match key {
                                Hotkey::Stop => done = true,
                                Hotkey::Mark => s.mark(),
                            }
                        }
                    }
                    let h = s.health();
                    if s.paused() || h.microphone_interrupted {
                        self.meter.value = 0.;
                    } else {
                        self.meter.update(h.microphone_level as f32);
                    }
                    let warn = h
                        .warning
                        .or_else(|| h.microphone_interrupted.then(|| "麦克风录音已中断".into()));
                    if warn != self.health_warning {
                        if let Some(m) = &warn {
                            self.error(m.clone(), w, cx);
                        } else if self.health_warning.as_ref() == Some(&self.status) {
                            self.status.clear();
                            self.layout(w, cx);
                        }
                        self.health_warning = warn;
                    }
                    if done {
                        self.stop(w, cx)
                    }
                }
            }
            Page::Review => {
                if let Some(take) = self.review.as_mut() {
                    match take.tick(w) {
                        Ok(false) => return 40,
                        Err(e) => self.error(e, w, cx),
                        _ => (),
                    }
                }
            }
            Page::Preview => {
                if let Some(cam) = &mut self.camera {
                    match cam.update(w) {
                        Ok(false) => return 30,
                        Err(e) => self.error(e, w, cx),
                        Ok(true) => (),
                    }
                }
            }
            Page::Undo if now >= self.deadline => {
                if let Some(take) = self.review.as_mut() {
                    match take.trash() {
                        Ok(()) => {
                            self.prefs.recent_project = None;
                            self.persist();
                            self.show(Page::Setup, w, cx)
                        }
                        Err(e) => {
                            self.show(Page::Review, w, cx);
                            self.error(e, w, cx)
                        }
                    }
                }
            }
            Page::Saved if now >= self.deadline => self.show(Page::Setup, w, cx),
            Page::Saved | Page::Undo | Page::Countdown | Page::Freeze | Page::Starting => (),
            _ => return 120,
        }
        cx.notify();
        if self.page == Page::Review {
            33
        } else {
            52
        }
    }
    fn edit(&mut self, p: Project, at: f64, w: &mut Window, cx: &mut Context<Self>) {
        let path = p.root.clone();
        match super::open_editor_at(p, at, cx) {
            Ok(()) => {
                self.remember(&path);
                self.beside_editor = true;
                self.show(Page::Setup, w, cx);
                self.hide_beside_editor(w, cx);
            }
            Err(e) => self.error(e, w, cx),
        }
    }
    fn keep(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.review.as_mut() {
            t.pause();
        }
        self.deadline = Instant::now() + Duration::from_secs(3);
        self.show(Page::Saved, w, cx);
    }
    fn pick(&mut self, kind: Picker, w: &mut Window, cx: &mut Context<Self>) {
        if self.choosing_path {
            return;
        }
        self.choosing_path = true;
        cx.refresh_windows();
        let files = matches!(kind, Picker::Video);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files,
            directories: !files,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = paths
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update_in(cx, |this, w, cx| {
                this.choosing_path = false;
                cx.refresh_windows();
                if !matches!(this.page, Page::Menu | Page::Quality | Page::Setup) {
                    return;
                }
                let path = match result {
                    Ok(Some(mut list)) if !list.is_empty() => list.remove(0),
                    Ok(_) => return,
                    Err(e) => return this.error(e, w, cx),
                };
                let p = match kind {
                    Picker::Project => Project::load(&path),
                    Picker::Video => super::import_video(&path),
                    Picker::Recover => crate::recovery::recover(&path),
                    Picker::Folder => {
                        this.prefs.directory = path;
                        this.persist();
                        cx.notify();
                        return;
                    }
                };
                match p {
                    Ok(p) => this.edit(p, 0., w, cx),
                    Err(e) => this.error(e, w, cx),
                }
            });
        })
        .detach();
    }
}
