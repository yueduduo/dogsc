//! Searchable shortcut reference and in-place key capture for the GPUI editor.
use super::*;
use crate::workspace::bindings;
use crate::workspace::controls::tooltip;

#[derive(Default)]
pub(super) struct State {
    listening: Option<&'static str>,
    error: Option<String>,
}

// These commands and gestures are handled outside the editor key map.
const REFERENCE: &[(&str, &str, &str)] = &[
    ("时间线", "框选片段", "拖动轨道空白处"),
    ("时间线", "展开为范围", "Alt+拖动标记"),
    ("时间线", "编辑标记名称", "双击标记"),
    ("时间线", "临时关闭吸附", "拖动中按 Alt / Ctrl"),
    ("时间线", "在点击处直接切分", "Alt+点击主片段"),
    (
        "时间线",
        "按像素移动选区，按住 Shift 移动 10 像素",
        "← ↑ ↓ →（裁切）",
    ),
    ("时间线", "预览选区，再按继续裁切", "空格（裁切）"),
    ("播放与导航", "预览所指帧，不移动播放头", "悬停时间线"),
    ("播放与导航", "以指针为锚缩放时间线", "Ctrl+滚轮"),
    ("片段编辑", "逐个增减选择", "Ctrl+点击"),
    ("片段编辑", "连续选择", "Shift+点击"),
    ("片段编辑", "选取主轨区间", "Shift+拖动时间尺"),
    ("片段编辑", "调整轨高", "拖动左侧轨道分隔线"),
    ("通用", "体验设置", "Ctrl+,"),
    ("通用", "快捷键速查", "Ctrl+/"),
    ("通用", "关闭窗口", "Ctrl+W"),
    ("通用", "放大界面", "Ctrl++"),
    ("通用", "缩小界面", "Ctrl+-"),
    ("通用", "恢复原始比例", "Ctrl+0"),
    ("通用", "恢复面板默认尺寸", "双击分栏柄"),
    ("通用", "取消裁切 / 中止时间线拖动", "Esc"),
    ("录制取景", "停止录制", "Ctrl+Alt+S"),
    ("录制取景", "录制时添加标记", "Ctrl+Alt+M"),
];

fn normalized(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<String>()
        .to_lowercase()
        .replace("control+", "ctrl+")
        .replace("空格", "space")
}
fn matches_query(query: &str, group: &str, title: &str, keys: &str) -> bool {
    query.is_empty()
        || [group, title, keys].iter().any(|term| {
            normalized(term).contains(query) || normalized(&localized(term)).contains(query)
        })
}

