use super::*;
use crate::localization::{set_language, text as tr};
use crate::workspace::inspector::library::{asset_folder, asset_folder_config};
use std::os::unix::fs::FileTypeExt;

#[derive(Default)]
pub(super) struct State {
    pub(super) support: bool,
    library: Option<PathBuf>,
    checks: Option<Vec<Check>>,
    request: u64,
}

#[derive(Clone, Copy)]
enum Folder {
    Projects,
    Library,
}
impl Folder {
    fn title(self) -> &'static str {
        match self {
            Self::Projects => "选择项目自动保存位置",
            Self::Library => "选择素材库位置",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Projects => "settings-projects",
            Self::Library => "settings-library",
        }
    }
    fn resolve(self, path: &Path) -> Result<PathBuf, String> {
        if !path.is_absolute() {
            return Err(tr("请输入绝对路径"));
        }
        let path = path
            .canonicalize()
            .map_err(|e| format!("{} · {e}", tr("无法打开文件夹")))?;
        // POSIX access checks avoid creating test files in a user's folder.
        let mode = match self {
            Self::Projects => 3,
            Self::Library => 5,
        };
        if !path.is_dir() || glib::access(&path, mode) != 0 {
            return Err(tr(match self {
                Self::Projects => "项目目录需要写入权限",
                Self::Library => "素材库目录需要读取权限",
            }));
        }
        Ok(path)
    }
}

fn store_library(file: &Path, folder: Option<&Path>) -> std::io::Result<()> {
    let dir = file
        .parent()
        .ok_or_else(|| std::io::Error::other("无效配置路径"))?;
    fs::create_dir_all(dir)?;
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(tmp.as_file(), &folder)?;
    tmp.persist(file)?;
    Ok(())
}

fn example_surface(dark: bool) -> Div {
    let p = palette(dark);
    let pill = |width: f32, height: f32, color| {
        div()
            .w(px(width))
            .h(px(height))
            .rounded_full()
            .bg(rgb(color))
    };
    div()
        .w(px(74.))
        .h(px(44.))
        .flex_none()
        .flex()
        .flex_col()
        .p(px(5.))
        .gap(px(3.))
        .bg(rgb(p.panel))
        .rounded(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .children((0..3).map(|_| pill(3., 3., p.muted)))
                .child(div().flex_1())
                .child(pill(12., 4., p.blue)),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .gap(px(4.))
                .child(
                    div().flex().flex_col().gap(px(3.)).children(
                        [p.blue, p.line, p.line]
                            .into_iter()
                            .map(|color| pill(12., 3., color)),
                    ),
                )
                .child(div().flex_1().rounded(px(3.)).bg(rgb(p.line)))
                .child(div().w(px(12.)).rounded(px(2.)).bg(rgb(p.well))),
        )
        .child(pill(64., 4., p.line))
}

impl SettingsView {
    pub(super) fn init_general(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.general.support = false;
        self.general.library = asset_folder();
        if matches!(self.section, Section::Permissions) {
            self.refresh_capabilities(cx);
        }
    }

