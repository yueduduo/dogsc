//! GPUI inspectors share one project, one undo stack, and the preview's selection.
//! UI state is local to a window. Media is copied only on insertion.
use super::*;
use crate::project::{Cue, Result as ProjectResult};
#[path = "EditorInspectorCursorControls.rs"]
mod cursor_controls;
#[path = "GpuiInsertedMediaInspector.rs"]
mod inserted;
#[path = "EditorInspectorKeyboardControls.rs"]
mod keyboard_controls;
#[path = "../Library/GpuiLibrary.rs"]
pub(in crate::workspace) mod library;
#[path = "GpuiSubtitleInspector.rs"]
mod subtitles;
#[path = "GpuiTitleInspector.rs"]
mod titles;
use library::{stem, Import};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
};
use titles::new_title;

#[path = "GpuiInspectorLayout.rs"]
mod panel_layout;
use panel_layout::{slider_fraction, CanvasRect, MediaGrid, MoveTitle};

#[derive(Default)]
pub(super) struct InspectorState {
    subtitle_review: subtitles::SubtitleReview,
    external: bool,
    files: Vec<PathBuf>,
    library_folder: library::SharedFolder,
    search: String,
    filter: usize,
    list: bool,
    preferred_width: Option<f32>,
    menu: bool,
    collapsed: HashSet<&'static str>,
    drag: Option<(&'static str, bool, f32)>,
    moving: Option<MoveTitle>,
    canvas: Rc<Cell<CanvasRect>>,
    thumbs: HashMap<PathBuf, Option<Arc<RenderImage>>>,
    decoding: bool,
    media: library::MediaState,
    cursor_ui: cursor_controls::CursorUiState,
}

struct Ui<'a, 'b> {
    cx: &'a Context<'b, Workspace>,
    state: &'a InspectorState,
    p: Palette,
    dark: bool,
    right: bool,
}

fn row() -> Div {
    div().flex().flex_row().items_center().flex_none()
}
fn column() -> Div {
    div().flex().flex_col().flex_none()
}
fn text(value: impl Into<SharedString>) -> Div {
    // Truncation should shorten long titles horizontally. In a short
    // inspector, labels keep a full line and the body scrolls vertically.
    div().min_h(ui(13.)).truncate().child(value.into())
}
fn text_line(value: impl Into<SharedString>) -> Div {
    // GPUI needs a definite line width before measuring ellipses in a column.
    row().w_full().child(text(value).flex_1())
}
fn gap() -> Div {
    div().flex_1()
}
fn swatch(color: &str) -> Div {
    let ink = u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0xffffff);
    div()
        .size(ui(11.))
        .rounded(ui(3.))
        .bg(rgb(ink))
        .border_1()
        .border_color(rgba(0x0000001b))
}

