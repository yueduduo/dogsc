//! Desktop window and project lifetime. All visible surfaces are GPUI elements.
//! Decoding, video compositing and the MCP socket are independent of the UI.
#[path = "../Agent/GpuiAssistant.rs"]
mod assistant;
#[path = "../DesignSystem/GpuiControls.rs"]
mod controls;
#[path = "Canvas/EditorCropAspect.rs"]
mod crop;
#[path = "Shell/EditorWorkspaceLayout.rs"]
mod desktop;
#[path = "../Export/GpuiExport.rs"]
mod export_view;
#[path = "../DesignSystem/GpuiInput.rs"]
mod input;
#[path = "Inspector/GpuiInspector.rs"]
mod inspector;
#[path = "Shell/GpuiPanelLayout.rs"]
mod layout;
#[path = "Shell/EditorMonitorViewMode.rs"]
mod monitor_mode;
use layout::{ui, zoom, Layout};
#[path = "Shell/EditorShortcutMap.rs"]
mod bindings;
#[path = "../App/AppWindowPlacement.rs"]
mod placement;
#[path = "Playback/GpuiPlayback.rs"]
mod playback;
#[path = "../Capture/GpuiRecorder.rs"]
mod recorder;
#[path = "../App/AppSettingsView.rs"]
mod settings;
#[path = "Timeline/GpuiTimeline.rs"]
mod timeline;

use crate::editor::clock;
use crate::mcp::{operation, server::Endpoint, Operation};
use crate::project::{Project, Result as ProjectResult};
use controls::glyph;
use gpui::{prelude::*, *};
#[cfg(test)]
use std::prelude::v1::test;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

// GPUI 0.2 can lay out and paint without presenting during key dispatch.
// Keep the texture alive until a frame boundary has passed and the Linux
// renderer has had a chance to submit queued atlas uploads.
pub(crate) fn release_image(window: &Window, image: Arc<RenderImage>) {
    window.on_next_frame(move |window, _| {
        window.on_next_frame(move |window, _| {
            let _ = window.drop_image(image);
        });
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Clip,
    Title,
    Subtitle,
    Sound,
    Assistant,
    Style,
    Zoom,
    Motion,
    Mask,
    Sticker,
    Video,
    Keyboard,
}

#[derive(Clone, Copy)]
struct Palette {
    bg: u32,
    panel: u32,
    text: u32,
    muted: u32,
    line: u32,
    well: u32,
    blue: u32,
    wash: u32,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: 0x1a1b1e,
            panel: 0x232428,
            text: 0xf3f4f7,
            muted: 0xb3b8c0,
            line: 0x393b40,
            well: 0x32353b,
            blue: 0x82bbff,
            wash: 0x233e61,
        }
    } else {
        Palette {
            bg: 0xf3f3f4,
            panel: 0xfcfcfd,
            text: 0x191d25,
            muted: 0x606671,
            line: 0xe5e6e8,
            well: 0xeeeef0,
            blue: 0x1768c7,
            wash: 0xe8f0fc,
        }
    }
}

struct Workspace {
    layout: Layout,
    mode: monitor_mode::MonitorMode,
    crop: Option<crop::Crop>,
    project: Project,
    position: f64,
    playing: bool,
    dark: bool,
    active: Tab,
    selected: Option<usize>,
    left: bool,
    right: bool,
    settings: bool,
    experience: Option<WindowHandle<settings::SettingsView>>,
    status: String,
    shown: Option<(String, Instant)>,
    timeline: timeline::TimelineState,
    inspector: inspector::InspectorState,
    export: export_view::ExportState,
    assistant: assistant::AssistantState,
    controls: controls::ControlState,
    undo: Vec<Project>,
    redo: Vec<Project>,
    focus: FocusHandle,
    volume: f32,
    player: playback::Player,
    frame: Option<Arc<RenderImage>>,
    prompt: Option<input::Prompt>,
    closing_export: bool,
    typing: bool,
    field: input::Field,
    revision: String,
    last_client: Option<u64>,
    endpoint: Option<Endpoint>,
    _lock: fs::File,
}

fn import_video(path: &Path) -> ProjectResult<Project> {
    let src = crate::project::probe(path)?;
    let folder = glib::user_special_dir(glib::UserDirectory::Videos)
        .unwrap_or_else(|| glib::home_dir().join("Videos"))
        .join("DogSC/项目");
    let root = crate::manifest::create_package(&folder, path.file_stem().and_then(|s| s.to_str()))?;
    let video = Project::copy_video(&root, src)?;
    let mut p = Project::new(root, video);
    crate::scene::apply_mac_defaults(&mut p);
    p.save()?;
    Ok(p)
}

