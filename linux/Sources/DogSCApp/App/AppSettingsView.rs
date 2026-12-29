//! Application-wide settings rendered by the same GPUI process as the recorder and editor.
use super::*;
use crate::localization::text as localized;
use input::FieldOwner;
#[path = "AppPreferences.rs"]
mod preferences;
use preferences::Preferences;
pub(super) use preferences::{
    appearance_changed, configure, dark, load, set_dark, set_fast, set_snap, skimming,
};
#[path = "AppSettingsWindowController.rs"]
mod controller;
#[path = "../DesignSystem/AppPageMotion.rs"]
mod motion;
pub(super) use controller::{open, window_closed};
#[path = "AppAboutSettingsView.rs"]
mod about;
#[path = "../Agent/AppSettingsAIPage.rs"]
mod ai;
#[path = "ExportCacheSettings.rs"]
mod cache;
#[path = "EditorSettings.rs"]
pub(super) mod editor;
#[path = "GeneralSettings.rs"]
mod general;
#[path = "SettingsOverview.rs"]
mod overview;
#[path = "RecordingSettings.rs"]
mod recording;
#[path = "../Agent/AppSettingsShortcutsPage.rs"]
mod shortcuts;

// Tool windows use the raised white surface in light appearance. Button
// backgrounds are 4.5% title ink over that surface, per EditorDesignTokens.
fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: 0x0a0a0a,
            panel: 0x141414,
            text: 0xf4f6f9,
            muted: 0xaab2bd,
            line: 0x303134,
            well: 0x1e1e1e,
            blue: 0x88c3ff,
            wash: 0x233e61,
        }
    } else {
        Palette {
            bg: 0xf2f2f2,
            panel: 0xffffff,
            text: 0x181c24,
            muted: 0x5b626d,
            line: 0xe8e8e9,
            well: 0xf5f5f5,
            blue: 0x155fc5,
            wash: 0xe8f0fc,
        }
    }
}
fn on_accent(dark: bool) -> u32 {
    if dark {
        0x09182f
    } else {
        0xffffff
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Section {
    Overview,
    General,
    Editor,
    Recording,
    Ai,
    Shortcuts,
    Permissions,
    About,
}
impl Section {
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "体验设置",
            Self::General => "通用",
            Self::Editor => "编辑与导出",
            Self::Recording => "录制",
            Self::Ai => "AI",
            Self::Shortcuts => "快捷键",
            Self::Permissions => "权限",
            Self::About => "关于 DogSC",
        }
    }
}
type Submit = Box<dyn FnOnce(&mut SettingsView, String, &mut Window, &mut Context<SettingsView>)>;
struct Prompt {
    label: String,
    submit: Submit,
}
pub(super) struct SettingsView {
    section: Section,
    owner: Option<WindowId>,
    transparent: bool,
    entered: Option<Instant>,
    dark: bool,
    recorder: recorder::Settings,
    prefs: Preferences,
    status: String,
    shown: Option<(String, Instant)>,
    current_package: Option<PathBuf>,
    ai: ai::State,
    cache: cache::State,
    editor: editor::State,
    general: general::State,
    recording: recording::State,
    focus: FocusHandle,
    pub(super) field: input::Field,
    prompt: Option<Prompt>,
    scroll: [ScrollHandle; 8],
    shortcuts: shortcuts::State,
}
impl FieldOwner for SettingsView {
    fn input_field(&mut self) -> &mut input::Field {
        &mut self.field
    }
    fn input_focus(&self) -> FocusHandle {
        self.focus.clone()
    }
    fn input_dark(&self) -> bool {
        self.dark
    }
}

