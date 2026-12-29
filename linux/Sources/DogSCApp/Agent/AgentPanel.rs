//! Ctrl+K. The GTK dialog owns the proposed change until explicit confirmation.
use super::{clock, label, Editor, Handle, Horizontal, Response};
use crate::{
    mcp::plan::{self, client::Provider, Preview},
    project::{Project, Result},
};
use gtk::prelude::*;
use serde_json::json;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

const PREVIEW: Response = Response::Other(1);
const GENERATE: Response = Response::Other(2);
const RETAKES: Response = Response::Other(3);
const ZOOM: Response = Response::Other(4);
const TRIM: Response = Response::Other(5);

fn button(dialog: &gtk::Dialog, title: &str, action: Response) -> gtk::Button {
    let b = gtk::Button::with_label(title);
    let weak = dialog.downgrade();
    b.connect_clicked(move |_| {
        if let Some(d) = weak.upgrade() {
            d.response(action);
        }
    });
    b
}

fn text_area(parent: &gtk::Box, editable: bool, height: i32) -> gtk::TextBuffer {
    let view = gtk::TextView::new();
    view.set_editable(editable);
    view.set_cursor_visible(editable);
    view.set_monospace(editable);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_left_margin(8);
    view.set_top_margin(6);
    view.set_bottom_margin(6);
    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_shadow_type(gtk::ShadowType::In);
    scroll.set_min_content_height(height);
    scroll.add(&view);
    parent.pack_start(&scroll, true, true, 0);
    view.buffer().unwrap()
}

struct Summary(gtk::TextBuffer);
impl Summary {
    fn set_text(&self, key: &str) {
        self.0.set_text(&crate::localization::text(key));
    }
}

struct Assistant {
    editor: Handle,
    original: Rc<Project>,
    time: f64,
    area: gtk::Box,
    prompt: gtk::Entry,
    captions: gtk::CheckButton,
    clicks: gtk::CheckButton,
    provider: gtk::ComboBoxText,
    code: gtk::TextBuffer,
    summary: Summary,
    ready: RefCell<Option<Preview>>,
    cancel: Arc<AtomicBool>,
}

impl Editor {
    /// Live MCP edits participate in the editor's own undo/redo stack. Never
    /// let an MCP connection undo another client's change or a manual edit.
    pub(super) fn enable_mcp(&self, window: &gtk::Window) {
        use crate::mcp::{operation, server, Operation};
        let handle = self.handle.clone();
        let mut current = Rc::downgrade(&self.project);
        let mut revision = uuid::Uuid::new_v4().to_string();
        let mut last_edit = None;
        let listener = server::listen(&self.project.root, move |client, params| {
            let handle = handle.upgrade().ok_or("剪辑台已关闭")?;
            let mut editor = handle
                .try_borrow_mut()
                .map_err(|_| "剪辑台正忙，请稍后重试")?;
            if !current.ptr_eq(&Rc::downgrade(&editor.project)) {
                current = Rc::downgrade(&editor.project);
                revision = uuid::Uuid::new_v4().to_string();
                last_edit = None;
            }
            let mut details = json!({});
            match operation(&editor.project, &revision, params)? {
                Operation::Read(mut result) => {
                    if let Some(info) = result.as_object_mut() {
                        info.insert("playhead".into(), json!(editor.position));
                        info.insert("live".into(), json!(true));
                    }
                    return Ok(result);
                }
                _ if editor.job.is_some()
                    || editor.timeline_drag.is_some()
                    || editor.camera_drag.is_some() =>
                {
                    return Err("剪辑台正忙，请稍后重试".into());
                }
                Operation::Replace(draft, result) => {
                    details = result;
                    editor.check_tracks(&draft)?;
                    let at = editor.position.min(draft.duration());
                    editor.pause();
                    editor.commit(*draft, at);
                    last_edit = Some(client);
                }
                Operation::Undo => {
                    if last_edit != Some(client) || editor.back.is_empty() {
                        return Err("最近一次修改不属于本会话，无法撤销".into());
                    }
                    editor.check_tracks(&editor.back.back().unwrap().0)?;
                    editor.pause();
                    editor.undo();
                    last_edit = None;
                }
            }
            editor.note("已应用 MCP 修改 · Ctrl+Z 撤销 · Ctrl+S 保存");
            revision = uuid::Uuid::new_v4().to_string();
            current = Rc::downgrade(&editor.project);
            details["ok"] = json!(true);
            details["revision"] = json!(revision);
            details["outputDuration"] = json!(editor.project.duration());
            details["live"] = json!(true);
            details["saved"] = json!(!editor.dirty());
            Ok(details)
        });
        match listener {
            Ok(listener) => {
                let listener = RefCell::new(Some(listener));
                window.connect_destroy(move |_| {
                    listener.take();
                });
            }
            Err(e) => self.note(&format!("实时 MCP 不可用 · {e}")),
        }
    }

