//! A hint belongs to the recorded source occurrence. Its edges are editable,
//! while dragging its centre never moves it into unrelated source footage.
use super::*;
use crate::keyboard::{Activity, Clip};

#[derive(Clone, Copy, PartialEq)]
pub(in crate::workspace) enum KeyAction {
    Show,
    Mute,
    Remove,
    TrimStart,
    TrimEnd,
    Split,
    Select,
    Preview,
}

impl KeyAction {
    pub(in crate::workspace) fn title(self, clip: Clip) -> &'static str {
        match self {
            Self::Show if clip.hidden => "显示这处提示",
            Self::Show => "隐藏这处提示",
            Self::Mute if clip.muted => "恢复这处按键声",
            Self::Mute => "静音这处按键声",
            Self::Remove => "移除此处按键",
            Self::TrimStart => "从播放头开始",
            Self::TrimEnd => "在播放头结束",
            Self::Split => "分割按键提示",
            Self::Select => "管理按键",
            Self::Preview => "预渲染此处按键",
        }
    }
}

fn seek_target(clip: Clip, at: f64) -> f64 {
    if (clip.start..clip.end).contains(&at) {
        at
    } else {
        clip.start + 0.39f64.min((clip.end - clip.start) * 0.58)
    }
}

impl TimelineState {
    /// Swift opens the temporary editing lane only after an explicit reveal.
    /// Do not let the editor preference affect playback or the saved document.
    pub(in crate::workspace) fn for_project(project: &Project) -> Self {
        let mut state = Self::default();
        if project.has_keyboard_activity() {
            state.hidden.push(Track::Keyboard);
        }
        state
    }
}

fn apply(p: &mut Project, i: usize, c: Clip, op: KeyAction, at: f64) -> EditResult<Option<usize>> {
    use KeyAction::*;
    if p.keyboard_clips().get(i) != Some(&c) {
        return Err("按键已变化，请重新选择".into());
    }
    match op {
        Select | Preview => return Ok(Some(i)),
        Show => p.edit_keyboard(i, !c.hidden, c.muted, false)?,
        Mute if c.activity == Activity::Typing => p.edit_keyboard(i, c.hidden, !c.muted, false)?,
        Mute => return Err("只有输入片段有打字声。".into()),
        Remove => {
            p.edit_keyboard(i, c.hidden, c.muted, true)?;
            return Ok(None);
        }
        TrimStart | TrimEnd | Split => {
            if at <= c.start || at >= c.end {
                return Err("请把播放头移到所选按键提示内。".into());
            }
            return p
                .adjust_keyboard(
                    i,
                    if op == TrimStart { at } else { c.start },
                    if op == TrimEnd { at } else { c.end },
                    (op == Split).then_some(at),
                )
                .map(Some);
        }
    }
    Ok(Some(i))
}

impl Workspace {
    pub(in crate::workspace) fn select_keyboard(&mut self, index: usize) {
        let Some(&clip) = self.project.keyboard_clips().get(index) else {
            return;
        };
        self.tab(Tab::Keyboard, Some(index));
        let at = seek_target(clip, self.position);
        if at != self.position {
            self.seek(at)
        }
    }
    pub(in crate::workspace) fn keyboard_action(&mut self, index: usize, action: KeyAction) {
        if action == KeyAction::Select {
            self.select_keyboard(index);
            return;
        }
        let Some(&clip) = self.project.keyboard_clips().get(index) else {
            return;
        };
        if action == KeyAction::Preview {
            if let Some(project) = marker_edit::range_project(&self.project, clip.start, clip.end) {
                if self.playing {
                    self.toggle_play()
                }
                self.timeline.preview = Some(media::ClipPreview::new(project));
            }
            return;
        }
        let mut next = None;
        let at = self.position;
        if self.edit(|p| {
            next = apply(p, index, clip, action, at)?;
            Ok(())
        }) {
            self.tab(Tab::Keyboard, next);
        }
    }
    pub(in crate::workspace) fn keyboard_lane_visible(&self) -> bool {
        !self.timeline.hidden.contains(&Track::Keyboard)
    }
    pub(in crate::workspace) fn toggle_keyboard_lane(&mut self) {
        self.timeline.toggle_track(Track::Keyboard);
        if !self.keyboard_lane_visible() && self.active == Tab::Keyboard {
            self.selected = None;
        }
    }

    pub(super) fn keyboard_press(&mut self, at: f64, scale: f64, ev: &MouseDownEvent) {
        let clips = self.project.keyboard_clips();
        let selected = self.selected.filter(|_| self.active == Tab::Keyboard);
        let right = ev.button == MouseButton::Right;
        let cut = self.timeline.tool == 1 || ev.modifiers.alt;
        let Some((index, &clip)) =
            keyboard_hit(&clips, at, scale, selected.filter(|_| !right && !cut))
        else {
            if !right {
                self.tab(Tab::Keyboard, None);
                self.seek(at);
            }
            return;
        };
        if right {
            self.timeline.menu = Some((Menu::Item(Track::Keyboard, index), ev.position));
            return;
        }
        if cut {
            self.tab(Tab::Keyboard, Some(index));
            self.seek(at);
            self.keyboard_action(index, KeyAction::Split);
            return;
        }
        let action = edge_at(clip, at, scale);
        if ev.click_count >= 2 {
            self.select_keyboard(index);
            self.timeline.menu = Some((Menu::Keyboard(index), ev.position));
        } else if let Some(action) = action.filter(|_| !self.timeline.locked(Tab::Keyboard)) {
            self.tab(Tab::Keyboard, Some(index));
            self.timeline.gesture = Some(Gesture::Edit(Drag {
                index,
                tab: Track::Keyboard,
                action,
                start: clip.start,
                end: clip.end,
                press_time: at,
                delta: 0.,
            }));
        } else if selected == Some(index) {
            self.seek(at);
        } else {
            self.select_keyboard(index);
        }
    }
}