impl SettingsView {
    fn navigate(&mut self, section: Section, w: &mut Window, cx: &mut Context<Self>) {
        if self.section != section {
            self.entered = Some(Instant::now());
        }
        self.section = section;
        self.status.clear();
        self.prompt = None;
        self.field = Default::default();
        self.focus.focus(w);
        match section {
            Section::General | Section::Permissions | Section::About => self.init_general(w, cx),
            Section::Recording => self.init_recording(w, cx),
            Section::Editor => {
                self.init_editor(w, cx);
                self.init_cache(w, cx);
            }
            Section::Ai => self.init_ai(w, cx),
            Section::Shortcuts => self.init_shortcuts(w, cx),
            _ => {}
        }
        cx.notify()
    }
    fn back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.section == Section::About && self.general.support {
            self.general.support = false;
            cx.notify();
        } else if self.section == Section::Overview {
            w.remove_window()
        } else {
            self.navigate(Section::Overview, w, cx)
        }
    }
    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.section == Section::Shortcuts
            && self.prompt.is_none()
            && self.shortcut_key(event, w, cx)
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let key = &event.keystroke;
        let ctrl = key.modifiers.control || key.modifiers.platform;
        if ctrl && key.key == "w" {
            w.remove_window();
            return;
        }
        if self.prompt.is_some() {
            match key.key.as_str() {
                "enter" | "escape" if self.field.marked.is_some() => return,
                "enter" | "escape" => self.end_prompt(key.key == "enter", w, cx),
                _ if !self.field.edit_key(key, cx) => return,
                _ => {}
            }
        } else {
            match key.key.as_str() {
                "escape" => self.back(w, cx),
                "enter" if self.section == Section::Overview => w.remove_window(),
                "," | "comma" if ctrl => self.navigate(Section::Overview, w, cx),
                "up" | "down" | "pageup" | "pagedown" | "home" | "end" => {
                    let h = &self.scroll[self.section as usize];
                    let max = h.max_offset().height;
                    let old = h.offset().y;
                    let page = h.bounds().size.height * 0.9;
                    let y = match key.key.as_str() {
                        "up" => old + px(36.),
                        "down" => old - px(36.),
                        "pageup" => old + page,
                        "pagedown" => old - page,
                        "home" => px(0.),
                        _ => -max,
                    };
                    h.set_offset(point(px(0.), y.clamp(-max, px(0.))));
                }
                _ => return,
            }
        }
        cx.stop_propagation();
        cx.notify()
    }
    fn prompt(
        &mut self,
        label: &str,
        initial: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.field = input::Field::at_end(initial.to_owned());
        self.field.selection = 0..initial.len();
        self.prompt = Some(Prompt {
            label: localized(label),
            submit: Box::new(action),
        });
        self.focus.focus(w);
        cx.notify()
    }
    fn end_prompt(&mut self, save: bool, w: &mut Window, cx: &mut Context<Self>) {
        let value = std::mem::take(&mut self.field).text;
        if let Some(prompt) = self.prompt.take().filter(|_| save) {
            (prompt.submit)(self, value, w, cx)
        }
        cx.notify()
    }
    fn input_sheet(&self, prompt: &Prompt, cx: &Context<Self>) -> Div {
        let p = palette(self.dark);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x00000055))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(relative(0.86))
                    .max_w(px(510.))
                    .p(px(18.))
                    .rounded(px(13.))
                    .bg(rgb(p.panel))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(15.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(prompt.label.clone()),
                    )
                    .child(
                        div()
                            .rounded(px(7.))
                            .p(px(9.))
                            .bg(rgb(p.bg))
                            .border_1()
                            .border_color(rgb(p.blue))
                            .child(self.render_field("settings-input", &self.field, true, "", cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(9.))
                            .child(self.button("prompt-cancel", "取消", cx, |s, w, cx| {
                                s.end_prompt(false, w, cx)
                            }))
                            .child(self.button("prompt-done", "确定", cx, |s, w, cx| {
                                s.end_prompt(true, w, cx)
                            })),
                    ),
            )
    }
    fn header(&self, cx: &Context<Self>) -> Div {
        let p = palette(self.dark);
        let icon = |id: &'static str, name: &str| {
            div()
                .id(id)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .size(px(if id == "settings-appearance" {
                    30.
                } else {
                    29.
                }))
                .rounded(px(8.))
                .cursor_pointer()
                .when(id != "settings-appearance", |d| d.bg(rgb(p.well)))
                .hover(|d| d.bg(rgb(p.line)))
                .child(glyph(
                    name,
                    if id == "settings-appearance" {
                        18.
                    } else {
                        14.
                    },
                    p.text,
                ))
        };
        div()
            .flex_none()
            .mx(px(23.))
            .h(px(61.))
            .flex()
            .gap(px(12.))
            .items_center()
            .border_b_1()
            .border_color(rgb(p.line))
            .when(self.section != Section::Overview, |d| {
                d.child(
                    icon("settings-back", "settings-back")
                        .on_click(cx.listener(|s, _, w, cx| s.back(w, cx))),
                )
            })
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_size(px(19.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(localized(self.section.label()))
                    .on_mouse_down(MouseButton::Left, |e, w, _| {
                        if e.click_count >= 2 {
                            w.zoom_window()
                        } else {
                            w.start_window_move()
                        }
                    }),
            )
            .child(
                icon(
                    "settings-appearance",
                    if self.dark { "moon" } else { "sun" },
                )
                .on_click(cx.listener(|s, _, _, cx| s.toggle_appearance(cx))),
            )
            .child(icon("settings-close", "close").on_click(|_, w, _| w.remove_window()))
    }
    fn status_view(&mut self, cx: &Context<Self>) -> Option<Div> {
        if self.status.is_empty() {
            self.shown = None;
            return None;
        }
        if self
            .shown
            .as_ref()
            .is_none_or(|(text, _)| text != &self.status)
        {
            let now = Instant::now();
            self.shown = Some((self.status.clone(), now));
            cx.spawn(async move |this, cx| {
                Timer::after(Duration::from_secs(4)).await;
                let _ = this.update(cx, |s, cx| {
                    if s.shown.as_ref().is_some_and(|(_, t)| *t == now) {
                        s.status.clear();
                        cx.notify()
                    }
                });
            })
            .detach();
        }
        let p = palette(self.dark);
        Some(
            div()
                .absolute()
                .bottom(px(10.))
                .left(px(18.))
                .right(px(18.))
                .rounded(px(9.))
                .px(px(12.))
                .py(px(8.))
                .bg(rgb(p.wash))
                .text_color(rgb(p.text))
                .shadow_md()
                .child(self.status.clone()),
        )
    }
}

