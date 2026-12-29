//! Shared GPUI input method for inspector prompts and the assistant composer.
//! Byte offsets stop at a Unicode boundary. Platform ranges are UTF-16 units.
use super::*;
use std::{cell::RefCell, ops::Range, rc::Rc};

type Submit = Box<dyn FnOnce(&mut Workspace, String)>;
pub(super) struct Prompt {
    label: String,
    pub(super) marker: Option<usize>,
    submit: Submit,
    previous: Field,
}

// The prompt borrows the keyboard, never the assistant's draft.
fn composer<'a>(field: &'a Field, typing: bool, prompt: Option<&'a Prompt>) -> (&'a Field, bool) {
    prompt.map_or((field, typing), |p| (&p.previous, false))
}

#[derive(Default)]
pub(super) struct Field {
    pub(super) text: String,
    pub(super) selection: Range<usize>,
    pub(super) marked: Option<Range<usize>>,
    painted: Rc<RefCell<Option<TextLayout>>>,
    anchor: Option<usize>,
    inline: Option<ScrollHandle>,
}
fn byte(text: &str, units: usize) -> usize {
    let mut n = 0;
    for (at, ch) in text.char_indices() {
        n += ch.len_utf16();
        if n > units {
            return at;
        }
    }
    text.len()
}
impl Field {
    pub(super) fn at_end(text: String) -> Self {
        let end = text.len();
        Self {
            text,
            selection: end..end,
            ..Default::default()
        }
    }
    pub(super) fn range(&self, r: Range<usize>) -> Range<usize> {
        byte(&self.text, r.start)..byte(&self.text, r.end.max(r.start))
    }
    pub(super) fn utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.text[..r.start].encode_utf16().count()..self.text[..r.end].encode_utf16().count()
    }
    fn index_at(&self, point: Point<Pixels>) -> usize {
        if self.text.is_empty() {
            return 0;
        }
        let last = self.painted.borrow();
        let Some(layout) = last.as_ref() else {
            return self.selection.end;
        };
        let index = layout.index_for_position(point).unwrap_or_else(|near| near);
        self.text.floor_char_boundary(index.min(self.text.len()))
    }
    fn select_to(&mut self, index: usize) {
        if let Some(start) = self.anchor {
            let anchor = self.text.floor_char_boundary(start.min(self.text.len()));
            self.selection = anchor.min(index)..anchor.max(index);
        }
    }
    pub(super) fn set(&mut self, index: usize) {
        self.selection = index..index;
        self.marked = None
    }
    pub(super) fn insert(&mut self, range: Option<Range<usize>>, text: &str) -> Range<usize> {
        // Pasted line breaks cannot create a second row in the marker strip.
        // Keep the UTF-16 length unchanged while the IME owns a selection.
        let single_line;
        let text = if self.inline.is_some() && text.contains(['\r', '\n']) {
            single_line = text.replace(['\r', '\n'], " ");
            &single_line
        } else {
            text
        };
        let r = range
            .map(|r| self.range(r))
            .or_else(|| self.marked.take())
            .unwrap_or_else(|| self.selection.clone());
        if self.text.len() - r.len() + text.len() > crate::mcp::plan::MAX_BYTES {
            return r.start..r.start;
        }
        let start = r.start;
        self.text.replace_range(r, text);
        self.set(start + text.len());
        start..start + text.len()
    }
    pub(super) fn left(&self) -> usize {
        self.text[..self.selection.start]
            .char_indices()
            .next_back()
            .map_or(0, |(n, _)| n)
    }
    pub(super) fn right(&self) -> usize {
        self.selection.end
            + self.text[self.selection.end..]
                .chars()
                .next()
                .map_or(0, char::len_utf8)
    }
}

