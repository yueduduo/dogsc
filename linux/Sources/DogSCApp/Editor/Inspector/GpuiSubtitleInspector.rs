//! Caption editing and bilingual text layout in the two inspector panels.
use super::*;

pub(super) fn new_cue(p: &mut Project, at: f64, value: String) -> ProjectResult<usize> {
    if value.trim().is_empty() {
        return Err("字幕不能为空".into());
    }
    let mut start = at.clamp(0., (p.duration() - 0.3).max(0.));
    let mut end = p.duration();
    for cue in &p.cues {
        if cue.start > start {
            end = cue.start;
            break;
        }
        start = start.max(cue.end);
    }
    end = end.min(start + 2.);
    if end - start < 0.1 {
        return Err("播放头附近没有足够的空白，请先移动播放头。".into());
    }
    let index = p.cues.partition_point(|c| c.start <= start);
    p.cues.insert(
        index,
        Cue {
            start,
            end,
            text: value,
        },
    );
    Ok(index)
}
pub(super) fn split_words(c: &Cue) -> (&str, &str) {
    c.text.split_once('\n').unwrap_or((&c.text, ""))
}

impl Workspace {
    fn add_caption(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.prompt_text("在播放头添加字幕", "新字幕", w, cx, |e, text| {
            let at = e.position;
            let mut i = 0;
            if e.edit(|p| {
                i = new_cue(p, at, text)?;
                Ok(())
            }) {
                e.tab(Tab::Subtitle, Some(i));
                e.seek(e.project.cues[i].start);
            }
        });
    }
    fn export_captions(&mut self, cx: &mut Context<Self>) {
        let choose = cx.prompt_for_new_path(
            self.project.root.parent().unwrap_or(&self.project.root),
            Some("字幕.srt"),
        );
        let srt = self
            .project
            .srt_with_secondary(self.project.subtitle.show_secondary);
        cx.spawn(async move |entity, cx| {
            let result = match choose.await {
                Ok(Ok(Some(path))) => std::fs::write(&path, srt)
                    .map(|_| format!("已导出字幕 · {}", path.display()))
                    .unwrap_or_else(|err| err.to_string()),
                Ok(Ok(None)) => return,
                _ => "未能打开文件选择器".into(),
            };
            let _ = entity.update(cx, |e, cx| {
                e.status = result;
                cx.notify();
            });
        })
        .detach();
    }
}