impl Render for SettingsView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(self.dark);
        // With a server-decorated X11 window the parent of a shaped child
        // can be opaque black. Only use alpha corners when the compositor
        // supplies the client with a transparent surface.
        let rounded = self.transparent
            && matches!(w.window_decorations(), Decorations::Client { .. })
            && !w.is_maximized()
            && !w.is_fullscreen();
        let overview = self.section == Section::Overview;
        let page = match self.section {
            Section::Overview => self.overview(w, cx),
            Section::Recording => self.recording_page(cx),
            Section::Editor => self.editor_page(cx),
            Section::General => self.general_page(cx),
            Section::Permissions => self.permissions_page(cx),
            Section::About => self.about_page(cx),
            Section::Ai => self.ai_page(cx),
            Section::Shortcuts => self.shortcuts_page(cx),
        };
        let body = div()
            .id(("settings-body", self.section as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll[self.section as usize])
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(if overview { 710. } else { 756. }))
                    .flex_none()
                    .px(px(23.))
                    .when(!overview, |d| d.pt(px(6.)).pb(px(24.)))
                    .child(
                        page.w((w.viewport_size().width - px(46.)).min(px(if overview {
                            664.
                        } else {
                            710.
                        }))),
                    ),
            );
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(body)
            .when(overview, |d| d.child(self.footer(cx)));
        let body = motion::transition(body, w, &mut self.entered, overview);
        let status = self.status_view(cx);
        let root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(rounded, |d| d.rounded(px(14.)))
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .font_family("Alibaba PuHuiTi 3.0")
            .text_size(px(13.))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(self.header(cx))
            .child(body)
            .children(status)
            .when_some(self.prompt.as_ref(), |d, prompt| {
                d.child(self.input_sheet(prompt, cx))
            });
        layout::resize_edges(root)
    }
}
#[path = "AppSettingsControls.rs"]
mod setting_controls;
