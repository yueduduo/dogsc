use super::*;
use actions::Command;

#[derive(Clone, Copy)]
pub(super) enum Menu {
    Primary(usize),
    Item(Track, usize),
    Keyboard(usize),
    Speed(usize),
    Add,
    Tracks,
    Keys,
    Markers,
    Marker(usize),
    Voice,
}

enum Row {
    Rule,
    Item(String, String, Option<Command>),
}

impl Command {
    fn binding(self) -> Option<&'static str> {
        use Command as C;
        Some(match self {
            C::Tool(0) => "select",
            C::Tool(1) => "blade",
            C::Tool(2) => "hand",
            C::Undo => "undo",
            C::Redo => "redo",
            C::Cut => "cut",
            C::Copy => "copy",
            C::Duplicate => "duplicate",
            C::Paste => "paste",
            C::Attributes => "attributes",
            C::Delete | C::DeleteGroup | C::MarkerAction(marker_edit::Command::Remove(_)) => {
                "remove"
            }
            C::Ripple(true) => "trim_before",
            C::Ripple(false) => "trim_after",
            C::Split => "split",
            C::Assist => "assistant",
            C::Snap => "snap",
            C::Menu(Menu::Markers) | C::Mark => "marker",
            C::Zoom(level) if level == -View::MAX_LEVEL => "fit",
            _ => return None,
        })
    }
}

fn item(title: impl Into<String>, hint: &'static str, cmd: Command, enabled: bool) -> Row {
    let hint = cmd
        .binding()
        .map(bindings::label)
        .unwrap_or_else(|| hint.into());
    Row::Item(title.into(), hint, enabled.then_some(cmd))
}