    fn appearance_choices(&self, cx: &Context<Self>) -> Div {
        let p = palette(self.dark);
        let active = if self.prefs.follow_system {
            0
        } else if self.prefs.dark {
            2
        } else {
            1
        };
        let mut choices = div().flex().gap(px(6.)).flex_none();
        for (index, name) in ["跟随系统", "浅色", "深色"].into_iter().enumerate() {
            let selected = active == index;
            let example = div()
                .relative()
                .w(px(74.))
                .h(px(44.))
                .rounded(px(8.))
                .overflow_hidden()
                .child(example_surface(index == 2))
                .when(index == 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .right_0()
                            .top_0()
                            .w(px(37.))
                            .h_full()
                            .overflow_hidden()
                            .child(div().absolute().right_0().child(example_surface(true))),
                    )
                });
            choices = choices.child(
                div()
                    .id(("appearance", index))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(5.))
                    .rounded(px(10.))
                    .p(px(4.))
                    .border_2()
                    .border_color(if selected { rgb(p.blue) } else { rgba(0) })
                    .hover(move |s| s.bg(rgb(p.well)))
                    .text_size(px(12.))
                    .text_color(rgb(if selected { p.blue } else { p.text }))
                    .child(example)
                    .child(tr(name))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.prefs.follow_system = index == 0;
                        view.prefs.dark = if index == 0 {
                            matches!(
                                window.appearance(),
                                WindowAppearance::Dark | WindowAppearance::VibrantDark
                            )
                        } else {
                            index == 2
                        };
                        view.save_preferences(cx);
                    })),
            );
        }
        choices
    }

    fn set_folder(&mut self, kind: Folder, raw: Option<PathBuf>, cx: &mut Context<Self>) {
        let directory = match raw.map(|p| kind.resolve(&p)).transpose() {
            Ok(path) => path,
            Err(error) => {
                self.status = error;
                cx.notify();
                return;
            }
        };
        match kind {
            Folder::Projects => {
                self.recorder.directory =
                    directory.unwrap_or_else(|| recorder::Settings::default().directory);
                self.save_recorder(cx);
            }
            Folder::Library => {
                if let Err(error) = store_library(&asset_folder_config(), directory.as_deref()) {
                    self.status = format!("{} · {error}", tr("无法保存素材库位置"));
                } else {
                    self.general.library = directory;
                    for win in cx
                        .windows()
                        .iter()
                        .filter_map(|h| h.downcast::<Workspace>())
                    {
                        let _ = win.update(cx, |view, _, cx| view.reload_asset_folder(cx));
                    }
                }
            }
        }
        cx.notify();
    }

    fn folder_controls(&self, kind: Folder, path: Option<&Path>, cx: &Context<Self>) -> Div {
        let initial = path.map_or_else(String::new, |p| p.to_string_lossy().into_owned());
        let label = path.map_or_else(
            || tr("未设置"),
            |p| {
                p.file_name()
                    .unwrap_or(p.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            },
        );
        let p = palette(self.dark);
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_none()
            .child(
                div()
                    .id((kind.key(), 1usize))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .cursor_pointer()
                    .max_w(px(127.))
                    .when(path.is_some(), |d| {
                        d.tooltip(crate::workspace::controls::tooltip(&initial, self.dark))
                    })
                    .h(px(26.))
                    .px(px(6.))
                    .rounded(px(6.))
                    .hover(move |s| s.bg(rgb(p.well)))
                    .text_color(rgb(p.blue))
                    .text_size(px(12.))
                    .child(glyph("folder", 13., p.blue))
                    .child(div().min_w_0().truncate().child(label))
                    .on_click(cx.listener(move |view, _, w, cx| {
                        view.prompt(kind.title(), &initial, w, cx, move |view, entry, _, cx| {
                            let path =
                                (!entry.trim().is_empty()).then(|| PathBuf::from(entry.trim()));
                            view.set_folder(kind, path, cx);
                        });
                    })),
            )
            .child(self.button(kind.key(), "选择…", cx, move |_, _, cx| {
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(tr(kind.title()).into()),
                });
                cx.spawn(async move |entity, cx| {
                    let picked = picker.await;
                    let _ = entity.update(cx, |view, cx| {
                        match picked {
                            Ok(Ok(Some(paths))) => {
                                if let Some(path) = paths.into_iter().next() {
                                    view.set_folder(kind, Some(path), cx);
                                }
                            }
                            Ok(Ok(None)) => (),
                            _ => view.status = tr("文件选择器不可用，请点击文件夹名称输入路径"),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }))
    }

    pub(super) fn general_page(&self, cx: &Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                self.group("")
                    .child(self.row(
                        "语言",
                        "",
                        self.choices(
                            "general-language",
                            &["跟随系统", "简体中文", "English"],
                            self.recorder.language.min(2) as usize,
                            cx,
                            |view, i, _, cx| {
                                view.recorder.language = i as u32;
                                view.save_recorder(cx);
                                set_language(view.recorder.language);
                                cx.refresh_windows();
                            },
                        ),
                    ))
                    .child(self.row("外观", "", self.appearance_choices(cx))),
            )
            .child(self.note("部分编辑器和录制条文字仍为简体中文。"))
            .child(
                self.group("文件")
                    .child(self.row(
                        "项目保存在",
                        "新录制自动存到这里",
                        self.folder_controls(Folder::Projects, Some(&self.recorder.directory), cx),
                    ))
                    .child(self.row(
                        "素材库",
                        "跨项目使用的收藏素材",
                        self.folder_controls(Folder::Library, self.general.library.as_deref(), cx),
                    )),
            )
            .child(self.note("点击文件夹名称可输入路径。留空可恢复默认位置或取消关联素材库。"))
    }
}

struct Check {
    label: &'static str,
    detail: String,
    status: &'static str,
    available: bool,
}
impl Check {
    fn new(label: &'static str, detail: impl Into<String>, ok: bool) -> Self {
        Self {
            label,
            detail: detail.into(),
            status: if ok { "可用" } else { "不可用" },
            available: ok,
        }
    }
}

fn supports_input(devices: &str, name: &str) -> bool {
    devices.lines().any(|line| {
        let mut fields = line.split_whitespace();
        fields.next().is_some_and(|s| s.starts_with('D'))
            && fields
                .next()
                .is_some_and(|names| names.split(',').any(|n| n == name))
    })
}

// No screen pixels, pointer events or audio are sampled. The capability
// report checks X11 extensions, codec setup, PulseAudio and device access.
fn capabilities(codec: crate::capture::CaptureCodec) -> Vec<Check> {
    use x11rb::connection::RequestConnection;
    let display = crate::capture::desktop();
    let record = display.is_ok()
        && x11rb::connect(None).is_ok_and(|(conn, _)| {
            conn.extension_information("RECORD")
                .ok()
                .flatten()
                .is_some()
        });
    let devices = std::process::Command::new("timeout")
        .args(["4", "ffmpeg", "-hide_banner", "-devices"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let screen = supports_input(&devices, "x11grab");
    let screen_info = match &display {
        Ok((_, _, w, h)) if screen => format!("X11 · {w} × {h}"),
        Ok(_) => tr("FFmpeg 缺少 x11grab"),
        Err(_) => tr("请使用 Xorg 会话并检查 X11 授权"),
    };
    let codec_ok = codec.encoder().is_ok() && glib::find_program_in_path("setpriv").is_some();
    let pulse = supports_input(&devices, "pulse");
    let (mics, monitors) = if pulse {
        crate::capture::audio_sources()
    } else {
        Default::default()
    };
    let cameras = (0..64)
        .map(|i| PathBuf::from(format!("/dev/video{i}")))
        .filter(|p| {
            p.metadata().is_ok_and(|m| m.file_type().is_char_device()) && glib::access(p, 6) == 0
        })
        .count();
    let v4l = supports_input(&devices, "v4l2");
    let count = |backend: &str, n: usize| format!("{backend} · {n} {}", tr("个输入"));
    vec![
        Check::new("屏幕录制", screen_info, screen && display.is_ok()),
        Check::new(
            "录制编码",
            if codec_ok {
                format!("FFmpeg · {}", codec.label())
            } else {
                tr("请检查 FFmpeg、编码器与 setpriv")
            },
            codec_ok,
        ),
        Check::new("鼠标点击", "X11 RECORD", record),
        Check::new(
            "摄像头",
            if v4l {
                count("V4L2", cameras)
            } else {
                tr("FFmpeg 缺少 V4L2")
            },
            v4l && cameras > 0,
        ),
        Check::new(
            "麦克风",
            if pulse {
                count("PulseAudio", mics.len())
            } else {
                tr("FFmpeg 缺少 PulseAudio")
            },
            !mics.is_empty(),
        ),
        Check::new(
            "系统声音",
            if pulse {
                count("PulseAudio", monitors.len())
            } else {
                tr("FFmpeg 缺少 PulseAudio")
            },
            !monitors.is_empty(),
        ),
    ]
}

impl SettingsView {
    fn refresh_capabilities(&mut self, cx: &mut Context<Self>) {
        self.general.request += 1;
        self.general.checks = None;
        let request = self.general.request;
        let codec = self.recorder.encoding.codec;
        let probe = cx
            .background_executor()
            .spawn(async move { capabilities(codec) });
        cx.spawn(async move |entity, cx| {
            let checks = probe.await;
            let _ = entity.update(cx, |view, cx| {
                if view.general.request == request {
                    view.general.checks = Some(checks);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn permissions_page(&self, cx: &Context<Self>) -> Div {
        let help = "检查本机录制接口和设备访问权限，不启动摄像头或麦克风。";
        let mut page = div().w_full().flex().flex_col().flex_none();
        let Some(checks) = &self.general.checks else {
            return page
                .child(self.note(help))
                .child(self.note("正在检查设备与权限…"));
        };
        page = page.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().min_w_0().flex_1().child(self.note(help)))
                .child(self.button("check-devices", "重新检查", cx, |view, _, cx| {
                    view.refresh_capabilities(cx)
                })),
        );
        let p = palette(self.dark);
        for (title, rows) in [("必需", &checks[..2]), ("可选", &checks[2..])] {
            let mut group = self.group(title);
            for item in rows {
                let color = if item.available {
                    if self.dark {
                        0x5adb8f
                    } else {
                        0x17834c
                    }
                } else {
                    p.muted
                };
                group = group.child(
                    self.row(
                        item.label,
                        &item.detail,
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(color))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(color)))
                            .child(tr(item.status)),
                    ),
                );
            }
            page = page.child(group);
        }
        page
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/GeneralSettingsTests.rs"]
mod tests;
