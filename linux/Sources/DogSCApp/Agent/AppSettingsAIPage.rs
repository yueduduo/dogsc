use super::*;
use crate::workspace::assistant::{
    preferences::{self, Options, Selection, Shared, Target},
    Mode,
};

#[derive(Default)]
pub(super) struct State {
    provider_menu: bool,
    model_menu: bool,
    project: Option<PathBuf>,
}

// The three geometric marks use the original AgentProviderLogo proportions.
// Draw them at the window's scale so they stay sharp on HiDPI displays.
fn provider_logo(title: &'static str, ink: u32, bg: u32) -> Div {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_3, PI};
    let artwork = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let point_at = |x: f32, y: f32| {
                bounds.origin + point(bounds.size.width * x, bounds.size.height * y)
            };
            let polar = |a: f32, d: f32, w: f32| {
                point_at(
                    0.5 + a.cos() * d - a.sin() * w,
                    0.5 + a.sin() * d + a.cos() * w,
                )
            };
            let path = match title {
                "Codex" => {
                    let mut p = PathBuilder::stroke(px(28. * 0.052));
                    let r = 0.44;
                    let inner = r * 0.42;
                    let tangent = r * 0.52 * 0.38;
                    p.move_to(polar(-FRAC_PI_2, inner, 0.));
                    for i in 0..6 {
                        let a = i as f32 * FRAC_PI_3 - FRAC_PI_2;
                        let next = a + FRAC_PI_3;
                        p.cubic_bezier_to(
                            polar(next, inner, 0.),
                            polar(a, r, tangent),
                            polar(next, r, -tangent),
                        );
                    }
                    p.close();
                    p
                }
                "Claude Code" => {
                    let mut p = PathBuilder::fill();
                    for i in 0..10 {
                        let a = i as f32 * PI / 5. - FRAC_PI_2;
                        let tip = polar(a, 0.49 * if i % 2 == 0 { 1. } else { 0.82 }, 0.);
                        if i == 0 {
                            p.move_to(tip)
                        } else {
                            p.line_to(tip)
                        }
                        p.line_to(polar(a + PI / 10., 0.49 * 0.24, 0.));
                    }
                    p.close();
                    p
                }
                _ => {
                    let mut p = PathBuilder::stroke(px(28. * 0.062));
                    p.move_to(point_at(0.14, 0.86));
                    p.curve_to(point_at(0.50, 0.12), point_at(0.34, 0.30));
                    p.curve_to(point_at(0.86, 0.86), point_at(0.66, 0.30));
                    p.move_to(point_at(0.24, 0.66));
                    p.curve_to(point_at(0.76, 0.66), point_at(0.50, 0.52));
                    p
                }
            };
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(ink));
            }
        },
    )
    .size(px(28. * 0.56));
    div()
        .size(px(28.))
        .flex_none()
        .rounded(px(7.))
        .bg(rgb(bg))
        .flex()
        .items_center()
        .justify_center()
        .child(artwork)
}

