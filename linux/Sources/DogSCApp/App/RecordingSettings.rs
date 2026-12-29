use super::*;
use recorder::PreviewShape;

#[derive(Default)]
pub(super) struct State {
    microphones: Vec<String>,
    default_mic: Option<String>,
    loading: bool,
    menu: Option<Menu>,
}
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Microphone,
    Camera,
}

impl State {
    fn preferred(&self, prefs: &recorder::Settings) -> Option<String> {
        // Never substitute another input for an explicitly selected device.
        if let Some(name) = &prefs.preferred_mic {
            return self.microphones.contains(name).then(|| name.clone());
        }
        self.default_mic
            .clone()
            .or_else(|| self.microphones.first().cloned())
    }
}
impl SettingsView {
    fn recording_group(&self, title: &str, icon: &str) -> Div {
        let p = palette(self.dark);
        div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .pt(px(14.))
            .pb(px(6.))
            .border_b_1()
            .border_color(rgb(p.line))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .h(px(24.))
                    .mb(px(5.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(14.))
                    .child(glyph(icon, 17., p.text))
                    .child(localized(title)),
            )
    }
    fn recording_row(&self, title: &str, detail: &str, control: impl IntoElement) -> Div {
        self.row(title, detail, control)
            .py(px(8.))
            .min_h(px(if detail.is_empty() { 48. } else { 54. }))
    }
    pub(super) fn init_recording(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.recording.menu = None;
        self.recording_devices(cx);
    }
    fn recording_devices(&mut self, cx: &mut Context<Self>) {
        if self.recording.loading {
            return;
        }
        self.recording.loading = true;
        let devices = cx.background_executor().spawn(async {
            let names = crate::capture::audio_sources().0;
            let default = crate::capture::default_microphone().filter(|id| names.contains(id));
            (names, default)
        });
        cx.spawn(async move |this, cx| {
            let (list, default) = devices.await;
            let _ = this.update(cx, |s, cx| {
                s.recording.loading = false;
                s.recording.microphones = list;
                s.recording.default_mic = default;
                cx.notify();
            });
        })
        .detach();
    }
    fn recording_menu(&self, menu: Menu, title: &str, cx: &Context<Self>) -> impl IntoElement {
        let p = palette(self.dark);
        let active = self.recording.menu == Some(menu);
        let disabled = menu == Menu::Camera && !self.recorder.camera_preview;
        div()
            .flex_none()
            .flex()
            .items_center()
            .id(if menu == Menu::Microphone {
                "recording-microphone"
            } else {
                "recording-camera"
            })
            .h(px(30.))
            .max_w(px(168.))
            .rounded(px(7.))
            .bg(rgb(p.well))
            .px(px(9.))
            .gap(px(7.))
            .when(disabled, |v| v.opacity(0.42))
            .when(!disabled, |v| {
                v.cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.wash)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.recording.menu = (!active).then_some(menu);
                        if menu == Menu::Microphone && !active {
                            s.recording_devices(cx);
                        }
                        cx.notify();
                    }))
            })
            .child(div().truncate().child(title.to_owned()))
            .child(glyph(
                if active { "chevron-up" } else { "chevron-down" },
                9.,
                p.muted,
            ))
    }
    fn recording_mic_choices(&self, cx: &Context<Self>) -> Div {
        let p = palette(self.dark);
        let devices = &self.recording.microphones;
        let mut list = div().flex_none().pl(px(30.)).child(
            div()
                .flex()
                .flex_col()
                .id("recording-input-list")
                .max_h(px(144.))
                .overflow_y_scroll()
                .children(devices.iter().enumerate().map(|(index, name)| {
                    let id = name.clone();
                    let selected = self
                        .recorder
                        .mic
                        .as_ref()
                        .or(self.recorder.preferred_mic.as_ref())
                        == Some(name);
                    div()
                        .id(("recording-input", index))
                        .flex_none()
                        .flex()
                        .items_center()
                        .h(px(32.))
                        .px(px(8.))
                        .gap(px(8.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(move |v| v.bg(rgb(p.wash)))
                        .child(
                            div()
                                .size(px(15.))
                                .when(selected, |v| v.child(glyph("check", 15., p.blue))),
                        )
                        .child(div().truncate().child(name.clone()))
                        .tooltip(crate::workspace::controls::tooltip(name, self.dark))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if !s.recording.microphones.contains(&id) {
                                return;
                            }
                            s.recorder.preferred_mic = Some(id.clone());
                            s.recorder.mic = Some(id.clone());
                            s.recording.menu = None;
                            s.save_recorder(cx);
                            cx.notify();
                        }))
                })),
        );
        if devices.is_empty() {
            list = list.child(self.note(if self.recording.loading {
                "正在查找麦克风…"
            } else {
                "没有可用的麦克风"
            }));
        }
        list
    }
    fn recording_audio(&self, cx: &Context<Self>) -> Div {
        let prefs = &self.recorder;
        let label = prefs
            .mic
            .as_ref()
            .or(prefs.preferred_mic.as_ref())
            .map_or("默认麦克风", String::as_str);
        let shape = match prefs.preview_shape {
            PreviewShape::Circle => "圆形",
            PreviewShape::RoundedSquare => "圆角方形",
            PreviewShape::SourceAspect => "画面比例",
        };
        self.recording_group("声音与镜头", "waveform")
            .child(self.recording_row(
                "录制系统声音",
                "电脑播放的声音",
                self.toggle("record-system", prefs.system.is_some(), cx, |s, _, cx| {
                    s.recorder.system = s.recorder.system.is_none().then(|| "default".into());
                    s.save_recorder(cx);
                }),
            ))
            .child(
                self.recording_row(
                    "录制麦克风",
                    "",
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(self.recording_menu(Menu::Microphone, label, cx))
                        .child(
                            self.toggle("record-mic", prefs.mic.is_some(), cx, |s, _, cx| {
                                if let Some(name) = s.recorder.mic.take() {
                                    s.recorder.preferred_mic = Some(name);
                                } else if let Some(name) = s.recording.preferred(&s.recorder) {
                                    s.recorder.mic = Some(name);
                                } else {
                                    s.recording.menu = Some(Menu::Microphone);
                                    s.recording_devices(cx);
                                    s.status = "请选择可用的麦克风".into();
                                    return;
                                }
                                s.recording.menu = None;
                                s.save_recorder(cx);
                            }),
                        ),
                ),
            )
            .when(self.recording.menu == Some(Menu::Microphone), |v| {
                v.child(self.recording_mic_choices(cx))
            })
            .child(
                self.recording_row(
                    "摄像头悬浮窗",
                    "单窗口或仅相机录制时显示自己",
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(self.recording_menu(Menu::Camera, shape, cx))
                        .child(self.toggle(
                            "record-preview",
                            prefs.camera_preview,
                            cx,
                            |s, _, cx| {
                                s.recorder.camera_preview = !s.recorder.camera_preview;
                                s.recording.menu = None;
                                s.save_recorder(cx);
                            },
                        )),
                ),
            )
            .when(self.recording.menu == Some(Menu::Camera), |v| {
                v.child(div().flex().justify_end().child(self.choices(
                    "record-camera-shape",
                    &["圆形", "圆角方形", "画面比例"],
                    prefs.preview_shape as usize,
                    cx,
                    |s, i, _, cx| {
                        s.recorder.preview_shape = [
                            PreviewShape::Circle,
                            PreviewShape::RoundedSquare,
                            PreviewShape::SourceAspect,
                        ][i];
                        s.recording.menu = None;
                        s.save_recorder(cx);
                    },
                )))
            })
    }
    pub(super) fn recording_page(&self, cx: &Context<Self>) -> Div {
        let prefs = &self.recorder;
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(self.note("下次开始录制时使用这些设置"))
            .child(self.recording_audio(cx))
            .child(
                self.recording_group("录制选项", "record")
                    .child(self.recording_row(
                        "录制帧率",
                        "30 帧节省空间，60 帧适合快速运动",
                        self.choices(
                            "record-rate",
                            &["30", "60"],
                            usize::from(prefs.fps == 60),
                            cx,
                            |s, i, _, cx| {
                                s.recorder.fps = [30, 60][i];
                                s.save_recorder(cx);
                            },
                        ),
                    ))
                    .child(self.recording_row(
                        "倒计时",
                        "",
                        self.choices(
                            "record-countdown",
                            &["关闭", "3 秒", "5 秒"],
                            match prefs.delay {
                                3 => 1,
                                5 => 2,
                                _ => 0,
                            },
                            cx,
                            |s, i, _, cx| {
                                s.recorder.delay = [0, 3, 5][i];
                                s.save_recorder(cx);
                            },
                        ),
                    ))
                    .child(self.recording_row(
                        "记录键盘提示",
                        "仅记录被录制的 DogSC 编辑器中的操作类型，不保存输入内容。",
                        self.toggle("record-keyboard", prefs.keyboard_hints, cx, |s, _, cx| {
                            s.recorder.keyboard_hints = !s.recorder.keyboard_hints;
                            s.save_recorder(cx);
                        }),
                    ))
                    .child(self.recording_row(
                        "录完直接进入剪辑台",
                        "",
                        self.toggle("record-open-editor", prefs.open_editor, cx, |s, _, cx| {
                            s.recorder.open_editor = !s.recorder.open_editor;
                            s.save_recorder(cx);
                        }),
                    )),
            )
            .child(
                self.recording_group("桌面与指针", "display")
                    .child(self.recording_row(
                        "显示鼠标与点击",
                        "仍保留已记录的指针轨迹，可在剪辑台更改显示方式。",
                        self.toggle("record-pointer", prefs.show_pointer, cx, |s, _, cx| {
                            s.recorder.show_pointer = !s.recorder.show_pointer;
                            s.save_recorder(cx);
                        }),
                    ))
                    .child(self.recording_row(
                        "开始时最小化录制条",
                        "快捷键可用时自动最小化",
                        self.toggle("record-minimize", prefs.minimize, cx, |s, _, cx| {
                            s.recorder.minimize = !s.recorder.minimize;
                            s.save_recorder(cx);
                        }),
                    ))
                    .child(self.recording_row(
                        "隐藏桌面图标",
                        "录屏时用纯色替换桌面图标和壁纸",
                        self.toggle("record-hide-desktop", prefs.hide_desktop, cx, |s, _, cx| {
                            s.recorder.hide_desktop = !s.recorder.hide_desktop;
                            s.save_recorder(cx);
                        }),
                    ))
                    .child(self.recording_row(
                        "隐藏程序坞",
                        "用纯色遮住 X11 标准程序坞和面板",
                        self.toggle("record-hide-dock", prefs.hide_dock, cx, |s, _, cx| {
                            s.recorder.hide_dock = !s.recorder.hide_dock;
                            s.save_recorder(cx);
                        }),
                    )),
            )
            .child(self.note(
                "仅影响屏幕及区域录制。开启任一隐藏选项时，录制条同样用纯色遮住；全部关闭时使用 x11grab，恢复录制条可能入镜。",
            ))
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/CaptureRecordingSettingsTests.rs"]
mod tests;
