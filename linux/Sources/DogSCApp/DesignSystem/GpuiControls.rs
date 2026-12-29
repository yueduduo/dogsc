//! GPUI window controls, inspector shortcuts and playback toolbar.
use super::*;
use crate::editor::scene::{presets_root, Preset};
use std::{cell::RefCell, collections::HashMap};

#[path = "DogArtwork.rs"]
mod artwork;
#[path = "../Editor/Library/GpuiRecentProjects.rs"]
mod recent;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Preferences,
    Project,
    Layers,
    Insert,
    Speed,
    Aspect,
    Scene,
    Monitor,
    Recent,
}

pub(super) struct ControlState {
    pub(super) rate: f64,
    pub(super) looping: bool,
    pub(super) guides: bool,
    pub(super) fast: bool,
    pub(super) confirming_trash: bool,
    menu: Menu,
    anchor: Point<Pixels>,
    adjusting: Option<Slider>,
    scenes: Vec<(String, PathBuf)>,
    recent: recent::State,
    before_mute: f32,
}

impl Default for ControlState {
    fn default() -> Self {
        Self {
            rate: 1.,
            looping: false,
            guides: false,
            fast: false,
            confirming_trash: false,
            menu: Menu::Preferences,
            anchor: Point::default(),
            adjusting: None,
            scenes: Vec::new(),
            recent: Default::default(),
            before_mute: 1.,
        }
    }
}

// Keep design size separate from texture size. A 12pt symbol viewed at 200%
// on a 2x display needs a 48px texture, with the same stroke proportions as
// its 24px counterpart at 100%. Avoid upsampling on high-density displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct GlyphSize {
    half_points: u32,
    pixels: u32,
}

impl GlyphSize {
    fn new(size: f32, density: f32) -> Self {
        let half_points = (size * 2.).round().clamp(2., 512.) as u32;
        let pixels = (size * density.max(2.)).round().clamp(2., 1024.) as u32;
        Self {
            half_points,
            pixels,
        }
    }
}

// GPUI places each glyph in its own atlas cell. The Mac toolbar mixes
// odd and even stroke extents; centring both on integer edges thickens
// one side or drops a row. Align the ink, leaving the button hitbox alone.
// Offsets are fractions of a backing pixel, independent of the density.
fn atlas_offset(name: &str, size: i32) -> (f64, f64) {
    let (x, y) = crate::icons::optical_offset(name, size, 2);
    let half = 0.5;
    let (dx, dy) = match (name, size) {
        ("layers", 14) | ("panel-right", 12) | ("microphone", 13) => (-half, 0.),
        ("more", 12) | ("shelf-ai", 16) => (0., half),
        ("sun", 12) => (-0.125, 0.125),
        ("trash", 12) => (-0.125, 0.25),
        ("settings", 12) | ("dot-circle", 13) => (half, 0.),
        ("fit-preview", 12) => (0.125, 0.),
        ("shelf-subtitle", 16) => (half, half),
        ("chevron-left", 10) => (0.375, 0.125),
        ("subtitle-bold", 10) => (0.25, 0.125),
        ("crop", 13) => (0.25, -0.25),
        ("cursor", 12) => (0.25, -0.125),
        ("scissors", 12) => (-0.25, 0.),
        ("chevron-down", 7) => (0., 0.25),
        ("chevron-down", 9) => (0., 0.125),
        ("fit", 12) => (0., 0.125),
        ("next", 10) => (0.75, 0.),
        ("magnet", 12) => (-0.25, -0.25),
        ("keyboard", 13) => (0., -0.25),
        _ => (0., 0.),
    };
    (x * 2. + dx, y * 2. + dy)
}

// Render an alpha mask once per glyph, size and appearance. GPUI's atlas
// stores straight-alpha BGRA. In particular, antialiased pixels should keep
// the original ink colour even on a dark background.
fn raster(name: &str, dimensions: GlyphSize, color: u32, selected: bool) -> Arc<RenderImage> {
    let side = dimensions.pixels;
    let size = f64::from(dimensions.half_points) / 2.;
    let scale = f64::from(side) / size;
    if name == "dog-mark" && size > 25. {
        return Arc::new(RenderImage::new(vec![image::Frame::new(artwork::large(
            side,
            size > 40.,
        ))]));
    }
    let mut frame = image::RgbaImage::new(side, side);
    let mut paint = |ink: u32, iris: bool| {
        let mut mask = cairo::ImageSurface::create(cairo::Format::A8, side as i32, side as i32)
            .expect("create icon mask");
        {
            let cr = cairo::Context::new(&mask).expect("create icon context");
            cr.scale(scale, scale);
            if name == "dog-mark" {
                artwork::small(&cr, size, iris);
            } else {
                // Preserve the original half-device-pixel phase in the atlas.
                let (dx, dy) = atlas_offset(name, size as i32);
                let (sx, sy) = match (name, size as i32) {
                    ("chevron-left", 10) => (1.1, 1.1),
                    ("fit", 12) => (1., 0.985),
                    ("subtitle-bold", 10) => (0.94, 0.985),
                    _ => (1., 1.),
                };
                cr.translate(
                    dx / scale + size * (1. - sx) / 2.,
                    dy / scale + size * (1. - sy) / 2.,
                );
                cr.scale(sx, sy);
                crate::icons::draw_state(&cr, name, 0., 0., size, selected);
            }
        }
        let stride = mask.stride() as usize;
        let data = mask.data().expect("read icon mask");
        let [_, red, green, blue] = ink.to_be_bytes();
        for (x, y, pixel) in frame.enumerate_pixels_mut() {
            let alpha = data[y as usize * stride + x as usize];
            if !iris || alpha > 0 {
                *pixel = image::Rgba([blue, green, red, alpha]);
            }
        }
    };
    paint(color, false);
    if name == "dog-mark" {
        // DogMark's eye occupies the transparent cutout in both themes.
        paint(
            if color == palette(true).text {
                0x86c4ff
            } else {
                0x0953ad
            },
            true,
        );
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(frame)]))
}

fn styled_glyph(name: &str, size: f32, color: u32, selected: bool) -> Img {
    type Variants = HashMap<(GlyphSize, u32, bool), Arc<RenderImage>>;
    thread_local! {
        static GLYPHS: RefCell<HashMap<Arc<str>, Variants>> = RefCell::new(HashMap::new());
    }
    let name = Arc::<str>::from(name);
    let view_scale = zoom();
    img(move |window: &mut Window, _: &mut App| {
        let dimensions = GlyphSize::new(size, window.scale_factor() * view_scale);
        Some(Ok(GLYPHS.with(|cache| {
            let mut cache = cache.borrow_mut();
            let variants = cache.entry(name.clone()).or_default();
            variants
                .entry((dimensions, color, selected))
                .or_insert_with(|| raster(&name, dimensions, color, selected))
                .clone()
        })))
    })
    .flex_none()
    .size(ui(size))
}