impl SettingsView {
    pub(super) fn init_shortcuts(&mut self, _: &mut Window, _: &mut Context<Self>) {
        bindings::load();
        self.shortcuts = Default::default();
        self.field = Default::default();
        self.shortcut_top();
    }
    fn shortcut_top(&self) {
        self.scroll[Section::Shortcuts as usize].set_offset(Point::default());
    }
    fn shortcut_result(&mut self, result: std::result::Result<(), String>, cx: &mut Context<Self>) {
        match result {
            Ok(()) => {
                self.shortcuts = Default::default();
                self.status.clear();
                cx.refresh_windows();
            }
            Err(error) if self.shortcuts.listening.is_some() => self.shortcuts.error = Some(error),
            Err(error) => self.status = error,
        }
        cx.notify();
    }
    pub(super) fn shortcut_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = &event.keystroke;
        if let Some(id) = self.shortcuts.listening {
            if !event.is_held {
                if key.key == "escape" {
                    self.shortcuts = Default::default();
                } else {
                    self.shortcut_result(bindings::assign(id, event), cx);
                }
            }
            return true;
        }
        if self.field.marked.is_some() {
            // The input method owns candidate navigation and cancellation.
            return matches!(
                key.key.as_str(),
                "escape" | "enter" | "up" | "down" | "left" | "right"
            );
        }
        match key.key.as_str() {
            "escape" if !self.field.text.is_empty() => self.field = Default::default(),
            "f" if key.modifiers.control || key.modifiers.platform => {
                self.field.selection = 0..self.field.text.len()
            }
            "enter" => return true,
            "home" | "end" if self.field.text.is_empty() => return false,
            _ if !self.field.edit_key(key, cx) => {
                // GPUI delivers printable characters and IME commits through
                // EntityInputHandler after bubbling the key event.
                if !key.modifiers.control && !key.modifiers.platform && key.key_char.is_some() {
                    self.shortcut_top();
                }
                return false;
            }
            _ => {}
        }
        self.shortcut_top();
        true
    }

    fn shortcut_search(&self, cx: &Context<Self>) -> Div {
        let p = palette(self.dark);
        let dirty = bindings::ENTRIES.iter().any(|e| bindings::customized(e.id));
        let search = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .bg(rgb(p.well))
            .rounded(px(9.))
            .px(px(10.))
            .py(px(6.))
            .child(glyph("search", 15., p.muted))
            .child(div().min_w_0().flex_1().child(self.render_field(
                "shortcut-query",
                &self.field,
                self.shortcuts.listening.is_none(),
                &localized("搜索快捷键或操作"),
                cx,
            )))
            .when(!self.field.text.is_empty(), |d| {
                d.child(
                    div()
                        .id("shortcut-clear")
                        .cursor_pointer()
                        .size(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .hover(move |d| d.bg(rgb(p.line)))
                        .child(glyph("close", 12., p.muted))
                        .tooltip(tooltip(&localized("清除搜索"), self.dark))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.field = Default::default();
                            s.shortcuts = Default::default();
                            s.shortcut_top();
                            cx.notify();
                        })),
                )
            });
        let reset = div()
            .id("shortcut-reset-all")
            .flex_none()
            .px(px(7.))
            .py(px(3.))
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(rgb(if dirty { p.blue } else { p.muted }))
            .child(localized("恢复默认"))
            .when(dirty, |d| {
                d.cursor_pointer()
                    .hover(move |d| d.bg(rgb(p.well)))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.shortcuts = Default::default();
                        s.shortcut_result(bindings::reset_all(), cx);
                    }))
            });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(4.))
            .child(search)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(px(11.5))
                            .text_color(rgb(p.muted))
                            .child(localized("点击按键可更改快捷键，按 Esc 取消")),
                    )
                    .child(reset),
            )
    }

    fn shortcut_entry(
        &self,
        title: &str,
        keys: &str,
        entry: Option<&bindings::Entry>,
        cx: &Context<Self>,
    ) -> Div {
        let p = palette(self.dark);
        let active = entry.is_some_and(|e| self.shortcuts.listening == Some(e.id));
        let changed = entry.is_some_and(|e| bindings::customized(e.id));
        let label = if active {
            localized("按下新快捷键…")
        } else {
            localized(keys)
        };
        let key = div()
            .flex_none()
            .min_w(px(32.))
            .h(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .px(px(7.))
            .bg(rgb(if active { p.wash } else { p.well }))
            .rounded(px(6.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(if active || changed { p.blue } else { p.text }))
            .border_1()
            .border_color(if changed || active {
                rgb(p.blue)
            } else {
                rgba(0)
            })
            .child(label);
        let mut buttons = div().flex_none().flex().items_center().gap(px(6.));
        if let Some(e) = entry {
            let id = e.id;
            if changed && !active {
                buttons = buttons.child(
                    div()
                        .id((id, 0usize))
                        .cursor_pointer()
                        .size(px(23.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(move |d| d.bg(rgb(p.well)))
                        .child(glyph("undo", 13., p.muted))
                        .tooltip(tooltip(
                            &format!("{} · {}", localized("恢复默认"), e.default),
                            self.dark,
                        ))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.shortcuts = Default::default();
                            s.shortcut_result(bindings::reset(id), cx);
                        })),
                );
            }
            buttons = buttons.child(
                key.id((id, 1usize))
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgb(p.wash)).text_color(rgb(p.blue)))
                    .when(active, |d| {
                        d.on_mouse_down_out(cx.listener(move |s, _, _, cx| {
                            if s.shortcuts.listening == Some(id) {
                                s.shortcuts = Default::default();
                                cx.notify();
                            }
                        }))
                    })
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.shortcuts = State {
                            listening: (!active).then_some(id),
                            error: None,
                        };
                        s.status.clear();
                        s.focus.focus(w);
                        cx.notify();
                    })),
            );
        } else {
            buttons = buttons.child(key);
        }
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(34.))
                    .gap(px(12.))
                    .child(div().min_w_0().flex_1().child(localized(title)))
                    .child(buttons),
            )
            .when(active, |d| {
                d.when_some(self.shortcuts.error.as_ref(), |d, error| {
                    d.child(
                        div()
                            .pb(px(5.))
                            .text_size(px(11.5))
                            .text_color(rgb(if self.dark { 0xff9488 } else { 0xb23426 }))
                            .child(error.clone()),
                    )
                })
            })
    }

    pub(super) fn shortcuts_page(&self, cx: &Context<Self>) -> Div {
        let mut page = div()
            .flex_none()
            .flex()
            .flex_col()
            .w_full()
            .child(self.shortcut_search(cx));
        let query = normalized(&self.field.text);
        let mut groups = Vec::new();
        for name in bindings::ENTRIES
            .iter()
            .map(|e| e.group)
            .chain(REFERENCE.iter().map(|r| r.0))
        {
            if !groups.contains(&name) {
                groups.push(name)
            }
        }
        let mut found = false;
        for name in groups {
            let mut rows = div().flex_none().flex().flex_col();
            let mut has_match = false;
            for entry in bindings::ENTRIES.iter().filter(|e| e.group == name) {
                let keys = bindings::label(entry.id);
                if matches_query(&query, name, entry.title, &keys) {
                    rows = rows.child(self.shortcut_entry(entry.title, &keys, Some(entry), cx));
                    has_match = true;
                }
            }
            for &(group, title, key) in REFERENCE {
                if name != group {
                    continue;
                }
                if matches_query(&query, name, title, key) {
                    rows = rows.child(self.shortcut_entry(title, key, None, cx));
                    has_match = true;
                }
            }
            if has_match {
                found = true;
                let icon = match name {
                    "时间线" => "split",
                    "播放与导航" => "play",
                    "片段编辑" => "layers",
                    "项目与导出" => "export",
                    "录制取景" => "record",
                    _ => "keyboard",
                };
                let p = palette(self.dark);
                let header = div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .mt(px(5.))
                    .pb(px(7.))
                    .border_b_1()
                    .border_color(rgb(p.line))
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(glyph(icon, 14., p.muted))
                    .child(localized(name));
                page = page.child(self.group("").child(header).child(rows));
            }
        }
        page.when(!found, |d| {
            d.child(self.note("没有匹配的快捷键").mt(px(20.)))
        })
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/ShortcutSettingsTests.rs"]
mod tests;