macro_rules! implement_text_input {
    ($view:ty) => {
        impl EntityInputHandler for $view {
            fn text_for_range(
                &mut self,
                r: Range<usize>,
                actual: &mut Option<Range<usize>>,
                _: &mut Window,
                _: &mut Context<Self>,
            ) -> Option<String> {
                let r = self.field.range(r);
                *actual = Some(self.field.utf16(&r));
                Some(self.field.text[r].into())
            }
            fn selected_text_range(
                &mut self,
                _: bool,
                _: &mut Window,
                _: &mut Context<Self>,
            ) -> Option<UTF16Selection> {
                Some(UTF16Selection {
                    range: self.field.utf16(&self.field.selection),
                    reversed: false,
                })
            }
            fn marked_text_range(
                &self,
                _: &mut Window,
                _: &mut Context<Self>,
            ) -> Option<Range<usize>> {
                self.field.marked.as_ref().map(|r| self.field.utf16(r))
            }
            fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
                self.field.marked = None
            }
            fn replace_text_in_range(
                &mut self,
                r: Option<Range<usize>>,
                text: &str,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) {
                self.field.insert(r, text);
                if !text.is_empty() {
                    recorder::editor_activity(crate::keyboard::Activity::Typing, window, cx);
                }
                cx.notify()
            }
            fn replace_and_mark_text_in_range(
                &mut self,
                r: Option<Range<usize>>,
                text: &str,
                selection: Option<Range<usize>>,
                _: &mut Window,
                cx: &mut Context<Self>,
            ) {
                let updated = self.field.insert(r, text);
                if !updated.is_empty() {
                    if let Some(sel) = selection {
                        let a = updated.start;
                        self.field.selection =
                            a + byte(text, sel.start)..a + byte(text, sel.end.max(sel.start));
                    }
                    self.field.marked = Some(updated);
                }
                cx.notify()
            }
            fn bounds_for_range(
                &mut self,
                range: Range<usize>,
                bounds: Bounds<Pixels>,
                _: &mut Window,
                _: &mut Context<Self>,
            ) -> Option<Bounds<Pixels>> {
                let layout = self.field.painted.borrow();
                let Some(text) = layout.as_ref() else {
                    return Some(bounds);
                };
                let r = self.field.range(range);
                let origin = text.position_for_index(r.start).unwrap_or(bounds.origin);
                let end = text.position_for_index(r.end).unwrap_or(origin);
                Some(Bounds::new(
                    origin,
                    size((end.x - origin.x).max(px(1.)), text.line_height()),
                ))
            }
            fn character_index_for_point(
                &mut self,
                point: Point<Pixels>,
                _: &mut Window,
                _: &mut Context<Self>,
            ) -> Option<usize> {
                let i = self.field.index_at(point);
                Some(self.field.utf16(&(i..i)).start)
            }
        }
    };
}
implement_text_input!(Workspace);
implement_text_input!(settings::SettingsView);

impl Workspace {
    pub(super) fn prompt_text(
        &mut self,
        label: &str,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        submit: impl FnOnce(&mut Self, String) + 'static,
    ) {
        let previous = std::mem::replace(
            &mut self.field,
            Field {
                text: initial.into(),
                selection: 0..initial.len(),
                ..Default::default()
            },
        );
        self.prompt = Some(Prompt {
            label: label.into(),
            marker: None,
            submit: Box::new(submit),
            previous,
        });
        self.settings = false;
        self.typing = false;
        self.focus.focus(window);
        cx.notify();
    }
    pub(super) fn prompt_marker(
        &mut self,
        index: usize,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        submit: impl FnOnce(&mut Self, String) + 'static,
    ) {
        self.prompt_text("标记名称", label, window, cx, submit);
        if let Some(prompt) = self.prompt.as_mut() {
            prompt.marker = Some(index);
            self.field.inline = Some(ScrollHandle::new());
        }
    }
    pub(super) fn finish_prompt(&mut self, save: bool) {
        if let Some(p) = self.prompt.take() {
            let value = std::mem::replace(&mut self.field, p.previous).text;
            if save {
                (p.submit)(self, value)
            }
        }
    }
    pub(super) fn input_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &ev.keystroke;
        let f = &mut self.field;
        match key.key.as_str() {
            "escape" | "enter" if f.inline.is_some() && f.marked.is_some() => return,
            "escape" => {
                self.finish_prompt(false);
                self.typing = false;
            }
            "enter" if key.modifiers.shift && f.inline.is_none() => {
                f.insert(None, "\n");
            }
            "enter" if self.prompt.is_some() => self.finish_prompt(true),
            "enter" => self.send_message(cx),
            _ if !f.edit_key(key, cx) => return,
            _ if (key.modifiers.control || key.modifiers.platform) && !ev.is_held => {
                use crate::keyboard::Activity::*;
                let action = match key.key.as_str() {
                    "a" => Some(SelectAll),
                    "c" => Some(Copy),
                    "x" => Some(Cut),
                    "v" => Some(Paste),
                    _ => None,
                };
                if let Some(action) = action {
                    recorder::editor_activity(action, window, cx);
                }
            }
            _ => {}
        }
        cx.stop_propagation();
        cx.notify();
    }
}
impl Field {
    pub(super) fn edit_key(&mut self, key: &Keystroke, cx: &mut App) -> bool {
        let ctrl = key.modifiers.control || key.modifiers.platform;
        let f = self;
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
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    f.insert(None, &text);
                }
            }
            "home" => f.set(0),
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
            _ => return false,
        }
        true
    }
}
impl Workspace {
    pub(super) fn field_view(&self, hint: &str, cx: &Context<Self>) -> AnyElement {
        let (field, active) = composer(&self.field, self.typing, self.prompt.as_ref());
        self.render_field("assistant-input", field, active, hint, cx)
    }
}