pub fn run(path: Option<PathBuf>) -> ProjectResult<()> {
    gstreamer::init().map_err(|e| e.to_string())?;
    if std::env::var_os("DISPLAY").is_none() {
        return Err("GPUI 需要 X11 显示器，请在 Xorg 桌面中运行。".into());
    }
    let start = path
        .map(|path| {
            if path.is_dir()
                || matches!(
                    path.file_name().and_then(|s| s.to_str()),
                    Some("project.json" | "linux.json")
                )
            {
                Project::load(&path)
            } else {
                import_video(&path)
            }
        })
        .transpose()?;
    let outcome = std::rc::Rc::new(std::cell::RefCell::new(Ok(())));
    let saved = outcome.clone();
    Application::new().run(move |cx: &mut App| {
        settings::load(cx);
        bindings::load();
        crate::localization::set_language(recorder::Settings::load().language);
        let dir = std::env::current_exe()
            .ok()
            .and_then(|path| Some(path.parent()?.join("../share/dogsc/Fonts")))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../Resources/Fonts"));
        let fonts = ["55-Regular", "65-Medium", "75-SemiBold"]
            .into_iter()
            .filter_map(|face| {
                fs::read(dir.join(format!("AlibabaPuHuiTi-3-{face}.otf")))
                    .ok()
                    .map(std::borrow::Cow::Owned)
            })
            .collect();
        if let Err(e) = cx.text_system().add_fonts(fonts) {
            eprintln!("GPUI 字体加载失败 · {e}");
        }
        cx.on_window_closed(|cx| {
            // A WM_DELETE callback may still hold GPUI's X11 client borrow.
            // Recheck after the event loop unwinds, including a recorder
            // switching windows during this update.
            settings::window_closed(cx);
            if cx.windows().is_empty() {
                cx.spawn(async move |cx| {
                    Timer::after(Duration::from_millis(1)).await;
                    let _ = cx.update(|cx| {
                        if cx.windows().is_empty() {
                            cx.quit();
                        }
                    });
                })
                .detach();
            }
        })
        .detach();
        let result = match start {
            Some(p) => open_editor(p, cx),
            None => recorder::open_recorder(cx),
        };
        if result.is_err() {
            *saved.borrow_mut() = result;
            cx.quit();
        } else {
            cx.activate(true);
        }
    });
    outcome.replace(Ok(()))
}

fn open_editor(p: Project, cx: &mut App) -> ProjectResult<()> {
    open_editor_at(p, 0., cx)
}

