//! Title artwork, motion styles and direct canvas manipulation.
use super::*;
use crate::project::Sticker;
use crate::title::{Face, Preset, TitleCard};

pub(super) fn title_card(
    p: &mut Project,
    i: usize,
    f: impl FnOnce(&mut TitleCard),
) -> ProjectResult<()> {
    let mut card = p
        .stickers
        .get(i)
        .and_then(|s| s.title.clone())
        .ok_or("请选择可编辑的标题")?;
    f(&mut card);
    p.edit_title(i, card)
}
pub(super) fn sticker_size(s: &mut Sticker, width: f64) {
    let center = (s.x + s.width / 2., s.y + s.height / 2.);
    let ratio = s.height / s.width;
    s.width = width.clamp(0.02, (1. / ratio).clamp(0.02, 1.));
    s.height = (s.width * ratio).min(1.);
    s.x = (center.0 - s.width / 2.).clamp(0., 1. - s.width);
    s.y = (center.1 - s.height / 2.).clamp(0., 1. - s.height);
}
pub(super) fn hide_sticker(s: &mut Sticker) {
    if let Some(html) = s.html.as_mut() {
        if let Some(opacity) = html.style.hidden_opacity.take() {
            s.opacity = opacity;
        } else {
            html.style.hidden_opacity = Some(s.opacity);
            s.opacity = 0.;
        }
    }
}
pub(super) fn new_title(e: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) {
    e.prompt_text("添加标题", "新标题", w, cx, |e, text| {
        let at = e.position;
        let mut index = 0;
        if e.edit_artwork(|p| {
            index = p.add_title(
                TitleCard {
                    text,
                    face: Face::Bold,
                    ink: "#FFFFFF".into(),
                },
                at,
            )?;
            Ok(())
        }) {
            e.tab(Tab::Title, Some(index));
        }
    });
}

impl Ui<'_, '_> {
    fn position(&self, i: usize, s: &Sticker) -> Div {
        let mut pad = column()
            .size(ui(42.))
            .p(ui(1.5))
            .bg(rgb(self.p.well))
            .rounded(ui(6.));
        let nearest = |x: f64, w: f64| {
            if w > 0.9999 {
                1
            } else {
                (x * 2. / (1. - w)).round() as usize
            }
        };
        for y in 0..3 {
            let mut line = row();
            for x in 0..3 {
                let selected = nearest(s.x, s.width) == x && nearest(s.y, s.height) == y;
                line = line.child(
                    self.button(("position", y * 3 + x), move |e, _, _| {
                        e.edit(|p| {
                            let s = &mut p.stickers[i];
                            s.x = (1. - s.width) * x as f64 / 2.;
                            s.y = (1. - s.height) * y as f64 / 2.;
                            Ok(())
                        });
                    })
                    .size(ui(13.))
                    .child(
                        row()
                            .size(ui(10.))
                            .justify_center()
                            .rounded(ui(3.))
                            .when(selected, |b| b.bg(rgb(0xffffff)).shadow_sm())
                            .child(
                                div()
                                    .rounded_full()
                                    .size(ui(if selected { 4.5 } else { 3. }))
                                    .bg(rgb(if selected { 0x181c24 } else { self.p.muted })),
                            ),
                    ),
                );
            }
            pad = pad.child(line);
        }
        let mut controls = row()
            .h(ui(42.))
            .gap(ui(6.))
            .child(self.label("位置").w(ui(49.)).flex_shrink())
            .child(pad);
        for (axis, coord) in [("X", s.x + s.width / 2.), ("Y", s.y + s.height / 2.)] {
            controls = controls.child(
                self.button(axis, move |e, w, cx| {
                    e.prompt_text(
                        axis,
                        &format!("{:.1}%", coord * 100.),
                        w,
                        cx,
                        move |e, text| {
                            e.edit(|p| {
                                let center = text
                                    .trim()
                                    .trim_end_matches('%')
                                    .parse::<f64>()
                                    .map_err(|_| "位置应为百分比")?
                                    / 100.;
                                let s = &mut p.stickers[i];
                                if axis == "X" {
                                    s.x = (center - s.width / 2.).clamp(0., 1. - s.width);
                                } else {
                                    s.y = (center - s.height / 2.).clamp(0., 1. - s.height);
                                }
                                Ok(())
                            });
                        },
                    );
                })
                .flex_1()
                .px(ui(6.))
                .bg(rgb(self.p.well))
                .text_color(rgb(self.p.muted))
                .child(axis)
                .child(gap())
                .child(format!("{:.0}%", coord * 100.)),
            );
        }
        controls
    }