pub(super) fn glyph(name: &str, size: f32, color: u32) -> Img {
    styled_glyph(name, size, color, false)
}

struct Hint {
    text: SharedString,
    dark: bool,
    scale: f32,
}

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(self.dark);
        // Hints render via a separate GPUI view after the workspace pass.
        let ui = |value: f32| px(value * self.scale);
        let body = div()
            .max_w(ui(300.))
            .rounded(ui(6.))
            .border_1()
            .border_color(rgb(if self.dark { 0x565961 } else { 0xd6d9de }))
            .bg(rgb(if self.dark { 0x34363c } else { 0xffffff }))
            .text_color(rgb(colors.text))
            .text_size(ui(12.))
            .line_height(ui(17.))
            .px(ui(8.))
            .py(ui(4.))
            .child(self.text.clone());
        // Leave the cursor hotspot and the hovered icon unobscured.
        div().pt(ui(13.)).child(body)
    }
}

// These are GPUI views painted in the owner window, including on X11 without
// a compositor. There is no separate transparent window or external shadow.
pub(super) fn tooltip(
    text: &str,
    dark: bool,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = SharedString::from(text.to_owned());
    let scale = zoom();
    move |_, cx| {
        cx.new(|_| Hint {
            text: text.clone(),
            dark,
            scale,
        })
        .into()
    }
}

pub(super) fn button(
    cx: &Context<Workspace>,
    dark: bool,
    id: impl Into<ElementId>,
    hint: &str,
    action: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> Stateful<Div> {
    let p = palette(dark);
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(ui(6.))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(p.well)))
        .active(move |s| s.bg(rgb(p.wash)))
        .tooltip(tooltip(hint, dark))
        .on_click(cx.listener(move |e, _, window, cx| {
            action(e, window, cx);
            cx.notify();
        }))
}

fn toolbar_button(
    cx: &Context<Workspace>,
    dark: bool,
    name: &'static str,
    size: f32,
    hint: &str,
    action: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> Stateful<Div> {
    let color = if dark {
        palette(true).text
    } else if matches!(name, "prev" | "next" | "crop" | "plus") {
        0x535963
    } else {
        0x333a44
    };
    button(cx, dark, name, hint, action)
        .size(ui(24.))
        .child(glyph(name, size, color))
}

fn divider(color: u32) -> Div {
    div()
        .flex_none()
        .w(ui(1.))
        .h(ui(13.))
        .mx(ui(5.5))
        .bg(rgb(color))
}

fn show_menu(menu: Menu) -> impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) {
    move |e, w, _| {
        if menu == Menu::Scene {
            e.controls.scenes = fs::read_dir(presets_root())
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| {
                    entry.file_type().is_ok_and(|f| f.is_dir())
                        && uuid::Uuid::parse_str(&entry.file_name().to_string_lossy()).is_ok()
                })
                .filter_map(|entry| {
                    Preset::read(&entry.path())
                        .ok()
                        .map(|preset| (preset.name, entry.path()))
                })
                .collect();
            e.controls.scenes.sort_by(|a, b| a.0.cmp(&b.0));
        }
        e.controls.anchor = w.mouse_position();
        e.settings = true;
        e.controls.menu = menu;
    }
}

fn select(tab: Tab) -> impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) {
    move |e, _, _| {
        e.left = true;
        e.right = true;
        if tab == Tab::Assistant {
            e.open_assistant();
        } else {
            e.tab(tab, None);
        }
    }
}

fn open_folder(e: &mut Workspace, _: &mut Window, _: &mut Context<Workspace>) {
    use gio::prelude::FileExt as _;
    let uri = gio::File::for_path(&e.project.root).uri();
    if let Err(error) = gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>) {
        e.status = format!("打开工程文件夹失败 · {error}");
    }
}

fn rename(e: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) {
    let initial = e.project.title.clone();
    e.prompt_text("修改工程名称", &initial, w, cx, |editor, title| {
        let title = title.trim();
        if title.is_empty() || title.contains('/') || matches!(title, "." | "..") {
            editor.status = "请输入有效的工程名称".into();
        } else if title != editor.project.title {
            editor.edit(|p| {
                p.title = title.to_owned();
                Ok(())
            });
        }
    });
}

fn can_trash(project: &Project) -> bool {
    let path = &project.root;
    path.extension().is_some_and(|s| s == "dogscproject")
        && !path.is_symlink()
        && path.join("project.json").is_file()
}

fn trash(e: &mut Workspace, _w: &mut Window, cx: &mut Context<Workspace>) {
    if !can_trash(&e.project) {
        return;
    }
    e.settings = false;
    e.controls.confirming_trash = true;
    cx.notify();
}