impl Workspace {
    fn menu_rows(&self, menu: Menu) -> Vec<Row> {
        let p = &self.project;
        let t = &self.timeline;
        let edit = !t.locks.contains(&Track::Clip);
        use Command as C;
        let deletion = |lane, i, label: &str, enabled| {
            if let Some(group) = t
                .multiple
                .as_ref()
                .filter(|s| s.len() > 1 && s.contains((lane, i)))
            {
                item(
                    format!("删除所选 {} 个片段", group.len()),
                    "",
                    C::DeleteGroup,
                    group.can_delete(p, &t.locks),
                )
            } else {
                item(label, "", C::Delete, enabled)
            }
        };
        match menu {
            Menu::Markers => {
                let mut rows = vec![
                    Row::Item(
                        format!("录制标记   {}", p.markers.len()),
                        String::new(),
                        None,
                    ),
                    item(
                        if markers::current(p, self.position).is_some() {
                            "删除录制标记"
                        } else {
                            "添加录制标记"
                        },
                        "",
                        C::Mark,
                        true,
                    ),
                    Row::Rule,
                ];
                if p.markers.is_empty() {
                    rows.push(Row::Item(
                        format!("双击时间尺或按 {} 添加标记", bindings::label("marker")),
                        String::new(),
                        None,
                    ));
                }
                for (i, m) in p.markers.iter().enumerate() {
                    let b = m.end(p.duration());
                    let stamp = if b > m.time {
                        format!("{}–{}", clock(m.time), clock(b))
                    } else {
                        clock(m.time)
                    };
                    rows.push(item(
                        format!(
                            "{}     {}",
                            m.label().chars().take(26).collect::<String>(),
                            stamp
                        ),
                        "",
                        C::MarkerAction(marker_edit::Command::Select(i)),
                        true,
                    ));
                }
                if !p.markers.is_empty() {
                    rows.push(Row::Rule);
                    rows.push(item(
                        "清除所有标记",
                        "",
                        C::MarkerAction(marker_edit::Command::Clear),
                        true,
                    ));
                }
                rows
            }
            Menu::Marker(i) if i < p.markers.len() => {
                use marker_edit::Command as M;
                let m = &p.markers[i];
                let range = m.end(p.duration()) > m.time;
                let mut rows = vec![
                    item(
                        format!("定位到 {}", m.label().chars().take(26).collect::<String>()),
                        "",
                        C::MarkerAction(M::Select(i)),
                        true,
                    ),
                    item(
                        if range {
                            "收起为单点标记"
                        } else {
                            "展开为范围标记"
                        },
                        "Shift",
                        C::MarkerAction(M::Range(i)),
                        true,
                    ),
                ];
                if range {
                    rows.push(item(
                        if self.controls.looping {
                            "停止循环"
                        } else {
                            "循环播放此范围"
                        },
                        "",
                        C::MarkerAction(M::Loop(i)),
                        true,
                    ));
                    rows.push(item(
                        "预渲染标记范围",
                        "",
                        C::MarkerAction(M::Preview(i)),
                        t.preview.is_none(),
                    ));
                }
                rows.push(Row::Rule);
                rows.push(item("删除标记", "", C::MarkerAction(M::Remove(i)), true));
                rows.push(item("清除所有标记", "", C::MarkerAction(M::Clear), true));
                rows
            }
            Menu::Primary(i) if i < p.segments.len() => {
                let start = main::start_of(p, i);
                let end = start + p.segments[i].length();
                let inside = edit && self.position > start + 1e-6 && self.position < end - 1e-6;
                let copied = matches!(
                    t.clipboard.as_ref().and_then(Clipboard::single),
                    Some(Selection::Clip(_))
                );
                let group = t
                    .multiple
                    .as_ref()
                    .filter(|s| s.len() > 1 && s.contains((Track::Clip, i)));
                let mut rows = vec![
                    item(
                        if group.is_some() {
                            "复制所选片段"
                        } else {
                            "复制片段"
                        },
                        "",
                        C::Copy,
                        true,
                    ),
                    item(
                        "制作副本",
                        "",
                        C::Duplicate,
                        edit && group.is_none_or(|s| !s.locked(&t.locks)),
                    ),
                    item("粘贴片段", "", C::Paste, t.clipboard.is_some()),
                    item(
                        if copied {
                            "粘贴属性"
                        } else {
                            "粘贴属性（请先复制一个片段）"
                        },
                        "",
                        C::Attributes,
                        copied && edit,
                    ),
                    Row::Rule,
                    item("预渲染此片段", "", C::Preview, t.preview.is_none()),
                    item(
                        "复制到画面叠加",
                        "",
                        C::Overlay,
                        !t.locks.contains(&Track::Video),
                    ),
                    item(
                        "分离音频",
                        "",
                        C::Detach,
                        edit && main::has_audio(p, i) && !t.locks.contains(&Track::Sound),
                    ),
                    Row::Rule,
                    item("在播放头处分割", "", C::Split, inside),
                    Row::Rule,
                    item("片段速度", "›", C::Menu(Menu::Speed(i)), edit),
                    Row::Rule,
                    item("波纹删除播放头之前", "", C::Ripple(true), inside),
                    item("波纹删除播放头之后", "", C::Ripple(false), inside),
                ];
                let mut gap = false;
                for boundary in [i, i + 1] {
                    let Some(change) = main::junction(p, boundary) else {
                        continue;
                    };
                    if !gap {
                        rows.push(Row::Rule);
                        gap = true;
                    }
                    let side = if boundary == i { "前" } else { "后" };
                    let title = match change {
                        main::Junction::Merge => format!("合并与{side}一片段"),
                        main::Junction::Restore(s) => {
                            let time = s.duration;
                            format!(
                                "还原{side}侧剪切缺口（已剪 {}:{:05.2}）",
                                (time / 60.) as usize,
                                time % 60.
                            )
                        }
                    };
                    rows.push(item(title, "", C::Repair(boundary), edit));
                }
                rows.push(Row::Rule);
                rows.push(deletion(
                    Track::Clip,
                    i,
                    "删除主片段",
                    edit && p.segments.len() > 1,
                ));
                rows
            }
            Menu::Speed(i) if i < p.segments.len() => {
                let rate = p.segments[i].speed;
                let mut rows = vec![
                    item("‹  片段速度", "", C::Menu(Menu::Primary(i)), true),
                    Row::Rule,
                ];
                for r in main::rates(rate) {
                    let current = (r - rate).abs() < 1e-6;
                    rows.push(item(
                        format!("{r}×"),
                        if current { "✓" } else { "" },
                        C::Rate(r),
                        edit && !current,
                    ));
                }
                rows.push(Row::Rule);
                rows.push(Row::Item(
                    "按住 Ctrl 拖右端自由变速".into(),
                    String::new(),
                    None,
                ));
                rows
            }
            Menu::Item(Track::Keyboard, i) => {
                use keyboard::KeyAction as K;
                let Some(&clip) = p.keyboard_clips().get(i) else {
                    return Vec::new();
                };
                let edit = !t.locks.contains(&Track::Keyboard);
                let action = |op: K| item(op.title(clip), "", C::Keyboard(i, op), edit);
                let mut rows = vec![
                    item(K::Select.title(clip), "", C::Menu(Menu::Keyboard(i)), true),
                    Row::Rule,
                    action(K::Show),
                ];
                if clip.activity == crate::keyboard::Activity::Typing {
                    rows.push(action(K::Mute))
                }
                rows.push(action(K::Remove));
                rows.push(Row::Rule);
                rows.push(item(
                    K::Preview.title(clip),
                    "",
                    C::Keyboard(i, K::Preview),
                    t.preview.is_none(),
                ));
                rows
            }
            Menu::Item(lane, i) => {
                let edit = !t.locks.contains(&lane);
                let copied = matches!(
                    (t.clipboard.as_ref().and_then(Clipboard::single), lane),
                    (Some(Selection::Motion(_)), Track::Motion)
                        | (Some(Selection::Video(_)), Track::Video)
                        | (Some(Selection::Zoom(_)), Track::Zoom)
                        | (Some(Selection::Audio(_)), Track::Sound)
                        | (Some(Selection::Sticker(_)), Track::Sticker)
                        | (Some(Selection::Mask(_)), Track::Mask)
                );
                let group = t
                    .multiple
                    .as_ref()
                    .filter(|s| s.len() > 1 && s.contains((lane, i)));
                vec![
                    item(
                        if group.is_some() {
                            "复制所选片段"
                        } else {
                            "复制片段"
                        },
                        "",
                        C::Copy,
                        true,
                    ),
                    item(
                        "制作副本",
                        "",
                        C::Duplicate,
                        edit && group.is_none_or(|s| !s.locked(&t.locks)),
                    ),
                    item("粘贴片段", "", C::Paste, t.clipboard.is_some()),
                    item("粘贴属性", "", C::Attributes, copied && edit),
                    Row::Rule,
                    deletion(
                        lane,
                        i,
                        match lane {
                            Track::Zoom => "删除缩放动画",
                            Track::Motion => "删除动画",
                            Track::Sound => "删除音频",
                            Track::Subtitle => "删除字幕",
                            Track::Mask => "删除遮罩",
                            _ => "删除叠加片段",
                        },
                        edit,
                    ),
                ]
            }
            Menu::Tracks => {
                let mut rows = Vec::new();
                for row in lanes(p, track(self.active), &[]) {
                    let clip = row.tab == Track::Clip;
                    let visible = if clip {
                        !t.waves_only
                    } else {
                        !t.hidden.contains(&row.tab)
                    };
                    rows.push(item(
                        if clip { "画面缩略图" } else { row.name },
                        if visible { "✓" } else { "" },
                        C::Toggle(row.tab),
                        true,
                    ));
                }
                rows.push(Row::Rule);
                rows.push(item("全部显示", "", C::Show, true));
                rows
            }
            Menu::Add => vec![
                item(
                    "在播放头添加字幕",
                    "",
                    C::Subtitle,
                    !t.locks.contains(&Track::Subtitle) && self.position + 0.02 < p.duration(),
                ),
                item("在播放头定格 2 秒", "", C::Freeze, edit),
                item("添加标记", "", C::Mark, true),
            ],
            Menu::Voice => vec![item(
                "从播放头开始录制麦克风旁白",
                "",
                C::Voice,
                self.position < p.duration() && !t.locks.contains(&Track::Sound),
            )],
            Menu::Keys => {
                let mut rows = vec![
                    item("自定义快捷键…", "Ctrl+/", C::Shortcuts, true),
                    Row::Rule,
                ];
                for entry in bindings::ENTRIES {
                    rows.push(Row::Item(
                        entry.title.into(),
                        bindings::label(entry.id),
                        None,
                    ));
                }
                rows.push(Row::Rule);
                rows.extend(
                    [
                        ("创建范围标记", "Alt 或 Shift+拖动标记"),
                        ("编辑标记名称", "双击标记"),
                        ("循环标记范围", "右键范围标记"),
                        ("缩放时间线", "Ctrl+滚轮"),
                        ("缩放界面", "Ctrl++ 或 Ctrl+-"),
                        ("恢复界面比例", "Ctrl+0"),
                        ("调整轨高", "拖动左侧轨道分隔线"),
                        ("恢复轨高", "双击左侧轨道分隔线"),
                        ("拖动主片段排序", "Shift+拖动"),
                        ("拖动右端变速", "Ctrl+拖动"),
                        ("逐个增减选择", "Ctrl+点击"),
                        ("连续选择", "Shift+点击"),
                        ("框选片段", "拖动轨道空白处"),
                        ("成组移动", "拖动已多选的片段"),
                        ("选取主轨区间", "Shift+拖动时间尺"),
                        ("取消编辑", "Esc"),
                    ]
                    .into_iter()
                    .map(|(a, b)| Row::Item(a.into(), b.into(), None)),
                );
                rows
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn timeline_popup(
        &self,
        menu: Menu,
        position: Point<Pixels>,
        cx: &Context<Self>,
    ) -> AnyElement {
        if let Menu::Keyboard(index) = menu {
            return self.keyboard_popup(index, position, cx);
        }
        let target = match menu {
            Menu::Primary(i) | Menu::Speed(i) => Some(i),
            _ => None,
        };
        let p = palette(self.dark);
        let mut list = div()
            .id("timeline-popup")
            .flex()
            .flex_col()
            .occlude()
            .max_h(ui(538.))
            .overflow_y_scroll()
            .p(ui(4.))
            .rounded(ui(10.))
            .shadow_lg()
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.line))
            .text_size(ui(11.))
            .line_height(ui(16.))
            .on_mouse_down_out(cx.listener(|e, _, _, cx| {
                e.timeline.menu = None;
                cx.notify();
            }));
        for (i, row) in self.menu_rows(menu).into_iter().enumerate() {
            let Row::Item(name, hint, cmd) = row else {
                list = list.child(div().h(ui(1.)).my(ui(3.)).mx(ui(8.)).bg(rgb(p.line)));
                continue;
            };
            let enabled = cmd.is_some() || matches!(menu, Menu::Keys);
            let hover_color = if self.dark { 0x0a1c30 } else { 0xffffff };
            let label = |value: String| {
                div()
                    .when(cmd.is_some(), |b| {
                        b.group_hover("menu-row", move |s| s.text_color(rgb(hover_color)))
                    })
                    .child(value)
            };
            let mut button = div()
                .id(("timeline-action", i))
                .flex_none()
                .group("menu-row")
                .flex()
                .items_center()
                .justify_between()
                .rounded(ui(5.))
                .gap(ui(14.))
                .px(ui(8.))
                .h(ui(21.))
                .text_color(rgb(if enabled { p.text } else { p.muted }))
                .when(!enabled, |b| b.opacity(0.7))
                .child(label(name))
                .child(label(hint).text_size(ui(10.)).opacity(0.8));
            if let Some(cmd) = cmd {
                button = button
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.blue)).text_color(rgb(hover_color)))
                    .on_click(cx.listener(move |e, _, _, cx| {
                        if let Menu::Item(lane, i) = menu {
                            let member = e
                                .timeline
                                .multiple
                                .as_ref()
                                .is_some_and(|s| s.len() > 1 && s.contains((lane, i)));
                            if !member
                                || !matches!(
                                    cmd,
                                    Command::Copy
                                        | Command::Duplicate
                                        | Command::Attributes
                                        | Command::DeleteGroup
                                )
                            {
                                e.tab(tab(lane), Some(i));
                            }
                        }
                        e.timeline_command(cmd, target, position, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }));
            }
            list = list.child(button);
        }
        deferred(
            anchored()
                .position(position)
                .snap_to_window_with_margin(ui(6.))
                .child(list),
        )
        .with_priority(1)
        .into_any_element()
    }

    fn timeline_slider(&self, cx: &Context<Self>) -> Stateful<Div> {
        let fraction = (-self.timeline.view.span.log2() / View::MAX_LEVEL) as f32;
        let p = palette(self.dark);
        let measured = std::rc::Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let assign = measured.clone();
        let apply = move |e: &mut Workspace, pos: Point<Pixels>| {
            let rect = measured.get();
            let value =
                (f32::from(pos.x - rect.left()) / f32::from(rect.size.width).max(1.)).clamp(0., 1.);
            e.timeline.view.zoom(
                value as f64 * View::MAX_LEVEL,
                e.position / e.project.duration(),
            );
        };
        let start = apply.clone();
        div()
            .id("timeline-zoom")
            .relative()
            .flex_none()
            // Inset both ends by the knob radius. Its outer edge stays
            // inside the same 72pt slot at either zoom limit.
            .mx(ui(5.))
            .w(ui(62.))
            .h(ui(20.))
            .cursor_pointer()
            .tooltip(controls::tooltip(
                "缩放时间线 · Ctrl+滚轮 · 双击显示全部",
                self.dark,
            ))
            .child(
                div()
                    .absolute()
                    .w_full()
                    .h(ui(2.5))
                    .top(ui(8.75))
                    .bg(rgb(if self.dark { p.line } else { 0xdadbdc }))
                    .rounded_full()
                    .child(
                        div()
                            .h_full()
                            .w(relative(fraction))
                            .bg(rgb(p.blue))
                            .rounded_full(),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top(ui(5.))
                    .left(relative(fraction))
                    .ml(ui(-5.))
                    .size(ui(10.))
                    .rounded_full()
                    .bg(rgb(0xffffff))
                    .border_1()
                    .border_color(rgb(0xeeeeef))
                    .shadow_sm(),
            )
            .child(
                canvas(move |b, _, _| assign.set(b), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, ev: &MouseDownEvent, _, cx| {
                    e.timeline.adjusting = true;
                    if ev.click_count >= 2 {
                        e.timeline.view.zoom(0., 0.);
                    } else {
                        start(e, ev.position);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |e, ev: &MouseMoveEvent, _, cx| {
                if e.timeline.adjusting && ev.dragging() {
                    apply(e, ev.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|e, _, _, _| e.timeline.adjusting = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|e, _, _, _| e.timeline.adjusting = false),
            )
    }

    pub(super) fn timeline_toolbar(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        use Command as C;
        let p = palette(self.dark);
        let dark = self.dark;
        let t = &self.timeline;
        let button = |name: &'static str, hint: &str, cmd: C, active: bool, enabled: bool| {
            let color = if active || name == "ai" {
                p.blue
            } else if !enabled {
                p.muted
            } else {
                p.text
            };
            let size = match name {
                "timeline-minus" => 10.,
                "timeline-plus" if matches!(cmd, C::Zoom(_)) => 11.,
                "microphone" | "ai" | "keyboard" => 13.,
                _ => 12.,
            };
            let segmented = matches!(cmd, C::Tool(_) | C::Waves(_));
            let color = if active && segmented { p.text } else { color };
            let mut b = div()
                .id((ElementId::from("timeline-tool"), hint.to_owned()))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .size(ui(22.))
                .rounded(ui(6.))
                .tooltip(controls::tooltip(
                    &cmd.binding().map_or_else(
                        || hint.to_owned(),
                        |id| format!("{hint} · {}", bindings::label(id)),
                    ),
                    dark,
                ))
                .when(active && !segmented, |b| b.bg(rgb(p.wash)))
                .when(active && segmented, |b| {
                    b.bg(rgb(if dark { 0x505259 } else { 0xffffff }))
                        .shadow_sm()
                })
                .child(glyph(name, size, color));
            if enabled {
                b = b
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.well)))
                    .on_click(cx.listener(move |e, _, w, cx| {
                        e.timeline_command(cmd, None, w.mouse_position(), cx);
                        cx.notify();
                    }));
            } else {
                b = b.opacity(0.30);
            }
            b
        };
        let group = || {
            div()
                .flex()
                .items_center()
                .gap(ui(4.25))
                .h(ui(23.))
                .rounded(ui(7.))
                .bg(rgb(p.well))
                .px(ui(2.))
        };
        let divider = || {
            div()
                .flex_none()
                .w(ui(1.))
                .h(ui(12.))
                .mx(ui(5.))
                .bg(rgb(p.line))
        };
        let (current, source) = self.project.locate(self.position);
        let clip = &self.project.segments[current];
        let split = if self.active == Tab::Keyboard {
            !t.locked(Tab::Keyboard)
                && self.selected.is_some_and(|i| {
                    self.project.keyboard_clips().get(i).is_some_and(|hint| {
                        self.position - hint.start >= 0.05 && hint.end - self.position >= 0.05
                    })
                })
        } else {
            !t.locks.contains(&Track::Clip)
                && source - clip.start > 1e-6
                && clip.start + clip.duration - source > 1e-6
        };
        let active = track(self.active);
        let delete = t.markers.selected.is_some()
            || t.multiple.as_ref().map_or_else(
                || {
                    !t.locks.contains(&active)
                        && (self.selected.is_some()
                            || active == Track::Clip && self.project.segments.len() > 1)
                },
                |s| s.can_delete(&self.project, &t.locks),
            );
        let zoomed = t.view.span < 1.;
        let mut bar = div()
            .flex()
            .w_full()
            .flex_none()
            .items_center()
            .gap(ui(1.))
            .pl(ui(9.))
            .pr(ui(7.))
            .h(ui(TOOLBAR))
            .pt(ui(1.))
            .border_y_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.panel))
            .child(
                group()
                    .child(button("cursor", "选择", C::Tool(0), t.tool == 0, true))
                    .child(button(
                        "scissors",
                        "分割工具",
                        C::Tool(1),
                        t.tool == 1,
                        true,
                    ))
                    .child(button("hand", "拖动时间线", C::Tool(2), t.tool == 2, true)),
            )
            .child(divider().mx(ui(2.75)))
            .child(button(
                "edit-undo-symbolic",
                "撤销",
                C::Undo,
                false,
                !self.undo.is_empty(),
            ))
            .child(button(
                "edit-redo-symbolic",
                "重做",
                C::Redo,
                false,
                !self.redo.is_empty(),
            ))
            .child(divider())
            .child(button("split", "分割", C::Split, false, split))
            .child(button(
                "edit-copy-symbolic",
                "复制片段",
                C::Copy,
                false,
                self.active != Tab::Keyboard,
            ))
            .child(button(
                "timeline-trash",
                if t.multiple.as_ref().is_some_and(|s| s.len() > 1) {
                    "删除所选片段"
                } else {
                    "删除"
                },
                C::Delete,
                false,
                delete,
            ))
            .child(
                button(
                    "bookmark-new-symbolic",
                    "录制标记 · 在播放头添加或移除",
                    C::Menu(Menu::Markers),
                    markers::current(&self.project, self.position).is_some()
                        || matches!(t.menu, Some((Menu::Markers, _))),
                    true,
                )
                .ml(ui(0.5)),
            )
            .child(
                button(
                    "timeline-plus",
                    "添加到时间线",
                    C::Menu(Menu::Add),
                    false,
                    true,
                )
                .ml(ui(1.5)),
            )
            .child(
                button(
                    "microphone",
                    if t.voice.is_some() {
                        "停止并添加旁白"
                    } else {
                        "补录旁白"
                    },
                    if t.voice.is_some() {
                        C::Voice
                    } else {
                        C::Menu(Menu::Voice)
                    },
                    t.voice.is_some(),
                    true,
                )
                .ml(ui(2.)),
            )
            .child(divider())
            .child(
                button("ai", "AI 剪辑", C::Assist, false, true)
                    .w(ui(61.))
                    .justify_start()
                    .pl(ui(8.5))
                    .gap(ui(4.))
                    .text_size(ui(10.))
                    .text_color(rgb(p.text))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("AI 剪辑"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(ui(6.))
                    .truncate()
                    .text_size(ui(10.))
                    .text_color(rgb(if t.voice.is_some() { 0xdb4132 } else { p.muted }))
                    .child(if self.status.is_empty() {
                        t.visible_selection()
                            .filter(|s| s.len() > 1)
                            .map(|s| format!("已选 {} 个片段", s.len()))
                            .unwrap_or_default()
                    } else {
                        self.status.clone()
                    }),
            );
        if f32::from(window.viewport_size().width) >= 700. * self.layout.zoom {
            bar = bar
                .child(
                    group()
                        .child(button(
                            "image-x-generic-symbolic",
                            "主轨画面和波形",
                            C::Waves(false),
                            !t.waves_only,
                            true,
                        ))
                        .child(button(
                            "waveform",
                            "主轨仅波形",
                            C::Waves(true),
                            t.waves_only,
                            true,
                        )),
                )
                .child(
                    button("magnet", "吸附到片段、标记和播放头", C::Snap, t.snap, true)
                        .ml(ui(4.))
                        .mr(ui(1.5)),
                )
                .child(button(
                    "timeline-eye",
                    "显示全部轨道",
                    C::Show,
                    t.hidden.is_empty() && !t.waves_only,
                    true,
                ))
                .child(divider().mx(ui(7.)));
        }
        bar.child(button(
            "fit",
            "显示整条时间线 · 双击缩放滑块",
            C::Zoom(-View::MAX_LEVEL),
            false,
            zoomed,
        ))
        .child(
            button(
                "timeline-minus",
                "缩小时间线 · Ctrl+向下滚轮",
                C::Zoom(-1.5_f64.log2()),
                false,
                zoomed,
            )
            .ml(ui(1.5)),
        )
        .child(self.timeline_slider(cx))
        .child(
            button(
                "timeline-plus",
                "放大时间线 · Ctrl+向上滚轮",
                C::Zoom(1.5_f64.log2()),
                false,
                t.view.span > View::MIN_SPAN,
            )
            .mr(ui(1.)),
        )
        .child(button(
            "keyboard",
            "快捷键与操作指南 · Ctrl+/",
            C::Menu(Menu::Keys),
            false,
            true,
        ))
        .into_any_element()
    }
}