    pub(super) fn assist(&mut self) {
        if self.job.is_some() {
            return;
        }
        self.pause();
        let dialog = gtk::Dialog::with_buttons(
            Some("DogSC · AI 剪辑"),
            self.window.upgrade().as_ref(),
            gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
            &[
                ("取消", Response::Cancel),
                ("预览计划", PREVIEW),
                ("应用计划", Response::Apply),
            ],
        );
        dialog.set_default_size(690, 560);
        dialog.set_response_sensitive(Response::Apply, false);
        let area = gtk::Box::new(gtk::Orientation::Vertical, 9);
        dialog.content_area().pack_start(&area, true, true, 0);
        area.set_margin(15);
        area.add(&label("剪辑要求"));
        let prompt = gtk::Entry::new();
        prompt.set_placeholder_text(Some("例如，移除口误和重复片段，给演示操作加自动缩放"));
        area.add(&prompt);
        let row = gtk::Box::new(Horizontal, 10);
        let provider = gtk::ComboBoxText::new();
        provider.append_text("手动 · Antigravity 等");
        let send = button(&dialog, "复制请求", GENERATE);
        for p in [Provider::Codex, Provider::Claude] {
            let suffix = if p.executable().is_none() {
                "（未安装）"
            } else {
                ""
            };
            provider.append_text(&format!("{}{suffix}", p.label()));
        }
        let captions = gtk::CheckButton::with_label("附字幕文字和时间");
        let clicks = gtk::CheckButton::with_label("附点击和自动焦点");
        row.add(&provider);
        row.add(&captions);
        row.add(&clicks);
        row.pack_end(&send, false, false, 0);
        area.add(&row);
        let notice = label("");
        notice.set_ellipsize(gtk::pango::EllipsizeMode::None);
        notice.set_line_wrap(true);
        notice.set_max_width_chars(73);
        area.add(&notice);
        provider.connect_changed(move |list| {
            if let Some(p) = selected(list) {
                let exe = p.executable();
                send.set_label(&format!("发送给 {}", p.label()));
                send.set_sensitive(exe.is_some());
                send.set_tooltip_text(exe.as_ref().and_then(|p| p.to_str()));
                notice.set_text("发送后，所选客户端可能将要求、时间线和勾选的数据交给在线服务。DogSC 不附带素材文件或路径。返回的计划需确认后才应用。");
            } else {
                send.set_label("复制请求");
                send.set_sensitive(true);
                send.set_tooltip_text(None);
                notice.set_text("可将要求、时间线和勾选的数据复制到剪贴板，自行提交给 Antigravity 等助手。把返回的 JSON 粘贴到下方预览。");
            }
        });
        provider.set_active(Some(0));
        area.add(&gtk::Separator::new(Horizontal));
        let local = gtk::Box::new(Horizontal, 8);
        local.pack_start(&label("离线生成计划"), true, true, 0);
        let trim = button(
            &dialog,
            &format!("剪掉 {} 之前", clock(self.position)),
            TRIM,
        );
        trim.set_sensitive(self.position > 0. && self.position < self.project.duration());
        local.add(&trim);
        let retakes = button(&dialog, "移除口误", RETAKES);
        retakes.set_tooltip_text(Some("根据字幕建议剪掉独立的语气词与相邻重复句的前一次录制"));
        local.add(&retakes);
        local.add(&button(&dialog, "自动缩放", ZOOM));
        area.add(&local);
        area.add(&label("编辑计划 · 可粘贴 JSON 或修改后再预览"));
        let code = text_area(&area, true, 105);
        code.set_text(&format!(
            r#"{{"edits":[{{"name":"marker_add","arguments":{{"start":{},"name":"复核"}}}}]}}"#,
            self.position
        ));
        area.add(&label("变更预览 · 应用后可按 Ctrl+Z 整体撤销"));
        let summary = Summary(text_area(&area, false, 82));
        summary.set_text("当前是示例计划。点击预览即可检查变更，取消将保留原工程。");

        let state = Rc::new(Assistant {
            editor: self.handle.clone(),
            original: self.project.clone(),
            time: self.position,
            area,
            prompt,
            captions,
            clicks,
            provider,
            code,
            summary,
            ready: RefCell::new(None),
            cancel: Arc::new(AtomicBool::new(false)),
        });
        let (weak, win) = (Rc::downgrade(&state), dialog.downgrade());
        state.code.connect_changed(move |_| {
            if let (Some(s), Some(d)) = (weak.upgrade(), win.upgrade()) {
                s.invalidate(&d);
                s.summary.set_text("计划已更改，请重新预览。");
            }
        });
        let cancel = state.cancel.clone();
        dialog.connect_destroy(move |_| cancel.store(true, Ordering::Relaxed));
        dialog.connect_response(move |d, response| match response {
            PREVIEW | GENERATE | ZOOM | TRIM | RETAKES => state.start(d, response),
            Response::Apply => state.apply(d),
            Response::DeleteEvent => state.cancel.store(true, Ordering::Relaxed),
            _ => d.close(),
        });
        dialog.show_all();
    }
}

