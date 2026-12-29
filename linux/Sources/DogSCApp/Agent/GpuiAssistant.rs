//! Inline assistant. Keep proposed edits inert until the user accepts the
//! locally computed changes against the exact project revision they saw.
use super::*;
#[path = "GpuiConversations.rs"]
mod conversations;
#[path = "AgentPreferences.rs"]
pub(crate) mod preferences;
use preferences::{Options, Shared, Target};
#[path = "SpeechEditReview.rs"]
mod speech_review;
use crate::mcp::plan::{self, client::Provider};
use conversations::Conversation;
use plan::local_plan;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Mode {
    #[default]
    Local,
    Copy,
    Codex,
    Claude,
}
impl Mode {
    fn provider(self) -> Option<Provider> {
        match self {
            Self::Claude => Some(Provider::Claude),
            Self::Codex => Some(Provider::Codex),
            _ => None,
        }
    }
    fn may_submit(self, text: &str, clicked: bool) -> bool {
        clicked || self.provider().is_none() || text.starts_with('{')
    }
    pub(crate) fn name(self) -> &'static str {
        self.provider().map_or(
            if self == Self::Copy {
                "复制请求"
            } else {
                "本机剪辑"
            },
            Provider::label,
        )
    }
}
struct Pending {
    revision: String,
    plan: plan::Preview,
}
struct Job {
    rx: mpsc::Receiver<ProjectResult<String>>,
    cancel: Arc<AtomicBool>,
    revision: String,
    at: f64,
    speech: bool,
    started: Instant,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst)
    }
}