impl Workspace {
    pub(super) fn trash_prompt(&self, cx: &Context<Self>) -> Stateful<Div> {
        let c = palette(self.dark);
        let root = self.project.root.clone();
        let path_text = root.display().to_string();
        let danger = 0xd64848;
        let buttons = div()
            .flex()
            .justify_end()
            .gap(ui(8.))
            .child(
                div()
                    .id("trash-cancel")
                    .px(ui(14.))
                    .py(ui(6.))
                    .rounded(ui(7.))
                    .bg(rgb(c.well))
                    .text_size(ui(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(c.text))
                    .cursor_pointer()
                    .hover(move |s| s.opacity(0.88))
                    .child("取消")
                    .on_click(cx.listener(|e, _, _, cx| {
                        cx.stop_propagation();
                        e.controls.confirming_trash = false;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("trash-accept")
                    .px(ui(14.))
                    .py(ui(6.))
                    .rounded(ui(7.))
                    .bg(rgb(danger))
                    .text_size(ui(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(0xffffff))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .child("移到回收站")
                    .on_click(cx.listener(move |e, _, w, cx| {
                        use gio::prelude::FileExt as _;
                        cx.stop_propagation();
                        e.controls.confirming_trash = false;
                        if root != e.project.root || !can_trash(&e.project) {
                            cx.notify();
                            return;
                        }
                        match e.project.save().and_then(|_| {
                            gio::File::for_path(&root)
                                .trash(gio::Cancellable::NONE)
                                .map_err(|err| err.to_string())
                        }) {
                            Ok(()) => w.remove_window(),
                            Err(error) => {
                                e.status = format!("未能移到回收站 · {error}");
                                cx.notify();
                            }
                        }
                    })),
            );
        div()
            .id("trash-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x10152242))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|e, _, _, cx| {
                    cx.stop_propagation();
                    e.controls.confirming_trash = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("trash-dialog")
                    .w(ui(380.))
                    .rounded(ui(14.))
                    .p(ui(18.))
                    .bg(rgb(c.panel))
                    .border_1()
                    .border_color(rgb(c.line))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(ui(12.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(ui(10.))
                            .child(
                                div()
                                    .size(ui(28.))
                                    .flex_none()
                                    .rounded(ui(8.))
                                    .bg(rgba(0xd648481a))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(glyph("trash", 14., danger)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .text_size(ui(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(c.text))
                                    .child("将整个工程移到回收站？"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(ui(11.5))
                            .text_color(rgb(c.muted))
                            .child("将先保存当前编辑，再将工程及其素材移到系统回收站。"),
                    )
                    .child(
                        div()
                            .w_full()
                            .rounded(ui(8.))
                            .bg(rgb(c.well))
                            .border_1()
                            .border_color(rgb(c.line))
                            .px(ui(10.))
                            .py(ui(7.))
                            .overflow_hidden()
                            .flex()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(ui(11.))
                                    .text_color(rgb(c.muted))
                                    .child(path_text),
                            ),
                    )
                    .child(buttons),
            )
    }
}

impl Workspace {
    pub(super) fn header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let dark = self.dark || self.mode.focused;
        let p = palette(dark);
        let width = f32::from(window.viewport_size().width) / self.layout.zoom;
        let compact = width < 940.;
        let mut lights = div()
            .id("traffic-lights")
            .flex_none()
            .flex()
            .items_center()
            .gap(ui(5.75))
            .mr(ui(13.));
        for (index, label, color) in [
            (0usize, "关闭", 0xff5f57),
            (1, "最小化", 0xffbd2e),
            (2, "最大化或还原", 0x28c840),
        ] {
            lights = lights.child(
                div()
                    .id(("window-control", index))
                    .size(ui(10.))
                    .rounded_full()
                    .bg(rgb(color))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.78))
                    .tooltip(tooltip(label, dark))
                    .on_click(cx.listener(move |e, _, window, cx| match index {
                        0 => e.request_close(window, cx),
                        1 => window.minimize_window(),
                        _ => window.zoom_window(),
                    })),
            );
        }
        let title = div()
            .id("drag-title")
            .max_w(ui(245.))
            .min_w(ui(0.))
            .truncate()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(ui(10.5))
            .ml(ui(9.5))
            .child(self.project.title.clone())
            .tooltip(tooltip(&self.project.root.display().to_string(), dark))
            .on_mouse_down(MouseButton::Left, |event, w, _| {
                if event.click_count == 2 {
                    w.zoom_window();
                } else {
                    w.start_window_move();
                }
            });
        if self.mode.focused {
            return div()
                .relative()
                .w_full()
                .flex_none()
                .h(ui(39.))
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(p.bg))
                .child(title)
                .child(div().absolute().left(ui(14.)).child(lights))
                .into_any_element();
        }
        let mut trash_button = div()
            .id("project-trash")
            .size(ui(26.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(ui(6.))
            .child(glyph("trash", 12., p.text));
        trash_button = if can_trash(&self.project) {
            trash_button
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(p.well)))
                .tooltip(tooltip("将工程移到回收站", dark))
                .on_click(cx.listener(|e, _, w, cx| trash(e, w, cx)))
        } else {
            trash_button
                .opacity(0.35)
                .tooltip(tooltip("仅可移除独立工程包", dark))
        };
        div()
            .id("editor-header")
            .flex_none()
            .w_full()
            .h(ui(39.))
            .px(ui(9.))
            .pt(ui(1.))
            .flex()
            .items_center()
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .text_size(ui(11.))
            .border_b_1()
            .border_color(rgb(p.line))
            .child(lights)
            .child(glyph("dog-mark", 16., p.text))
            .child(title)
            .child(
                toolbar_button(
                    cx,
                    dark,
                    "chevron-down",
                    8.,
                    "工程",
                    show_menu(Menu::Project),
                )
                .w(ui(18.)),
            )
            // Both actions remain accessible through the project menu.
            .when(!compact, |bar| {
                bar.child(toolbar_button(
                    cx,
                    dark,
                    "pencil",
                    11.,
                    "修改工程名称",
                    rename,
                ))
                .child(toolbar_button(
                    cx,
                    dark,
                    "folder",
                    13.,
                    "打开工程文件夹",
                    open_folder,
                ))
            })
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |event, w, _| {
                        if event.click_count == 2 {
                            w.zoom_window();
                        } else {
                            w.start_window_move();
                        }
                    }),
            )
            .when(!self.left, |bar| {
                bar.child(toolbar_button(
                    cx,
                    dark,
                    "panel-left",
                    12.,
                    "显示素材栏",
                    |e, _, _| {
                        e.mode.wide = None;
                        e.left = true
                    },
                ))
            })
            .when(!self.right, |bar| {
                bar.child(toolbar_button(
                    cx,
                    dark,
                    "panel-right",
                    12.,
                    "显示检查器",
                    |e, _, _| {
                        e.mode.wide = None;
                        e.right = true
                    },
                ))
            })
            .child(
                button(cx, dark, "scene", "场景预设", show_menu(Menu::Scene))
                    .h(ui(25.))
                    .w(ui(if compact { 26. } else { 81. }))
                    .justify_start()
                    .px(ui(6.))
                    .gap(ui(4.))
                    .text_size(ui(10.))
                    .child(glyph("layers", 14., p.text))
                    .when(!compact, |item| {
                        item.child("场景预设")
                            .child(glyph("chevron-down", 8., p.text))
                    }),
            )
            .child(
                toolbar_button(
                    cx,
                    dark,
                    if dark { "moon" } else { "sun" },
                    12.,
                    if dark { "浅色外观" } else { "深色外观" },
                    |e, _, cx| settings::set_dark(!e.dark, cx),
                )
                .w(ui(26.)),
            )
            .child(trash_button)
            .child(
                toolbar_button(
                    cx,
                    dark,
                    "settings",
                    12.,
                    "体验设置",
                    show_menu(Menu::Preferences),
                )
                .w(ui(26.)),
            )
            .when(!compact, |bar| bar.child(divider(p.line).mx(ui(7.))))
            .child(
                button(
                    cx,
                    dark,
                    "export-config",
                    "导出偏好",
                    Self::open_export_preferences,
                )
                .h(ui(25.))
                .w(ui(if compact { 24. } else { 70. }))
                .justify_start()
                .pl(ui(5.))
                .gap(ui(4.))
                .text_size(ui(10.))
                .when(self.export_preferences_open(), |item| {
                    item.bg(rgb(p.wash)).text_color(rgb(p.blue))
                })
                .when(self.exporting(), |item| item.opacity(0.55))
                .child(glyph(
                    "bolt-circle",
                    14.,
                    if self.export_preferences_open() {
                        p.blue
                    } else if dark {
                        0xcfd4db
                    } else {
                        0x3c424b
                    },
                ))
                .when(!compact, |item| {
                    item.child(if self.exporting() {
                        "正在导出"
                    } else {
                        "导出偏好"
                    })
                }),
            )
            .child(
                div()
                    .id("export")
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(ui(6.))
                    .cursor_pointer()
                    .tooltip(tooltip("导出视频或音频", dark))
                    .on_click(cx.listener(|e, _, _, cx| {
                        e.open_export();
                        cx.notify();
                    }))
                    .ml(ui(if compact { 4. } else { 14. }))
                    .w(ui(57.))
                    .h(ui(25.))
                    .gap(ui(5.))
                    .bg(rgb(0x1462cd))
                    .hover(|s| s.bg(rgb(0x0c56b8)))
                    .text_color(rgb(0xffffff))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(glyph("export", 11., 0xffffff))
                    .child("导出"),
            )
            .into_any_element()
    }

    pub(super) fn rail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.controls.recent.register(&self.project.root, cx);
        if !self.settings || self.controls.menu != Menu::Recent {
            self.controls.recent.release(window);
        }
        let dark = self.dark || self.mode.focused;
        let p = palette(dark);
        let compact = f32::from(self.monitor_size(window).height) + 84. < 320.;
        let mut rail = div()
            .id("shelf")
            .flex_none()
            .w(ui(45.))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .pt(ui(8.))
            .pl(ui(1.))
            .pb(ui(7.5))
            .gap(ui(if compact { 2. } else { 5.25 }))
            .bg(rgb(p.panel))
            .border_r_1()
            .border_color(rgb(p.line));
        for (label, name, tab) in [
            ("素材", "shelf-media", Tab::Clip),
            ("标题", "shelf-title", Tab::Title),
            ("字幕", "shelf-subtitle", Tab::Subtitle),
            ("配乐", "shelf-music", Tab::Sound),
            ("助手", "shelf-ai", Tab::Assistant),
        ] {
            let selected = self.active == tab;
            let fg = if selected {
                p.blue
            } else if dark {
                p.text
            } else {
                0x363d47
            };
            rail = rail.child(
                button(cx, dark, name, label, select(tab))
                    .flex_col()
                    .relative()
                    .w(ui(35.))
                    .h(ui(if compact { 25. } else { 42. }))
                    .gap(ui(2.))
                    .text_size(ui(9.))
                    .line_height(ui(13.))
                    .text_color(rgb(fg))
                    .when(selected, |item| {
                        item.bg(rgb(p.wash))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(
                                div()
                                    .absolute()
                                    .left(ui(-2.))
                                    .top(ui(if compact { 6. } else { 14.5 }))
                                    .w(ui(2.))
                                    .h(ui(13.))
                                    .rounded_full()
                                    .bg(rgb(p.blue)),
                            )
                    })
                    .child(
                        styled_glyph(name, 16., fg, selected)
                            .when(name == "shelf-media", |g| g.relative().top(ui(0.5))),
                    )
                    .when(!compact, |item| item.child(label)),
            );
        }
        let recorder_title = recorder::recorder_title(cx);
        let mut record = div()
            .id("editor.recorder")
            .flex_none()
            .size(ui(24.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(ui(7.))
            .tooltip(tooltip(recorder_title, dark))
            .when(recorder_title != "显示录制条", |item| {
                item.bg(rgb(p.wash))
            })
            .child(glyph("dot-circle", 13., p.blue).relative().top(ui(0.5)));
        if recorder_title == "正在选择录制范围" {
            record = record.opacity(0.55);
        } else {
            record = record
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(p.well)))
                .on_click(cx.listener(|editor, _, _, cx| {
                    if let Err(err) = recorder::toggle_recorder(cx) {
                        editor.status = err;
                    }
                    cx.notify();
                }));
        }
        rail.child(div().flex_1())
            .child(record)
            .child(toolbar_button(
                cx,
                dark,
                "projects",
                12.,
                "最近项目",
                recent::open,
            ))
            .into_any_element()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slider {
    Progress,
    Volume,
}

// The frame buttons and play disk occupy a single 82pt block. Both wings
// always get equal space, even when the clock wraps or volume is collapsed.
#[derive(Debug, Clone, Copy)]
struct MonitorLayout {
    padding: f32,
    wing: f32,
    compact: bool,
    overflow: bool,
}

impl MonitorLayout {
    fn new(width: f32) -> Self {
        let padding = if width >= 400. { 17. } else { 7. };
        Self {
            padding,
            wing: ((width - 82.) / 2. - padding).max(0.),
            compact: width < 400.,
            overflow: width < 300.,
        }
    }

    fn volume_track(&self) -> Option<f32> {
        let width = (self.wing - 29.).min(49.);
        (width >= 20.).then_some(width)
    }
}

fn ratio_at(bounds: Bounds<Pixels>, x: Pixels) -> f32 {
    (f32::from(x - bounds.left()) / f32::from(bounds.size.width).max(1.)).clamp(0., 1.)
}

fn scrubber(e: &Workspace, kind: Slider, cx: &Context<Workspace>) -> Stateful<Div> {
    use std::{cell::Cell, rc::Rc};
    let p = palette(e.dark || e.mode.focused);
    let volume = kind == Slider::Volume;
    let (id, label, ratio) = if volume {
        ("monitor-volume", "监听音量，仅影响预览", e.volume)
    } else {
        (
            "monitor-position",
            "拖动定位到指定时间",
            (e.position / e.project.duration().max(1e-6)) as f32,
        )
    };
    let ratio = ratio.clamp(0., 1.);
    // Measure GPUI's actual allocation after both sidebars have been laid out.
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let allocation = bounds.clone();
    let press = bounds.clone();
    div()
        .id(id)
        .flex_none()
        .relative()
        .w_full()
        .h(ui(if volume { 16. } else { 9. }))
        .cursor_pointer()
        .tooltip(tooltip(label, e.dark || e.mode.focused))
        .child(
            div()
                .absolute()
                .top(ui(if volume { 6.5 } else { 3.5 }))
                .w_full()
                .h(ui(if volume { 3. } else { 2. }))
                .rounded_full()
                .bg(rgb(p.line))
                .child(
                    div()
                        .h_full()
                        .w(relative(ratio))
                        .rounded_full()
                        .bg(rgb(p.blue)),
                ),
        )
        .when(volume, |bar| {
            bar.child(
                div()
                    .absolute()
                    .left(relative(ratio))
                    .ml(ui(-4.))
                    .top(ui(4.))
                    .size(ui(8.))
                    .rounded_full()
                    .bg(rgb(0xffffff))
                    .border_1()
                    .border_color(rgb(0xd7d9df)),
            )
        })
        .child(
            canvas(move |rect, _, _| allocation.set(rect), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |e, event: &MouseDownEvent, _, cx| {
                e.controls.adjusting = Some(kind);
                e.set_ratio(kind, ratio_at(press.get(), event.position.x));
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(move |e, event: &MouseMoveEvent, _, cx| {
            if event.dragging() && e.controls.adjusting == Some(kind) {
                e.set_ratio(kind, ratio_at(bounds.get(), event.position.x));
                cx.notify();
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|e, _, _, _| e.controls.adjusting = None),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |e, _, _, _| {
                if e.controls.adjusting == Some(kind) {
                    e.controls.adjusting = None;
                }
            }),
        )
}

impl Workspace {
    fn set_ratio(&mut self, kind: Slider, value: f32) {
        match kind {
            Slider::Progress => self.seek(f64::from(value) * self.project.duration()),
            Slider::Volume => self.volume = value,
        }
    }

    pub(super) fn monitor_step(&mut self, direction: f64) {
        if self.playing {
            self.toggle_play();
        }
        if let Some(segment) = self.project.segments.get(self.index()) {
            let fps = self.project.sources[segment.source].fps.max(1.);
            self.seek(
                (self.position + direction / (fps * segment.speed))
                    .clamp(0., self.project.duration()),
            );
        }
    }

    fn playback_controls(&self, layout: MonitorLayout, cx: &Context<Self>) -> Div {
        let dark = self.dark || self.mode.focused;
        let p = palette(dark);
        let playing = self.playing;
        let stacked = layout.wing < 165.;
        let display_time = |time| {
            let mut label = clock(time);
            if layout.wing < 58. {
                label.truncate(label.len().saturating_sub(3));
            }
            label
        };
        let total = display_time(self.project.duration());
        div()
            .w_full()
            .flex_none()
            .h(ui(37.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(ui(5.))
                    .text_size(ui(11.))
                    .when(stacked, |wing| {
                        wing.flex_col()
                            .items_start()
                            .gap(ui(0.))
                            .line_height(ui(13.))
                            .text_size(ui(10.))
                    })
                    .font_family("DejaVu Sans Mono")
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .child(display_time(self.position))
                    .child(div().text_color(rgb(p.muted)).child(if stacked {
                        total
                    } else {
                        format!("/  {total}")
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(ui(3.5))
                    .child(toolbar_button(
                        cx,
                        dark,
                        "prev",
                        10.,
                        "上一帧  ←",
                        |e, _, _| e.monitor_step(-1.),
                    ))
                    .child(
                        div()
                            .id("play")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(ui(27.))
                            .rounded_full()
                            .bg(rgb(p.text))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .tooltip(tooltip(
                                &format!(
                                    "{}  {}",
                                    if playing { "暂停" } else { "播放" },
                                    bindings::label("play")
                                ),
                                dark,
                            ))
                            .on_click(cx.listener(|e, _, _, cx| {
                                e.toggle_play();
                                cx.notify();
                            }))
                            .child(glyph(if playing { "pause" } else { "play" }, 14., p.panel)),
                    )
                    .child(toolbar_button(
                        cx,
                        dark,
                        "next",
                        10.,
                        "下一帧  →",
                        |e, _, _| e.monitor_step(1.),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(toolbar_button(
                        cx,
                        dark,
                        if self.volume == 0. { "mute" } else { "volume" },
                        12.,
                        "静音 / 恢复监听",
                        |e, _, _| {
                            if e.volume > 0. {
                                e.controls.before_mute = e.volume;
                                e.volume = 0.;
                            } else {
                                e.volume = e.controls.before_mute;
                            }
                        },
                    ))
                    .when_some(layout.volume_track(), |bar, width| {
                        bar.child(scrubber(self, Slider::Volume, cx).w(ui(width)).mr(ui(3.5)))
                    })
                    .when(self.mode.focused, |bar| {
                        bar.child(toolbar_button(
                            cx,
                            dark,
                            "contract",
                            13.,
                            "退出专注预览  Esc",
                            |e, _, _| e.toggle_focus(),
                        ))
                    }),
            )
    }

    pub(super) fn transport(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.crop.is_some() {
            return self.crop_transport(window, cx);
        }
        let dark = self.dark || self.mode.focused;
        let p = palette(dark);
        let layout = MonitorLayout::new(f32::from(self.monitor_size(window).width));
        let c = &self.controls;
        if self.mode.focused {
            return div()
                .w_full()
                .h(ui(54.))
                .flex_none()
                .flex()
                .flex_col()
                .px(ui(14.))
                .bg(rgb(p.bg))
                .child(scrubber(self, Slider::Progress, cx))
                .child(self.playback_controls(layout, cx))
                .into_any_element();
        }
        let mut quality = div()
            .flex_none()
            .flex()
            .items_center()
            .h(ui(20.))
            .p(ui(1.5))
            .bg(rgb(p.well))
            .rounded(ui(5.));
        for (label, fast) in [("流畅", true), ("原画", false)] {
            quality = quality.child(
                button(
                    cx,
                    dark,
                    label,
                    if fast { "流畅预览" } else { "原画预览" },
                    move |_, _, cx| settings::set_fast(fast, cx),
                )
                .h(ui(17.))
                .w(ui(30.))
                .rounded(ui(4.))
                .text_size(ui(10.))
                .text_color(rgb(p.muted))
                .when(c.fast == fast, |s| {
                    s.bg(rgb(p.panel))
                        .text_color(rgb(p.text))
                        .font_weight(FontWeight::MEDIUM)
                })
                .child(label),
            );
        }
        let ratio = if self.project.scene.aspect == "original" {
            "适应"
        } else {
            &self.project.scene.aspect
        };
        let expanded = self.mode.wide.is_some();
        let tools = div()
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .h(ui(30.))
            .text_size(ui(10.))
            .child(
                button(cx, dark, "aspect", "画布比例", show_menu(Menu::Aspect))
                    .h(ui(24.))
                    .min_w(ui(if layout.compact { 24. } else { 51. }))
                    .justify_start()
                    .px(ui(6.))
                    .gap(ui(4.))
                    .text_color(rgb(p.blue))
                    .child(glyph("fit-preview", 12., p.muted))
                    .when(!layout.compact, |item| {
                        item.child(div().max_w(ui(48.)).truncate().child(ratio.to_string()))
                    }),
            )
            .when(layout.wing >= 45., |row| {
                row.child(toolbar_button(cx, dark, "crop", 13., "裁切主画面", crop))
            })
            .child(toolbar_button(
                cx,
                dark,
                "plus",
                12.,
                "添加到画面",
                show_menu(Menu::Insert),
            ))
            .when(!layout.overflow, |row| {
                row.child(
                    toolbar_button(
                        cx,
                        dark,
                        "grid",
                        12.,
                        "构图参考线，仅影响预览",
                        |e, _, _| e.controls.guides = !e.controls.guides,
                    )
                    .relative()
                    .left(ui(0.5))
                    .when(c.guides, |b| b.bg(rgb(p.wash))),
                )
            })
            .child(div().flex_1())
            .child(
                button(cx, dark, "speed", "播放速度", show_menu(Menu::Speed))
                    .h(ui(24.))
                    .min_w(ui(28.))
                    .px(ui(5.))
                    .child(format!("{}×", c.rate)),
            )
            .when(!layout.overflow, |row| {
                row.child(
                    toolbar_button(cx, dark, "repeat", 12., "循环播放", |e, _, _| {
                        e.controls.looping = !e.controls.looping
                    })
                    .relative()
                    .left(ui(0.5))
                    .when(c.looping, |b| b.bg(rgb(p.wash))),
                )
                .when(!layout.compact, |row| row.child(divider(p.line)))
                .child(quality)
                .when(!layout.compact, |row| row.child(divider(p.line)))
                .child(
                    toolbar_button(
                        cx,
                        dark,
                        if expanded {
                            "narrow-monitor"
                        } else {
                            "wide-monitor"
                        },
                        12.,
                        if expanded {
                            "还原两侧面板"
                        } else {
                            "收起两侧面板"
                        },
                        |e, _, _| e.toggle_wide(),
                    )
                    .w(ui(26.))
                    .when(expanded, |b| b.bg(rgb(p.wash))),
                )
            })
            .when(layout.overflow, |row| {
                row.child(toolbar_button(
                    cx,
                    dark,
                    "more",
                    12.,
                    "更多预览选项",
                    show_menu(Menu::Monitor),
                ))
            })
            .child(
                toolbar_button(
                    cx,
                    dark,
                    "fullscreen",
                    12.,
                    &format!("专注预览  {}", bindings::label("focus")),
                    |e, _, _| e.toggle_focus(),
                )
                .relative()
                .left(ui(-0.5))
                .w(ui(19.)),
            );
        div()
            .id("transport")
            .w_full()
            .h(ui(84.))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .px(ui(layout.padding))
            .bg(rgb(p.bg))
            .text_color(rgb(p.text))
            .child(scrubber(self, Slider::Progress, cx))
            .child(self.playback_controls(layout, cx))
            .child(tools)
            .into_any_element()
    }
}

pub(super) fn crop_values(input: &str) -> Option<[f64; 4]> {
    let parts = input
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，'))
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.trim_end_matches('%')
                .parse::<f64>()
                .ok()
                .map(|v| v / 100.)
        })
        .collect::<Option<Vec<_>>>()?;
    let [x, y, w, h]: [f64; 4] = parts.try_into().ok()?;
    (x >= 0. && y >= 0. && w >= 0.02 && h >= 0.02 && x + w <= 1. + 1e-8 && y + h <= 1. + 1e-8)
        .then_some([x, y, w, h])
}

fn crop(e: &mut Workspace, w: &mut Window, _: &mut Context<Workspace>) {
    e.begin_crop(w)
}

#[derive(Clone, Copy)]
enum Command {
    Experience,
    Open(Tab),
    Layers,
    Save,
    Rename,
    Folder,
    Dark,
    Quality,
    Repeat,
    Guides,
    Left,
    Right,
    Wide,
    ResetPanels,
    Crop,
    Rate(f64),
    Aspect(&'static str),
    CustomAspect,
    ResetCrop,
    DefaultScene,
    PlainScene,
    SaveScene,
    ApplyScene(usize),
}

impl Workspace {
    fn run_control(&mut self, command: Command, w: &mut Window, cx: &mut Context<Self>) {
        self.settings = false;
        self.controls.menu = Menu::Preferences;
        match command {
            Command::Open(tab) => select(tab)(self, w, cx),
            Command::Layers => show_menu(Menu::Layers)(self, w, cx),
            Command::Save => {
                self.save();
            }
            Command::Rename => rename(self, w, cx),
            Command::Folder => open_folder(self, w, cx),
            Command::Experience => self.open_experience(cx),
            Command::Dark => settings::set_dark(!self.dark, cx),
            Command::Quality => settings::set_fast(!self.controls.fast, cx),
            Command::Repeat => self.controls.looping = !self.controls.looping,
            Command::Guides => self.controls.guides = !self.controls.guides,
            Command::Wide => self.toggle_wide(),
            Command::Left => {
                self.mode.wide = None;
                self.left = !self.left
            }
            Command::Right => {
                self.mode.wide = None;
                self.right = !self.right
            }
            Command::ResetPanels => self.reset_panels(),
            Command::Crop => crop(self, w, cx),
            Command::Rate(rate) => self.controls.rate = rate,
            Command::Aspect(aspect) => {
                self.edit(|p| {
                    p.scene.aspect = aspect.into();
                    Ok(())
                });
            }
            Command::CustomAspect => {
                let initial = if self.project.scene.aspect == "original" {
                    "16:9".to_string()
                } else {
                    self.project.scene.aspect.clone()
                };
                self.prompt_text(
                    "自定义画布比例（宽:高）",
                    &initial,
                    w,
                    cx,
                    |e, value| {
                        e.edit(|p| {
                            p.scene.aspect = value.trim().replace('：', ":");
                            p.scene.validate(&p.root)
                        });
                    },
                );
            }
            Command::ResetCrop => {
                let index = self.index();
                let mut crop =
                    crop::Crop::begin(&self.project, index, self.right, self.revision.clone());
                crop.reset();
                self.edit(|p| {
                    crop.apply(p);
                    Ok(())
                });
            }
            Command::DefaultScene => {
                self.edit(|p| {
                    crate::scene::apply_mac_defaults(p);
                    Ok(())
                });
            }
            Command::PlainScene => {
                self.edit(|p| {
                    p.scene = Default::default();
                    p.padding = 0;
                    p.background = "#2D3342".into();
                    Ok(())
                });
            }
            Command::SaveScene => {
                self.prompt_text("保存场景预设", "我的场景", w, cx, |e, name| {
                    let name = name.trim();
                    if name.is_empty() {
                        e.status = "预设名称不能为空".into();
                        return;
                    }
                    e.status = match Preset::save(&presets_root(), name.to_owned(), &e.project) {
                        Ok(_) => format!("已保存场景预设「{name}」"),
                        Err(error) => error,
                    };
                })
            }
            Command::ApplyScene(index) => {
                if let Some((_, dir)) = self.controls.scenes.get(index).cloned() {
                    self.edit(|p| Preset::read(&dir)?.apply(&dir, p));
                }
            }
        }
        cx.notify();
    }

    fn zoom_controls(&self, cx: &Context<Self>) -> Div {
        let p = palette(self.dark);
        let step = |id, hint, delta: i32| {
            button(cx, self.dark, id, hint, move |e, window, cx| {
                e.ui_zoom(delta, window, cx);
            })
            .h(ui(23.))
            .min_w(ui(23.))
        };
        div()
            .w_full()
            .flex_none()
            .h(ui(33.))
            .mt(ui(3.))
            .border_t_1()
            .border_color(rgb(p.line))
            .px(ui(6.))
            .flex()
            .items_center()
            .child(div().flex_1().child("界面缩放"))
            .child(step("zoom-out", "缩小界面", -1).child(glyph("minus", 11., p.text)))
            .child(
                step("zoom-reset", "还原界面缩放至 100%", 0)
                    .w(ui(43.))
                    .text_size(ui(11.))
                    .text_color(rgb(p.blue))
                    .child(format!("{:.0}%", self.layout.zoom * 100.)),
            )
            .child(step("zoom-in", "放大界面", 1).child(glyph("plus", 11., p.text)))
    }

    pub(super) fn settings_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(self.dark);
        let c = &self.controls;
        let rows = match c.menu {
            Menu::Recent => return recent::panel(self, cx),
            Menu::Scene => {
                let mut choices = vec![
                    ("默认场景", Command::DefaultScene, false),
                    ("原始画面", Command::PlainScene, false),
                ];
                choices.extend(
                    c.scenes
                        .iter()
                        .enumerate()
                        .map(|(i, (label, _))| (label.as_str(), Command::ApplyScene(i), false)),
                );
                choices.push(("另存为新预设…", Command::SaveScene, false));
                choices.push(("画布与摄像头", Command::Open(Tab::Style), false));
                choices
            }
            Menu::Preferences => vec![
                ("深色外观", Command::Dark, self.dark),
                ("流畅预览", Command::Quality, c.fast),
                ("循环播放", Command::Repeat, c.looping),
                ("构图参考线", Command::Guides, c.guides),
                ("显示素材栏", Command::Left, self.left),
                ("显示检查器", Command::Right, self.right),
                ("画布与摄像头", Command::Open(Tab::Style), false),
                ("按键提示", Command::Open(Tab::Keyboard), false),
                ("还原面板布局", Command::ResetPanels, false),
                ("体验设置…", Command::Experience, false),
            ],
            Menu::Monitor => vec![
                ("收起两侧面板", Command::Wide, self.mode.wide.is_some()),
                ("裁切主画面", Command::Crop, false),
                ("构图参考线", Command::Guides, c.guides),
                ("循环播放", Command::Repeat, c.looping),
                ("流畅预览", Command::Quality, c.fast),
                ("视频叠加", Command::Open(Tab::Video), false),
            ],
            Menu::Project => vec![
                ("保存工程", Command::Save, false),
                ("修改工程名称…", Command::Rename, false),
                ("打开工程文件夹", Command::Folder, false),
                ("全片设置", Command::Open(Tab::Style), false),
                ("图层…", Command::Layers, false),
            ],
            Menu::Insert | Menu::Layers => [
                ("标题", Tab::Title),
                ("字幕", Tab::Subtitle),
                ("配乐", Tab::Sound),
                ("贴图与动效", Tab::Sticker),
                ("视频叠加", Tab::Video),
                ("遮罩与高亮", Tab::Mask),
                ("缩放运镜", Tab::Zoom),
                ("屏幕 3D", Tab::Motion),
            ]
            .into_iter()
            .map(|(label, tab)| (label, Command::Open(tab), self.active == tab))
            .collect(),
            Menu::Speed => [
                ("0.25×", 0.25),
                ("0.5×", 0.5),
                ("0.75×", 0.75),
                ("1×", 1.),
                ("1.25×", 1.25),
                ("1.5×", 1.5),
                ("2×", 2.),
                ("3×", 3.),
                ("4×", 4.),
            ]
            .into_iter()
            .map(|(label, rate)| (label, Command::Rate(rate), c.rate == rate))
            .collect(),
            Menu::Aspect => {
                let mut choices: Vec<_> = [
                    "original", "16:9", "9:16", "4:3", "3:4", "1:1", "2.39:1", "1:2.39",
                ]
                .into_iter()
                .map(|ratio| {
                    (
                        if ratio == "original" {
                            "适应原始比例"
                        } else {
                            ratio
                        },
                        Command::Aspect(ratio),
                        self.project.scene.aspect == ratio,
                    )
                })
                .collect();
                choices.push(("自定义比例…", Command::CustomAspect, false));
                choices.push(("恢复完整画面", Command::ResetCrop, false));
                choices
            }
        };
        let header = matches!(c.menu, Menu::Scene | Menu::Preferences | Menu::Project);
        let available = window.viewport_size().height - ui(if header { 47. } else { 12. });
        let mut popup = div()
            .id("control-options")
            .max_h(available.clamp(ui(90.), ui(382.)))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(ui(5.))
            .w(ui(if c.menu == Menu::Speed { 110. } else { 185. }))
            .rounded(ui(10.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .text_size(ui(12.))
            .shadow_md()
            .occlude()
            .on_mouse_down_out(cx.listener(|e, _, _, cx| {
                e.settings = false;
                e.controls.menu = Menu::Preferences;
                cx.stop_propagation();
                cx.notify();
            }));
        for (i, (label, command, checked)) in rows.into_iter().enumerate() {
            popup = popup.child(
                div()
                    .id(("choice", i))
                    .w_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(ui(27.))
                    .gap(ui(5.))
                    .px(ui(6.))
                    .rounded(ui(5.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.well)))
                    .child(
                        div()
                            .w(ui(13.))
                            .flex_none()
                            .when(checked, |v| v.child(glyph("check", 12., p.blue))),
                    )
                    .child(div().flex_1().truncate().child(label.to_owned()))
                    .on_click(cx.listener(move |e, _, w, cx| e.run_control(command, w, cx))),
            );
        }
        if c.menu == Menu::Preferences {
            popup = popup.child(self.zoom_controls(cx));
        } else if c.menu == Menu::Monitor {
            popup = popup.child(div().flex_none().px(ui(9.)).child(scrubber(
                self,
                Slider::Volume,
                cx,
            )));
        }
        let mut at = c.anchor;
        let corner = match c.menu {
            Menu::Project => {
                at.y = ui(39.);
                Corner::TopLeft
            }
            Menu::Preferences | Menu::Scene => {
                at.y = ui(39.);
                Corner::TopRight
            }
            Menu::Speed | Menu::Monitor => {
                at.y -= ui(14.);
                Corner::BottomRight
            }
            _ => {
                at.y -= ui(14.);
                Corner::BottomLeft
            }
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .child(
                anchored()
                    .anchor(corner)
                    .position(at)
                    .snap_to_window_with_margin(ui(6.))
                    .child(popup),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{crop_values, raster, ratio_at, GlyphSize, MonitorLayout};
    use gpui::{point, px, size, Bounds};

    #[test]
    fn glyph_uses_straight_bgra_and_distinct_selected_paths() {
        let normal = raster("shelf-media", GlyphSize::new(16., 2.), 0x1020e0, false);
        let hover = raster("shelf-media", GlyphSize::new(16., 2.), 0x1020e0, true);
        let raw = normal.as_bytes(0).unwrap();
        assert_eq!(raw.len(), 32 * 32 * 4);
        assert!(raw
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0 && p[3] < 255));
        assert!(raw
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0..3] == [0xe0, 0x20, 0x10]));
        assert_ne!(raw, hover.as_bytes(0).unwrap());
    }

    #[test]
    fn brand_uses_separate_focus_ink_for_the_eye_in_both_themes() {
        for (dark, eye) in [(false, [0xad, 0x53, 0x09]), (true, [0xff, 0xc4, 0x86])] {
            let color = super::palette(dark).text;
            let mark = raster("dog-mark", GlyphSize::new(16., 2.), color, false);
            let pixels = mark.as_bytes(0).unwrap().as_chunks::<4>().0;
            // The original iris centre is (550, 463), relative to (56, 44)
            // in a 912-unit square. Check the cutout and rim independently.
            let iris = pixels[14 * 32 + 17];
            assert_eq!(iris[..3], eye);
            assert!(iris[3] > 240);
            assert_eq!(pixels[16 * 32 + 13][3], 0);
            let [_, r, g, b] = color.to_be_bytes();
            assert_eq!(pixels[7 * 32 + 18], [b, g, r, 255]);
        }
    }

    #[test]
    fn monitor_add_icon_stays_centred_on_device_pixels() {
        let add = raster("plus", GlyphSize::new(12., 2.), 0x535963, false);
        let pixels = add.as_bytes(0).unwrap().as_chunks::<4>().0;
        let alpha = |x: usize, y: usize| pixels[y * 24 + x][3];
        // The cross is at x=12.5, y=11.5 in the two-times atlas. A half-pixel
        // shift would split the stroke unevenly between adjacent columns.
        assert_eq!(alpha(12, 7), 255);
        assert_eq!(alpha(7, 11), 255);
        assert!(alpha(11, 7).abs_diff(alpha(13, 7)) <= 1);
        assert!(alpha(7, 10).abs_diff(alpha(7, 12)) <= 1);
    }

    #[test]
    fn glyph_texture_scales_with_display_and_view_without_changing_design_size() {
        let mut coverage = Vec::new();
        for (scale, zoom, pixels) in [
            (1., 0.7, 24),
            (2., 1., 24),
            (2., 1.25, 30),
            (2., 2., 48),
            (3., 2., 72),
        ] {
            let dims = GlyphSize::new(12., scale * zoom);
            assert_eq!(dims.half_points, 24);
            assert_eq!(dims.pixels, pixels);
            let icon = raster("fit-preview", dims, 0x333a44, false);
            let raw = icon.as_bytes(0).unwrap().as_chunks::<4>().0;
            assert_eq!(raw.len(), (pixels * pixels) as usize);
            coverage.push(raw.iter().map(|p| f32::from(p[3])).sum::<f32>() / raw.len() as f32);
        }
        assert!(
            coverage.iter().all(|v| (v / coverage[0] - 1.).abs() < 0.03),
            "{coverage:?}"
        );
    }

    #[test]
    fn monitor_layout_keeps_button_centred_and_preserves_volume_room() {
        for width in [180., 240., 300., 355., 400., 662., 1920.] {
            let layout = MonitorLayout::new(width);
            assert_eq!(layout.wing + layout.padding + 41., width / 2.);
            if let Some(track) = layout.volume_track() {
                assert!(track + 24. + 3.5 <= layout.wing);
            }
        }
        let narrow = MonitorLayout::new(355.);
        assert!(narrow.compact && !narrow.overflow);
        assert_eq!(narrow.volume_track(), Some(49.));
    }

    #[test]
    fn crop_accepts_percentages_and_rejects_out_of_range() {
        assert_eq!(crop_values("10%，20%, 80 70"), Some([0.1, 0.2, 0.8, 0.7]));
        assert_eq!(crop_values("0,0,100,100"), Some([0., 0., 1., 1.]));
        for input in [
            "0 0 1 20",
            "40,50,80,20",
            "0,0,100",
            "NaN 0 10 30",
            "0,0,100,100,0",
        ] {
            assert!(crop_values(input).is_none());
        }
    }

    #[test]
    fn scrubber_uses_allocated_origin_and_clamps_at_edges() {
        let rect = Bounds::new(point(px(210.), px(50.)), size(px(200.), px(10.)));
        assert_eq!(ratio_at(rect, px(200.)), 0.);
        assert_eq!(ratio_at(rect, px(310.)), 0.5);
        assert_eq!(ratio_at(rect, px(510.)), 1.);
    }
}
