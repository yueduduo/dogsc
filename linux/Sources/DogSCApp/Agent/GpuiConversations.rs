//! Session-only transcript storage. Project snapshots, jobs, permissions and
//! undo state belong to the active turn and never enter the history list.
use super::*;
use uuid::Uuid;

pub(super) struct Message {
    pub user: bool,
    pub text: String,
    pub mode: Mode,
}

pub(super) struct Conversation {
    id: Uuid,
    pub messages: Vec<Message>,
    pub log: String,
    modified: Instant,
    draft: input::Field,
}

impl Default for Conversation {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            messages: Vec::new(),
            log: String::new(),
            modified: Instant::now(),
            draft: input::Field::default(),
        }
    }
}

impl Conversation {
    pub fn title(&self) -> String {
        let title = self.messages.iter().find(|m| m.user).map_or_else(
            || {
                if self.draft.text.trim().is_empty() {
                    "新对话"
                } else {
                    self.draft.text.trim()
                }
            },
            |m| m.text.as_str(),
        );
        title
            .lines()
            .next()
            .unwrap_or("新对话")
            .chars()
            .take(100)
            .collect()
    }

    fn age(&self) -> String {
        match self.modified.elapsed().as_secs() {
            0..=59 => "刚刚".into(),
            n @ 60..=3599 => format!("{} 分钟前", n / 60),
            n @ 3600..=86399 => format!("{} 小时前", n / 3600),
            n => format!("{} 天前", n / 86400),
        }
    }

    fn add(&mut self, user: bool, text: String, mode: Mode) {
        self.modified = Instant::now();
        // Changing the next request's provider while a reply is pending
        // must not relabel the finished turn. Pasted JSON always stays local.
        let mode = if !user {
            self.messages.last().map_or(mode, |previous| previous.mode)
        } else if text.starts_with('{') {
            Mode::Local
        } else {
            mode
        };
        self.messages.push(Message { user, text, mode });
    }
}

impl AssistantState {
    pub(super) fn add(&mut self, user: bool, text: String) {
        self.current.add(user, text, self.mode);
        self.scroll.scroll_to_bottom();
    }

    pub(super) fn can_start(&self) -> bool {
        self.job.is_none() && !self.current.messages.is_empty()
    }

    pub(super) fn clear_turn(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = None;
        self.applied = None;
        self.report = Default::default();
        self.visible_steps = 12;
        self.copied = None;
        self.expanded = false;
        self.options = false;
        self.actions = false;
        self.more = false;
        self.confirm_retry = None;
    }

    pub(super) fn expire(&mut self, revision: &str) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.revision != revision)
        {
            self.clear_turn();
            self.add(false, "工程已更新，请重新生成编辑计划。".into());
        } else if self.applied.as_deref().is_some_and(|r| r != revision) {
            self.applied = None;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub(super) fn may_undo(&self, revision: &str, generation: u64) -> bool {
        self.generation == generation && self.applied.as_deref() == Some(revision)
    }

    fn switch(&mut self, id: Option<Uuid>, field: &mut input::Field) -> bool {
        if self.job.is_some() {
            return false;
        }
        let mut next = match id {
            None if self.can_start() => Conversation::default(),
            None => return false,
            Some(id) => {
                let Some(i) = self.threads.iter().position(|t| t.id == id) else {
                    return false;
                };
                self.threads.remove(i)
            }
        };
        // Never carry a composition range into a different input session.
        field.marked = None;
        self.current.draft = std::mem::take(field);
        *field = std::mem::take(&mut next.draft);
        let previous = std::mem::replace(&mut self.current, next);
        if !previous.messages.is_empty() || !previous.draft.text.trim().is_empty() {
            let index = self
                .threads
                .partition_point(|t| t.modified > previous.modified);
            self.threads.insert(index, previous);
        }
        self.clear_turn();
        self.mode = Mode::Local;
        self.synced = None;
        self.captions = false;
        self.clicks = false;
        self.scroll = ScrollHandle::new();
        if !self.current.messages.is_empty() {
            self.scroll.scroll_to_bottom();
        }
        true
    }

    fn delete(&mut self, id: Uuid) {
        if self.job.is_none() {
            self.threads.retain(|t| t.id != id);
        }
    }

    // Replacing the last reply leaves older rounds intact. Retrying an
    // earlier turn appends a fresh request, retaining later user messages.
    pub(super) fn retry_request(&mut self, index: usize, generation: u64) -> Option<String> {
        if self.job.is_some() || self.generation != generation {
            return None;
        }
        let messages = &mut self.current.messages;
        if messages.get(index)?.user {
            return None;
        }
        let user = messages[..index].iter().rposition(|m| m.user)?;
        let text = messages[user].text.clone();
        if self.mode.provider().is_some()
            && !text.starts_with('{')
            && self.confirm_retry != Some(index)
        {
            self.confirm_retry = Some(index);
            return None;
        }
        self.confirm_retry = None;
        if !messages[index + 1..].iter().any(|m| m.user) {
            messages.truncate(if user + 1 == index { user } else { index });
        }
        Some(text)
    }
}