fn edge_at(clip: Clip, at: f64, scale: f64) -> Option<Action> {
    let edge = (7. / scale).min((clip.end - clip.start) / 3.);
    if at - clip.start < edge {
        Some(Action::In)
    } else if clip.end - at < edge {
        Some(Action::Out)
    } else {
        None
    }
}

pub(super) fn hover(
    p: &Project,
    at: f64,
    scale: f64,
    selected: Option<usize>,
) -> Option<(usize, bool)> {
    let clips = p.keyboard_clips();
    let (i, &clip) = keyboard_hit(&clips, at, scale, selected)?;
    Some((i, edge_at(clip, at, scale).is_some()))
}

// Narrow clips draw their handles just outside the chip. Resolve the selected
// handle before testing neighbouring faces, including on high-DPI displays.
fn keyboard_hit(
    clips: &[Clip],
    at: f64,
    scale: f64,
    selected: Option<usize>,
) -> Option<(usize, &Clip)> {
    if let Some((i, c)) = selected.and_then(|i| clips.get(i).map(|c| (i, c))) {
        if (c.end - c.start) * scale < 30.
            && (c.start - 5.25 / scale..c.end + 5.25 / scale).contains(&at)
        {
            return Some((i, c));
        }
    }
    clips
        .iter()
        .enumerate()
        .rev()
        .find(|(_, c)| c.start <= at && at < c.end)
}

pub(super) fn bounded_delta(p: &Project, drag: Drag) -> f64 {
    let Some((lo, hi)) = p.keyboard_limits(drag.index) else {
        return 0.;
    };
    let (a, b) = drag.range(p.duration());
    match drag.action {
        Action::In => a.max(lo) - drag.start,
        Action::Out => b.min(hi) - drag.end,
        _ => 0.,
    }
}

impl Workspace {
    pub(super) fn keyboard_popup(
        &self,
        index: usize,
        position: Point<Pixels>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let clips = self.project.keyboard_clips();
        let Some(&clip) = clips.get(index) else {
            return Empty.into_any_element();
        };
        let p = palette(self.dark);
        let locked = self.timeline.locked(Tab::Keyboard);
        let revision = self.revision.clone();
        let button =
            |name: &'static str, hint: &'static str, op: KeyAction, idx: usize, enabled: bool| {
                let color = if op == KeyAction::Remove {
                    0xdd4333
                } else {
                    p.text
                };
                let rev = revision.clone();
                div()
                    .id((ElementId::from("key-action"), name))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(ui(21.))
                    .rounded(ui(5.))
                    .child(glyph(name, 12., color))
                    .tooltip(controls::tooltip(hint, self.dark))
                    .when(!enabled, |d| d.opacity(0.3))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.well)))
                            .on_click(cx.listener(move |e, _, _, cx| {
                                if e.revision != rev {
                                    e.timeline.menu = None;
                                    cx.notify();
                                    return;
                                }
                                e.keyboard_action(idx, op);
                                if op == KeyAction::Remove {
                                    e.timeline.menu = None
                                } else {
                                    e.timeline.gesture_revision.clone_from(&e.revision);
                                    e.timeline.menu = Some((Menu::Keyboard(idx), position));
                                }
                                cx.stop_propagation();
                                cx.notify();
                            }))
                    })
            };
        let action = |name, op: KeyAction| button(name, op.title(clip), op, index, !locked);
        let card = div()
            .id("keyboard-clip-menu")
            .occlude()
            .flex()
            .items_center()
            .gap(ui(3.))
            .rounded(ui(9.))
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.line))
            .shadow_lg()
            .p(ui(5.))
            .text_size(ui(10.))
            .text_color(rgb(p.text))
            .on_mouse_down_out(cx.listener(|e, _, _, cx| {
                e.timeline.menu = None;
                cx.notify()
            }))
            .child(button(
                "chevron-left",
                "上一处按键",
                KeyAction::Select,
                index.saturating_sub(1),
                index > 0,
            ))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(clip.activity.shortcut().unwrap_or("正在输入")),
            )
            .child(
                div()
                    .text_color(rgb(p.muted))
                    .ml(ui(2.))
                    .child(clock(clip.start)),
            )
            .child(button(
                "chevron-right",
                "下一处按键",
                KeyAction::Select,
                index + 1,
                index + 1 < clips.len(),
            ))
            .child(div().w(ui(1.)).h(ui(12.)).bg(rgb(p.line)))
            .child(action(
                if clip.hidden { "eye-off" } else { "eye" },
                KeyAction::Show,
            ))
            .when(clip.activity == Activity::Typing, |d| {
                d.child(action(
                    if clip.muted { "mute" } else { "volume" },
                    KeyAction::Mute,
                ))
            })
            .child(action("trash", KeyAction::Remove));
        deferred(
            anchored()
                .position(point(position.x, position.y - ui(42.)))
                .snap_to_window_with_margin(ui(5.))
                .child(card),
        )
        .with_priority(1)
        .into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/EditorKeyboardTimelineTests.rs"]
mod tests;