impl Ui<'_, '_> {
    pub(super) fn caption_list(&self, e: &Workspace) -> AnyElement {
        let add = self
            .command("cue-add", "在播放头添加", Workspace::add_caption)
            .flex_1()
            .text_size(ui(9.))
            .flex_row_reverse()
            .child(glyph("plus", 9., self.p.text));
        let mut content = self.body("cue-library").px(ui(10.)).gap(ui(12.)).child(
            row().mr(ui(-1.)).gap(ui(5.)).child(add).child(
                self.icon("more", "更多字幕操作", |e, _, _| {
                    e.inspector.menu = !e.inspector.menu
                })
                .bg(rgb(self.p.well))
                .w(ui(22.)),
            ),
        );
        if self.state.menu {
            content = content.child(
                row()
                    .gap(ui(4.))
                    .child(
                        self.command("srt-in", "导入 SRT", |e, _, cx| {
                            e.choose_media(Import::Subtitles, cx)
                        })
                        .flex_1(),
                    )
                    .child(
                        self.command("srt-out", "导出 SRT", |e, _, cx| e.export_captions(cx))
                            .flex_1(),
                    ),
            );
        }
        let expanded = self.state.collapsed.contains("show-left-style");
        content = content.child(
            self.button("left-style", |e, _, _| {
                if !e.inspector.collapsed.remove("show-left-style") {
                    e.inspector.collapsed.insert("show-left-style");
                }
            })
            .h(ui(29.))
            .pr(ui(1.5))
            .child(
                text("全部字幕的样式")
                    .text_size(ui(10.5))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(gap())
            .child(glyph(
                if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                9.,
                self.p.muted,
            )),
        );
        if expanded {
            content = content.child(self.caption_style(e));
        }
        let mut list = column().mt(ui(-1.)).gap(ui(1.5));
        if e.project.cues.is_empty() {
            list = list
                .items_center()
                .gap(ui(6.))
                .child(self.label("还没有字幕"))
                .child(self.label("在播放头添加，或导入 SRT 文件"));
        }
        for (i, cue) in e.project.cues.iter().enumerate() {
            let time = cue.start;
            let words = split_words(cue).0.to_owned();
            let selected = e.selected == Some(i);
            let b = self
                .button(("cue", i), move |e, w, cx| {
                    if e.selected == Some(i) {
                        let value = split_words(&e.project.cues[i]).0.to_owned();
                        e.prompt_text("文字", &value, w, cx, move |e, v| {
                            replace_caption(e, i, false, v)
                        });
                    } else {
                        e.tab(Tab::Subtitle, Some(i));
                        e.seek(time);
                    }
                })
                .h(ui(27.))
                .px(ui(8.))
                .gap(ui(7.))
                .when(selected, |b| b.bg(rgb(self.p.well)))
                .child(
                    text(clock(time))
                        .w(ui(50.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(rgb(self.p.muted))
                        .text_size(ui(10.)),
                )
                .child(text(words).flex_1().text_size(ui(10.5)));
            list = list.child(b);
        }
        self.shell()
            .child(self.header("字幕", false, None))
            .child(content.child(list))
            .into_any_element()
    }
    fn caption_style(&self, e: &Workspace) -> Div {
        let s = &e.project.subtitle;
        let font = s.font_family.clone();
        let family = self
            .button("cue-family", move |e, w, cx| {
                e.prompt_text(
                    "字体名称，留空使用系统默认",
                    &font,
                    w,
                    cx,
                    |e, text| {
                        e.edit(|p| {
                            p.subtitle.font_family = text.trim().to_owned();
                            Ok(())
                        });
                    },
                )
            })
            .flex_1()
            .bg(rgb(self.p.well))
            .px(ui(6.))
            .pr(ui(5.5))
            .child(
                text(if s.font_family.is_empty() {
                    "系统默认".into()
                } else {
                    s.font_family.clone()
                })
                .flex_1()
                .text_size(ui(9.))
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(glyph("chevron-down", 7., self.p.muted));
        let bold = self
            .button("cue-bold", |e, _, _| {
                e.edit(|p| {
                    p.subtitle.bold = !p.subtitle.bold;
                    Ok(())
                });
            })
            .w(ui(21.))
            .bg(rgb(if s.bold { self.p.wash } else { self.p.well }))
            .font_weight(FontWeight::BOLD)
            .child("B");
        const KEYS: [&str; 5] = ["none", "fade", "rise", "pop", "typewriter"];
        let active = KEYS
            .iter()
            .position(|name| *name == s.entrance)
            .unwrap_or(0);
        column()
            .gap(ui(6.5))
            .child(row().gap(ui(5.)).child(family).child(bold))
            .child(self.color("subtitle-color", "文字颜色", &s.color, |p, c| {
                p.subtitle.color = c;
                Ok(())
            }))
            .child(self.slider(
                "cue-size",
                "字号",
                s.font_scale * 100.,
                (2., 9.),
                |p, v| p.subtitle.font_scale = v / 100.,
            ))
            .child(self.slider(
                "cue-opacity",
                "底框",
                s.background_opacity * 100.,
                (0., 100.),
                |p, v| p.subtitle.background_opacity = v / 100.,
            ))
            .child(self.slider(
                "cue-bottom",
                "离底部",
                s.bottom_margin * 100.,
                (2., 60.),
                |p, v| p.subtitle.bottom_margin = v / 100.,
            ))
            .child(self.segment(
                "cue-animation",
                &["无", "淡入", "上浮", "弹出", "打字"],
                active,
                |e, i| {
                    e.edit(|p| {
                        p.subtitle.entrance = KEYS[i].into();
                        Ok(())
                    });
                },
            ))
            .child(self.switch("显示第二语言", s.show_secondary, |p| {
                p.subtitle.show_secondary = !p.subtitle.show_secondary
            }))
    }
    pub(super) fn caption_fields(&self, e: &Workspace) -> AnyElement {
        let mut body = self.body("subtitle-fields").pt(ui(11.)).gap(ui(5.4));
        let selected = e.selected.filter(|i| *i < e.project.cues.len());
        if let Some(i) = selected {
            let cue = &e.project.cues[i];
            let (main, secondary) = split_words(cue);
            for (id, title, initial, second) in [
                ("main", "文字", main, false),
                ("secondary", "第二语言", secondary, true),
            ] {
                if !second || e.project.subtitle.show_secondary {
                    body = body.child(column().gap(ui(2.)).child(self.label(title)).child(
                        self.field(id, title, initial, move |e, v| {
                            replace_caption(e, i, second, v)
                        }),
                    ));
                }
            }
            let at = cue.start;
            body = body
                .child(
                    self.button("cue-start", move |e, _, _| e.seek(at))
                        .h(ui(12.))
                        .justify_start()
                        .text_size(ui(9.))
                        .text_color(rgb(self.p.muted))
                        .child(format!("{} – {}", clock(cue.start), clock(cue.end))),
                )
                .child(self.line());
        } else {
            body =
                body.child(self.command("cue-create", "在播放头添加字幕", Workspace::add_caption));
        }
        body = body.child(self.section(
            "cue-style",
            "全部字幕的样式",
            "subtitle",
            self.caption_style(e),
        ));
        if let Some(i) = selected {
            body = body.child(self.remove("删除字幕", move |p| {
                p.cues.remove(i);
                Ok(())
            }));
        }
        self.shell()
            .child(self.header("字幕", true, None))
            .child(body)
            .into_any_element()
    }
}

fn replace_caption(e: &mut Workspace, index: usize, second: bool, value: String) {
    e.edit(|p| {
        let cue = p.cues.get_mut(index).ok_or("该字幕已移除")?;
        let (a, b) = split_words(cue);
        let (a, b) = if second {
            (a, value.trim())
        } else {
            (value.trim(), b)
        };
        if a.is_empty() {
            return Err("主字幕不能为空".into());
        }
        cue.text = if b.is_empty() {
            a.into()
        } else {
            format!("{a}\n{b}")
        };
        Ok(())
    });
}