#[derive(Default)]
pub(super) struct AssistantState {
    synced: Option<Options>,
    more: bool,
    mode: Mode,
    options: bool,
    actions: bool,
    captions: bool,
    clicks: bool,
    current: Conversation,
    threads: Vec<Conversation>,
    history_focus: Option<FocusHandle>,
    copied: Option<(usize, Instant)>,
    confirm_retry: Option<usize>,
    generation: u64,
    pending: Option<Pending>,
    applied: Option<String>,
    report: plan::OperationLog,
    visible_steps: usize,
    expanded: bool,
    job: Option<Job>,
    scroll: ScrollHandle,
}
impl Workspace {
    fn sync_assistant(&mut self, cx: &mut Context<Self>) {
        preferences::ensure(cx);
        let value = &cx.global::<Shared>().options;
        let a = &mut self.assistant;
        if a.synced.as_ref() != Some(value) || a.mode != value.mode {
            a.mode = value.mode;
            a.clicks = value.clicks;
            a.captions = value.captions;
            a.synced = Some(value.clone());
            a.confirm_retry = None;
        }
    }
    fn assistant_prefs(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Options)) {
        if let Err(e) = preferences::update(cx, edit) {
            self.status = e;
        }
        self.sync_assistant(cx);
    }
    fn assistant_settings(&mut self, cx: &mut Context<Self>) {
        self.assistant.more = false;
        self.assistant.options = false;
        self.assistant.actions = false;
        if let Err(e) =
            crate::workspace::settings::open(crate::workspace::settings::Section::Ai, cx)
        {
            self.status = e;
        }
    }
    fn review_response(
        &mut self,
        result: ProjectResult<String>,
        revision: String,
        at: f64,
        job: Option<&Job>,
    ) {
        if revision != self.revision {
            self.assistant
                .add(false, "工程已更新，请重新生成编辑计划。".into());
            return;
        }
        match result.and_then(|raw| plan::preview(&self.project, at, &raw)) {
            Ok(mut value) => {
                self.assistant.report = std::mem::take(&mut value.log);
                self.assistant.current.log = value.changes.clone();
                let mut summary = value
                    .changes
                    .lines()
                    .next()
                    .unwrap_or("编辑计划已就绪")
                    .to_owned();
                if let Some(job) = job {
                    let source = if job.speech {
                        "本地口播分析"
                    } else {
                        "计划生成"
                    };
                    summary.push_str(&format!(
                        "\n{source}用时 {} 秒。",
                        job.started.elapsed().as_secs()
                    ));
                } else if self.project.cues.is_empty()
                    && self
                        .assistant
                        .current
                        .messages
                        .last()
                        .is_some_and(|m| plan::wants_speech(&m.text))
                {
                    summary.push_str("\n暂无字幕，本轮未分析口播。");
                }
                self.assistant.add(false, summary);
                self.assistant.pending = Some(Pending {
                    revision,
                    plan: value,
                });
            }
            Err(e) => self.assistant.add(false, e),
        }
    }
    pub(super) fn poll_assistant(&mut self) {
        self.assistant.expire(&self.revision);
        if let Some(job) = &self.assistant.job {
            let result = match job.rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("助手已退出".into()),
            };
            let job = self.assistant.job.take().unwrap();
            self.review_response(result, job.revision.clone(), job.at, Some(&job))
        }
    }
    // Enter is local-only for model execution. A CLI request requires an
    // explicit click on Send or the provider-specific retry confirmation.
    pub(super) fn send_message(&mut self, cx: &mut Context<Self>) {
        self.submit_field(false, cx)
    }

    fn submit_field(&mut self, clicked: bool, cx: &mut Context<Self>) {
        let a = &self.assistant;
        let text = self.field.text.trim().to_owned();
        if a.job.is_some() || a.history_focus.is_some() || text.is_empty() {
            return;
        }
        if !a.mode.may_submit(&text, clicked) {
            self.status = format!("请点击发送按钮，将请求和时间线交给 {}。", a.mode.name());
            cx.notify();
            return;
        }
        self.field = Default::default();
        self.send_turn(text, cx)
    }

    fn send_turn(&mut self, text: String, cx: &mut Context<Self>) {
        let a = &mut self.assistant;
        a.clear_turn();
        a.current.log.clear();
        a.add(true, text.clone());
        let at = self.position;
        if a.mode == Mode::Local || text.starts_with('{') {
            self.review_response(
                local_plan(&self.project, at, &text),
                self.revision.clone(),
                at,
                None,
            );
        } else {
            let request = match plan::request(&self.project, at, &text, a.captions, a.clicks) {
                Ok(r) => r,
                Err(e) => {
                    a.add(false, e);
                    return;
                }
            };
            if let Some(provider) = a.mode.provider() {
                let selection = cx
                    .global::<Shared>()
                    .options
                    .selected(a.mode)
                    .cloned()
                    .unwrap_or_default();
                let (tx, rx) = mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                a.job = Some(Job {
                    rx,
                    cancel: cancel.clone(),
                    revision: self.revision.clone(),
                    at,
                    speech: false,
                    started: Instant::now(),
                });
                std::thread::spawn(move || {
                    let _ = tx.send(provider.generate_with(
                        &request,
                        &cancel,
                        &selection.model,
                        &selection.effort,
                    ));
                });
            } else {
                cx.write_to_clipboard(ClipboardItem::new_string(request));
                a.add(
                    false,
                    "已复制剪辑请求。将助手返回的 JSON 粘贴到下方，即可预览计划。".into(),
                );
            }
        }
        cx.notify();
    }
    fn accept_plan(&mut self) {
        let Some(pending) = self.assistant.pending.take() else {
            return;
        };
        if pending.revision != self.revision {
            self.assistant.add(false, "工程已更新，请重新预览。".into());
            return;
        }
        if self.edit(|p| {
            *p = pending.plan.project;
            Ok(())
        }) {
            self.seek(pending.plan.position);
            self.assistant.applied = Some(self.revision.clone());
            self.assistant.add(
                false,
                format!(
                    "已把剪辑写入当前时间线，成片约 {}。",
                    clock(self.project.duration())
                ),
            );
        } else {
            self.assistant.add(false, self.status.clone())
        }
    }
    fn undo_turn(&mut self, generation: u64) {
        if self.assistant.may_undo(&self.revision, generation) {
            let origin = self.assistant.report.origin;
            self.undo();
            if !self.assistant.may_undo(&self.revision, generation) {
                self.seek(origin);
                self.assistant.clear_turn();
                self.assistant.add(false, "已撤销本轮修改。".into());
            }
        }
    }
    pub(super) fn assistant_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.sync_assistant(cx);
        self.assistant.expire(&self.revision);
        let c = palette(self.dark);
        let small =
            |id: &'static str,
             name: &'static str,
             f: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
                div()
                    .id(id)
                    .size(ui(23.))
                    .rounded(ui(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgb(c.well)))
                    .child(glyph(name, 12., c.muted))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        f(s, w, cx);
                        cx.notify();
                    }))
            };
        let row = || div().flex().items_center().gap(ui(4.));
        let col = || div().flex().flex_col().gap(ui(9.));
        let card = || {
            col()
                .flex_none()
                .border_1()
                .border_color(rgb(c.line))
                .bg(rgb(c.panel))
                .rounded(ui(9.))
                .p(ui(9.))
        };
        let fill = || div().flex_1().min_w_0();
        let a = &self.assistant;
        let generation = a.generation;
        let mut messages = col()
            .id("ai-history")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&a.scroll)
            .px(ui(10.))
            .py(ui(6.));
        if a.current.messages.is_empty() {
            messages = messages
                .child(
                    row().child(glyph("dog-mark", 15., c.text)).child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("想怎么改这段视频？"),
                    ),
                )
                .child(
                    div()
                        .text_color(rgb(c.muted))
                        .flex_none()
                        .text_size(ui(10.))
                        .child(speech_review::context_labels(&self.project)),
                );
            for (i, label) in ["智能剪辑", "移除重复口误", "在播放头添加标记", "自动运镜"]
                .into_iter()
                .enumerate()
            {
                messages = messages.child(
                    row()
                        .id(("quick", i))
                        .flex_none()
                        .rounded(ui(8.))
                        .border_1()
                        .border_color(rgb(c.line))
                        .p(ui(8.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgb(c.wash)))
                        .child(glyph(
                            match i {
                                0 | 1 => "scissors",
                                2 => "bookmark",
                                _ => "fit-preview",
                            },
                            13.,
                            c.blue,
                        ))
                        .child(label)
                        .child(fill())
                        .child(glyph("chevron-right", 10., c.muted))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            let previous = s.assistant.mode;
                            s.assistant.mode = Mode::Local;
                            s.field = Default::default();
                            s.field.text = match i {
                                0 => "帮我智能剪辑这个项目。",
                                2 => "添加标记",
                                _ => label,
                            }
                            .into();
                            s.send_message(cx);
                            s.assistant.mode = previous;
                        })),
                );
            }
        }
        for (i, message) in a.current.messages.iter().enumerate() {
            let text = &message.text;
            let item = if message.user {
                row().justify_end().child(
                    div()
                        .max_w(ui((self.panel_width(window, false) - 50.).max(72.)))
                        .px(ui(9.))
                        .py(ui(6.))
                        .rounded(ui(9.))
                        .bg(rgb(c.wash))
                        .child(text.clone()),
                )
            } else {
                let copied = a.copied.is_some_and(|(j, time)| {
                    i == j && time.elapsed() < Duration::from_millis(1600)
                });
                let running = a.job.is_some();
                let confirm = a.confirm_retry == Some(i);
                let mut tools = row()
                    .flex_none()
                    .gap(ui(1.))
                    .h(ui(11.))
                    .line_height(ui(11.))
                    .text_size(ui(9.))
                    .text_color(rgb(c.muted));
                if !confirm {
                    tools = tools
                        .child(div().pr(ui(4.)).child(message.mode.name()))
                        .child(
                            div()
                                .id(("copy-response", i))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(ui(19.))
                                .h(ui(16.))
                                .rounded(ui(4.))
                                .cursor_pointer()
                                .hover(move |d| d.bg(rgb(c.well)))
                                .child(glyph(if copied { "check" } else { "paste" }, 11., c.muted))
                                .tooltip(controls::tooltip("复制", self.dark))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    let a = &mut s.assistant;
                                    if a.generation != generation {
                                        return;
                                    }
                                    if let Some(reply) =
                                        a.current.messages.get(i).filter(|m| !m.user)
                                    {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            reply.text.clone(),
                                        ));
                                        a.copied = Some((i, Instant::now()));
                                        cx.notify();
                                    }
                                })),
                        );
                }
                tools = tools.child(
                    div()
                        .id(("retry-response", i))
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(ui(16.))
                        .rounded(ui(4.))
                        .when(!confirm, |d| {
                            d.w(ui(19.)).child(glyph("refresh", 11., c.muted))
                        })
                        .when(confirm, |d| {
                            d.px(ui(4.))
                                .text_color(rgb(c.blue))
                                .child(format!("发送至 {} 重新回答", a.mode.name()))
                        })
                        .when(running, |d| d.opacity(0.4))
                        .when(!running, |d| {
                            d.cursor_pointer().hover(move |d| d.bg(rgb(c.well)))
                        })
                        .tooltip(controls::tooltip(
                            if confirm {
                                "发送原请求和当前时间线"
                            } else {
                                "重新回答"
                            },
                            self.dark,
                        ))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(prompt) = s.assistant.retry_request(i, generation) {
                                s.send_turn(prompt, cx);
                            }
                            cx.notify();
                        })),
                );
                if confirm {
                    tools = tools.child(
                        small("dismiss-retry", "close", |s, _, _| {
                            s.assistant.confirm_retry = None
                        })
                        .size(ui(16.)),
                    );
                } else if copied {
                    tools = tools.child(div().pl(ui(3.)).child("已复制"));
                }
                row()
                    .items_start()
                    .child(glyph("dog-mark", 14., c.text))
                    .child(
                        col()
                            .gap(ui(3.))
                            .flex_1()
                            .min_w_0()
                            .child(text.clone())
                            .child(tools),
                    )
            };
            messages = messages.child(item.flex_none());
        }
        if let Some(job) = &a.job {
            messages = messages.child(
                row()
                    .flex_none()
                    .text_size(ui(10.))
                    .text_color(rgb(c.blue))
                    .child(glyph(
                        if job.speech { "waveform" } else { "ai" },
                        13.,
                        c.blue,
                    ))
                    .child(div().flex_1().min_w_0().child(if job.speech {
                        format!("正在分析口播\n00:00–{}", clock(self.project.duration()))
                    } else {
                        "正在等待助手响应".into()
                    }))
                    .child(format!("{} 秒", job.started.elapsed().as_secs())),
            );
        }
        if self.project.cues.is_empty()
            && a.job.is_none()
            && a.applied.is_none()
            && (a.current.messages.is_empty()
                || a.current
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.user)
                    .is_some_and(|m| m.mode == Mode::Local && plan::wants_speech(&m.text)))
        {
            messages = messages.child(
                row()
                    .id("local-speech")
                    .flex_none()
                    .py(ui(6.))
                    .px(ui(8.))
                    .rounded(ui(6.))
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgb(c.wash)))
                    .child(glyph("waveform", 12., c.blue))
                    .child(
                        div()
                            .flex_1()
                            .text_size(ui(10.))
                            .child("选本地模型分析口播并剪辑…"),
                    )
                    .tooltip(controls::tooltip(
                        "使用 whisper.cpp 本地识别，字幕仅供分析，不写入工程",
                        self.dark,
                    ))
                    .on_click(cx.listener(|s, _, _, cx| s.analyze_speech(cx))),
            );
        }
        if !a.current.log.is_empty() {
            messages = messages.child(
                card()
                    .gap(ui(5.))
                    .child(
                        row()
                            .id("ai-log")
                            .cursor_pointer()
                            .child("操作记录")
                            .child(div().text_color(rgb(c.muted)).child(format!(
                                "{} 次",
                                a.current.log.lines().count().saturating_sub(1)
                            )))
                            .child(fill())
                            .child(glyph(
                                if a.expanded {
                                    "chevron-up"
                                } else {
                                    "chevron-down"
                                },
                                11.,
                                c.muted,
                            ))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.assistant.expanded = !s.assistant.expanded;
                                cx.notify()
                            })),
                    )
                    .when(a.expanded, |d| d.child(self.review_steps(cx))),
            );
        }
        let applied = a.may_undo(&self.revision, generation);
        if a.pending.is_some() || applied {
            messages = messages.child(
                card()
                    .child(
                        row()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(glyph(if applied { "check" } else { "ai" }, 12., c.blue))
                            .child(if applied {
                                "本轮修改已应用"
                            } else {
                                "本轮修改待确认"
                            }),
                    )
                    .child(self.review_summary())
                    .child(
                        row()
                            .child(
                                div()
                                    .id("apply-plan")
                                    .flex()
                                    .items_center()
                                    .gap(ui(4.))
                                    .when(applied, |d| {
                                        d.child(glyph(
                                            if self.playing { "pause" } else { "play" },
                                            10.,
                                            0xffffff,
                                        ))
                                    })
                                    .cursor_pointer()
                                    .bg(rgb(0x266ec8))
                                    .text_color(white())
                                    .px(ui(10.))
                                    .py(ui(3.))
                                    .rounded(ui(6.))
                                    .child(if applied {
                                        if self.playing {
                                            "暂停"
                                        } else {
                                            "预览"
                                        }
                                    } else {
                                        "应用计划"
                                    })
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if s.assistant.generation != generation {
                                            return;
                                        }
                                        if applied {
                                            s.play_review(generation)
                                        } else {
                                            s.accept_plan()
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("cancel-plan")
                                    .cursor_pointer()
                                    .text_color(rgb(c.muted))
                                    .px(ui(6.))
                                    .child(if applied { "撤销本轮" } else { "取消" })
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if s.assistant.generation != generation {
                                            return;
                                        }
                                        if applied {
                                            s.undo_turn(generation);
                                        } else {
                                            s.assistant.clear_turn();
                                        }
                                        cx.notify()
                                    })),
                            ),
                    ),
            );
        }
        let mut body = col()
            .relative()
            .size_full()
            .gap(ui(0.))
            .bg(rgb(c.panel))
            .text_size(ui(11.))
            .line_height(ui(17.))
            .child(
                row()
                    .flex_none()
                    .h(ui(37.))
                    .border_b_1()
                    .border_color(rgb(c.line))
                    .px(ui(9.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(ui(12.))
                            .child("助手"),
                    )
                    .child(fill())
                    .child(small("fold-ai", "panel-left", |s, _, _| s.left = false)),
            )
            .child(
                row()
                    .px(ui(10.))
                    .py(ui(4.))
                    .flex_none()
                    .child(
                        fill()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(a.current.title()),
                    )
                    .child(
                        small("thread-history", "clock", Self::open_history)
                            .tooltip(controls::tooltip("对话记录", self.dark)),
                    )
                    .child(
                        small("new-chat", "plus", |s, w, _| s.new_conversation(w))
                            .when(!a.can_start(), |d| d.opacity(0.4))
                            .tooltip(controls::tooltip("新对话", self.dark)),
                    )
                    .child(
                        small("more-ai", "more", |s, _, _| {
                            s.assistant.more = !s.assistant.more;
                            s.assistant.options = false;
                            s.assistant.actions = false
                        })
                        .tooltip(controls::tooltip("更多助手操作", self.dark)),
                    ),
            )
            .when(a.more, |d| {
                let mut menu = card().mx(ui(9.)).gap(ui(3.));
                for (i, (label, icon)) in [
                    ("复制 MCP 配置", "copy"),
                    ("复制接入说明", "paste"),
                    ("AI 助手设置", "settings"),
                ]
                .into_iter()
                .enumerate()
                {
                    menu = menu.child(
                        row()
                            .id(("assistant-more", i))
                            .rounded(ui(5.))
                            .px(ui(6.))
                            .py(ui(4.))
                            .cursor_pointer()
                            .hover(move |d| d.bg(rgb(c.well)))
                            .child(glyph(icon, 12., c.muted))
                            .child(label)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.assistant.more = false;
                                if i == 2 {
                                    s.assistant_settings(cx);
                                } else {
                                    let target = if i == 0 { Target::Other } else { Target::Help };
                                    match target.config(&s.project.root) {
                                        Ok(data) => {
                                            cx.write_to_clipboard(ClipboardItem::new_string(data));
                                            s.status = "已复制当前工程的 MCP 接入信息。".into();
                                        }
                                        Err(e) => s.status = e,
                                    }
                                }
                                cx.notify();
                            })),
                    );
                }
                d.child(menu)
            })
            .child(messages);
        if a.options {
            let mut options = card().mx(ui(9.)).gap(ui(3.));
            for (i, mode) in [Mode::Local, Mode::Copy, Mode::Codex, Mode::Claude]
                .into_iter()
                .enumerate()
            {
                let installed = cx.global::<Shared>().available(mode);
                options = options.child(
                    row()
                        .id(("ai-mode", i))
                        .cursor_pointer()
                        .rounded(ui(4.))
                        .px(ui(5.))
                        .py(ui(2.))
                        .hover(move |d| d.bg(rgb(c.well)))
                        .child(mode.name())
                        .child(fill())
                        .when(!installed, |d| d.child("未安装"))
                        .when(mode == a.mode, |d| d.child(glyph("check", 12., c.blue)))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if installed {
                                s.assistant_prefs(cx, |v| v.mode = mode);
                                s.assistant.confirm_retry = None;
                                s.assistant.options = false
                            }
                            cx.notify()
                        })),
                );
            }
            options = options.child(
                row()
                    .id("assistant-model-settings")
                    .cursor_pointer()
                    .gap(ui(5.))
                    .px(ui(4.))
                    .py(ui(3.))
                    .child(glyph("settings", 11., c.muted))
                    .child(div().flex_1().min_w_0().truncate().child(
                        if a.mode.provider().is_some() {
                            cx.global::<Shared>().selected_name(a.mode)
                        } else {
                            "AI 助手设置".into()
                        },
                    ))
                    .child(glyph("chevron-right", 10., c.muted))
                    .on_click(cx.listener(|s, _, _, cx| s.assistant_settings(cx))),
            );
            body = body.child(options);
        }
        if a.actions {
            let mut menu = card().mx(ui(9.));
            for (label, value) in [
                ("附字幕文字和时间", a.captions),
                ("附点击和自动焦点", a.clicks),
            ] {
                menu = menu.child(
                    row()
                        .id(label)
                        .cursor_pointer()
                        .child(label)
                        .child(fill())
                        .when(value, |d| d.child(glyph("check", 12., c.blue)))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.assistant_prefs(cx, |p| {
                                if label.starts_with("附字幕") {
                                    p.captions = !value
                                } else {
                                    p.clicks = !value
                                }
                            });
                            cx.notify()
                        })),
                );
            }
            body = body.child(menu);
        }
        let running = a.job.is_some();
        if !running && a.mode.provider().is_some() {
            let mut shared = String::from("请求、时间线");
            if a.captions {
                shared.push_str("、字幕")
            }
            if a.clicks {
                shared.push_str("、点击和自动焦点")
            }
            body = body.child(
                div()
                    .flex_none()
                    .mx(ui(11.))
                    .text_size(ui(10.))
                    .text_color(rgb(c.muted))
                    .child(format!("点击发送将{shared}交给 {}", a.mode.name())),
            );
        }
        body.child(
            card()
                .m(ui(9.))
                .shadow_sm()
                .gap(ui(8.))
                .p(ui(7.))
                .child(self.field_view(
                    if a.job.as_ref().is_some_and(|j| j.speech) {
                        "正在用本地模型分析口播…"
                    } else if running {
                        "正在生成剪辑计划…"
                    } else if a.current.messages.is_empty() {
                        "输入剪辑要求…"
                    } else {
                        "继续说…"
                    },
                    cx,
                ))
                .child(
                    row()
                        .child(small("ai-plus", "plus", |s, _, _| {
                            s.assistant.more = false;
                            s.assistant.actions = !s.assistant.actions;
                            s.assistant.options = false
                        }))
                        .child(fill())
                        .child(
                            row()
                                .id("ai-mode")
                                .cursor_pointer()
                                .child(div().size(ui(5.)).rounded_full().bg(rgb(c.blue)))
                                .child(
                                    div().max_w(ui(130.)).truncate().child(
                                        if cx
                                            .global::<Shared>()
                                            .options
                                            .selected(a.mode)
                                            .is_some_and(|m| !m.model.is_empty())
                                        {
                                            cx.global::<Shared>().selected_name(a.mode)
                                        } else {
                                            a.mode.name().into()
                                        },
                                    ),
                                )
                                .child(glyph("chevron-down", 9., c.muted))
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.assistant.more = false;
                                    s.assistant.options = !s.assistant.options;
                                    s.assistant.actions = false;
                                    cx.notify()
                                })),
                        )
                        .child(
                            row()
                                .id("ai-send")
                                .size(ui(23.))
                                .rounded_full()
                                .justify_center()
                                .bg(rgb(if self.field.text.trim().is_empty() {
                                    c.well
                                } else {
                                    c.wash
                                }))
                                .cursor_pointer()
                                .child(glyph(
                                    if running { "close" } else { "arrow-up" },
                                    13.,
                                    if self.field.text.trim().is_empty() {
                                        c.muted
                                    } else {
                                        c.blue
                                    },
                                ))
                                .on_click(cx.listener(|s, _, _, cx| {
                                    if s.assistant.job.is_some() {
                                        s.assistant.job = None;
                                        s.assistant
                                            .add(false, "已停止本轮分析，时间线未修改。".into());
                                        cx.notify()
                                    } else {
                                        s.submit_field(true, cx)
                                    }
                                })),
                        ),
                ),
        )
        .when_some(a.history_focus.as_ref(), |d, focus| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .track_focus(focus)
                    .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                        if event.keystroke.key == "escape" {
                            s.close_history(w);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    .on_mouse_down_out(cx.listener(|s, _, w, cx| {
                        s.close_history(w);
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, w, cx| {
                            s.close_history(w);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(self.conversation_menu(window, cx)),
            )
        })
        .into_any_element()
    }
}