impl Ui<'_, '_> {
    fn button(
        &self,
        id: impl Into<ElementId>,
        action: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) -> Stateful<Div> {
        let over = self.p.well;
        row()
            .id(id)
            .h(ui(21.))
            .rounded(ui(6.))
            .cursor_pointer()
            .justify_center()
            .hover(move |s| s.bg(rgb(over)))
            .on_click(self.cx.listener(move |e, _, window, cx| {
                cx.stop_propagation();
                action(e, window, cx);
                cx.notify();
            }))
    }
    fn icon(
        &self,
        name: &'static str,
        hint: &'static str,
        action: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) -> Stateful<Div> {
        self.button(name, action)
            .w(ui(20.))
            .child(glyph(
                name,
                if name == "chevron-left" { 10. } else { 12. },
                self.p.muted,
            ))
            .tooltip(controls::tooltip(hint, self.dark))
    }
    fn command(
        &self,
        id: &'static str,
        name: &'static str,
        action: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) -> Stateful<Div> {
        self.button(id, action)
            .px(ui(6.))
            .gap(ui(4.))
            .bg(rgb(self.p.well))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(ui(9.5))
            .child(name)
    }
    fn field(
        &self,
        id: &'static str,
        title: &'static str,
        initial: &str,
        submit: impl Fn(&mut Workspace, String) + 'static + Copy,
    ) -> Stateful<Div> {
        let value = initial.to_owned();
        self.button(id, move |e, w, cx| {
            e.prompt_text(title, &value, w, cx, submit)
        })
        .justify_start()
        .bg(rgb(self.p.well))
        .px(ui(6.))
        .gap(ui(6.))
        .text_size(ui(9.5))
        .child(text(initial.to_owned()))
    }
    fn line(&self) -> Div {
        div().h(ui(1.)).w_full().bg(rgb(self.p.line)).flex_none()
    }
    fn label(&self, name: &'static str) -> Div {
        div()
            .child(name)
            .whitespace_nowrap()
            .flex_none()
            .text_color(rgb(self.p.muted))
            .font_weight(FontWeight::MEDIUM)
            .text_size(ui(10.))
    }
    fn property(&self, name: &'static str) -> Div {
        // Short labels keep the 55 pt column. A longer label uses its
        // measured width plus a gap, so it never shares a slider's hit area.
        row()
            .h(ui(22.))
            .child(self.label(name).min_w(ui(48.)).mr(ui(7.)))
    }
    fn switch(
        &self,
        name: &'static str,
        value: bool,
        set: impl Fn(&mut Project) + 'static,
    ) -> Stateful<Div> {
        self.button(name, move |e, _, _| {
            e.edit(|p| {
                set(p);
                Ok(())
            });
        })
        .child(self.label(name))
        .child(gap())
        .child(
            row()
                .w(ui(23.))
                .h(ui(13.5))
                .rounded_full()
                .px(ui(1.5))
                .bg(rgb(if value {
                    self.p.blue
                } else if self.dark {
                    0x48494d
                } else {
                    0xd6d7da
                }))
                .when(value, |s| s.justify_end())
                .child(div().size(ui(10.5)).rounded_full().bg(rgb(0xffffff))),
        )
    }
    fn header(&self, title: &'static str, right: bool, extra: Option<AnyElement>) -> Div {
        row()
            .h(ui(37.))
            .pl(ui(if right { 9. } else { 11. }))
            .pr(ui(8.5))
            .pt(ui(if right { 3. } else { 2. }))
            .gap(ui(5.))
            .border_b_1()
            .border_color(rgb(self.p.line))
            .when(right, |r| {
                r.child(
                    self.icon("chevron-left", "返回素材", |e, _, _| {
                        e.tab(Tab::Clip, None)
                    })
                    .w(ui(16.)),
                )
            })
            .child(
                text(title)
                    .when(right, |t| t.ml(ui(3.)))
                    .font_weight(FontWeight::BOLD)
                    .text_size(ui(11.5))
                    .flex_1(),
            )
            .children(extra)
            .child(if right {
                self.icon("panel-right", "收起面板", |e, _, _| e.right = false)
            } else {
                self.icon("panel-left", "收起面板", |e, _, _| e.left = false)
            })
    }
    fn section(
        &self,
        key: &'static str,
        name: &'static str,
        icon_name: &'static str,
        contents: Div,
    ) -> Div {
        let closed = self.state.collapsed.contains(key);
        column()
            .gap(ui(6.))
            .mt(ui(match key {
                "layout" => 15.,
                "appearance" | "elements" | "title-animation" => 18.,
                _ => 13.,
            }))
            .child(
                self.button(key, move |e, _, _| {
                    if !e.inspector.collapsed.remove(key) {
                        e.inspector.collapsed.insert(key);
                    }
                })
                .relative()
                .top(ui(0.5))
                .gap(ui(5.))
                .child(glyph(icon_name, 12., self.p.text))
                .child(
                    text(name)
                        .text_size(ui(10.25))
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex_1(),
                )
                .child(glyph(
                    if closed {
                        "chevron-right"
                    } else {
                        "chevron-down"
                    },
                    9.,
                    self.p.muted,
                )),
            )
            .when(!closed, |v| v.child(contents))
            .child(self.line())
    }
    fn segment(
        &self,
        key: &'static str,
        names: &[&str],
        active: usize,
        change: impl Fn(&mut Workspace, usize) + 'static + Copy,
    ) -> Div {
        let mut r = row().p(ui(1.5)).bg(rgb(self.p.well)).rounded(ui(7.));
        for (i, name) in names.iter().enumerate() {
            let b = self
                .button((key, i), move |e, _, _| change(e, i))
                .flex_1()
                .h(ui(19.))
                .text_size(ui(9.5))
                .text_color(rgb(self.p.muted))
                .font_weight(FontWeight::MEDIUM)
                .when(i == active, |s| {
                    s.bg(rgb(if self.dark { 0x44464d } else { 0xffffff }))
                        .shadow_sm()
                        .text_color(rgb(self.p.text))
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .child(text((*name).to_owned()));
            r = r.child(b);
        }
        r
    }
    // A single geometry path drives project sliders and the thumbnail size.
    // Use a window listener only for an active drag so the pointer can leave
    // its narrow track. The release point is authoritative even on X11 where
    // intermediate move events may be coalesced.
    fn track(
        &self,
        key: &'static str,
        t: f32,
        update: impl Fn(&mut Workspace, f32, bool) + Copy + 'static,
    ) -> Stateful<Div> {
        let right = self.right;
        let active = move |state: &InspectorState| {
            state
                .drag
                .is_some_and(|(k, side, _)| k == key && side == right)
        };
        let radius = f32::from(ui(5.));
        let bounds = Rc::new(Cell::new((0f32, 1f32)));
        let measure = bounds.clone();
        let position = move |x: Pixels| {
            let (left, width) = bounds.get();
            slider_fraction(x.into(), left, width, radius)
        };
        let start = position.clone();
        let end = position.clone();
        let release = move |e: &mut Workspace,
                            event: &MouseUpEvent,
                            _: &mut Window,
                            cx: &mut Context<Workspace>| {
            if active(&e.inspector) {
                e.inspector.drag = None;
                update(e, end(event.position.x), true);
                cx.notify();
            }
        };
        let dragging = active(self.state);
        let motion = self.cx.listener(move |e, event: &MouseMoveEvent, _, cx| {
            if !active(&e.inspector) {
                return;
            }
            if event.pressed_button == Some(MouseButton::Left) {
                let next = position(event.position.x);
                e.inspector.drag = Some((key, right, next));
                update(e, next, false);
            } else {
                e.inspector.drag = None;
            }
            cx.notify();
        });
        row()
            .id(key)
            .flex_1()
            .min_w_0()
            .relative()
            .h(ui(20.))
            .cursor_pointer()
            .child(
                canvas(
                    move |b, _, _| measure.set((b.origin.x.into(), b.size.width.into())),
                    move |_, _, window, _| {
                        if dragging {
                            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, w, cx| {
                                if phase.capture() {
                                    motion(ev, w, cx);
                                }
                            });
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .h(ui(2.2))
                    .w_full()
                    .rounded_full()
                    .bg(rgb(if self.dark { 0x393c42 } else { 0xdedee0 }))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(rgb(self.p.blue))
                            .w(relative(t)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right(ui(10.))
                    .h(ui(10.))
                    .top(ui(5.))
                    .child(
                        div()
                            .relative()
                            .left(relative(t))
                            .size(ui(10.))
                            .rounded_full()
                            .bg(rgb(0xffffff))
                            .shadow_sm(),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                self.cx.listener(move |e, event: &MouseDownEvent, _, cx| {
                    if key == "card-size" && event.click_count == 2 {
                        e.inspector.list = false;
                        e.inspector.preferred_width = None;
                        e.inspector.drag = None;
                    } else {
                        let next = start(event.position.x);
                        e.inspector.drag = Some((key, right, next));
                        update(e, next, false);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(MouseButton::Left, self.cx.listener(release.clone()))
            .on_mouse_up_out(MouseButton::Left, self.cx.listener(release))
    }

    // Project sliders commit just once for one undo snapshot and one save.
    fn slider(
        &self,
        key: &'static str,
        name: &'static str,
        value: f64,
        range: (f64, f64),
        set: impl Fn(&mut Project, f64) + 'static + Copy,
    ) -> Div {
        let (min, max) = range;
        let interpolate = move |t: f32| min + f64::from(t) * (max - min);
        let value = self
            .state
            .drag
            .filter(|(k, _, _)| *k == key)
            .map_or(value, |(_, _, t)| interpolate(t));
        let t = ((value - min) / (max - min)).clamp(0., 1.) as f32;
        let track = self.track(key, t, move |e, v, released| {
            if released {
                e.edit(|p| {
                    set(p, interpolate(v));
                    Ok(())
                });
            }
        });
        let formatted = format!("{value:.0}%");
        let number = self
            .button((key, 1usize), move |e, w, cx| {
                e.prompt_text(name, &format!("{value:.1}"), w, cx, move |e, input| {
                    if let Some(v) = input
                        .trim()
                        .trim_end_matches('%')
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                    {
                        e.edit(|p| {
                            set(p, v.clamp(min, max));
                            Ok(())
                        });
                    } else {
                        e.status = "请输入有效的百分比".into();
                    }
                })
            })
            .w(ui(34.))
            .h(ui(20.))
            .ml(ui(12.))
            .bg(rgb(self.p.well))
            .child(formatted);
        self.property(name).child(track).child(number)
    }
    fn remove(
        &self,
        title: &'static str,
        delete: impl Fn(&mut Project) -> ProjectResult<()> + 'static,
    ) -> Div {
        let danger = if self.dark { 0xff9388 } else { 0xb6352c };
        row().mt(ui(8.)).justify_end().child(
            self.button("inspector-remove", move |e, _, _| {
                if e.edit(&delete) {
                    e.selected = None;
                }
            })
            .px(ui(7.))
            .gap(ui(5.))
            .text_color(rgb(danger))
            .child(glyph("trash", 10., danger))
            .child(title),
        )
    }
    fn shell(&self) -> Div {
        column()
            .size_full()
            .overflow_hidden()
            .bg(rgb(self.p.panel))
            .text_color(rgb(self.p.text))
            .text_size(ui(10.))
            .line_height(ui(13.))
            .font_weight(FontWeight::MEDIUM)
    }
    fn body(&self, key: &'static str) -> Stateful<Div> {
        div()
            .id(key)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_x_hidden()
            .overflow_y_scroll()
            .px(ui(12.))
            .pt(ui(10.))
            .pb(ui(12.))
            .gap(ui(6.5))
    }
}

fn color_code(s: &str) -> ProjectResult<String> {
    let rgb = s.trim().trim_start_matches('#');
    if rgb.len() != 6 || !rgb.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("请输入六位十六进制颜色，例如 #FFFFFF".into());
    }
    Ok(format!("#{}", rgb.to_ascii_uppercase()))
}
impl Ui<'_, '_> {
    fn color(
        &self,
        id: &'static str,
        name: &'static str,
        color: &str,
        submit: impl Fn(&mut Project, String) -> ProjectResult<()> + 'static + Copy,
    ) -> Div {
        let value = color.to_owned();
        self.property(name).child(
            self.button(id, move |e, w, cx| {
                e.prompt_text(name, &value, w, cx, move |e, input| {
                    if matches!(id, "title-fill" | "title-ink") {
                        e.edit_artwork(|p| submit(p, color_code(&input)?));
                    } else {
                        e.edit(|p| submit(p, color_code(&input)?));
                    }
                })
            })
            .flex_1()
            .bg(rgb(self.p.well))
            .px(ui(6.))
            .gap(ui(6.))
            .justify_start()
            .child(swatch(color).when(id == "subtitle-color", |s| s.size(ui(12.))))
            .child(color.to_owned()),
        )
    }
}

impl Workspace {
    pub(super) fn left_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let media = if self.active == Tab::Clip || self.active == Tab::Sticker {
            Some(self.library_assets(cx))
        } else {
            None
        };
        let widgets = Ui {
            cx,
            state: &self.inspector,
            p: palette(self.dark),
            dark: self.dark,
            right: false,
        };
        if let Some((count, items)) = media {
            let grid = MediaGrid::new(
                self.panel_width(window, false),
                self.layout.zoom,
                self.inspector.preferred_width,
            );
            return widgets.library(count, items, grid);
        }
        if self.active == Tab::Subtitle {
            return widgets.caption_list(self);
        }
        if self.active == Tab::Keyboard {
            return widgets.keyboard_list(self);
        }
        widgets.list(self)
    }
    pub(super) fn right_panel(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let widgets = Ui {
            cx,
            state: &self.inspector,
            p: palette(self.dark),
            dark: self.dark,
            right: true,
        };
        if self.active == Tab::Subtitle {
            return widgets.caption_fields(self);
        }
        if self.active == Tab::Keyboard {
            return widgets.keyboard_fields(self);
        }
        if matches!(self.active, Tab::Sticker | Tab::Title) {
            if let Some(i) = self.selected.filter(|i| *i < self.project.stickers.len()) {
                return widgets.sticker(i, &self.project.stickers[i]);
            }
        }
        widgets.properties(self)
    }
}

fn tab_name(tab: Tab) -> &'static str {
    match tab {
        Tab::Clip => "视频",
        Tab::Title => "标题",
        Tab::Subtitle => "字幕",
        Tab::Sticker => "贴图",
        Tab::Sound => "音频",
        Tab::Motion => "3D 运镜",
        Tab::Zoom => "缩放",
        Tab::Mask => "遮罩",
        Tab::Video => "画中画",
        Tab::Style => "画布",
        Tab::Keyboard => "按键",
        Tab::Assistant => "助手",
    }
}
impl Ui<'_, '_> {
    fn list(&self, e: &Workspace) -> AnyElement {
        let tab = e.active;
        let p = &e.project;
        let mut body = self.body("track-list");
        let mut entries = Vec::new();
        match tab {
            Tab::Title => {
                body = body
                    .child(self.command("title-add", "添加标题", new_title))
                    .child(self.command("html-add", "导入 HTML 动效", |e, _, cx| {
                        e.choose_media(Import::Title, cx)
                    }))
                    .child(self.label("支持单个纯文本标题及 dogsc-params"));
                for (i, s) in p.stickers.iter().enumerate() {
                    if let Some(c) = &s.title {
                        entries.push((i, s.start, c.text.clone()));
                    }
                }
            }
            Tab::Sound => {
                body = body.child(self.command("music-add", "导入音频", |e, _, cx| {
                    e.choose_media(Import::Music, cx)
                }));
                for (i, a) in p.audio_clips.iter().enumerate() {
                    entries.push((i, a.start, stem(&a.path)));
                }
            }
            Tab::Video => {
                body = body.child(self.command("video-add", "添加画中画", |e, _, cx| {
                    e.choose_media(Import::Overlay, cx)
                }));
                for (i, v) in p.video_clips.iter().enumerate() {
                    entries.push((i, v.start, stem(&v.path)));
                }
            }
            Tab::Zoom | Tab::Motion | Tab::Mask => {
                body =
                    body.child(self.command("effect-add", "在播放头添加", move |e, _, _| {
                        let start = e.position.min((e.project.duration() - 0.25).max(0.));
                        let mut i = 0;
                        if e.edit(|p| {
                            let end = (start + 2.).min(p.duration());
                            match tab {
                                Tab::Zoom => {
                                    i = p.zooms.len();
                                    p.zooms.push(crate::project::Zoom {
                                        start,
                                        end,
                                        x: 0.5,
                                        y: 0.5,
                                        scale: 1.6,
                                        automatic: false,
                                    });
                                }
                                Tab::Mask => {
                                    i = p.masks.len();
                                    p.masks.push(crate::project::Mask {
                                        start,
                                        end,
                                        x: 0.25,
                                        y: 0.25,
                                        width: 0.5,
                                        height: 0.5,
                                        spotlight: false,
                                    });
                                }
                                _ => {
                                    i = p.screen_motions.len();
                                    p.screen_motions.push(crate::scene::ScreenMotion {
                                        start,
                                        end,
                                        rotation_y: 12.,
                                        scale: 1.2,
                                        ..Default::default()
                                    });
                                }
                            }
                            Ok(())
                        }) {
                            e.tab(tab, Some(i));
                            e.seek(start);
                        }
                    }));
                match tab {
                    Tab::Zoom => {
                        body = body.child(self.command(
                            "automatic-zoom",
                            "自动缩放",
                            |e, _, _| {
                                e.edit(|p| {
                                    p.auto_zoom();
                                    Ok(())
                                });
                                e.selected = None;
                            },
                        ));
                        for (i, z) in p.zooms.iter().enumerate() {
                            entries.push((i, z.start, format!("缩放 {:.1}×", z.scale)));
                        }
                    }
                    Tab::Mask => {
                        for (i, m) in p.masks.iter().enumerate() {
                            entries.push((
                                i,
                                m.start,
                                if m.spotlight { "聚光" } else { "遮罩" }.into(),
                            ));
                        }
                    }
                    _ => {
                        for (i, m) in p.screen_motions.iter().enumerate() {
                            entries.push((i, m.start, "3D 运镜".into()));
                        }
                    }
                }
            }
            Tab::Style => {
                body = body
                    .child(self.label("画布比例"))
                    .child(self.ratios(p))
                    .child(self.label("背景图案"));
                for (id, name) in [
                    ("none", "纯色"),
                    ("gradient", "渐变"),
                    ("grid", "网格"),
                    ("dots", "圆点"),
                    ("mesh", "网状渐变"),
                ] {
                    body = body.child(
                        self.command(id, name, move |e, _, _| {
                            e.edit(|p| {
                                p.scene.pattern = id.into();
                                p.scene.background_image = None;
                                Ok(())
                            });
                        })
                        .when(p.scene.pattern == id, |b| {
                            b.bg(rgb(self.p.wash)).text_color(rgb(self.p.blue))
                        }),
                    );
                }
                body = body.child(self.command("image-bg", "导入背景图片", |e, _, cx| {
                    e.choose_media(Import::Background, cx)
                }));
            }
            _ => {}
        }
        for (i, at, title) in entries {
            body = body.child(
                self.button(("track-entry", i), move |e, _, _| {
                    e.tab(tab, Some(i));
                    e.seek(at);
                })
                .h(ui(27.))
                .px(ui(7.))
                .gap(ui(7.))
                .when(e.selected == Some(i), |s| s.bg(rgb(self.p.well)))
                .child(text(clock(at)).text_color(rgb(self.p.muted)))
                .child(text(title).flex_1()),
            );
        }
        self.shell()
            .child(self.header(tab_name(tab), false, None))
            .child(body)
            .into_any_element()
    }

    fn ratios(&self, p: &Project) -> Div {
        const ASPECTS: [&str; 5] = ["original", "16:9", "9:16", "4:3", "1:1"];
        self.segment(
            "aspect",
            &["原始", "16:9", "9:16", "4:3", "1:1"],
            ASPECTS
                .iter()
                .position(|a| *a == p.scene.aspect)
                .unwrap_or(5),
            |e, i| {
                e.edit(|p| {
                    p.scene.aspect = ASPECTS[i].into();
                    Ok(())
                });
            },
        )
    }
    fn appearance(&self, p: &Project) -> Div {
        let mut fields = column()
            .gap(ui(6.))
            .child(self.ratios(p))
            .child(self.color("canvas-bg", "背景颜色", &p.background, |p, c| {
                p.background = c;
                p.scene.background_image = None;
                Ok(())
            }))
            .child(self.color(
                "pattern-color",
                "图案颜色",
                &p.scene.pattern_color,
                |p, c| {
                    p.scene.pattern_color = c;
                    Ok(())
                },
            ))
            .child(self.slider(
                "padding",
                "边距",
                p.padding as f64 / 10.,
                (0., 100.),
                |p, v| p.padding = (v * 10.).round() as u32,
            ))
            .child(self.slider(
                "corners",
                "圆角",
                p.scene.corner_radius / 5.,
                (0., 100.),
                |p, v| p.scene.corner_radius = v * 5.,
            ))
            .child(self.slider(
                "shadow",
                "阴影",
                p.scene.shadow * 100.,
                (0., 100.),
                |p, v| p.scene.shadow = v / 100.,
            ))
            .child(self.slider(
                "content",
                "画面大小",
                p.scene.content_scale * 100.,
                (10., 400.),
                |p, v| p.scene.content_scale = v / 100.,
            ));
        if p.sources.iter().any(|s| s.camera.is_some()) {
            fields = fields
                .child(self.line())
                .child(self.switch("显示摄像头", p.show_camera, |p| {
                    p.show_camera = !p.show_camera
                }))
                .child(self.switch("镜像", p.scene.camera_mirrored, |p| {
                    p.scene.camera_mirrored = !p.scene.camera_mirrored
                }))
                .child(self.slider(
                    "camera-size",
                    "画面宽度",
                    p.scene.camera_width * 100.,
                    (1., 100.),
                    |p, v| p.scene.camera_width = v / 100.,
                ))
                .child(self.slider(
                    "camera-x",
                    "水平位置",
                    p.scene.camera_x * 100.,
                    (0., 100.),
                    |p, v| p.scene.camera_x = v / 100.,
                ))
                .child(self.slider(
                    "camera-y",
                    "垂直位置",
                    p.scene.camera_y * 100.,
                    (0., 100.),
                    |p, v| p.scene.camera_y = v / 100.,
                ));
        }
        fields
    }
    fn properties(&self, e: &Workspace) -> AnyElement {
        let p = &e.project;
        let mut body = self.body("project-properties");
        match e.active {
            Tab::Clip | Tab::Assistant => {
                let i = e.index();
                let s = &p.segments[i];
                const SPEEDS: [f64; 6] = [1., 1.25, 1.5, 2., 3., 4.];
                body = body
                    .child(
                        text_line(format!("{} · 第 {} 段", p.title, i + 1))
                            .text_color(rgb(self.p.muted)),
                    )
                    .child(self.label("播放速度"))
                    .child(self.segment(
                        "rate",
                        &["1×", "1.25×", "1.5×", "2×", "3×", "4×"],
                        SPEEDS.iter().position(|v| *v == s.speed).unwrap_or(6),
                        move |e, j| {
                            e.edit(|p| p.speed(i, SPEEDS[j]));
                        },
                    ))
                    .child(
                        row()
                            .gap(ui(6.))
                            .child(
                                self.command("clip-split", "分割", |e, _, _| e.timeline_split())
                                    .flex_1(),
                            )
                            .child(
                                self.command("clip-delete", "删除片段", move |e, _, _| {
                                    if e.edit(|p| p.delete(i)) {
                                        e.selected = None;
                                    }
                                })
                                .flex_1(),
                            ),
                    );
                if let Some(media) = &p.sources[s.source].inserted {
                    body = body.child(self.inserted_controls(e, i, media));
                }
                body = body
                    .child(self.section("clip-canvas", "画布", "layout", self.appearance(p)))
                    .child(self.section("cursor", "光标", "cursor", self.cursor_controls(e)));
                if p.has_keyboard_activity() {
                    body = body.child(self.keyboard_link(e));
                }
            }
            Tab::Style => {
                body = body
                    .child(self.appearance(p))
                    .child(self.section("cursor", "光标", "cursor", self.cursor_controls(e)))
                    .child(self.keyboard_link(e))
            }
            Tab::Sound => {
                body = body
                    .child(self.switch("麦克风静音", p.mic_muted, |p| {
                        p.mic_muted = !p.mic_muted
                    }))
                    .child(self.slider(
                        "mic",
                        "麦克风",
                        p.mic_volume * 100.,
                        (0., 100.),
                        |p, v| p.mic_volume = v / 100.,
                    ))
                    .child(self.switch("系统声音静音", p.system_muted, |p| {
                        p.system_muted = !p.system_muted
                    }))
                    .child(self.slider(
                        "system-audio",
                        "系统声音",
                        p.system_volume * 100.,
                        (0., 100.),
                        |p, v| p.system_volume = v / 100.,
                    ));
                if let Some(i) = e.selected.filter(|i| *i < p.audio_clips.len()) {
                    let a = &p.audio_clips[i];
                    body = body
                        .child(self.line())
                        .child(text_line(stem(&a.path)))
                        .child(self.slider(
                            "music",
                            "音量",
                            a.volume * 100.,
                            (0., 100.),
                            move |p, v| p.audio_clips[i].volume = v / 100.,
                        ))
                        .child(self.slider(
                            "fade-in",
                            "淡入",
                            a.fade_in / (a.end - a.start) * 100.,
                            (0., 100.),
                            move |p, v| {
                                let a = &mut p.audio_clips[i];
                                a.fade_in = (a.end - a.start) * v / 100.;
                            },
                        ))
                        .child(self.slider(
                            "fade-out",
                            "淡出",
                            a.fade_out / (a.end - a.start) * 100.,
                            (0., 100.),
                            move |p, v| {
                                let a = &mut p.audio_clips[i];
                                a.fade_out = (a.end - a.start) * v / 100.;
                            },
                        ))
                        .child(self.remove("删除音频", move |p| {
                            p.audio_clips.remove(i);
                            Ok(())
                        }));
                }
            }
            Tab::Zoom if e.selected.is_some_and(|i| i < p.zooms.len()) => {
                let i = e.selected.unwrap();
                let z = &p.zooms[i];
                body = body
                    .child(self.slider(
                        "zoom-factor",
                        "倍率",
                        z.scale * 100.,
                        (100., 600.),
                        move |p, v| p.zooms[i].scale = v / 100.,
                    ))
                    .child(self.slider(
                        "zoom-x",
                        "水平焦点",
                        z.x * 100.,
                        (0., 100.),
                        move |p, v| p.zooms[i].x = v / 100.,
                    ))
                    .child(self.slider(
                        "zoom-y",
                        "垂直焦点",
                        z.y * 100.,
                        (0., 100.),
                        move |p, v| p.zooms[i].y = v / 100.,
                    ))
                    .child(self.remove("删除缩放", move |p| {
                        p.zooms.remove(i);
                        Ok(())
                    }));
            }
            Tab::Mask if e.selected.is_some_and(|i| i < p.masks.len()) => {
                let i = e.selected.unwrap();
                let m = &p.masks[i];
                body = body
                    .child(self.switch("聚光", m.spotlight, move |p| {
                        p.masks[i].spotlight = !p.masks[i].spotlight
                    }))
                    .child(self.slider(
                        "mask-x",
                        "水平位置",
                        m.x * 100.,
                        (0., 100.),
                        move |p, v| {
                            let m = &mut p.masks[i];
                            m.x = (v / 100.).min(1. - m.width);
                        },
                    ))
                    .child(self.slider(
                        "mask-y",
                        "垂直位置",
                        m.y * 100.,
                        (0., 100.),
                        move |p, v| {
                            let m = &mut p.masks[i];
                            m.y = (v / 100.).min(1. - m.height);
                        },
                    ))
                    .child(self.slider(
                        "mask-w",
                        "宽度",
                        m.width * 100.,
                        (1., 100.),
                        move |p, v| {
                            let m = &mut p.masks[i];
                            m.width = (v / 100.).min(1. - m.x);
                        },
                    ))
                    .child(self.slider(
                        "mask-h",
                        "高度",
                        m.height * 100.,
                        (1., 100.),
                        move |p, v| {
                            let m = &mut p.masks[i];
                            m.height = (v / 100.).min(1. - m.y);
                        },
                    ))
                    .child(self.remove("删除遮罩", move |p| {
                        p.masks.remove(i);
                        Ok(())
                    }));
            }
            Tab::Motion if e.selected.is_some_and(|i| i < p.screen_motions.len()) => {
                let i = e.selected.unwrap();
                let m = &p.screen_motions[i];
                body = body
                    .child(self.slider(
                        "motion-size",
                        "倍率",
                        m.scale * 100.,
                        (10., 400.),
                        move |p, v| p.screen_motions[i].scale = v / 100.,
                    ))
                    .child(self.slider(
                        "motion-x",
                        "水平焦点",
                        m.x * 100.,
                        (0., 100.),
                        move |p, v| p.screen_motions[i].x = v / 100.,
                    ))
                    .child(self.slider(
                        "motion-y",
                        "垂直焦点",
                        m.y * 100.,
                        (0., 100.),
                        move |p, v| p.screen_motions[i].y = v / 100.,
                    ))
                    .child(self.slider(
                        "motion-tilt",
                        "俯仰",
                        m.rotation_x / 0.75,
                        (-100., 100.),
                        move |p, v| p.screen_motions[i].rotation_x = v * 0.75,
                    ))
                    .child(self.slider(
                        "motion-yaw",
                        "偏航",
                        m.rotation_y / 0.75,
                        (-100., 100.),
                        move |p, v| p.screen_motions[i].rotation_y = v * 0.75,
                    ))
                    .child(self.slider(
                        "motion-roll",
                        "旋转",
                        m.rotation_z / 1.8,
                        (-100., 100.),
                        move |p, v| p.screen_motions[i].rotation_z = v * 1.8,
                    ))
                    .child(self.slider(
                        "motion-depth",
                        "透视",
                        m.perspective * 100.,
                        (0., 100.),
                        move |p, v| p.screen_motions[i].perspective = v / 100.,
                    ))
                    .child(self.switch("缓慢推进", m.slow_push, move |p| {
                        p.screen_motions[i].slow_push = !p.screen_motions[i].slow_push
                    }))
                    .child(self.remove("删除运镜", move |p| {
                        p.screen_motions.remove(i);
                        Ok(())
                    }));
            }
            Tab::Video if e.selected.is_some_and(|i| i < p.video_clips.len()) => {
                let i = e.selected.unwrap();
                let v = &p.video_clips[i];
                body = body
                    .child(text_line(stem(&v.path)))
                    .child(self.slider(
                        "pip-x",
                        "水平位置",
                        v.x * 100.,
                        (0., 100.),
                        move |p, value| {
                            let v = &mut p.video_clips[i];
                            v.x = (value / 100.).min(1. - v.width);
                        },
                    ))
                    .child(self.slider(
                        "pip-y",
                        "垂直位置",
                        v.y * 100.,
                        (0., 100.),
                        move |p, value| {
                            let v = &mut p.video_clips[i];
                            v.y = (value / 100.).min(1. - v.height);
                        },
                    ))
                    .child(self.slider(
                        "pip-width",
                        "大小",
                        v.width * 100.,
                        (2., 100.),
                        move |p, value| {
                            let v = &mut p.video_clips[i];
                            let ratio = v.height / v.width;
                            v.width = (value / 100.).min(1. / ratio);
                            v.height = v.width * ratio;
                            v.x = v.x.min(1. - v.width);
                            v.y = v.y.min(1. - v.height);
                        },
                    ))
                    .child(self.slider(
                        "pip-opacity",
                        "不透明度",
                        v.opacity * 100.,
                        (0., 100.),
                        move |p, v| p.video_clips[i].opacity = v / 100.,
                    ))
                    .child(self.remove("删除画中画", move |p| {
                        p.video_clips.remove(i);
                        Ok(())
                    }));
            }
            Tab::Title | Tab::Sticker => {
                body = body
                    .child(self.command("create-card", "添加标题", new_title))
                    .child(self.command("insert-html", "导入 HTML 动效", |e, _, cx| {
                        e.choose_media(Import::Title, cx)
                    }))
                    .child(self.command("insert-sticker", "添加图片", |e, _, cx| {
                        e.choose_media(Import::Picture, cx)
                    }));
            }
            _ => body = body.child(self.label("从左侧或时间线选择片段")),
        }
        self.shell()
            .child(self.header(
                if e.active == Tab::Assistant {
                    "视频"
                } else {
                    tab_name(e.active)
                },
                true,
                None,
            ))
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/GpuiInspectorTests.rs"]
mod tests;