    fn bold(&self, i: usize, s: &Sticker) -> Stateful<Div> {
        let active = s
            .html
            .as_ref()
            .is_some_and(|h| h.style.bold.unwrap_or(true));
        self.button("title-bold", move |e, _, _| {
            e.edit_artwork(|p| {
                let h = p.stickers[i].html.as_mut().ok_or("请先选择动效")?;
                h.style.bold = active.then_some(false);
                title_card(p, i, |_| {})
            });
        })
        .w(ui(22.))
        .when(active, |b| b.bg(rgb(self.p.well)))
        .child(glyph("bold", 12., self.p.text))
    }
    fn font(&self, i: usize, s: &Sticker, compact: bool) -> Stateful<Div> {
        let font = s.html.as_ref().unwrap().style.family.clone();
        let label = if compact {
            "字体".into()
        } else if font.is_empty() {
            "原始字体".into()
        } else {
            font.clone()
        };
        self.button("font", move |e, w, cx| {
            e.prompt_text(
                "字体名称，留空恢复原始字体",
                &font,
                w,
                cx,
                move |e, v| {
                    e.edit_artwork(|p| {
                        p.stickers[i]
                            .html
                            .as_mut()
                            .ok_or("请先选择动效")?
                            .style
                            .family = v.trim().into();
                        title_card(p, i, |_| {})
                    });
                },
            );
        })
        .px(ui(6.))
        .max_w(ui(115.))
        .text_size(ui(9.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(self.p.muted))
        .child(text(label))
    }
    fn eye(&self, i: usize, s: &Sticker) -> Stateful<Div> {
        let hidden = s
            .html
            .as_ref()
            .is_some_and(|h| h.style.hidden_opacity.is_some());
        self.icon(
            if hidden { "eye-off" } else { "eye" },
            "显示或隐藏文字",
            move |e, _, _| {
                e.edit_artwork(|p| {
                    hide_sticker(&mut p.stickers[i]);
                    Ok(())
                });
            },
        )
        .w(ui(22.))
    }

    pub(super) fn sticker(&self, i: usize, s: &Sticker) -> AnyElement {
        let mut body = self.body("sticker-properties").gap(ui(0.)).pt(ui(12.));
        let name = if let Some(html) = &s.html {
            body = body.child(
                text_line(html.name.clone())
                    .flex_none()
                    .h(ui(13.))
                    .text_size(ui(9.5))
                    .text_color(rgb(self.p.muted))
                    .mb(ui(5.)),
            );
            "动效"
        } else if s.title.is_some() {
            "标题"
        } else {
            "贴图"
        };
        let initial = s.html.as_ref().map_or(1., |h| h.width * h.style.scale);
        let mut layout = column()
            .gap(ui(6.))
            .child(self.position(i, s))
            .child(self.slider(
                "sticker-size",
                "大小",
                s.width / initial * 100.,
                (2., if s.html.is_some() { 200. } else { 100. }),
                move |p, v| sticker_size(&mut p.stickers[i], initial * v / 100.),
            ));
        if s.html.is_some() {
            layout = layout.child(
                self.button("restore-layout", move |e, _, _| {
                    e.edit_artwork(|p| {
                        let total = p.duration();
                        let s = &mut p.stickers[i];
                        let html = s.html.as_ref().ok_or("未选择动效")?;
                        s.end = (s.start + html.duration).min(total);
                        sticker_size(s, initial);
                        s.x = (1. - s.width) / 2.;
                        s.y = (1. - s.height) / 2.;
                        Ok(())
                    });
                })
                .h(ui(15.))
                .justify_start()
                .child(self.label("恢复模板布局与时长")),
            );
        }
        let opacity = s
            .html
            .as_ref()
            .and_then(|h| h.style.hidden_opacity)
            .unwrap_or(s.opacity);
        body = body
            .child(self.section("layout", "布局", "layout", layout))
            .child(self.section(
                "appearance",
                "外观",
                "half-circle",
                column().child(self.slider(
                    "sticker-opacity",
                    "不透明度",
                    opacity * 100.,
                    (0., 100.),
                    move |p, v| {
                        let s = &mut p.stickers[i];
                        if let Some(a) = s
                            .html
                            .as_mut()
                            .and_then(|h| h.style.hidden_opacity.as_mut())
                        {
                            *a = v / 100.;
                        } else {
                            s.opacity = v / 100.;
                        }
                    },
                )),
            ));
        if let Some(c) = &s.title {
            let mut fields = column()
                .gap(ui(7.))
                .child(
                    column()
                        .gap(ui(2.))
                        .child(self.label("文字"))
                        .child(self.field("title-label", "文字", &c.text, move |e, v| {
                            e.edit_artwork(|p| title_card(p, i, |c| c.text = v));
                        })),
                )
                .child(self.color("title-ink", "文字颜色", &c.ink, move |p, v| {
                    title_card(p, i, |c| c.ink = v)
                }));
            if let Some(html) = &s.html {
                fields = fields.child(
                    self.property("字体")
                        .child(gap())
                        .child(self.bold(i, s))
                        .child(self.font(i, s, false)),
                );
                if let Some(fill) = &html.style.fill {
                    fields = fields.child(
                        row()
                            .gap(ui(4.))
                            .child(
                                self.color("title-fill", "填充颜色", fill, move |p, v| {
                                    p.stickers[i].html.as_mut().ok_or("未选择动效")?.style.fill =
                                        Some(v);
                                    title_card(p, i, |_| {})
                                })
                                .flex_1(),
                            )
                            .child(self.icon("close", "移除填充", move |e, _, _| {
                                e.edit_artwork(|p| {
                                    p.stickers[i].html.as_mut().ok_or("未选择动效")?.style.fill =
                                        None;
                                    title_card(p, i, |_| {})
                                });
                            })),
                    );
                } else {
                    fields = fields.child(
                        self.property("填充颜色").child(
                            self.button("fill-add", move |e, w, cx| {
                                e.prompt_text("填充颜色", "#FFFFFF", w, cx, move |e, v| {
                                    e.edit_artwork(|p| {
                                        p.stickers[i]
                                            .html
                                            .as_mut()
                                            .ok_or("未选择动效")?
                                            .style
                                            .fill = Some(color_code(&v)?);
                                        title_card(p, i, |_| {})
                                    });
                                });
                            })
                            .flex_1()
                            .px(ui(6.))
                            .gap(ui(4.))
                            .bg(rgb(self.p.well))
                            .justify_start()
                            .child(glyph("plus", 11., self.p.muted))
                            .child(self.label("无填充")),
                        ),
                    );
                }
                fields = fields
                    .child(self.slider(
                        "title-scale",
                        "大小",
                        html.style.scale * 100.,
                        (50., 250.),
                        move |p, v| {
                            let s = &mut p.stickers[i];
                            if let Some(h) = s.html.as_mut() {
                                let ratio = v / 100. / h.style.scale;
                                h.style.scale = v / 100.;
                                sticker_size(s, s.width * ratio);
                            }
                        },
                    ))
                    .child(
                        row()
                            .child(
                                self.button("restore-style", move |e, _, _| {
                                    e.edit_artwork(|p| {
                                        let s = &mut p.stickers[i];
                                        let h = s.html.as_mut().ok_or("未选择动效")?;
                                        let mut card = h.original.clone();
                                        card.text =
                                            s.title.as_ref().ok_or("标题已移除")?.text.clone();
                                        let scale = h.style.scale;
                                        let hidden = h.style.hidden_opacity;
                                        *h.style = Default::default();
                                        h.style.hidden_opacity = hidden;
                                        sticker_size(s, s.width / scale);
                                        p.edit_title(i, card)
                                    });
                                })
                                .child(self.label("恢复文字样式")),
                            )
                            .child(gap())
                            .child(self.eye(i, s)),
                    );
            }
            const FACES: [Face; 4] = [Face::Bold, Face::Spaced, Face::Chapter, Face::Serif];
            fields = fields.child(self.segment(
                "faces",
                &["醒目", "疏排", "章节", "衬线"],
                FACES.iter().position(|f| *f == c.face).unwrap_or(0),
                move |e, j| {
                    e.edit_artwork(|p| title_card(p, i, |c| c.face = FACES[j]));
                },
            ));
            body = body.child(self.section("elements", "画面元素", "stack", fields));
        }
        const FX: [Preset; 7] = [
            Preset::None,
            Preset::Fade,
            Preset::Pop,
            Preset::SlideLeft,
            Preset::SlideRight,
            Preset::SlideUp,
            Preset::SlideDown,
        ];
        let mut animation = column().gap(ui(6.));
        for (id, name, active) in [
            ("intro", "入场", Some(s.motion.animation)),
            ("outro", "退场", s.motion.exit_animation),
        ] {
            let index = FX.iter().position(|v| Some(*v) == active).unwrap_or(7);
            animation = animation.child(self.label(name)).child(self.segment(
                id,
                &["无", "淡化", "弹出", "左", "右", "上", "下"],
                index,
                move |e, j| {
                    e.edit_artwork(|p| {
                        if id == "intro" {
                            p.stickers[i].motion.animation = FX[j];
                        } else {
                            p.stickers[i].motion.exit_animation = Some(FX[j]);
                        }
                        Ok(())
                    });
                },
            ));
        }
        for (id, name, value) in [
            ("title-enter", "入场时长", s.motion.enter_duration),
            ("title-exit", "退场时长", s.motion.exit_duration),
        ] {
            let seconds = self.field(id, name, &format!("{value:.2} s"), move |e, text| {
                e.edit_artwork(|p| {
                    let v = text
                        .trim()
                        .trim_end_matches('s')
                        .trim()
                        .parse::<f64>()
                        .map_err(|_| "请输入秒数")?;
                    let m = &mut p.stickers[i].motion;
                    if id == "title-enter" {
                        m.enter_duration = v;
                    } else {
                        m.exit_duration = v;
                    }
                    m.validate()
                });
            });
            animation = animation.child(self.property(name).child(seconds.flex_1()));
        }
        use crate::title::Curve;
        const CURVES: [Curve; 3] = [Curve::Swift, Curve::Gentle, Curve::Smooth];
        animation = animation.child(
            self.segment(
                "title-curve",
                &["迅捷", "轻柔", "平滑"],
                CURVES
                    .iter()
                    .position(|v| *v == s.motion.animation_curve)
                    .unwrap_or(0),
                move |e, j| {
                    e.edit_artwork(|p| {
                        p.stickers[i].motion.animation_curve = CURVES[j];
                        Ok(())
                    });
                },
            ),
        );
        body = body
            .child(self.section("title-animation", "动画", "sparkle", animation))
            .child(self.remove(
                if s.html.is_some() {
                    "删除动效"
                } else {
                    "删除贴图"
                },
                move |p| {
                    p.stickers.remove(i);
                    Ok(())
                },
            ));
        self.shell()
            .child(self.header(name, true, None))
            .child(body)
            .into_any_element()
    }
}

impl Workspace {
    pub(super) fn edit_artwork(
        &mut self,
        update: impl FnOnce(&mut Project) -> ProjectResult<()>,
    ) -> bool {
        // A title edit may render a new file. Refuse a locked track before
        // touching the artwork cache, in addition to the final project check.
        if self.timeline.locked(Tab::Sticker) {
            self.status = "贴图轨已锁定，请先解锁。".into();
            return false;
        }
        self.edit(update)
    }