impl Workspace {
    pub(super) fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let a = &mut self.assistant;
        a.options = false;
        a.actions = false;
        a.more = false;
        a.confirm_retry = None;
        self.typing = false;
        let focus = cx.focus_handle();
        focus.focus(window);
        a.history_focus = Some(focus);
    }

    pub(super) fn close_history(&mut self, window: &mut Window) {
        if self.assistant.history_focus.take().is_some() {
            self.focus.focus(window);
        }
    }

    pub(super) fn new_conversation(&mut self, window: &mut Window) {
        self.open_conversation(None, window);
    }

    fn open_conversation(&mut self, id: Option<Uuid>, window: &mut Window) {
        if self.assistant.switch(id, &mut self.field) {
            self.close_history(window);
            self.typing = false;
        }
    }

    pub(super) fn conversation_menu(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let c = palette(self.dark);
        let a = &self.assistant;
        let start = a.can_start();
        let busy = a.job.is_some();
        let max_height =
            (f32::from(self.monitor_size(window).height) + 84. - 124.).clamp(72., 250.);
        let mut list = div()
            .id("chat-threads")
            .max_h(ui(max_height))
            .overflow_y_scroll()
            .overflow_x_hidden();
        if a.threads.is_empty() {
            list = list.child(
                div()
                    .p(ui(8.))
                    .text_color(rgb(c.muted))
                    .child("还没有更早的对话。开始新对话后，当前这段会保存在这里。"),
            );
        }
        for thread in &a.threads {
            let id = thread.id;
            let group = SharedString::from(id.to_string());
            list = list.child(
                div()
                    .id(group.clone())
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .w_full()
                    .h(ui(42.))
                    .rounded(ui(6.))
                    .px(ui(8.))
                    .gap(ui(5.))
                    .when(busy, |d| d.opacity(0.5))
                    .when(!busy, |d| {
                        d.cursor_pointer().hover(move |d| d.bg(rgb(c.well)))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().w_full().truncate().child(thread.title()))
                            .child(
                                div()
                                    .text_size(ui(9.5))
                                    .line_height(ui(13.))
                                    .text_color(rgb(c.muted))
                                    .child(thread.age()),
                            ),
                    )
                    .when(!busy, |d| {
                        d.child(
                            div()
                                .id("delete-thread")
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(ui(20.))
                                .rounded(ui(5.))
                                .opacity(0.)
                                .group_hover(group, |d| d.opacity(1.))
                                .hover(move |d| d.bg(rgb(c.panel)))
                                .child(glyph("trash", 11., c.muted))
                                .tooltip(controls::tooltip("删除这段对话", self.dark))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    cx.stop_propagation();
                                    s.assistant.delete(id);
                                    cx.notify();
                                })),
                        )
                    })
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.open_conversation(Some(id), w);
                        cx.notify();
                    })),
            );
        }
        div()
            .id("thread-popover")
            .absolute()
            .top(ui(69.))
            .right(ui(7.))
            .w(ui((self.panel_width(window, false) - 15.).min(250.)))
            .occlude()
            .p(ui(5.))
            .rounded(ui(9.))
            .shadow_lg()
            .bg(rgb(c.panel))
            .border_1()
            .border_color(rgb(c.line))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(ui(29.))
                    .pl(ui(8.))
                    .pr(ui(3.))
                    .mb(ui(3.))
                    .border_b_1()
                    .border_color(rgb(c.line))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("对话记录"),
                    )
                    .child(
                        div()
                            .id("history-new-chat")
                            .flex()
                            .items_center()
                            .rounded(ui(5.))
                            .px(ui(5.))
                            .gap(ui(3.))
                            .h(ui(21.))
                            .when(!start, |v| v.opacity(0.4))
                            .when(start, |v| {
                                v.cursor_pointer().hover(move |d| d.bg(rgb(c.well)))
                            })
                            .child(glyph("plus", 10., c.muted))
                            .child("新对话")
                            .on_click(cx.listener(|s, _, w, cx| {
                                s.new_conversation(w);
                                cx.notify();
                            })),
                    ),
            )
            .child(list)
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/GpuiConversationTests.rs"]
mod tests;
