//! Per-window preview for caption replacement, cleanup and acoustic alignment.
//! Worker tasks own only an immutable snapshot and never save the project.
use super::*;
use crate::transcribe::{self, Action, Proposal};
use std::sync::atomic::{AtomicBool, Ordering};

const STALE: &str = "工程已变化，请重新分析字幕。";
const LOCKED: &str = "请先解锁字幕轨道。";
const NO_WHISPER: &str = "本地转写需要 whisper.cpp 的 whisper-cli 和本机模型文件。";

struct Task {
    title: &'static str,
    cancel: Arc<AtomicBool>,
    started: Instant,
}

impl Drop for Task {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(crate) struct SubtitleReview {
    pub(super) menu: bool,
    task: Option<Task>,
    message: Option<String>,
    pending: Option<Review>,
}

struct Review {
    revision: String,
    proposal: Proposal,
    original_lines: bool,
    applied: bool,
    shown: usize,
    changes: Vec<(Option<usize>, Option<usize>)>,
}

impl Review {
    fn new(proposal: Proposal, revision: String) -> Self {
        let mut result = Self {
            proposal,
            revision,
            original_lines: false,
            applied: false,
            shown: 6,
            changes: Vec::new(),
        };
        result.update();
        result
    }

    fn cues(&self) -> &[Cue] {
        if self.original_lines {
            &self.proposal.raw
        } else {
            &self.proposal.cues
        }
    }

    fn update(&mut self) {
        let p = &self.proposal;
        self.shown = 6;
        self.changes = if p.replace || p.splits > 0 {
            (0..self.cues().len()).map(|i| (None, Some(i))).collect()
        } else if p.cues.len() == p.raw.len() {
            p.raw
                .iter()
                .zip(&p.cues)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(i, _)| (Some(i), Some(i)))
                .collect()
        } else {
            // Tidy can drop a filler-only cue. Compare by time so the next
            // surviving caption is not reported as an edit of that filler.
            let mut after = 0;
            let mut changes = Vec::new();
            for (i, old) in p.raw.iter().enumerate() {
                let new = p
                    .cues
                    .get(after)
                    .filter(|c| c.start == old.start && c.end == old.end);
                if new != Some(old) {
                    changes.push((Some(i), new.map(|_| after)));
                }
                if new.is_some() {
                    after += 1;
                }
            }
            changes
        };
    }

    fn current(&self, revision: &str) -> ProjectResult<()> {
        if self.revision != revision || self.applied {
            return Err(STALE.into());
        }
        Ok(())
    }
}

impl SubtitleReview {
    fn notice(&mut self, text: String) {
        *self = Self {
            message: Some(text),
            ..Default::default()
        };
    }

    fn finish(
        &mut self,
        cancel: &Arc<AtomicBool>,
        started: &str,
        revision: &str,
        result: ProjectResult<Proposal>,
    ) {
        if !self
            .task
            .as_ref()
            .is_some_and(|t| Arc::ptr_eq(&t.cancel, cancel))
        {
            return;
        }
        self.task = None;
        if started != revision {
            self.notice(STALE.into());
        } else {
            match result {
                Ok(proposal) => self.pending = Some(Review::new(proposal, revision.into())),
                Err(error) => self.notice(error),
            }
        }
    }
}