    fn finish_title_drag(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(mut drag) = self.inspector.moving.take() else {
            return;
        };
        drag.update(self.inspector.canvas.get().point(event.position));
        if self.revision == drag.revision
            && self.selected == Some(drag.index)
            && self.position == drag.time
            && matches!(self.active, Tab::Title | Tab::Sticker)
            && drag.delta != (0., 0.)
        {
            self.edit_artwork(|p| {
                let s = p.stickers.get_mut(drag.index).ok_or("标题已移除")?;
                drag.apply(s);
                Ok(())
            });
        }
        cx.notify();
    }

    pub(in super::super) fn motion_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(i) = self
            .selected
            .filter(|_| matches!(self.active, Tab::Title | Tab::Sticker))
        else {
            return Empty.into_any_element();
        };
        let Some(s) = self.project.stickers.get(i).filter(|s| {
            s.html.is_some() && !self.playing && (s.start..s.end).contains(&self.position)
        }) else {
            return Empty.into_any_element();
        };
        let Some(card) = &s.title else {
            return Empty.into_any_element();
        };
        let widgets = Ui {
            cx,
            state: &self.inspector,
            p: palette(self.dark),
            dark: self.dark,
            right: true,
        };
        let p = widgets.p;
        let current = card.text.clone();
        let color = card.ink.clone();
        let mut base = s.clone();
        if let Some(drag) = self
            .inspector
            .moving
            .as_ref()
            .filter(|d| d.index == i && d.revision == self.revision && d.time == self.position)
        {
            drag.apply(&mut base);
        }
        let displayed = crate::title::pose(&base, self.position);
        let bounds = self.inspector.canvas.clone();
        let (x, y, width) = bounds.get().toolbar(&displayed, self.layout.zoom);
        let toolbar = row()
            .id("floating-tools")
            .absolute()
            .left(ui(x))
            .top(ui(y))
            .bg(rgb(p.panel))
            .rounded(ui(8.))
            .p(ui(2.))
            .px(ui(3.5))
            .shadow_md()
            .text_size(ui(9.))
            .child(
                widgets
                    .icon("pencil", "编辑文字", move |e, w, cx| {
                        e.prompt_text("文字", &current, w, cx, move |e, v| {
                            e.edit_artwork(|p| title_card(p, i, |card| card.text = v));
                        });
                    })
                    .w(ui(22.)),
            )
            .when(width >= 95., |v| v.child(widgets.bold(i, s)))
            .when(width >= 126., |v| v.child(widgets.font(i, s, true)))
            .when(width >= 95., |v| {
                v.child(
                    widgets
                        .button("color", move |e, w, cx| {
                            e.prompt_text("文字颜色", &color, w, cx, move |e, v| {
                                e.edit_artwork(|p| {
                                    let ink = color_code(&v)?;
                                    title_card(p, i, |c| c.ink = ink)
                                });
                            });
                        })
                        .w(ui(22.))
                        .child(swatch(&card.ink)),
                )
            })
            .child(widgets.eye(i, s));
        let s = displayed;
        let dragging = self.inspector.moving.is_some();
        let motion = cx.listener(move |e, event: &MouseMoveEvent, _, cx| {
            if let Some(drag) = &mut e.inspector.moving {
                if event.pressed_button != Some(MouseButton::Left) {
                    e.inspector.moving = None;
                } else {
                    drag.update(e.inspector.canvas.get().point(event.position));
                }
                cx.notify();
            }
        });
        div()
            .id("motion-canvas")
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(ui(8.))
                    .border_1()
                    .border_color(rgb(p.blue)),
            )
            .child(
                canvas(
                    move |b, window, _| {
                        let next = CanvasRect::from(b);
                        if bounds.replace(next) != next {
                            window.request_animation_frame();
                        }
                    },
                    move |_, _, window, _| {
                        if dragging {
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
                                if phase.capture() {
                                    motion(event, w, cx);
                                }
                            });
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_title_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_title_drag))
            .children(
                [(false, false), (true, false), (false, true), (true, true)]
                    .into_iter()
                    .map(|(right, bottom)| {
                        div()
                            .absolute()
                            .size(ui(6.5))
                            .when(right, |d| d.right(ui(1.)))
                            .when(!right, |d| d.left(ui(1.)))
                            .when(bottom, |d| d.bottom(ui(1.)))
                            .when(!bottom, |d| d.top(ui(1.)))
                            .rounded(ui(1.))
                            .bg(rgb(0xffffff))
                            .border_1()
                            .border_color(rgb(p.blue))
                    }),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(s.x as f32))
                    .top(relative(s.y as f32))
                    .w(relative(s.width as f32))
                    .h(relative(s.height as f32))
                    .rounded(ui(4.))
                    .border_1()
                    .border_color(rgb(p.blue))
                    .child(div().absolute().inset_0().cursor_pointer().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, event: &MouseDownEvent, _, cx| {
                            if e.timeline.locked(Tab::Sticker) {
                                e.status = "贴图轨已锁定，请先解锁。".into();
                            } else {
                                e.inspector.moving = Some(MoveTitle::new(
                                    e.revision.clone(),
                                    i,
                                    e.position,
                                    &e.project.stickers[i],
                                    e.inspector.canvas.get().point(event.position),
                                ));
                            }
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .absolute()
                            .top(ui(-17.))
                            .left_0()
                            .px(ui(4.5))
                            .rounded(ui(3.))
                            .bg(rgb(p.blue))
                            .text_color(rgb(0xffffff))
                            .text_size(ui(8.))
                            .line_height(ui(13.))
                            .child("文字"),
                    ),
            )
            .child(toolbar)
            .into_any_element()
    }
}