fn open_editor_at(p: Project, at: f64, cx: &mut App) -> ProjectResult<()> {
    let lock = fs::File::open(&p.root).map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|e| format!("无法独占工程，请先关闭其他剪辑台或 MCP 会话 · {e}"))?;
    let p = Project::load(&p.root)?;
    let desktop = desktop::current(cx);
    let display = desktop.bounds.size;
    let layout = Layout::load(display);
    let target = layout.initial_size(display);
    let bounds = Bounds::centered_at(desktop.bounds.center(), target);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some("dogsc".into()),
            window_min_size: Some(layout::physical_minimum(display, desktop.scale)),
            ..Default::default()
        },
        move |window, cx| {
            window.set_window_title(&format!("{} · DogSC", p.title));
            cx.new(|cx| {
                cx.defer_in(window, |_, _, _| placement::set_icon(None));
                let focus = cx.focus_handle();
                focus.focus(window);
                let mut status = String::new();
                let endpoint = Endpoint::bind(&p.root)
                    .map_err(|e| status = format!("实时 MCP 不可用 · {e}"))
                    .ok();
                let timeline = timeline::TimelineState::for_project(&p);
                let mut view = Workspace {
                    layout,
                    project: p,
                    position: 0.,
                    playing: false,
                    dark: false,
                    active: Tab::Clip,
                    selected: None,
                    left: true,
                    right: true,
                    mode: Default::default(),
                    crop: None,
                    settings: false,
                    experience: None,
                    status,
                    shown: None,
                    timeline,
                    inspector: Default::default(),
                    export: Default::default(),
                    assistant: Default::default(),
                    controls: Default::default(),
                    undo: vec![],
                    redo: vec![],
                    focus,
                    volume: 1.,
                    player: Default::default(),
                    frame: None,
                    prompt: None,
                    closing_export: false,
                    typing: false,
                    field: Default::default(),
                    revision: uuid::Uuid::new_v4().to_string(),
                    last_client: None,
                    endpoint,
                    _lock: lock,
                };
                settings::configure(&mut view);
                view.reload_asset_folder(cx);
                cx.observe_window_appearance(window, |_, window, cx| {
                    settings::appearance_changed(window.appearance(), cx)
                })
                .detach();
                let weak = cx.weak_entity();
                window.on_window_should_close(cx, move |_, cx| {
                    weak.update(cx, |editor: &mut Workspace, cx| editor.may_close(cx))
                        .unwrap_or(true)
                });
                view.seek(at);
                cx.spawn_in(window, async move |this, cx| {
                    let mut last = Instant::now();
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                        if this
                            .update_in(cx, |view: &mut Workspace, window, cx| {
                                let changed = view.poll_player(window);
                                view.poll_assistant();
                                let mut updated = false;
                                if let Some(mut endpoint) = view.endpoint.take() {
                                    endpoint.poll(|client, params| {
                                        updated = true;
                                        view.mcp(client, params)
                                    });
                                    view.endpoint = Some(endpoint);
                                }
                                if changed
                                    || updated
                                    || view.export.visible
                                    || last.elapsed() >= Duration::from_millis(200)
                                {
                                    last = Instant::now();
                                    cx.notify();
                                }
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
                view
            })
        },
    )
    .map_err(|e| format!("GPUI 无法打开剪辑台 · {e:#}"))?;
    Ok(())
}

impl Workspace {
    fn open_experience(&mut self, cx: &mut Context<Self>) {
        self.settings = false;
        if let Err(message) = settings::open(settings::Section::Overview, cx) {
            self.status = message;
        }
        cx.notify()
    }
    fn tab(&mut self, tab: Tab, selected: Option<usize>) {
        self.mode.wide = None;
        self.timeline.clear_selection();
        if tab == Tab::Keyboard && !self.keyboard_lane_visible() {
            self.toggle_keyboard_lane();
        }
        self.active = tab;
        self.selected = selected;
        self.settings = false;
        self.typing = false;
        self.left = true;
        if tab != Tab::Assistant {
            self.right = true;
        }
    }
    fn open_assistant(&mut self) {
        self.tab(Tab::Assistant, None);
    }
    fn open_export(&mut self) {
        self.settings = false;
        self.typing = false;
        if self.playing {
            self.toggle_play();
        }
        self.begin_export()
    }
    fn index(&self) -> usize {
        self.project.locate(self.position).0
    }
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.exporting() {
            self.closing_export = true;
            cx.notify();
            return false;
        }
        self.stop_export();
        true
    }
    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(cx) {
            window.remove_window();
        }
    }
    fn close_prompt(&self, cx: &Context<Self>) -> Div {
        let c = palette(self.dark);
        let mut choices = div().flex().justify_end().gap(ui(8.));
        for (name, close) in [("继续导出", false), ("停止导出并关闭", true)] {
            choices = choices.child(
                div()
                    .id(name)
                    .px(ui(14.))
                    .py(ui(6.))
                    .rounded(ui(7.))
                    .bg(rgb(if close { c.well } else { 0x1768c7 }))
                    .text_color(rgb(if close { c.text } else { 0xffffff }))
                    .cursor_pointer()
                    .child(name)
                    .on_click(cx.listener(move |e, _, w, cx| {
                        e.closing_export = false;
                        if close {
                            e.stop_export();
                            w.remove_window();
                        } else {
                            cx.notify();
                        }
                    })),
            );
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x10152242))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(ui(360.))
                    .rounded(ui(14.))
                    .p(ui(18.))
                    .bg(rgb(c.panel))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(ui(12.))
                    .child(
                        div()
                            .text_size(ui(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("要停止导出并关闭工程吗？"),
                    )
                    .child("视频仍在导出。现在关闭会取消本次导出，已保存的工程不受影响。")
                    .child(choices),
            )
    }
    fn save(&mut self) {
        self.status = self
            .project
            .save()
            .err()
            .unwrap_or_else(|| "工程已保存".into());
    }
    fn replace_project(&mut self, draft: Project) -> ProjectResult<Project> {
        if self.crop.is_some() {
            return Err("请先完成或取消裁切".into());
        }
        self.timeline.check_tracks(&self.project, &draft)?;
        draft.save()?;
        let old = std::mem::replace(&mut self.project, draft);
        self.timeline.clear_selection();
        self.playing = false;
        self.revision = uuid::Uuid::new_v4().to_string();
        self.last_client = None;
        self.seek(self.position);
        self.status.clear();
        Ok(old)
    }
    fn edit(&mut self, f: impl FnOnce(&mut Project) -> ProjectResult<()>) -> bool {
        let mut draft = self.project.clone();
        match f(&mut draft).and_then(|_| self.replace_project(draft)) {
            Ok(old) => {
                if self.undo.len() == 80 {
                    self.undo.remove(0);
                }
                self.undo.push(old);
                self.redo.clear();
                true
            }
            Err(e) => {
                self.status = e;
                false
            }
        }
    }
    fn history(&mut self, back: bool) {
        let next = if back {
            self.undo.last()
        } else {
            self.redo.last()
        };
        let Some(next) = next else { return };
        match self.replace_project(next.clone()) {
            Ok(old) => {
                if back {
                    self.undo.pop();
                    self.redo.push(old)
                } else {
                    self.redo.pop();
                    self.undo.push(old)
                }
                self.selected = None;
            }
            Err(e) => self.status = e,
        }
    }
    fn undo(&mut self) {
        self.history(true)
    }
    fn redo(&mut self) {
        self.history(false)
    }
    fn mcp(&mut self, client: u64, params: &serde_json::Value) -> ProjectResult<serde_json::Value> {
        use serde_json::json;
        let mut details = json!({});
        match operation(&self.project, &self.revision, params)? {
            Operation::Read(mut value) => {
                if let Some(info) = value.as_object_mut() {
                    info.insert("playhead".into(), json!(self.position));
                    info.insert("live".into(), json!(true));
                }
                return Ok(value);
            }
            _ if self.export.visible || self.prompt.is_some() || self.crop.is_some() => {
                return Err("剪辑台正忙，请稍后重试".into())
            }
            Operation::Replace(draft, result) => {
                details = result;
                if !self.edit(|p| {
                    *p = *draft;
                    Ok(())
                }) {
                    return Err(self.status.clone());
                }
                self.selected = None;
                self.last_client = Some(client);
            }
            Operation::Undo => {
                if self.last_client != Some(client) || self.undo.is_empty() {
                    return Err("本会话没有可撤销的更改".into());
                }
                self.undo();
                if self.last_client.is_some() {
                    return Err(self.status.clone());
                }
            }
        }
        self.status = format!("已应用 MCP 修改 · {} 撤销", bindings::label("undo"));
        details["ok"] = json!(true);
        details["revision"] = json!(self.revision);
        details["outputDuration"] = json!(self.project.duration());
        details["live"] = json!(true);
        details["saved"] = json!(true);
        Ok(details)
    }
    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        if self.experience.is_some() {
            cx.stop_propagation();
            return;
        }
        if self.controls.confirming_trash {
            if key == "escape" {
                self.controls.confirming_trash = false;
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        if self.closing_export {
            if matches!(key, "escape" | "enter") {
                self.closing_export = false;
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        if (mods.control || mods.platform) && self.prompt.is_none() {
            if matches!(key, "," | "comma") {
                self.open_experience(cx);
                cx.stop_propagation();
                return;
            }
            let step = match key {
                "=" | "+" | "plus" | "kp_add" => Some(1),
                "-" | "minus" | "kp_subtract" => Some(-1),
                "0" | "kp_0" => Some(0),
                _ => None,
            };
            if let Some(step) = step {
                self.ui_zoom(step, window, cx);
                cx.stop_propagation();
                return;
            }
        }
        if self.typing || self.prompt.is_some() {
            self.input_key(ev, window, cx);
            return;
        }
        if key == "w" && (mods.control || mods.platform) {
            self.request_close(window, cx);
            return;
        }
        if self.crop.is_some() {
            self.crop_key(ev, window);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.export_key(key) || self.timeline_modal(key) {
            cx.notify();
            return;
        }
        let Some(mapped) = bindings::translate(ev) else {
            cx.stop_propagation();
            return;
        };
        let ev = &mapped;
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        if self.monitor_key(ev) {
            cx.notify();
            return;
        }
        let ctrl = mods.control || mods.platform;
        if ctrl && !ev.is_held {
            use crate::keyboard::Activity::*;
            let action = match key {
                "s" => Some(Save),
                "z" if !mods.shift => Some(Undo),
                "z" | "y" => Some(Redo),
                "c" => Some(Copy),
                "v" if !mods.shift => Some(Paste),
                "x" => Some(Cut),
                "a" => Some(SelectAll),
                _ => None,
            };
            if let Some(action) = action {
                recorder::editor_activity(action, window, cx);
            }
        }
        match key {
            "escape" if self.settings => self.settings = false,
            "k" if ctrl => self.open_assistant(),
            "/" | "slash" if ctrl => {
                if let Err(e) = settings::open(settings::Section::Shortcuts, cx) {
                    self.status = e;
                }
            }
            "s" if ctrl => self.save(),
            "e" if ctrl => self.open_export(),
            "x" if mods.alt => self.begin_selected_export(),
            "z" if ctrl && !mods.shift => self.undo(),
            "z" | "y" if ctrl => self.redo(),
            _ => {
                self.timeline_key(key, ctrl, mods.shift, cx);
            }
        }
        cx.notify();
    }
    fn toast(&mut self, window: &Window) -> Option<Div> {
        if self.status.is_empty() {
            self.shown = None;
            return None;
        }
        if self.shown.as_ref().is_none_or(|(s, _)| s != &self.status) {
            self.shown = Some((self.status.clone(), Instant::now()))
        }
        if self.shown.as_ref()?.1.elapsed() > Duration::from_secs(4) {
            return None;
        }
        Some(
            div()
                .absolute()
                .bottom(ui(self.timeline_height(window) + 96.))
                .left(ui(45. + self.panel_width(window, false) + 16.))
                .max_w(ui(
                    (f32::from(self.monitor_size(window).width) - 32.).clamp(1., 540.)
                ))
                .bg(rgba(0x20232bec))
                .text_color(rgb(0xffffff))
                .rounded(ui(8.))
                .px(ui(12.))
                .py(ui(7.))
                .child(self.status.clone()),
        )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _scale = self.layout.scale(window);
        let c = palette(self.dark || self.mode.focused);
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .font_family("Alibaba PuHuiTi 3.0")
            .text_size(ui(12.))
            .line_height(ui(18.))
            .bg(rgb(c.panel))
            .text_color(rgb(c.text))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(Self::move_media_handle))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release_media_handle))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release_media_handle))
            .child(self.header(window, cx));
        if self.mode.focused {
            root = root
                .child(self.monitor(window, cx))
                .child(self.transport(window, cx));
            root = self.settings_backdrop(root);
            return if window.is_maximized() || window.is_fullscreen() {
                root
            } else {
                layout::resize_edges(root)
            };
        }
        let ai = self.active == Tab::Assistant;
        let rail_width = self.panel_width(window, false);
        let right_width = self.panel_width(window, true);
        let timeline_height = self.timeline_height(window);
        let mut middle = div()
            .flex()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(self.mode.wide.is_none(), |bar| {
                bar.child(self.rail(window, cx))
            });
        if self.left {
            let panel = if ai {
                self.assistant_panel(window, cx)
            } else {
                self.left_panel(window, cx)
            };
            middle = middle.child(
                div()
                    .w(ui(rail_width))
                    .h_full()
                    .flex_none()
                    .overflow_hidden()
                    .border_r_1()
                    .border_color(rgb(c.line))
                    .child(panel),
            );
        }
        let monitor = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.monitor(window, cx))
            .child(self.transport(window, cx));
        middle = middle.child(monitor);
        if self.right {
            middle = middle.child(
                div()
                    .w(ui(right_width))
                    .h_full()
                    .flex_none()
                    .overflow_hidden()
                    .border_l_1()
                    .border_color(rgb(c.line))
                    .child(if self.crop.is_some() {
                        self.crop_inspector(cx)
                    } else {
                        self.right_panel(window, cx)
                    }),
            );
        }
        root = root
            .child(middle)
            .child(
                div()
                    .h(ui(timeline_height))
                    .w_full()
                    .flex_none()
                    .child(self.timeline_view(window, cx)),
            )
            .children(self.toast(window));
        if self.crop.is_some() {
            root = self.crop_overlays(root, window);
        }
        root = self.with_dividers(root, window, cx);
        if self.settings {
            root = root.child(self.settings_menu(window, cx))
        }
        root = root.child(self.export_view(window, cx));
        if self.prompt.is_some() {
            root = root.child(self.prompt_view(cx))
        }
        if self.controls.confirming_trash {
            root = root.child(self.trash_prompt(cx));
        }
        if self.closing_export {
            if self.exporting() {
                root = root.child(self.close_prompt(cx));
            } else {
                self.closing_export = false;
            }
        }
        self.settings_backdrop(root)
    }
}