impl Workspace {
    fn select_subtitle_input(&mut self, model: bool, cx: &mut Context<Self>) {
        self.inspector.subtitle_review.menu = false;
        if self.timeline.locked(Tab::Subtitle) {
            self.inspector.subtitle_review.notice(LOCKED.into());
            return;
        }
        if model && glib::find_program_in_path("whisper-cli").is_none() {
            self.inspector.subtitle_review.notice(NO_WHISPER.into());
            return;
        }
        if self.playing {
            self.toggle_play();
        }
        let revision = self.revision.clone();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                if model {
                    "选择本地 whisper.cpp 模型"
                } else {
                    "导入 SRT 字幕"
                }
                .into(),
            ),
        });
        cx.spawn(async move |entity, cx| {
            let paths = picker.await;
            let _ = entity.update(cx, |e, cx| {
                let state = &mut e.inspector.subtitle_review;
                if state.task.is_some() {
                    return;
                }
                match paths {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        if e.revision != revision {
                            state.notice(STALE.into());
                        } else {
                            let path = paths[0].clone();
                            e.prepare_captions(
                                if model {
                                    Action::Recognize(path)
                                } else {
                                    Action::Import(path)
                                },
                                cx,
                            );
                        }
                    }
                    Ok(Ok(_)) => return,
                    _ => state.notice("未能打开文件选择器。".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn prepare_captions(&mut self, action: Action, cx: &mut Context<Self>) {
        let state = &mut self.inspector.subtitle_review;
        if state.task.is_some() {
            return;
        }
        if self.timeline.locked(Tab::Subtitle) {
            state.notice(LOCKED.into());
            return;
        }
        let revision = self.revision.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        *state = SubtitleReview {
            task: Some(Task {
                title: action.title(),
                cancel: cancel.clone(),
                started: Instant::now(),
            }),
            ..Default::default()
        };
        let source = self.project.clone();
        let stop = cancel.clone();
        let job = cx
            .background_executor()
            .spawn(async move { transcribe::prepare(source, action, &stop) });
        cx.spawn(async move |entity, cx| {
            let result = job.await;
            let _ = entity.update(cx, |s, cx| {
                s.inspector
                    .subtitle_review
                    .finish(&cancel, &revision, &s.revision, result);
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_captions(&mut self) {
        let mut state = std::mem::take(&mut self.inspector.subtitle_review);
        let Some(review) = state.pending.as_mut() else {
            return;
        };
        if let Err(message) = review.current(&self.revision) {
            self.inspector.subtitle_review.notice(message);
            return;
        }
        let selected = review.changes.iter().find_map(|(_, i)| *i).unwrap_or(0);
        let cues = review.cues();
        if cues == self.project.cues {
            self.inspector
                .subtitle_review
                .notice("字幕没有变化。".into());
            return;
        }
        if self.edit(|p| {
            p.cues = cues.to_vec();
            p.validate()
        }) {
            review.revision = self.revision.clone();
            review.applied = true;
            state.message = None;
            self.tab(Tab::Subtitle, Some(selected));
            self.seek(self.project.cues[selected].start);
        } else {
            state.message = Some(self.status.clone());
        }
        self.inspector.subtitle_review = state;
    }
}

impl Ui<'_, '_> {
    pub(super) fn subtitle_tools(&self, e: &Workspace) -> Option<Div> {
        let s = &self.state.subtitle_review;
        let mut content = column()
            .gap(ui(5.))
            .p(ui(7.))
            .rounded(ui(8.))
            .border_1()
            .border_color(rgb(self.p.line));
        if let Some(task) = &s.task {
            return Some(
                content.child(
                    row()
                        .gap(ui(5.))
                        .child(glyph("waveform", 12., self.p.blue))
                        .child(
                            text(format!(
                                "{}中 · {} 秒",
                                task.title,
                                task.started.elapsed().as_secs()
                            ))
                            .flex_1(),
                        )
                        .child(self.command("stop-subtitles", "取消", |e, _, _| {
                            e.inspector.subtitle_review = Default::default()
                        })),
                ),
            );
        }
        if s.menu {
            let empty = e.project.cues.is_empty();
            for (i, (label, icon, disabled, detail)) in [
                (
                    "用 AI 生成字幕…",
                    "sparkle",
                    false,
                    "选择本地 whisper.cpp 模型转写",
                ),
                (
                    "整理字幕",
                    "wand.and.stars",
                    empty,
                    "整理文字，保留字幕时间",
                ),
                (
                    "自动分行",
                    "subtitle",
                    empty,
                    "按语句分行，按字符比例估算分界",
                ),
                ("对齐语音", "waveform", empty, "微调字幕两端的短暂静音"),
                ("导入 SRT…", "import", false, "预览分行和时间后替换字幕"),
                ("导出 SRT…", "export", empty, "依照第二语言开关导出"),
            ]
            .into_iter()
            .enumerate()
            {
                if i == 4 {
                    content = content.child(self.line());
                }
                content = content.child(
                    self.button(("subtitle-menu", i), move |e, _, cx| {
                        if disabled {
                            return;
                        }
                        e.inspector.subtitle_review.menu = false;
                        match i {
                            0 => e.select_subtitle_input(true, cx),
                            1 => e.prepare_captions(Action::Tidy, cx),
                            2 => e.prepare_captions(Action::Split, cx),
                            3 => e.prepare_captions(Action::Align, cx),
                            4 => e.select_subtitle_input(false, cx),
                            _ => e.export_captions(cx),
                        }
                    })
                    .gap(ui(7.))
                    .px(ui(5.))
                    .h(ui(24.))
                    .justify_start()
                    .when(disabled, |b| b.opacity(0.45).cursor_default())
                    .child(glyph(icon, 12., self.p.muted))
                    .child(label)
                    .tooltip(controls::tooltip(detail, self.dark)),
                );
            }
            return Some(content);
        }
        if let Some(message) = &s.message {
            content = content.child(div().text_color(rgb(self.p.muted)).child(message.clone()));
        }
        let close = || {
            self.command("close-subtitle-review", "关闭", |e, _, _| {
                e.inspector.subtitle_review = Default::default()
            })
        };
        let Some(review) = &s.pending else {
            return s.message.is_some().then(|| content.child(close()));
        };
        if review.revision != e.revision {
            return (!review.applied).then(|| content.child(STALE).child(close()));
        }
        let p = &review.proposal;
        let cues = review.cues();
        content = content.child(
            row()
                .gap(ui(4.))
                .child(text(p.title).flex_1().font_weight(FontWeight::SEMIBOLD))
                .child(
                    text(if review.applied {
                        "已应用"
                    } else {
                        "待确认"
                    })
                    .text_color(rgb(self.p.blue)),
                ),
        );
        if p.replace {
            content = content.child(if review.applied {
                format!("已写入 {} 条字幕", cues.len())
            } else {
                format!("当前 {} 条，替换为 {} 条", e.project.cues.len(), cues.len())
            });
        } else if p.splits == 0 {
            content = content.child(format!(
                "校正 {} 条，共 {} 条",
                review.changes.len(),
                p.raw.len()
            ));
        }
        if !review.original_lines && p.splits > 0 {
            content = content.child(format!(
                "自动分行 {} → {} 条，新增分界按字数估时",
                p.raw.len(),
                cues.len()
            ));
        }
        if p.replace && p.splits > 0 && !review.applied {
            content = content.child(self.command(
                "split-captions",
                if review.original_lines {
                    "恢复自动分行"
                } else {
                    "保留原始分行"
                },
                |e, _, _| {
                    if let Some(r) = e.inspector.subtitle_review.pending.as_mut() {
                        r.original_lines = !r.original_lines;
                        r.update();
                    }
                },
            ));
        }
        if review.applied {
            content = content.child(row().child("Ctrl+Z 撤销").child(gap()).child(close()));
        } else {
            content = content.child(
                row()
                    .gap(ui(5.))
                    .child(
                        row()
                            .id("accept-subtitles")
                            .flex_1()
                            .h(ui(21.))
                            .justify_center()
                            .rounded(ui(6.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(ui(9.5))
                            .cursor_pointer()
                            .bg(rgb(0x266ec8))
                            .hover(|s| s.bg(rgb(0x1e5faf)))
                            .text_color(white())
                            .child("应用字幕")
                            .on_click(self.cx.listener(|e, _, _, cx| {
                                cx.stop_propagation();
                                e.apply_captions();
                                cx.notify();
                            })),
                    )
                    .child(self.command("reject-subtitles", "取消", |e, _, _| {
                        e.inspector.subtitle_review = Default::default()
                    })),
            );
        }
        for (i, &(before, after)) in review.changes.iter().enumerate().take(review.shown) {
            let old = before.map(|j| &p.raw[j]);
            let new = after.map(|j| &cues[j]);
            let Some(cue) = new.or(old) else {
                continue;
            };
            let time = cue.start;
            let span = |c: &Cue| format!("{}–{}", clock(c.start), clock(c.end));
            let mut detail = column().gap(ui(2.)).flex_1().min_w_0().text_size(ui(9.));
            if let Some(old) = old {
                if old.text != cue.text || new.is_none() {
                    detail = detail.child(
                        text(format!("原文  {}", split_words(old).0)).text_color(rgb(self.p.muted)),
                    );
                } else {
                    detail = detail
                        .child(text(format!("原  {}", span(old))).text_color(rgb(self.p.muted)));
                }
            }
            if let Some(new) = new {
                detail = detail
                    .child(text(span(new)).text_color(rgb(self.p.blue)))
                    .child(text(split_words(new).0.to_owned()).text_size(ui(10.)));
                if !split_words(new).1.is_empty() {
                    detail = detail
                        .child(text(split_words(new).1.to_owned()).text_color(rgb(self.p.muted)));
                }
            } else {
                detail = detail.child(text("移除空白或语气词").text_color(rgb(self.p.blue)));
            }
            let selected = if review.applied { after } else { before };
            let hover = cue.text.clone();
            content = content.child(self.line()).child(
                self.button(("caption-correction", i), move |e, _, _| {
                    e.playing = false;
                    e.selected = selected;
                    e.seek(time);
                })
                .h_auto()
                .py(ui(4.))
                .px(ui(3.))
                .gap(ui(4.))
                .child(detail)
                .child(glyph("arrow-right", 11., self.p.muted))
                .tooltip(controls::tooltip(&hover, self.dark)),
            );
        }
        if review.changes.len() > review.shown {
            content = content.child(self.command("more-corrections", "查看更多", |e, _, _| {
                if let Some(r) = e.inspector.subtitle_review.pending.as_mut() {
                    r.shown += 8;
                }
            }));
        }
        Some(content)
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/EditorSubtitleReviewTests.rs"]
mod tests;
