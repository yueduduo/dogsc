use super::*;
use crate::export::{loudness, VideoSettings, RESOLUTIONS};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::process::{Command, Stdio};

// The project's own codec and quality are persisted by VideoSettings. This
// file contains only user-level delivery choices shared across documents.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Delivery {
    directory: Option<PathBuf>,
    completion_sound: bool,
}
impl Default for Delivery {
    fn default() -> Self {
        Self {
            directory: None,
            completion_sound: true,
        }
    }
}
impl Delivery {
    fn path() -> PathBuf {
        glib::user_config_dir().join("dogsc/editor-export.json")
    }
    fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
    fn save(&self, path: &Path) -> Result<(), String> {
        let dir = path.parent().ok_or("缺少设置目录")?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&mut file, self).map_err(|e| e.to_string())?;
        file.as_file().sync_all().map_err(|e| e.to_string())?;
        file.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
    fn folder(&self) -> PathBuf {
        self.directory
            .clone()
            .filter(|p| p.is_absolute() && p.is_dir())
            .unwrap_or_else(|| {
                glib::user_special_dir(glib::UserDirectory::Videos)
                    .unwrap_or_else(|| glib::home_dir().join("Videos"))
                    .join("DogSC")
                    .join("导出")
            })
    }
}

pub(in crate::workspace) fn export_directory() -> Result<PathBuf, String> {
    let path = Delivery::load(&Delivery::path()).folder();
    fs::create_dir_all(&path).map_err(|e| format!("无法创建导出目录 · {e}"))?;
    Ok(path)
}

pub(in crate::workspace) fn remember_directory(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || !path.is_dir() {
        return Err("请选择存在的保存文件夹。".into());
    }
    let file = Delivery::path();
    let mut delivery = Delivery::load(&file);
    delivery.directory = Some(path.to_path_buf());
    delivery.save(&file)
}

// A single damped glass strike. Keep this independent of proprietary system
// alerts and never insert it in the user's rendered soundtrack.
fn chime() -> Vec<u8> {
    let mut data = Vec::with_capacity(38400);
    for i in 0..19200 {
        let t = i as f64 / 24000.;
        let phase = std::f64::consts::TAU * 1048. * t;
        let tone = phase.sin() + 0.35 * (phase * 2.76).sin() * (-6. * t).exp();
        let env = (1. - (-900. * t).exp()) * (-8.5 * t).exp();
        data.extend_from_slice(&((7500. * env * tone) as i16).to_le_bytes());
    }
    data
}
fn play_chime() -> Result<(), String> {
    let mut out = Command::new("paplay")
        .args([
            "--raw",
            "--format=s16le",
            "--channels=1",
            "--rate=24000",
            "--stream-name=DogSC",
        ])
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let sent = out
        .stdin
        .take()
        .ok_or("无法创建声音管线")?
        .write_all(&chime());
    let status = out.wait().map_err(|e| e.to_string())?;
    if status.success() && sent.is_ok() {
        Ok(())
    } else {
        Err("无法播放提示音，请检查音频输出设备。".into())
    }
}
pub(in crate::workspace) fn play_completion() {
    if Delivery::load(&Delivery::path()).completion_sound {
        let _ = std::thread::Builder::new()
            .name("dogsc-complete".into())
            .spawn(play_chime);
    }
}