impl SettingsView {
    fn ai_group(&self, label: &str, link: bool) -> Div {
        let c = palette(self.dark);
        let icon = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let pt = |x: f32, y: f32| {
                    bounds.origin
                        + point(
                            bounds.size.width * (x / 20.),
                            bounds.size.height * (y / 20.),
                        )
                };
                let mut p = PathBuilder::stroke(px(1.3));
                if link {
                    p.move_to(pt(8.5, 11.5));
                    p.line_to(pt(11.5, 8.5));
                    for (x, y, a) in [(13., 7., -130.), (7., 13., 50.)] {
                        p.move_to(if x > 10. { pt(9.5, 6.) } else { pt(10.5, 14.) });
                        for d in 0..=17 {
                            let angle = (a + 10. * d as f32).to_radians();
                            p.line_to(pt(x + 3.2 * angle.cos(), y + 3.2 * angle.sin()));
                        }
                        if x > 10. {
                            p.line_to(pt(14., 10.5))
                        } else {
                            p.line_to(pt(6., 9.5))
                        }
                    }
                } else {
                    p.move_to(pt(6.5, 6.));
                    p.line_to(pt(3., 10.));
                    p.line_to(pt(6.5, 14.));
                    p.move_to(pt(13.5, 6.));
                    p.line_to(pt(17., 10.));
                    p.line_to(pt(13.5, 14.));
                    p.move_to(pt(11.5, 4.5));
                    p.line_to(pt(8.5, 15.5));
                }
                if let Ok(path) = p.build() {
                    window.paint_path(path, rgb(c.text));
                }
            },
        )
        .size(px(17.));
        self.group("")
            .w(Length::Auto)
            .pt(px(14.))
            .border_t_1()
            .border_color(rgb(c.line))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(7.))
                    .mb(px(5.))
                    .h(px(24.))
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon)
                    .child(localized(label)),
            )
    }

    pub(super) fn init_ai(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.ai = State::default();
        preferences::ensure(cx);
    }

    fn ai_save(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Options)) {
        self.ai.model_menu = false;
        self.ai.provider_menu = false;
        if let Err(error) = preferences::update(cx, edit) {
            self.status = error;
        }
        cx.notify();
    }

    fn ai_menu_button(
        &self,
        id: &'static str,
        label: &str,
        provider: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let c = palette(self.dark);
        div()
            .id(id)
            .h(px(30.))
            .rounded(px(7.))
            .px(px(10.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(7.))
            .cursor_pointer()
            .bg(rgb(c.well))
            .hover(move |d| d.bg(rgb(c.wash)))
            .child(div().max_w(px(228.)).truncate().child(localized(label)))
            .child(glyph("chevron-down", 9., c.muted))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.ai.provider_menu = provider && !s.ai.provider_menu;
                s.ai.model_menu = !provider && !s.ai.model_menu;
                cx.notify();
            }))
            .into_any_element()
    }

    fn ai_pick_project(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择允许 MCP 编辑的 .dogscproject 工程".into()),
        });
        cx.spawn(async move |entity, cx| {
            let result = picker.await;
            let _ = entity.update(cx, |s, cx| {
                match result {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        let path = &paths[0];
                        if path.join("project.json").is_file() {
                            s.ai.project = Some(path.clone());
                        } else {
                            s.status = "请选择含 project.json 的工程目录。".into();
                        }
                    }
                    Ok(Ok(_)) => return,
                    _ => s.status = "无法打开文件选择器。".into(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn ai_project(&self) -> Option<&Path> {
        self.ai
            .project
            .as_deref()
            .or(self.current_package.as_deref())
    }
    fn ai_copy(&mut self, target: Target, cx: &mut Context<Self>) {
        let Some(path) = self.ai_project() else {
            self.status = "请先选择要配置的工程。".into();
            self.ai_pick_project(cx);
            return;
        };
        match target.config(path) {
            Ok(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.status = if target == Target::Help {
                    "已复制接入说明"
                } else {
                    "已复制此工程的 MCP 配置"
                }
                .into();
            }
            Err(error) => self.status = error,
        }
    }

    fn ai_modes(&self, cx: &Context<Self>, shared: &Shared) -> Div {
        let mut list = div().flex().flex_col().flex_none().gap(px(2.));
        let c = palette(self.dark);
        for (i, mode) in [Mode::Local, Mode::Copy, Mode::Codex, Mode::Claude]
            .into_iter()
            .enumerate()
        {
            let installed = shared.available(mode);
            list = list.child(
                div()
                    .id(("ai-provider", i))
                    .h(px(30.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(9.))
                    .rounded(px(6.))
                    .when(installed, |v| {
                        v.cursor_pointer().hover(move |h| h.bg(rgb(c.well)))
                    })
                    .when(!installed, |v| v.opacity(0.55))
                    .child(div().flex_1().child(mode.name()))
                    .when(!installed, |v| v.child("未安装"))
                    .when(mode == shared.options.mode, |v| {
                        v.child(glyph("check", 12., c.blue))
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if installed {
                            s.ai_save(cx, |v| v.mode = mode);
                        }
                    })),
            );
        }
        list
    }

    fn ai_models(&self, mode: Mode, cx: &Context<Self>, shared: &Shared) -> Div {
        let mut list = div()
            .id("ai-model-list")
            .flex()
            .flex_col()
            .flex_none()
            .max_h(px(188.))
            .overflow_y_scroll();
        let c = palette(self.dark);
        let current = shared.options.selected(mode).cloned().unwrap_or_default();
        let models = std::iter::once(("默认模型", Selection::default())).chain(
            shared
                .catalog(mode)
                .iter()
                .map(|m| (m.name.as_str(), m.selected.clone())),
        );
        for (i, (name, sel)) in models.enumerate() {
            list = list.child(
                div()
                    .id(("ai-model-row", i))
                    .h(px(29.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgb(c.well)))
                    .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                    .when(sel.model == current.model, |v| {
                        v.child(glyph("check", 12., c.blue))
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.ai_save(cx, |v| v.set_model(mode, sel.clone()))
                    })),
            );
        }
        let custom = current.model;
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(4.))
            .child(list)
            .child(
                self.action_link("custom-model", "指定模型 ID…", cx, move |s, w, cx| {
                    s.prompt(
                        "模型 ID，留空使用默认模型",
                        &custom,
                        w,
                        cx,
                        move |s, model, _, cx| {
                            let id = model.trim();
                            if !id.is_empty() && !preferences::valid_model(id) {
                                s.status = "模型 ID 含无效字符。".into();
                                return;
                            }
                            let choice = cx
                                .global::<Shared>()
                                .catalog(mode)
                                .iter()
                                .find(|m| m.selected.model == id)
                                .map(|m| m.selected.clone())
                                .unwrap_or_else(|| Selection {
                                    model: id.into(),
                                    effort: String::new(),
                                });
                            s.ai_save(cx, |p| p.set_model(mode, choice));
                        },
                    );
                }),
            )
    }

    pub(super) fn ai_page(&self, cx: &Context<Self>) -> Div {
        let Some(shared) = cx.try_global::<Shared>() else {
            return div();
        };
        let c = palette(self.dark);
        let mode = shared.options.mode;
        let mut main = self.group("").w(Length::Auto).child(self.row(
            "默认 AI",
            "对话里也可以随时切换",
            self.ai_menu_button("preferred-ai", mode.name(), true, cx),
        ));
        if self.ai.provider_menu {
            main = main.child(self.ai_modes(cx, shared));
        }
        if let Some(selected) = shared.options.selected(mode) {
            let title = shared.selected_name(mode);
            main = main.child(self.row(
                "模型",
                "",
                self.ai_menu_button("preferred-model", &title, false, cx),
            ));
            if self.ai.model_menu {
                main = main.child(self.ai_models(mode, cx, shared));
            }
            if let Some(model) = shared
                .catalog(mode)
                .iter()
                .find(|m| m.selected.model == selected.model && !m.levels.is_empty())
            {
                let levels = model.levels.clone();
                let values = levels
                    .iter()
                    .map(|s| preferences::effort_title(s))
                    .collect::<Vec<_>>();
                let index = levels
                    .iter()
                    .position(|s| s == &selected.effort)
                    .or_else(|| levels.iter().position(|s| s == &model.selected.effort))
                    .unwrap_or(0);
                let choices = self.choices(
                    "reasoning-effort",
                    &values,
                    index,
                    cx,
                    move |s, i, _, cx| {
                        let shared = cx.global::<Shared>();
                        if let Some(model) = shared.catalog(mode).iter().find(|m| {
                            Some(&m.selected.model)
                                == shared.options.selected(mode).map(|v| &v.model)
                        }) {
                            if let Some(value) = model.levels.get(i) {
                                let choice = Selection {
                                    model: model.selected.model.clone(),
                                    effort: value.clone(),
                                };
                                s.ai_save(cx, |v| v.set_model(mode, choice));
                            }
                        }
                    },
                );
                main = main
                    .child(self.row("思考强度", "越高越慢、越仔细", div()))
                    .child(div().flex().justify_end().flex_none().child(choices));
            }
        }
        let mut agents = self.ai_group("本机助手", false);
        for cli in &shared.clients {
            let current = mode.name() == cli.title;
            let installed = cli.path.is_some();
            let status = if !installed {
                "未安装"
            } else if cli.title == "Antigravity CLI" {
                "仅 MCP"
            } else if current {
                "当前使用"
            } else {
                "已检测"
            };
            let detail = match (&cli.version, &cli.note) {
                (Some(version), Some(note)) => format!("v{version} · {note}"),
                (Some(version), None) => format!("v{version}"),
                (None, Some(note)) => note.clone(),
                (None, None) if installed => "已找到本地程序".into(),
                (None, None) => "未在 PATH 或 VS Code 扩展中找到".into(),
            };
            let badge = div()
                .flex()
                .items_center()
                .flex_none()
                .gap(px(4.))
                .rounded_full()
                .py(px(4.))
                .px(px(10.))
                .text_size(px(12.))
                .bg(rgb(if installed { c.wash } else { c.well }))
                .text_color(rgb(if installed { c.blue } else { c.muted }))
                .when(installed, |v| v.child(glyph("check", 10., c.blue)))
                .child(status);
            agents = agents.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .flex_none()
                    .child(provider_logo(cli.title, c.text, c.well))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(self.row(cli.title, &detail, badge)),
                    ),
            );
        }
        agents = agents.child(self.row(
            "本机版本",
            "仅检查本地程序和模型缓存",
            self.button("refresh-ai", "重新检测", cx, |s, _, cx| {
                cx.set_global(Shared::discover());
                cx.refresh_windows();
                s.status = "已刷新本机助手，未查询账号。".into();
            }),
        ));
        let project = self
            .ai_project()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("未选择工程");
        let mut integrations = self.ai_group("从其他应用编辑 DogSC", true).child(self.row(
            "目标工程",
            project,
            self.button("mcp-project", "选择工程…", cx, |s, _, cx| {
                s.ai_pick_project(cx)
            }),
        ));
        for (id, target, title) in [
            ("mcp-claude", Target::Claude, "Claude Code"),
            ("mcp-codex", Target::Codex, "Codex"),
            ("mcp-agy", Target::Antigravity, "Antigravity CLI"),
            ("mcp-opencode", Target::OpenCode, "OpenCode"),
        ] {
            integrations = integrations.child(self.row(
                title,
                if target == Target::Codex {
                    "config.toml"
                } else {
                    "JSON 配置"
                },
                self.button(id, "复制配置", cx, move |s, _, cx| {
                    s.ai_copy(target, cx)
                }),
            ));
        }
        integrations = integrations
            .child(
                self.row(
                    "其他 MCP 客户端",
                    "",
                    div()
                        .flex()
                        .gap(px(6.))
                        .child(self.action_link(
                            "mcp-generic",
                            "复制 MCP 配置",
                            cx,
                            |s, _, cx| s.ai_copy(Target::Other, cx),
                        ))
                        .child(self.button("mcp-help", "复制接入说明", cx, |s, _, cx| {
                            s.ai_copy(Target::Help, cx)
                        })),
                ),
            )
            .child(
                self.note(
                    "仅将配置交给可信客户端。MCP 可读取字幕、点击和时间线，直接修改指定工程。",
                ),
            );
        let captions = self.toggle("share-captions", shared.options.captions, cx, |s, _, cx| {
            s.ai_save(cx, |v| v.captions = !v.captions)
        });
        let clicks = self.toggle("share-clicks", shared.options.clicks, cx, |s, _, cx| {
            s.ai_save(cx, |v| v.clicks = !v.clicks)
        });
        let note = "仅影响复制请求及发送到外部助手的内容。点击发送后才会调用助手，默认只附时间线结构，不附原始素材。";
        let privacy = self
            .group("请求隐私")
            .w(Length::Auto)
            .child(self.row("附字幕文字和时间", "", captions))
            .child(self.row("附点击和自动焦点", "", clicks))
            .child(self.note(note));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .child(main)
            .child(agents)
            .child(integrations)
            .child(privacy)
    }
}
