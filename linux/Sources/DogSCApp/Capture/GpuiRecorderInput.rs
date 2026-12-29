//! GPUI sends native composition ranges in UTF-16. Reuse the same byte
//! boundary conversion as editor controls for both markers and prompter text.
use super::*;
use std::ops::Range;
#[path = "RecorderScript.rs"]
mod script;
use script::{Draft, SPEEDS};

pub(super) struct Prompter {
    pub text: input::Field,
    pub style: Draft,
    pub scroll: ScrollHandle,
    pub running: Option<Instant>,
    dirty: Option<Instant>,
}
impl Prompter {
    pub fn new() -> Self {
        let mut style = Draft::load();
        let value = std::mem::take(&mut style.text);
        Self {
            text: input::Field::at_end(value),
            style,
            scroll: ScrollHandle::new(),
            running: None,
            dirty: None,
        }
    }
    pub fn adjust(&mut self, index: usize) {
        match index {
            0 => {
                if self.running.take().is_none() {
                    if -self.scroll.offset().y >= self.scroll.max_offset().height {
                        self.scroll.set_offset(point(px(0.), px(0.)));
                    }
                    self.running = Some(Instant::now());
                }
                return;
            }
            1 => {
                let i = SPEEDS
                    .iter()
                    .position(|&r| r == self.style.speed)
                    .unwrap_or(3);
                self.style.speed = SPEEDS[(i + 1) % SPEEDS.len()];
            }
            2 => self.style.font_size = (self.style.font_size - 2).max(12),
            3 => self.style.font_size = (self.style.font_size + 2).min(48),
            _ => {
                self.style.opacity = if self.style.opacity < 0.65 {
                    1.
                } else {
                    self.style.opacity - 0.1
                }
            }
        }
        self.dirty = Some(Instant::now())
    }
    pub fn tick(&mut self) {
        let now = Instant::now();
        if self
            .dirty
            .is_some_and(|t| now.duration_since(t) >= Duration::from_millis(300))
        {
            self.save()
        }
        if let Some(last) = self.running {
            let dt = now.duration_since(last).as_secs_f64().min(0.1);
            let dy = px((dt * self.style.speed * self.style.font_size as f64 * 0.85) as f32);
            let end = self.scroll.max_offset().height;
            let offset = (-self.scroll.offset().y + dy).min(end);
            self.scroll.set_offset(point(px(0.), -offset));
            self.running = (offset < end).then_some(now);
        }
    }
    pub fn save(&mut self) {
        if self.dirty.take().is_none() {
            return;
        }
        self.style.text.clone_from(&self.text.text);
        if let Err(e) = self.style.save() {
            eprintln!("保存提词草稿失败 · {e}")
        }
        self.style.text.clear();
    }
}
impl Drop for Prompter {
    fn drop(&mut self) {
        self.save()
    }
}

impl Recorder {
    fn field(&mut self) -> &mut input::Field {
        if self.page == Page::Script {
            &mut self.script.text
        } else {
            &mut self.memo
        }
    }
    fn text_changed(&mut self) {
        if self.page == Page::Script {
            self.script.dirty = Some(Instant::now())
        }
    }
    pub(super) fn edit_field(&mut self, key: &Keystroke, cx: &mut Context<Self>) {
        let script = self.page == Page::Script;
        let ctrl = key.modifiers.control || key.modifiers.platform;
        let f = self.field();
        match key.key.as_str() {
            "a" if ctrl => f.selection = 0..f.text.len(),
            "c" | "x" if ctrl => {
                if !f.selection.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        f.text[f.selection.clone()].into(),
                    ));
                    if key.key == "x" {
                        f.insert(None, "");
                    }
                }
            }
            "v" if ctrl => {
                if let Some(text) = cx.read_from_clipboard().and_then(|v| v.text()) {
                    if script {
                        f.insert(None, &text);
                    } else {
                        f.insert(None, &text.replace(['\n', '\r'], " "));
                    }
                }
            }
            "home" => f.set(0),
            "enter" if script && f.marked.is_none() => {
                f.insert(None, "\n");
            }
            "end" => f.set(f.text.len()),
            "left" => f.set(if f.selection.is_empty() {
                f.left()
            } else {
                f.selection.start
            }),
            "right" => f.set(if f.selection.is_empty() {
                f.right()
            } else {
                f.selection.end
            }),
            "backspace" | "delete" => {
                if f.selection.is_empty() {
                    if key.key == "delete" {
                        f.selection.end = f.right()
                    } else {
                        f.selection.start = f.left()
                    }
                }
                f.insert(None, "");
            }
            _ => return,
        }
        self.text_changed();
        cx.stop_propagation();
        cx.notify();
    }
    pub(super) fn marker_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = palette(self.dark);
        let f = &self.memo;
        let owner = cx.entity();
        let focus = self.focus.clone();
        let mut text = f.text.clone();
        if f.selection.is_empty() {
            text.insert(f.selection.start, '│');
        }
        if f.text.is_empty() {
            text.push_str("输入标记内容，或 Ctrl+V 粘贴");
        }
        div()
            .relative()
            .cursor_text()
            .bg(rgb(if f.selection.is_empty() {
                p.well
            } else {
                p.wash
            }))
            .text_color(rgb(if f.text.is_empty() { p.muted } else { p.text }))
            .rounded(px(6.))
            .px(px(6.))
            .py(px(5.))
            .truncate()
            .child(text)
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, cx| {
                        w.handle_input(&focus, ElementInputHandler::new(b, owner), cx)
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
    pub(super) fn script_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = palette(self.dark);
        let field = &self.script.text;
        let mut text = field.text.clone();
        if self.script.running.is_none() && field.selection.is_empty() {
            text.insert(field.selection.start, '│')
        }
        if field.text.is_empty() {
            text.push_str("写下或粘贴要讲的内容…")
        }
        let size = self.script.style.font_size as f32;
        let owner = cx.entity();
        let focus = self.focus.clone();
        div()
            .relative()
            .id("script-entry")
            .track_scroll(&self.script.scroll)
            .overflow_y_scroll()
            .w_full()
            .h(self.viewport(372.))
            .px(px(16.))
            .py(px(14.))
            .text_size(px(size))
            .line_height(px(size * 1.45))
            .cursor_text()
            .text_color(rgb(if field.text.is_empty() {
                p.muted
            } else {
                p.text
            }))
            .child(text)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| {
                        w.handle_input(&focus, ElementInputHandler::new(bounds, owner), cx)
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
}

impl EntityInputHandler for Recorder {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let field = self.field();
        let r = field.range(range);
        *actual = Some(field.utf16(&r));
        Some(field.text[r].into())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let f = self.field();
        Some(UTF16Selection {
            range: f.utf16(&f.selection),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let f = if self.page == Page::Script {
            &self.script.text
        } else {
            &self.memo
        };
        f.marked.as_ref().map(|r| f.utf16(r))
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.field().marked = None;
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.field().insert(r, text);
        self.text_changed();
        cx.notify()
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let f = self.field();
        let updated = f.insert(r, text);
        if !updated.is_empty() {
            if let Some(sel) = selected {
                let offset = f.utf16(&updated).start;
                f.selection = f.range(offset + sel.start..offset + sel.end.max(sel.start));
            }
            f.marked = Some(updated);
        }
        self.text_changed();
        cx.notify()
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let f = self.field();
        Some(f.utf16(&f.selection).end)
    }
}
