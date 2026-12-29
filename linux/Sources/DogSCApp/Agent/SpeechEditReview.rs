//! Keep live seek targets separate from archived, read-only transcript text.
use super::*;

pub(super) fn context_labels(p: &Project) -> String {
    let mut labels = vec![format!("时长 {}", clock(p.duration()))];
    for (count, name) in [
        (p.cues.len(), "条字幕"),
        (p.zooms.len() + p.screen_motions.len(), "处运镜"),
        (p.markers.len(), "处标记"),
        (inspector::library::project_assets(p).len(), "个素材"),
    ] {
        if count > 0 {
            labels.push(format!("{count} {name}"));
        }
    }
    if labels.len() < 4 {
        format!("{}\n先预览改动，再应用到时间线。", labels.join(" · "))
    } else {
        format!("{}\n{}", labels[..2].join(" · "), labels[2..].join(" · "))
    }
}

impl Workspace {
    pub(super) fn review_steps(&self, cx: &Context<Self>) -> Div {
        let a = &self.assistant;
        let c = palette(self.dark);
        let generation = a.generation;
        let applied = a.may_undo(&self.revision, generation);
        let active = applied
            || a.pending
                .as_ref()
                .is_some_and(|v| v.revision == self.revision);
        let mut list = div().flex().flex_col().gap(ui(3.)).flex_none();
        if !active {
            return list.child(a.current.log.lines().skip(1).collect::<Vec<_>>().join("\n"));
        }
        for (i, step) in a.report.steps.iter().enumerate().take(a.visible_steps) {
            let time = if applied { step.after } else { step.before };
            list =
                list.child(
                    div()
                        .id(("review-step", i))
                        .flex()
                        .items_center()
                        .gap(ui(5.))
                        .flex_none()
                        .border_t_1()
                        .border_color(rgb(c.line))
                        .py(ui(5.))
                        .px(ui(2.))
                        .cursor_pointer()
                        .hover(move |d| d.bg(rgb(c.well)))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .flex_1()
                                .child(div().text_color(rgb(c.muted)).text_size(ui(9.)).child(
                                    format!(
                                        "{} · {}",
                                        if applied { "成片" } else { "原片" },
                                        clock(time)
                                    ),
                                ))
                                .child(div().text_size(ui(10.)).child(step.detail.clone())),
                        )
                        .child(glyph("arrow-right", 11., c.muted))
                        .tooltip(controls::tooltip(
                            if applied {
                                "定位到成片"
                            } else {
                                "定位到剪辑前的画面"
                            },
                            self.dark,
                        ))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            let a = &s.assistant;
                            if a.generation == generation
                                && (if applied {
                                    a.may_undo(&s.revision, generation)
                                } else {
                                    a.pending.as_ref().is_some_and(|p| p.revision == s.revision)
                                })
                            {
                                s.playing = false;
                                s.seek(time);
                                cx.notify();
                            }
                        })),
                );
        }
        if a.report.steps.len() > a.visible_steps {
            list = list.child(
                div()
                    .id("more-review-steps")
                    .text_color(rgb(c.blue))
                    .cursor_pointer()
                    .child(format!(
                        "再显示 {} 项",
                        (a.report.steps.len() - a.visible_steps).min(12)
                    ))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.assistant.visible_steps += 12;
                        cx.notify();
                    })),
            );
        }
        list
    }

    pub(super) fn review_summary(&self) -> Div {
        let c = palette(self.dark);
        let mut rows = div().flex().flex_col().flex_none().gap(ui(3.));
        for (label, value) in &self.assistant.report.rows {
            rows = rows.child(
                div()
                    .flex()
                    .items_start()
                    .flex_none()
                    .gap(ui(6.))
                    .child(
                        div()
                            .w(ui(54.))
                            .flex_none()
                            .text_color(rgb(c.muted))
                            .child(*label),
                    )
                    .child(div().min_w_0().flex_1().child(value.clone())),
            );
        }
        rows
    }

    pub(super) fn play_review(&mut self, generation: u64) {
        if !self.assistant.may_undo(&self.revision, generation) {
            return;
        }
        if self.playing {
            self.toggle_play();
        } else if let Some(first) = self.assistant.report.first_output() {
            // Include the lead-in to a cut, including a cut at the very end.
            self.playing = true;
            self.seek((first - 0.5).max(0.));
        }
    }

    pub(super) fn analyze_speech(&mut self, cx: &mut Context<Self>) {
        if self.assistant.job.is_some() {
            return;
        }
        if glib::find_program_in_path("whisper-cli").is_none() {
            self.status = "本地口播分析需要 whisper.cpp 的 whisper-cli 和本地模型文件。".into();
            cx.notify();
            return;
        }
        let revision = self.revision.clone();
        let generation = self.assistant.generation;
        let ask = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 whisper.cpp 模型并分析口播".into()),
        });
        cx.spawn(async move |entity, cx| {
            let result = ask.await;
            let _ = entity.update(cx, |s, cx| {
                if s.assistant.generation != generation
                    || s.revision != revision
                    || s.assistant.job.is_some()
                {
                    s.status = "对话或工程已更新，请重新选择模型。".into();
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Ok(Some(files))) if !files.is_empty() => s.start_speech(files[0].clone()),
                    Ok(Ok(_)) => return,
                    _ => s.status = "无法打开本地模型文件选择器。".into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_speech(&mut self, model: PathBuf) {
        let mut draft = self.project.clone();
        let at = self.position;
        let a = &mut self.assistant;
        let prompt = a
            .current
            .messages
            .iter()
            .rev()
            .find(|m| m.user)
            .filter(|m| plan::wants_speech(&m.text) && m.mode == Mode::Local)
            .map_or_else(|| "帮我智能剪辑这个项目。".into(), |m| m.text.clone());
        a.clear_turn();
        a.current.log.clear();
        a.mode = Mode::Local;
        a.add(true, prompt.clone());
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        a.job = Some(Job {
            rx,
            cancel: cancel.clone(),
            revision: self.revision.clone(),
            at,
            speech: true,
            started: Instant::now(),
        });
        // Recognition runs on a clone. Keep the transcript private and do
        // not insert subtitles, change the project or call a model provider.
        std::thread::spawn(move || {
            let result = crate::transcribe::recognize(&mut draft, &model, "auto", &cancel)
                .and_then(|_| local_plan(&draft, at, &prompt));
            let _ = tx.send(result);
        });
    }
}
