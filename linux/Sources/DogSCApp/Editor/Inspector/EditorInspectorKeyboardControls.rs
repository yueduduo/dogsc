//! Existing recording activity only. The timeline, canvas and inspector use
//! the same occurrence index and all committed changes go through Workspace::edit.
use super::*;
use crate::keyboard::{Activity, Clip};
use crate::workspace::timeline::keyboard::KeyAction;
const SOUNDS: [(&str, &str); 4] = [
    ("felt", "毛毡键盘"),
    ("walnut", "胡桃木"),
    ("laptop", "轻薄键盘"),
    ("typewriter", "复古打字机"),
];
const PAGE: usize = 64;

fn name(clip: Clip) -> &'static str {
    clip.activity.shortcut().unwrap_or("正在输入")
}

impl Ui<'_, '_> {
    pub(super) fn keyboard_link(&self, e: &Workspace) -> Stateful<Div> {
        let status = if !e.project.has_keyboard_activity() {
            "未记录"
        } else if e.project.show_keyboard {
            "已显示"
        } else {
            "已隐藏"
        };
        self.button("keyboard-controls", |e, _, _| {
            e.tab(Tab::Keyboard, None);
        })
        .h(ui(25.))
        .gap(ui(5.))
        .child(glyph("keyboard", 12., self.p.text))
        .child("按键")
        .child(gap())
        .child(self.label(status))
        .child(glyph("chevron-right", 9., self.p.muted))
    }

    pub(super) fn keyboard_list(&self, e: &Workspace) -> AnyElement {
        let clips = e.project.keyboard_clips();
        let count = clips.len();
        let selected = e.selected.filter(|&i| i < count);
        let first = selected.unwrap_or(0) / PAGE * PAGE;
        let last = (first + PAGE).min(count);
        let mut list = self.body("keyboard-list").px(ui(9.)).gap(ui(4.));
        if count == 0 {
            list = list.child(div().flex_none().text_color(rgb(self.p.muted)).child(
                if e.project.has_keyboard_activity() {
                    "按键已移除，可撤销"
                } else {
                    "当前剪辑没有按键记录。"
                },
            ));
        } else {
            let mut title = row()
                .h(ui(24.))
                .gap(ui(4.))
                .child(glyph("keyboard", 13., self.p.text))
                .child(text(format!("共 {count} 处按键")))
                .child(gap());
            if first > 0 {
                title = title.child(
                    self.button("keys-prev-page", move |e, _, _| {
                        e.select_keyboard(first - 1)
                    })
                    .child(glyph("chevron-left", 11., self.p.text))
                    .w(ui(20.))
                    .tooltip(controls::tooltip("上一页", self.dark)),
                )
            }
            if last < count {
                title = title.child(
                    self.button("keys-next-page", move |e, _, _| e.select_keyboard(last))
                        .child(glyph("chevron-right", 11., self.p.text))
                        .w(ui(20.))
                        .tooltip(controls::tooltip("下一页", self.dark)),
                )
            }
            list = list.child(title);
        }
        for (i, &clip) in clips.iter().enumerate().take(last).skip(first) {
            list = list.child(
                self.button(("keyboard-clip", i), move |e, _, _| e.select_keyboard(i))
                    .h(ui(29.))
                    .px(ui(7.))
                    .gap(ui(6.))
                    .rounded(ui(7.))
                    .when(selected == Some(i), |v| {
                        v.bg(rgb(self.p.wash)).text_color(rgb(self.p.blue))
                    })
                    .child(
                        text(clock(clip.start))
                            .text_size(ui(9.5))
                            .text_color(rgb(self.p.muted)),
                    )
                    .child(text(name(clip)).min_w_0().flex_1())
                    .when(clip.hidden, |v| {
                        v.child(glyph("eye-off", 11., self.p.muted))
                    })
                    .when(clip.activity == Activity::Typing && clip.muted, |v| {
                        v.child(glyph("mute", 11., self.p.muted))
                    }),
            );
        }
        self.shell()
            .child(self.header("按键", false, None))
            .child(list)
            .into_any_element()
    }