#[derive(Default)]
pub(super) struct State {
    delivery: Delivery,
    defaults: VideoSettings,
    reset: bool,
    playing: bool,
}
impl SettingsView {
    pub(super) fn init_editor(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.editor.delivery = Delivery::load(&Delivery::path());
        self.editor.defaults = VideoSettings::for_new_project();
        self.editor.reset = false;
    }
    fn choose_export_directory(&mut self, cx: &mut Context<Self>) {
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择成片导出位置".into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match selected.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next().ok_or("请选择保存文件夹"),
                Ok(Ok(None)) => return,
                _ => Err("无法打开文件选择器，请检查桌面文件门户。"),
            };
            let _ = this.update(cx, |s, cx| {
                if let Err(message) = path
                    .map_err(str::to_owned)
                    .and_then(|p| remember_directory(&p))
                {
                    s.status = message;
                }
                s.editor.delivery = Delivery::load(&Delivery::path());
                cx.notify();
            });
        })
        .detach();
    }
    fn preview_completion_sound(&mut self, cx: &mut Context<Self>) {
        if self.editor.playing || !self.editor.delivery.completion_sound {
            return;
        }
        self.editor.playing = true;
        let work = cx.background_executor().spawn(async { play_chime() });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |s, cx| {
                s.editor.playing = false;
                if let Err(message) = result {
                    s.status = message;
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn editor_page(&self, cx: &Context<Self>) -> Div {
        let c = palette(self.dark);
        let reset = self.editor.reset;
        let restore = self.button("reset-editor", "恢复", cx, |s, _, cx| {
            if !s.editor.reset {
                s.reset_panels(cx);
                s.editor.reset = true;
            }
        });
        let edit = self.editor_controls(cx).child(
            self.row(
                "编辑窗口布局",
                if reset {
                    "已恢复默认大小和面板宽度"
                } else {
                    "恢复默认大小和面板宽度"
                },
                div()
                    .flex_none()
                    .opacity(if reset { 0.45 } else { 1. })
                    .child(restore),
            ),
        );
        let folder = self.editor.delivery.folder();
        let short = folder
            .file_name()
            .unwrap_or(folder.as_os_str())
            .to_string_lossy()
            .into_owned();
        let location = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.))
            .child(glyph("export-folder", 14., c.muted))
            .child(
                div()
                    .id("editor-export-path")
                    .cursor_pointer()
                    .max_w(px(145.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(rgb(c.muted))
                    .child(short)
                    .on_click(cx.listener(|s, _, _, cx| match export_directory() {
                        Ok(folder) => cx.open_with_system(&folder),
                        Err(message) => {
                            s.status = message;
                            cx.notify();
                        }
                    }))
                    .tooltip(controls::tooltip(&folder.display().to_string(), self.dark)),
            )
            .child(self.button("change-export-dir", "更改", cx, |s, _, cx| {
                s.choose_export_directory(cx)
            }));
        let active = RESOLUTIONS
            .iter()
            .position(|v| v.0 == self.editor.defaults.resolution)
            .unwrap_or_default();
        let resolutions = self.choices(
            "editor-default-height",
            &RESOLUTIONS.map(|(_, label)| label),
            active,
            cx,
            |s, i, _, _| {
                let mut defaults = VideoSettings::for_new_project();
                defaults.resolution = RESOLUTIONS[i].0;
                match defaults.remember() {
                    Ok(()) => s.editor.defaults = defaults,
                    Err(e) => s.status = format!("无法保存默认分辨率 · {e}"),
                }
            },
        );
        let loud = self.toggle(
            "editor-volume-calibration",
            loudness::enabled(),
            cx,
            |s, _, _| {
                if let Err(e) = loudness::set_enabled(!loudness::enabled()) {
                    s.status = e;
                }
            },
        );
        let enabled = self.editor.delivery.completion_sound;
        let sound = self.toggle("editor-completion-sound", enabled, cx, |s, _, _| {
            let mut delivery = Delivery::load(&Delivery::path());
            delivery.completion_sound = !delivery.completion_sound;
            match delivery.save(&Delivery::path()) {
                Ok(()) => s.editor.delivery = delivery,
                Err(e) => s.status = format!("无法保存提示音偏好 · {e}"),
            }
        });
        let audition = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id("editor-preview-completion")
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(5.))
                    .h(px(26.))
                    .text_size(px(12.))
                    .text_color(rgb(c.muted))
                    .opacity(if enabled { 1. } else { 0.45 })
                    .child(glyph("play", 12., c.muted))
                    .child(if self.editor.playing {
                        localized("播放中")
                    } else {
                        localized("试听")
                    })
                    .when(enabled && !self.editor.playing, |d| {
                        d.cursor_pointer().on_click(cx.listener(|s, _, _, cx| {
                            s.preview_completion_sound(cx);
                            cx.notify();
                        }))
                    }),
            )
            .child(sound);
        let export = self
            .group("导出")
            .child(self.row("导出到", "", location))
            .child(self.row("默认分辨率", "用于新录制的项目", resolutions))
            .child(self.row(
                "声音响度自适应",
                "自动提升偏轻的录音并保护录音峰值，剪辑试听与导出共用",
                loud,
            ))
            .child(self.row("导出完成时播放提示音", "", audition));
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .child(edit)
            .child(export)
            .child(self.cache_settings(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_preferences_preserve_folder_and_completion_toggle() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("settings/editor-export.json");
        let mut v = Delivery::load(&path);
        assert!(v.completion_sound);
        v.directory = Some(d.path().to_owned());
        v.completion_sound = false;
        v.save(&path).unwrap();
        let stored = Delivery::load(&path);
        assert_eq!(stored.folder(), d.path());
        assert!(!stored.completion_sound);
    }
    #[test]
    fn completion_alert_is_short_and_decays() {
        let bytes = chime();
        assert_eq!(bytes.len(), 38400);
        let peak = |slice: &[u8]| {
            slice
                .as_chunks::<2>()
                .0
                .iter()
                .map(|s| i16::from_le_bytes(*s).unsigned_abs())
                .max()
                .unwrap()
        };
        assert!(peak(&bytes[..9600]) > 1000);
        assert!(peak(&bytes[28800..]) < 100);
    }
}