fn selected(list: &gtk::ComboBoxText) -> Option<Provider> {
    match list.active() {
        Some(1) => Some(Provider::Codex),
        Some(2) => Some(Provider::Claude),
        _ => None,
    }
}

enum Update {
    Copy(String),
    Proposed(String, Result<Box<Preview>>),
}

impl Assistant {
    fn invalidate(&self, dialog: &gtk::Dialog) {
        self.ready.take();
        dialog.set_response_sensitive(Response::Apply, false);
    }

    fn start(self: &Rc<Self>, dialog: &gtk::Dialog, action: Response) {
        if !self.area.is_sensitive() {
            return;
        }
        self.invalidate(dialog);
        let provider = selected(&self.provider);
        let prompt = self.prompt.text().to_string();
        let (captions, clicks) = (self.captions.is_active(), self.clicks.is_active());
        let input = self
            .code
            .text(&self.code.start_iter(), &self.code.end_iter(), true)
            .unwrap_or_default()
            .to_string();
        self.summary
            .set_text(if action == GENERATE && provider.is_some() {
                "正在等待客户端返回计划… 可取消并关闭。"
            } else {
                "正在本地检查…"
            });
        self.area.set_sensitive(false);
        dialog.set_response_sensitive(PREVIEW, false);
        let cancel = self.cancel.clone();
        let project = self.original.as_ref().clone();
        let at = self.time;
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let prepare = || -> Result<Update> {
                let code = match action {
                    GENERATE => {
                        let request = plan::request(&project, at, &prompt, captions, clicks)?;
                        let Some(p) = provider else {
                            return Ok(Update::Copy(request));
                        };
                        p.generate(&request, &cancel)?
                    }
                    ZOOM => plan::AUTO.to_owned(),
                    RETAKES => plan::retakes(&project)?,
                    TRIM => format!(
                        r#"{{"edits":[{{"name":"timeline_cut","arguments":{{"ranges":[{{"start":0,"end":{at}}}]}}}}]}}"#
                    ),
                    _ => input,
                };
                let preview = plan::preview(&project, at, &code).map(Box::new);
                Ok(Update::Proposed(code, preview))
            };
            let _ = tx.send(prepare());
        });
        let (weak, win) = (Rc::downgrade(self), dialog.downgrade());
        glib::timeout_add_local(Duration::from_millis(60), move || {
            let (Some(s), Some(d)) = (weak.upgrade(), win.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if s.cancel.load(Ordering::Relaxed) {
                return glib::ControlFlow::Break;
            }
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => Err("生成计划意外中断".into()),
            };
            s.area.set_sensitive(true);
            d.set_response_sensitive(PREVIEW, true);
            match result {
                Ok(Update::Copy(text)) => {
                    gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(&text);
                    s.summary
                        .set_text("请求已复制。请将助手返回的 JSON 粘贴到计划框，再点击预览。");
                }
                Ok(Update::Proposed(code, result)) => {
                    if action != PREVIEW {
                        s.code.set_text(&code);
                    }
                    match result {
                        Ok(preview) => {
                            s.summary.set_text(&preview.changes);
                            s.ready.replace(Some(*preview));
                            d.set_response_sensitive(Response::Apply, true);
                        }
                        Err(e) => s.summary.set_text(&e),
                    }
                }
                Err(e) => s.summary.set_text(&e),
            }
            glib::ControlFlow::Break
        });
    }

    fn apply(&self, dialog: &gtk::Dialog) {
        let (Some(editor), Some(preview)) = (self.editor.upgrade(), self.ready.take()) else {
            return;
        };
        let mut editor = editor.borrow_mut();
        if !Rc::ptr_eq(&editor.project, &self.original) || editor.job.is_some() {
            self.invalidate(dialog);
            self.summary.set_text("项目已更改，请重新打开 AI 剪辑。");
            return;
        }
        if let Err(error) = editor.check_tracks(&preview.project) {
            self.invalidate(dialog);
            self.summary.set_text(&error);
            return;
        }
        editor.commit(preview.project, preview.position);
        drop(editor);
        dialog.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Command, time::Instant};

    fn wait(done: impl Fn() -> bool) {
        let since = Instant::now();
        while !done() {
            assert!(since.elapsed() < Duration::from_secs(10));
            gtk::main_iteration_do(false);
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn offline_dialog_requires_preview_and_one_undo_restores_all_edits() {
        if env::var_os("DOGSC_ASSISTANT_XVFB").is_none() {
            assert!(Command::new("xvfb-run")
                .arg("-a")
                .arg(format!("/proc/{}/exe", std::process::id()))
                .arg("--exact")
                .arg(thread::current().name().unwrap())
                .arg("--nocapture")
                .env("DOGSC_ASSISTANT_XVFB", "1")
                .env("GDK_BACKEND", "x11")
                .status()
                .unwrap()
                .success());
            return;
        }
        gtk::init().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let video = tmp.path().join("demo.mp4");
        assert!(Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=s=160x120:r=15:d=3"
            ])
            .arg(&video)
            .status()
            .unwrap()
            .success());
        let project = Project::new(
            tmp.path().to_owned(),
            crate::project::probe(&video).unwrap(),
        );
        let (window, state) = super::super::build(project);
        window.show_all();
        let open = || {
            state.borrow_mut().assist();
            gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Dialog>().ok())
                .find(|d| d.is_visible() && d.title().as_deref() == Some("DogSC · AI 剪辑"))
                .unwrap()
        };
        let d = open();
        let apply = d.widget_for_response(Response::Apply).unwrap();
        assert!(!apply.is_sensitive());
        d.response(PREVIEW);
        assert!(d
            .widget_for_response(Response::Cancel)
            .unwrap()
            .is_sensitive());
        wait(|| apply.is_sensitive());
        let code = d
            .content_area()
            .children()
            .into_iter()
            .filter_map(|c| c.downcast::<gtk::Box>().ok())
            .flat_map(|b| b.children())
            .filter_map(|c| c.downcast::<gtk::ScrolledWindow>().ok())
            .filter_map(|s| s.child())
            .filter_map(|c| c.downcast::<gtk::TextView>().ok())
            .find(|v| v.is_editable())
            .unwrap()
            .buffer()
            .unwrap();
        code.set_text(r#"{"edits":[{"name":"marker_add","arguments":{"start":2}},{"name":"timeline_cut","arguments":{"ranges":[{"start":0,"end":1}]}}]}"#);
        assert!(!apply.is_sensitive());
        d.response(PREVIEW);
        wait(|| apply.is_sensitive());
        assert!(state.borrow().project.markers.is_empty());
        d.response(Response::Apply);
        wait(|| !d.is_visible());
        assert_eq!(state.borrow().project.duration(), 2.);
        assert_eq!(state.borrow().project.markers[0].time, 1.);
        state.borrow_mut().undo();
        assert!(state.borrow().project.markers.is_empty());
        assert_eq!(state.borrow().project.duration(), 3.);
        let d = open();
        d.response(PREVIEW);
        d.response(Response::Cancel);
        wait(|| !d.is_visible());
        assert!(state.borrow().project.markers.is_empty());
        window.close();
        wait(|| !window.is_visible());
    }
}