impl FieldOwner for Workspace {
    fn input_field(&mut self) -> &mut Field {
        &mut self.field
    }
    fn input_focus(&self) -> FocusHandle {
        self.focus.clone()
    }
    fn input_dark(&self) -> bool {
        self.dark
    }
    fn press_field(&mut self) {
        self.typing = self.prompt.is_none();
    }
    fn blur_field(&mut self, cx: &mut Context<Self>) {
        if self.typing {
            self.typing = false;
            cx.notify()
        }
    }
}
pub(super) trait FieldOwner: EntityInputHandler + Sized + 'static {
    fn input_field(&mut self) -> &mut Field;
    fn input_focus(&self) -> FocusHandle;
    fn input_dark(&self) -> bool;
    fn press_field(&mut self) {}
    fn blur_field(&mut self, _: &mut Context<Self>) {}
    fn render_field(
        &self,
        id: &'static str,
        f: &Field,
        active: bool,
        hint: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let c = palette(self.input_dark());
        let inline = f.inline.is_some();
        let mut line = div()
            .id(id)
            .on_mouse_down_out(cx.listener(|s, _, _, cx| s.blur_field(cx)))
            .relative()
            .cursor_text()
            .w_full()
            .when(!inline, |d| {
                d.min_h(ui(21.))
                    .max_h(ui(105.))
                    .overflow_y_scroll()
                    .line_height(ui(18.))
                    .text_size(ui(12.))
            })
            .when_some(f.inline.as_ref(), |d, scroll| {
                d.h_full()
                    .flex()
                    .items_center()
                    .overflow_x_scroll()
                    .track_scroll(scroll)
                    .whitespace_nowrap()
                    .line_height(ui(11.5))
                    .text_size(ui(8.25))
                    .font_weight(FontWeight::MEDIUM)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, ev: &MouseDownEvent, window, cx| {
                    s.press_field();
                    s.input_focus().focus(window);
                    let f = s.input_field();
                    let i = f.index_at(ev.position);
                    f.marked = None;
                    if ev.click_count >= 2 {
                        f.selection = 0..f.text.len();
                        f.anchor = None;
                    } else {
                        f.anchor = Some(if ev.modifiers.shift {
                            f.selection.start
                        } else {
                            i
                        });
                        f.select_to(i);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|s, ev: &MouseMoveEvent, _, cx| {
                let f = s.input_field();
                if ev.dragging() && f.anchor.is_some() {
                    f.select_to(f.index_at(ev.position));
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.input_field().anchor = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, _, _, _| s.input_field().anchor = None),
            );
        let mut text = if f.text.is_empty() {
            line = line.text_color(rgb(c.muted));
            StyledText::new(if hint.is_empty() {
                " ".to_owned()
            } else {
                hint.to_owned()
            })
        } else {
            StyledText::new(f.text.clone())
        };
        if active && !f.selection.is_empty() {
            text = text.with_highlights([(
                f.selection.clone(),
                HighlightStyle {
                    background_color: Some(rgb(c.blue).into()),
                    color: Some(
                        rgb(if self.input_dark() {
                            0x101522
                        } else {
                            0xffffff
                        })
                        .into(),
                    ),
                    ..Default::default()
                },
            )]);
        }
        let layout = text.layout().clone();
        let saved = f.painted.clone();
        let caret = f.selection.is_empty().then_some(f.selection.start);
        let view = cx.entity();
        let focus = self.input_focus();
        let height = ui(if inline { 11. } else { 15. });
        let scrolling = f.inline.clone();
        // Center the text element itself. TextLayout maps carets from the
        // element's left edge, even when glyph alignment is set to center.
        let line = if inline {
            line.child(
                div()
                    .flex_none()
                    .min_w(relative(1.))
                    .flex()
                    .justify_center()
                    .child(div().flex_none().px(px(1.)).child(text)),
            )
        } else {
            line.child(text)
        };
        line.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    *saved.borrow_mut() = Some(layout.clone());
                    if active {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
                        if let Some(at) = caret {
                            let origin = layout.position_for_index(at).unwrap_or(bounds.origin);
                            if let Some(scroll) = &scrolling {
                                let viewport = scroll.bounds();
                                let offset = scroll.offset();
                                let edge = (viewport.right() - px(1.)).max(viewport.left());
                                let dx = origin.x.clamp(viewport.left(), edge) - origin.x;
                                let x = (offset.x + dx).clamp(-scroll.max_offset().width, px(0.));
                                if (offset.x - x).abs() > px(0.1) {
                                    scroll.set_offset(point(x, offset.y));
                                    window.refresh();
                                }
                            }
                            window.paint_quad(fill(
                                Bounds::new(origin, size(px(1.), height)),
                                rgb(c.blue),
                            ));
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
    }
}
impl Workspace {
    pub(super) fn prompt_view(&self, cx: &Context<Self>) -> AnyElement {
        if let Some(index) = self.prompt.as_ref().and_then(|p| p.marker) {
            let Some(bounds) = self.timeline.marker_field_bounds(&self.project, index) else {
                return div().into_any_element();
            };
            return div()
                .absolute()
                .left(bounds.left())
                .top(bounds.top())
                .w(bounds.size.width)
                .h(bounds.size.height)
                .occlude()
                .overflow_hidden()
                // Save before the same press activates its new target.
                .on_mouse_down_out(cx.listener(move |s, _, _, cx| {
                    if s.prompt.as_ref().and_then(|p| p.marker) == Some(index) {
                        s.finish_prompt(true);
                        cx.notify();
                    }
                }))
                .child(self.render_field("marker-input", &self.field, true, "", cx))
                .into_any_element();
        }
        let c = palette(self.dark);
        let mut actions = div().flex().justify_end().gap(ui(8.));
        for (name, save) in [("取消", false), ("确定", true)] {
            actions = actions.child(
                div()
                    .id(name)
                    .rounded(ui(6.))
                    .px(ui(18.))
                    .py(ui(5.))
                    .cursor_pointer()
                    .bg(rgb(if save { 0x256bc7 } else { c.well }))
                    .text_color(rgb(if save { 0xffffff } else { c.text }))
                    .child(name)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.finish_prompt(save);
                        cx.notify();
                    })),
            );
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x10152242))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .bg(rgb(c.panel))
                    .shadow_lg()
                    .rounded(ui(14.))
                    .w(ui(420.))
                    .flex()
                    .flex_col()
                    .p(ui(18.))
                    .gap(ui(12.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(ui(14.))
                            .child(self.prompt.as_ref().unwrap().label.clone()),
                    )
                    .child(
                        div()
                            .bg(rgb(c.well))
                            .rounded(ui(7.))
                            .p(ui(9.))
                            .border_1()
                            .border_color(rgb(c.blue))
                            .child(self.render_field("prompt-input", &self.field, true, "", cx)),
                    )
                    .child(actions),
            )
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_marker_has_single_line_ime_selection_without_touching_the_composer() {
        let prompt = Prompt {
            label: "标记名称".into(),
            marker: Some(1),
            submit: Box::new(|_, _| {}),
            previous: Field::at_end("助手\n草稿".into()),
        };
        let mut field = Field {
            text: "标记 3".into(),
            selection: 0.."标记 3".len(),
            inline: Some(ScrollHandle::new()),
            ..Default::default()
        };
        let range = field.insert(None, "镜头\n🐕");
        assert_eq!(field.text, "镜头 🐕");
        assert_eq!(field.utf16(&range), 0..5);
        field.insert(Some(3..5), "二");
        assert_eq!(field.text, "镜头 二");
        let (draft, active) = composer(&field, true, Some(&prompt));
        assert!(!active);
        assert_eq!(draft.text, "助手\n草稿");
        assert!(draft.inline.is_none());
    }
    #[test]
    fn modal_does_not_show_project_name_in_the_composer() {
        let mut previous = Field::default();
        previous.insert(None, "保留这段");
        let p = Prompt {
            label: "重命名".into(),
            marker: None,
            submit: Box::new(|_, _| {}),
            previous,
        };
        let mut field = Field::default();
        field.insert(None, "工程 2");
        let (draft, active) = composer(&field, true, Some(&p));
        assert!(!active);
        assert_eq!(draft.text, "保留这段");
        assert_eq!(field.text, "工程 2");
        assert!(composer(draft, true, None).1);
    }
    #[test]
    fn ime_and_emoji_replacement() {
        let mut f = Field::default();
        f.insert(None, "字幕🐕GPUI");
        assert_eq!(f.utf16(&f.selection), 8..8);
        f.insert(Some(2..4), "中文");
        assert_eq!(f.text, "字幕中文GPUI");
        f.marked = Some(6..12);
        f.insert(None, "中");
        assert_eq!(f.text, "字幕中GPUI");
        assert_eq!(f.left(), 6);
    }
}