    fn keyboard_actions(&self, i: usize, clip: Clip) -> Div {
        let button = |icon, action: KeyAction| {
            let color = if action == KeyAction::Remove {
                0xe44c40
            } else {
                self.p.text
            };
            self.button(("key-option", action as usize), move |e, _, _| {
                e.keyboard_action(i, action)
            })
            .w(ui(20.))
            .child(glyph(icon, 12., color))
            .tooltip(controls::tooltip(action.title(clip), self.dark))
        };
        let range = |id, op: KeyAction| {
            self.command(id, op.title(clip), move |e, _, _| e.keyboard_action(i, op))
                .flex_1()
        };
        column()
            .gap(ui(6.))
            .child(
                row()
                    .gap(ui(3.))
                    .child(
                        text(name(clip))
                            .font_weight(FontWeight::SEMIBOLD)
                            .min_w_0()
                            .flex_1(),
                    )
                    .child(text(clock(clip.start)).text_color(rgb(self.p.muted)))
                    .child(button(
                        if clip.hidden { "eye-off" } else { "eye" },
                        KeyAction::Show,
                    ))
                    .when(clip.activity == Activity::Typing, |r| {
                        r.child(button(
                            if clip.muted { "mute" } else { "volume" },
                            KeyAction::Mute,
                        ))
                    })
                    .child(button("trash", KeyAction::Remove)),
            )
            .child(
                row()
                    .gap(ui(4.))
                    .child(range("key-in", KeyAction::TrimStart))
                    .child(range("key-out", KeyAction::TrimEnd)),
            )
            .child(self.command("key-split", "分割按键提示", move |e, _, _| {
                e.keyboard_action(i, KeyAction::Split)
            }))
            .child(self.line())
    }

    fn keyboard_track(&self, visible: bool) -> Stateful<Div> {
        self.button("keyboard-track", |e, _, _| e.toggle_keyboard_lane())
            .child(self.label("展开按键轨道"))
            .child(gap())
            .child(
                row()
                    .w(ui(23.))
                    .h(ui(13.5))
                    .rounded_full()
                    .px(ui(1.5))
                    .bg(rgb(if visible {
                        self.p.blue
                    } else if self.dark {
                        0x48494d
                    } else {
                        0xd6d7da
                    }))
                    .when(visible, |r| r.justify_end())
                    .child(div().size(ui(10.5)).rounded_full().bg(rgb(0xffffff))),
            )
    }

    fn keyboard_style(&self, p: &Project) -> Div {
        let style = p.keyboard_style;
        column()
            .gap(ui(7.))
            .child(self.slider(
                "keyboard-size",
                "提示大小",
                style.scale * 100.,
                (50., 160.),
                |p, v| p.keyboard_style.scale = v / 100.,
            ))
            .child(self.slider(
                "keyboard-bg",
                "背景不透明度",
                style.background_opacity * 100.,
                (0., 100.),
                |p, v| p.keyboard_style.background_opacity = v / 100.,
            ))
            .child(self.slider(
                "keyboard-opacity",
                "整体不透明度",
                style.opacity * 100.,
                (0., 100.),
                |p, v| p.keyboard_style.opacity = v / 100.,
            ))
            .child(row().justify_end().child(self.command(
                "keyboard-reset",
                "复原样式",
                |e, _, _| {
                    if e.project.keyboard_style != Default::default() {
                        e.edit(|p| {
                            p.keyboard_style = Default::default();
                            Ok(())
                        });
                    }
                },
            )))
    }

    fn keyboard_sound(&self, editor: &Workspace) -> Div {
        let state = &editor.project.interaction;
        let mut sound = column().gap(ui(7.)).child(self.switch(
            "打字声（全片）",
            state.typing_sounds,
            |p| p.interaction.typing_sounds = !p.interaction.typing_sounds,
        ));
        if !state.typing_sounds {
            return sound;
        }
        sound = sound.child(self.slider(
            "typing-volume",
            "打字音量",
            state.sound_mix.typing_volume * 100.,
            (0., 100.),
            |p, v| p.interaction.sound_mix.typing_volume = v / 100.,
        ));
        for (i, (id, title)) in SOUNDS.into_iter().enumerate() {
            let selected = state.sound_mix.typing == id;
            let progress = editor.typing_progress(id);
            let foreground = self.p.blue;
            let background = self.p.muted;
            let unit = f32::from(ui(1.));
            let wave = canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let Some(peaks) = crate::interaction::typing_peaks(id) else {
                        return;
                    };
                    let width = f32::from(bounds.size.width);
                    let height = f32::from(bounds.size.height);
                    if width < unit {
                        return;
                    }
                    let columns = ((width / (3. * unit)) as usize).clamp(1, peaks.len());
                    let step = width / columns as f32;
                    let bar = (step * 0.62).min(2.5 * unit);
                    for column in 0..columns {
                        let start = column * peaks.len() / columns;
                        let end = (column + 1) * peaks.len() / columns;
                        let peak = peaks[start..end].iter().copied().fold(0., f32::max);
                        let h = (peak * height).max(unit);
                        let x = (column as f32 + 0.5) * step;
                        let origin =
                            bounds.origin + point(px(x - bar * 0.5), px((height - h) * 0.5));
                        let color = if x <= progress.unwrap_or(0.) * width {
                            rgb(foreground)
                        } else {
                            rgba((background << 8) | 166)
                        };
                        window.paint_quad(
                            gpui::fill(Bounds::new(origin, size(px(bar), px(h))), color)
                                .corner_radii(px(bar * 0.5)),
                        );
                    }
                },
            )
            .flex_1()
            .min_w_0()
            .h(ui(17.));
            let active = progress.is_some();
            sound = sound.child(
                row()
                    .id(("typing-option", i))
                    .rounded(ui(6.))
                    .on_hover(self.cx.listener(move |e, inside: &bool, _, cx| {
                        e.hover_typing(id, *inside);
                        cx.notify();
                    }))
                    .child(
                        self.button(("typing-play", i), move |e, _, _| e.audition_typing(id))
                            .w(ui(23.))
                            .child(glyph(
                                if active { "stop" } else { "play" },
                                10.,
                                if active { foreground } else { background },
                            ))
                            .tooltip(controls::tooltip(
                                if active {
                                    "停止试听"
                                } else if state.sound_mix.typing_volume <= 0. {
                                    "调高音量后可试听"
                                } else {
                                    "试听"
                                },
                                self.dark,
                            )),
                    )
                    .child(
                        self.button(("typing-style", i), move |e, _, _| {
                            if !selected {
                                e.edit(|p| {
                                    p.interaction.sound_mix.typing = id.to_owned();
                                    Ok(())
                                });
                            }
                        })
                        .flex_1()
                        .min_w_0()
                        .justify_start()
                        .px(ui(5.))
                        .gap(ui(6.))
                        .child(self.label(title).w(ui(66.)).text_color(rgb(self.p.text)))
                        .child(wave)
                        .child(
                            row()
                                .w(ui(12.))
                                .when(selected, |v| v.child(glyph("check", 11., self.p.blue))),
                        ),
                    ),
            );
        }
        sound
    }

    pub(super) fn keyboard_fields(&self, e: &Workspace) -> AnyElement {
        let p = &e.project;
        let mut fields = self.body("keyboard-fields").gap(ui(8.));
        let clips = p.keyboard_clips();
        if let Some(i) = e.selected.filter(|&i| i < clips.len()) {
            fields = fields.child(self.keyboard_actions(i, clips[i]));
        }
        if e.timeline.locked(Tab::Keyboard) {
            fields = fields.child(self.label("按键轨道已锁定，请先解锁。"));
        }
        if !p.has_keyboard_activity() {
            fields = fields.child(
                div()
                    .flex_none()
                    .text_color(rgb(self.p.muted))
                    .child("当前剪辑没有按键记录。可设置样式，含按键活动的源片段才能显示提示。"),
            );
        }
        fields =
            fields.child(self.switch("显示键盘提示（全片）", p.show_keyboard, |p| {
                p.show_keyboard = !p.show_keyboard
            }));
        if p.show_keyboard || !p.has_keyboard_activity() {
            fields = fields.child(self.keyboard_style(p));
        }
        if p.has_keyboard_activity() {
            fields = fields.child(self.keyboard_track(e.keyboard_lane_visible()));
        }
        if clips.iter().any(|c| c.activity == Activity::Typing) {
            fields = fields.child(self.line()).child(self.keyboard_sound(e));
        }
        fields = fields.child(self.line()).child(
            div()
                .flex_none()
                .text_color(rgb(self.p.muted))
                .child("只使用工程里的快捷键类别和输入时间，不读取输入内容。"),
        );
        self.shell()
            .child(self.header("按键", true, None))
            .child(fields)
            .into_any_element()
    }
}
