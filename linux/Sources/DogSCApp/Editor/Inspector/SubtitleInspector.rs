//! The library and inspector both edit the same project-wide caption style.
//! Keep controls alive during a slider drag or IME composition.
use super::*;
use crate::project::SubtitleStyle;

const ENTRANCES: [(&str, &str); 5] = [
    ("none", "无"),
    ("fade", "淡入"),
    ("rise", "上浮"),
    ("pop", "弹出"),
    ("typewriter", "打字"),
];

pub(super) struct Panel {
    fields: Option<Fields>,
    styles: [Controls; 2],
}

struct Fields {
    inline: gtk::Entry,
    primary: gtk::Entry,
    secondary: gtk::Entry,
    translation: gtk::Box,
}

#[derive(Clone)]
struct Controls {
    family: gtk::ComboBoxText,
    bold: gtk::ToggleButton,
    color: gtk::ColorButton,
    code: gtk::Entry,
    size: gtk::Scale,
    background: gtk::Scale,
    margin: gtk::Scale,
    modes: Vec<gtk::ToggleButton>,
    secondary: gtk::Switch,
}

pub(super) fn hex(color: &gtk::ColorButton) -> String {
    let c = color.rgba();
    let ch = |v: f64| (v * 255.).round() as u8;
    format!(
        "#{:02X}{:02X}{:02X}",
        ch(c.red()),
        ch(c.green()),
        ch(c.blue())
    )
}

fn field_label(value: &str) -> gtk::Label {
    let caption = label(value);
    caption.style_context().add_class("cue-caption");
    caption
}

fn entry(value: &str) -> gtk::Entry {
    let input = gtk::Entry::new();
    input.set_width_chars(4);
    input.set_text(value);
    input
}

fn cue_icon(name: &str, size: i32) -> gtk::Image {
    let icon = crate::icons::icon(name, size);
    icon.style_context().add_class(name);
    icon
}

fn disclosure(panel: &gtk::Box, initial: bool, side: bool) -> gtk::Box {
    let header = gtk::ToggleButton::new();
    header.style_context().add_class("cue-disclosure");
    let row = gtk::Box::new(Horizontal, 5);
    if side {
        row.add(&cue_icon("subtitle", 12));
    }
    row.pack_start(&label("全部字幕的样式"), true, true, 0);
    let icon = gtk::Stack::new();
    icon.style_context().add_class("cue-chevron");
    if !side {
        icon.set_width_request(15);
    }
    icon.add_named(&cue_icon("chevron-down", 9), "shown");
    icon.add_named(&cue_icon("chevron-right", 9), "hidden");
    icon.show_all();
    row.add(&icon);
    header.add(&row);
    panel.add(&header);
    let body = gtk::Box::new(Vertical, 6);
    body.set_no_show_all(true);
    panel.add(&body);
    let controls = gtk::Box::new(Vertical, 6);
    body.add(&controls);
    let children = controls.clone();
    let toggle = move |show| {
        icon.set_visible_child_name(if show { "shown" } else { "hidden" });
        children.show_all();
        body.set_visible(show);
    };
    header.set_active(initial);
    toggle(initial);
    header.connect_toggled(move |b| toggle(b.is_active()));
    controls
}

// Keep the original GTK picker, including its keyboard navigation, language
// updates and popup. Only its theme-dependent solid arrow is replaced.
fn family_picker(family: &gtk::ComboBoxText) -> gtk::Overlay {
    let overlay = gtk::Overlay::new();
    overlay.style_context().add_class("cue-family");
    overlay.add(family);
    let arrow = cue_icon("chevron-down", 7);
    arrow.set_halign(gtk::Align::End);
    arrow.set_margin_end(6);
    overlay.add_overlay(&arrow);
    overlay.set_overlay_pass_through(&arrow, true);
    overlay
}

// GTK reserves space for two theme icons in a switch. Paint SkySwitchTrack
// inside that larger hit target and preserve GtkSwitch's accessible state,
// dragging and keyboard behavior. Each Swift point occupies 3/4 of a logical
// GTK pixel in the reference layout, independent of monitor scale.
fn language_switch() -> gtk::Switch {
    let toggle = gtk::Switch::new();
    toggle.set_valign(gtk::Align::Center);
    toggle.style_context().add_class("cue-language");
    toggle.connect_draw(|w, cr| {
        let flags = w.state_flags();
        let ink = w.style_context().color(flags);
        let width = 31. * 0.75;
        let height = 18. * 0.75;
        let x = w.allocated_width() as f64 - width;
        let y = (w.allocated_height() as f64 - height) / 2.;
        rounded(cr, (x, y, width, height), height / 2.);
        cr.set_source_rgba(ink.red(), ink.green(), ink.blue(), ink.alpha());
        let _ = cr.fill();
        let pressed = flags.contains(gtk::StateFlags::ACTIVE);
        let thumb = if pressed { 17. } else { 14. } * 0.75;
        let tx = x + if w.is_active() {
            width - thumb - 1.5
        } else {
            1.5
        };
        rounded(cr, (tx, y + 1.5, thumb, 10.5), 5.25);
        if w.is_active()
            && w.toplevel()
                .is_some_and(|t| t.style_context().has_class("dark"))
        {
            rgb(cr, 0x09182F);
        } else {
            cr.set_source_rgb(1., 1., 1.);
        }
        let _ = cr.fill();
        if w.has_visible_focus() {
            gtk::render_focus(&w.style_context(), cr, x, y, width, height);
        }
        Propagation::Stop
    });
    toggle
}

fn property_row(title: &str) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 7);
    row.style_context().add_class("cue-property");
    row.set_height_request(22);
    let name = field_label(title);
    name.set_width_request(48);
    // EditorPropertyRowMetrics allocates 64 pt to Chinese and 88 pt to
    // English. Reflow existing controls when the display language changes.
    name.connect_label_notify(|label| {
        label.set_width_request(if label.text().is_ascii() { 66 } else { 48 });
    });
    row.add(&name);
    row
}

fn percentage(
    h: &Handle,
    panel: &gtk::Box,
    title: &'static str,
    (min, max, reset): (f64, f64, f64),
    set: fn(&mut SubtitleStyle, f64),
) -> gtk::Scale {
    let row = property_row(title);
    let scale = gtk::Scale::with_range(Horizontal, min, max, 0.1);
    scale.set_margin_end(6);
    scale.set_draw_value(false);
    scale.set_has_origin(true);
    scale.set_digits(2);
    row.pack_start(&scale, true, true, 0);
    let value = entry("");
    value.set_valign(gtk::Align::Center);
    value.set_width_chars(3);
    value.set_max_width_chars(4);
    gtk::prelude::EntryExt::set_alignment(&value, 1.);
    value.style_context().add_class("cue-number");
    value.set_tooltip_text(Some("输入百分比并回车，双击滑条还原默认值"));
    row.add(&value);
    let target = scale.downgrade();
    let parse = move |v: &gtk::Entry| {
        if let Some(scale) = target.upgrade() {
            if let Ok(f) = v.text().trim().trim_end_matches('%').parse::<f64>() {
                if f.is_finite() {
                    scale.set_value(f.clamp(min, max));
                }
            }
            v.set_text(&format!("{:.0}%", scale.value()));
        }
    };
    value.connect_activate(parse.clone());
    value.connect_focus_out_event(move |v, _| {
        parse(v);
        Propagation::Proceed
    });
    scale.connect_button_press_event(move |s, e| {
        if e.event_type() == gdk::EventType::DoubleButtonPress && e.button() == 1 {
            s.set_value(reset);
            return Propagation::Stop;
        }
        Propagation::Proceed
    });
    let weak = h.clone();
    value.set_text(&format!("{min:.0}%"));
    scale.connect_value_changed(move |s| {
        value.set_text(&format!("{:.0}%", s.value()));
        apply(&weak, |e| {
            e.subtitle_change(title, |style| set(style, s.value() / 100.))
        });
    });
    panel.add(&row);
    scale
}

impl Controls {
    fn new(editor: &Editor, panel: &gtk::Box) -> Self {
        let h = &editor.handle;
        let row = gtk::Box::new(Horizontal, 5);
        let family = gtk::ComboBoxText::new();
        family.append(Some(""), "系统默认");
        family.set_tooltip_text(Some("字体"));
        for item in gtk::prelude::CellLayoutExt::cells(&family) {
            if let Ok(renderer) = item.downcast::<gtk::CellRendererText>() {
                renderer.set_ellipsize(pango::EllipsizeMode::End);
                renderer.set_width_chars(6);
            }
        }
        let mut names: Vec<_> = panel
            .pango_context()
            .list_families()
            .into_iter()
            .map(|f| f.name().to_string())
            .collect();
        if !editor.project.subtitle.font_family.is_empty() {
            names.push(editor.project.subtitle.font_family.clone());
        }
        names.sort_unstable();
        names.dedup();
        for name in names {
            family.append(Some(&name), &name);
        }
        let weak = h.clone();
        family.connect_changed(move |c| {
            if let Some(id) = c.active_id() {
                apply(&weak, |e| {
                    e.subtitle_change("字体", |s| s.font_family = id.to_string())
                });
            }
        });
        row.pack_start(&family_picker(&family), true, true, 0);
        let bold = gtk::ToggleButton::with_label("B");
        bold.style_context().add_class("cue-bold");
        bold.set_tooltip_text(Some("粗体"));
        let weak = h.clone();
        bold.connect_toggled(move |b| {
            apply(&weak, |e| {
                e.subtitle_change("粗体", |s| s.bold = b.is_active())
            })
        });
        row.add(&bold);
        panel.add(&row);
        let row = property_row("文字颜色");
        let well = gtk::Box::new(Horizontal, 2);
        well.style_context().add_class("cue-color");
        let color = gtk::ColorButton::new();
        if let Some(swatch) = color.child() {
            swatch.set_size_request(12, 12);
            swatch.set_valign(gtk::Align::Center);
            let picker = color.downgrade();
            swatch.connect_draw(move |w, cr| {
                let Some(button) = picker.upgrade() else {
                    return Propagation::Proceed;
                };
                let x = (w.allocated_width() as f64 - 12.) / 2.;
                let y = (w.allocated_height() as f64 - 12.) / 2.;
                let c = button.rgba();
                rounded(cr, (x, y, 12., 12.), 3.75);
                cr.set_source_rgb(c.red(), c.green(), c.blue());
                let _ = cr.fill_preserve();
                cr.set_source_rgba(0., 0., 0., 0.14);
                cr.set_line_width(1.5);
                cr.clip_preserve();
                let _ = cr.stroke();
                Propagation::Stop
            });
        }
        color.set_title("字幕文字颜色");
        let weak = h.clone();
        color.connect_color_set(move |c| {
            apply(&weak, |e| {
                e.subtitle_change("文字颜色", |s| s.color = hex(c))
            })
        });
        well.add(&color);
        let code = entry("");
        code.set_max_length(7);
        code.set_tooltip_text(Some("输入 #RRGGBB 并回车"));
        let weak = h.clone();
        let set_color = move |v: &gtk::Entry| {
            apply(&weak, |e| {
                if v.parent().is_none() {
                    return;
                }
                let text = v.text();
                let code = text.trim_start_matches('#');
                if code.len() == 6 && code.bytes().all(|b| b.is_ascii_hexdigit()) {
                    e.subtitle_change("文字颜色", |s| {
                        s.color = format!("#{}", code.to_ascii_uppercase())
                    });
                } else {
                    v.set_text(&e.project.subtitle.color);
                    e.note("请输入六位十六进制颜色，例如 #FFFFFF");
                }
            })
        };
        code.connect_activate(set_color.clone());
        code.connect_focus_out_event(move |v, _| {
            set_color(v);
            Propagation::Proceed
        });
        well.pack_start(&code, true, true, 0);
        row.pack_start(&well, true, true, 0);
        panel.add(&row);
        let size = percentage(h, panel, "字号", (2., 9., 3.), |s, v| s.font_scale = v);
        let background = percentage(h, panel, "底框", (0., 100., 100.), |s, v| {
            s.background_opacity = v
        });
        let margin = percentage(h, panel, "离底部", (2., 60., 5.), |s, v| {
            s.bottom_margin = v
        });
        let row = gtk::Box::new(Horizontal, 1);
        row.style_context().add_class("cue-motion");
        row.set_homogeneous(true);
        let mut modes = Vec::new();
        for (id, title) in ENTRANCES {
            let button = gtk::ToggleButton::with_label(title);
            button.set_focus_on_click(false);
            let weak = h.clone();
            button.connect_toggled(move |_| {
                apply(&weak, |e| {
                    e.subtitle_change("字幕动画", |s| s.entrance = id.to_owned())
                })
            });
            row.add(&button);
            modes.push(button);
        }
        panel.add(&row);
        let secondary = language_switch();
        let weak = h.clone();
        secondary.connect_active_notify(move |b| {
            apply(&weak, |e| {
                e.subtitle_change("显示第二语言", |s| s.show_secondary = b.is_active())
            })
        });
        let row = gtk::Box::new(Horizontal, 6);
        row.style_context().add_class("cue-property");
        row.set_height_request(22);
        let caption = field_label("显示第二语言");
        caption.set_mnemonic_widget(Some(&secondary));
        row.pack_start(&caption, true, true, 0);
        row.add(&secondary);
        panel.add(&row);
        panel.show_all();
        let controls = Self {
            family,
            bold,
            color,
            code,
            size,
            background,
            margin,
            modes,
            secondary,
        };
        controls.update(&editor.project.subtitle);
        controls
    }

    fn update(&self, style: &SubtitleStyle) {
        self.family.set_active_id(Some(&style.font_family));
        self.bold.set_active(style.bold);
        if let Ok(value) = gdk::RGBA::parse(&style.color) {
            self.color.set_rgba(&value);
            self.code.set_text(&style.color);
        }
        self.size.set_value(style.font_scale * 100.);
        self.background.set_value(style.background_opacity * 100.);
        self.margin.set_value(style.bottom_margin * 100.);
        for (button, (id, _)) in self.modes.iter().zip(ENTRANCES) {
            button.set_active(id == style.entrance);
        }
        self.secondary.set_active(style.show_secondary);
    }
}

fn select_cue(editor: &mut Editor, index: usize, focus: bool) {
    if let Some(cue) = editor.project.cues.get(index) {
        if editor.position < cue.start || editor.position >= cue.end {
            editor.seek(cue.start + 0.01_f64.min((cue.end - cue.start) / 2.), false);
        }
        editor.tab(Tab::Subtitle, Some(index));
        if focus {
            if let Some(fields) = editor
                .subtitle_panel
                .borrow()
                .as_ref()
                .and_then(|p| p.fields.as_ref())
            {
                fields.inline.grab_focus();
                fields.inline.set_position(-1);
            }
        }
    }
}

fn range_control(editor: &Editor, index: usize, cue: &Cue) -> gtk::MenuButton {
    let timing = gtk::MenuButton::new();
    timing.set_label(&format!("{} – {}", clock(cue.start), clock(cue.end)));
    timing.set_halign(gtk::Align::Start);
    timing.style_context().add_class("cue-time");
    timing.set_tooltip_text(Some("修改字幕的开始与结束时间"));
    let popup = gtk::Popover::new(None::<&gtk::Widget>);
    let rows = gtk::Box::new(Vertical, 6);
    rows.set_margin(10);
    let start = spin(
        &rows,
        "开始 (秒)",
        cue.start,
        0.,
        editor.project.duration(),
        0.01,
        3,
    );
    let end = spin(
        &rows,
        "结束 (秒)",
        cue.end,
        0.,
        editor.project.duration(),
        0.01,
        3,
    );
    let error = label("");
    rows.add(&error);
    primary(&editor.handle, &rows, "应用时间", move |e| {
        let (a, b) = (start.value(), end.value());
        if a >= b {
            error.set_text("开始时间需要早于结束时间");
            return;
        }
        if e.active != Tab::Subtitle || e.selected != Some(index) {
            return;
        }
        if e.locked_tracks.contains(&Tab::Subtitle) {
            error.set_text("请先解锁字幕轨道");
            return;
        }
        let mut to = index;
        e.edit((a + b) / 2., |p| {
            let mut cue = p.cues.remove(index);
            cue.start = a;
            cue.end = b;
            to = p.cues.partition_point(|c| c.start <= a);
            p.cues.insert(to, cue);
            Ok(())
        });
        select_cue(e, to, false);
    });
    popup.add(&rows);
    rows.show_all();
    timing.set_popover(Some(&popup));
    timing
}

fn new_range(project: &Project, time: f64) -> Option<(f64, f64)> {
    let mut start = time.clamp(0., (project.duration() - 0.3).max(0.));
    let mut end = project.duration();
    for cue in &project.cues {
        if cue.start > start {
            end = end.min(cue.start);
            break;
        }
        start = start.max(cue.end);
    }
    end = end.min(start + 2.);
    (end - start > 0.1).then_some((start, end))
}

fn split_translation(value: &str, share: f64) -> (String, String) {
    let chars: Vec<_> = value.chars().collect();
    if chars.len() < 2 {
        return (value.to_owned(), String::new());
    }
    let at = ((chars.len() as f64 * share).round() as usize).clamp(1, chars.len() - 1);
    let split = (1..chars.len())
        .filter(|&i| chars[i].is_whitespace() || ",.;:!?，。；：！？、".contains(chars[i - 1]))
        .min_by_key(|&i| i.abs_diff(at))
        .unwrap_or(at);
    let before: String = chars[..split].iter().collect();
    let after: String = chars[split..].iter().collect();
    (before.trim().into(), after.trim().into())
}

fn parts(text: &str) -> (&str, &str) {
    text.split_once('\n').unwrap_or((text, ""))
}
fn bilingual(first: &str, second: &str) -> String {
    if second.trim().is_empty() {
        first.to_owned()
    } else {
        format!("{first}\n{second}")
    }
}

impl Editor {
    fn subtitle_change(&mut self, key: &'static str, set: impl FnOnce(&mut SubtitleStyle)) {
        if self.active != Tab::Subtitle {
            return;
        }
        let mut style = self.project.subtitle.clone();
        set(&mut style);
        if self.project.subtitle != style {
            let before = self.project.clone();
            self.scene_change(key, |p| p.subtitle = style);
            if !Rc::ptr_eq(&before, &self.project) {
                self.note("已更新全部字幕的样式 · Ctrl+Z 撤销 · Ctrl+S 保存");
            }
        }
        if let Some(panel) = self.subtitle_panel.borrow().as_ref() {
            for controls in &panel.styles {
                controls.update(&self.project.subtitle);
            }
            if let Some(fields) = &panel.fields {
                fields
                    .translation
                    .set_visible(self.project.subtitle.show_secondary);
            }
        }
    }

    pub(super) fn add_subtitle(&mut self) {
        self.pause();
        let Some((start, end)) = new_range(&self.project, self.position) else {
            self.note("播放头附近没有足够的空白，请先移动播放头或缩短相邻字幕。");
            return;
        };
        let index = self.project.cues.partition_point(|c| c.start <= start);
        let before = self.project.clone();
        self.edit(start + 0.01, |p| {
            p.cues.insert(
                index,
                Cue {
                    start,
                    end,
                    text: "新字幕".into(),
                },
            );
            Ok(())
        });
        if !Rc::ptr_eq(&before, &self.project) {
            select_cue(self, index, false);
            if let Some(fields) = self
                .subtitle_panel
                .borrow()
                .as_ref()
                .and_then(|p| p.fields.as_ref())
            {
                fields.primary.grab_focus();
                fields.primary.select_region(0, -1);
            }
        }
    }

    fn split_subtitle(&mut self, index: usize, offset: usize) {
        if self.active != Tab::Subtitle || self.selected != Some(index) {
            return;
        }
        let cue = &self.project.cues[index];
        let (primary, secondary) = parts(&cue.text);
        let length = primary.chars().count();
        if offset == 0 || offset >= length {
            return;
        }
        let first: String = primary.chars().take(offset).collect();
        let second: String = primary.chars().skip(offset).collect();
        if first.trim().is_empty() || second.trim().is_empty() {
            return;
        }
        let share = offset as f64 / length as f64;
        let t = cue.start + share * (cue.end - cue.start);
        let (a, b) = split_translation(secondary, share);
        let before = self.project.clone();
        self.edit(t, |p| {
            let mut tail = p.cues[index].clone();
            tail.start = t;
            tail.text = bilingual(second.trim(), &b);
            p.cues[index].end = t;
            p.cues[index].text = bilingual(first.trim(), &a);
            p.cues.insert(index + 1, tail);
            Ok(())
        });
        if !Rc::ptr_eq(&before, &self.project) {
            select_cue(self, index + 1, true);
        }
    }

    fn update_words(&mut self, index: usize, input: &gtk::Entry, second: bool) {
        if self.active != Tab::Subtitle || self.selected != Some(index) {
            return;
        }
        let value = input.text();
        if !second && value.trim().is_empty() {
            return;
        }
        let cue = &self.project.cues[index];
        let (a, b) = parts(&cue.text);
        let next = if second {
            bilingual(a, &value)
        } else {
            bilingual(&value, b)
        };
        if cue.text != next {
            let before = self.project.clone();
            self.scene_change(if second { "第二语言" } else { "文字" }, |p| {
                p.cues[index].text = next
            });
            if !Rc::ptr_eq(&before, &self.project) {
                self.timeline.queue_draw();
                self.note("已编辑字幕 · Ctrl+Z 撤销 · Ctrl+S 保存");
            }
        }
        if let Some(fields) = self
            .subtitle_panel
            .borrow()
            .as_ref()
            .and_then(|p| p.fields.as_ref())
        {
            let (a, b) = parts(&self.project.cues[index].text);
            for (entry, text) in [
                (&fields.primary, a),
                (&fields.inline, a),
                (&fields.secondary, b),
            ] {
                if entry.text() != text {
                    entry.set_text(text);
                }
            }
        }
    }

    fn cue_inputs(&self, index: usize, inline: gtk::Entry, side: &gtk::Box) -> Fields {
        let cue = &self.project.cues[index];
        let (a, b) = parts(&cue.text);
        let primary = entry(a);
        let secondary = entry(b);
        let translation = gtk::Box::new(Vertical, 1);
        translation.style_context().add_class("cue-text");
        translation.add(&field_label("第二语言"));
        translation.add(&secondary);
        translation.show_all();
        translation.set_no_show_all(true);
        translation.set_visible(self.project.subtitle.show_secondary);
        let words = gtk::Box::new(Vertical, 2);
        words.style_context().add_class("cue-text");
        words.add(&field_label("文字"));
        words.add(&primary);
        side.add(&words);
        side.add(&translation);
        side.add(&range_control(self, index, cue));
        side.add(&gtk::Separator::new(Horizontal));
        for (entry, second) in [(&inline, false), (&primary, false), (&secondary, true)] {
            let weak = self.handle.clone();
            entry.connect_changed(move |input| {
                apply(&weak, |e| e.update_words(index, input, second))
            });
            if !second {
                let weak = self.handle.clone();
                entry.connect_focus_out_event(move |input, _| {
                    if input.text().trim().is_empty() {
                        apply(&weak, |e| {
                            if let Some(cue) = e.project.cues.get(index) {
                                input.set_text(parts(&cue.text).0);
                                e.note("字幕文字不能为空。如需移除，请点击删除字幕。");
                            }
                        });
                    }
                    Propagation::Proceed
                });
            }
        }
        let weak = self.handle.clone();
        inline.set_tooltip_text(Some("编辑文字，在字间按回车拆分字幕"));
        inline.connect_activate(move |entry| {
            apply(&weak, |e| {
                e.split_subtitle(index, entry.position() as usize)
            })
        });
        Fields {
            inline,
            primary,
            secondary,
            translation,
        }
    }

    fn subtitle_menu(&self) -> gtk::MenuButton {
        let menu = gtk::MenuButton::new();
        if let Some(child) = menu.child() {
            menu.remove(&child);
        }
        menu.add(&cue_icon("ellipsis", 12));
        menu.style_context().add_class("cue-more");
        menu.set_tooltip_text(Some("更多字幕操作"));
        let actions = gtk::Menu::new();
        let available = !self.project.cues.is_empty();
        let action = |title: &str, enabled: bool, run: fn(&mut Editor)| {
            let item = gtk::MenuItem::with_label(title);
            item.set_sensitive(enabled);
            let weak = self.handle.clone();
            item.connect_activate(move |_| apply(&weak, run));
            actions.append(&item);
        };
        action("用 AI 生成字幕…", true, Self::transcribe);
        action("整理字幕", available, |e| {
            e.edit(e.position, |p| {
                for cue in &mut p.cues {
                    cue.text = cue
                        .text
                        .lines()
                        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
                        .filter(|line| !line.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n");
                }
                Ok(())
            });
        });
        actions.append(&gtk::SeparatorMenuItem::new());
        action("导入 SRT…", true, Self::load_srt);
        action("导出 SRT…", available, Self::save_srt);
        actions.show_all();
        menu.set_popup(Some(&actions));
        menu
    }

    pub(super) fn subtitle_fields(&self) {
        let library = gtk::Box::new(Vertical, 11);
        library.style_context().add_class("subtitle-library");
        self.panel.add(&library);
        let side = gtk::Box::new(Vertical, 5);
        side.style_context().add_class("subtitle-inspector");
        self.inspector.add(&side);
        let row = gtk::Box::new(Horizontal, 5);
        let add = button(&self.handle, "在播放头添加", Self::add_subtitle);
        add.style_context().add_class("cue-add");
        let plus = cue_icon("plus", 9);
        plus.set_margin_end(2);
        add.set_image(Some(&plus));
        add.set_always_show_image(true);
        row.pack_start(&add, true, true, 0);
        row.add(&self.subtitle_menu());
        library.add(&row);
        let left = Controls::new(self, &disclosure(&library, false, false));
        let list = gtk::Box::new(Vertical, 1);
        library.add(&list);
        let mut fields = None;
        if self.project.cues.is_empty() {
            for text in ["还没有字幕", "在播放头添加，或用 AI 从语音生成"] {
                let message = field_label(text);
                message.set_xalign(0.5);
                list.add(&message);
            }
        }
        for (index, cue) in self.project.cues.iter().enumerate() {
            let value = parts(&cue.text).0;
            let name = field_label(&clock(cue.start));
            name.set_width_request(50);
            let row = gtk::Box::new(Horizontal, 7);
            row.style_context().add_class("cue-row");
            // Swift's 2 pt row gap becomes 1.5 logical pixels.
            row.set_margin_top((index % 2 == 0) as i32);
            if self.selected == Some(index) {
                let go = button(&self.handle, "", move |e| select_cue(e, index, false));
                go.set_label(&clock(cue.start));
                if let Some(time) = go.child().and_then(|w| w.downcast::<gtk::Label>().ok()) {
                    time.set_xalign(0.);
                }
                go.style_context().add_class("cue-jump");
                go.set_width_request(50);
                row.add(&go);
                let inline = entry(value);
                row.style_context().add_class("current");
                row.pack_start(&inline, true, true, 0);
                fields = Some(self.cue_inputs(index, inline, &side));
                list.add(&row);
            } else {
                row.add(&name);
                let summary = label(value);
                summary.set_max_width_chars(13);
                row.pack_start(&summary, true, true, 0);
                let select = button(&self.handle, "", move |e| select_cue(e, index, true));
                if let Some(child) = select.child() {
                    select.remove(&child);
                }
                select.style_context().add_class("cue-select");
                select.set_tooltip_text(Some(&cue.text));
                select.add(&row);
                list.add(&select);
            }
        }
        let right = Controls::new(self, &disclosure(&side, true, true));
        if fields.is_some() {
            side.add(&gtk::Separator::new(Horizontal));
            let delete = button(&self.handle, "删除字幕", |e| {
                if e.active == Tab::Subtitle && e.selected.is_some() {
                    e.delete();
                }
            });
            let icon = cue_icon("trash", 11);
            delete.set_image(Some(&icon));
            delete.set_always_show_image(true);
            delete.set_halign(gtk::Align::End);
            delete.style_context().add_class("remove-cue");
            side.add(&delete);
        }
        self.subtitle_panel.replace(Some(Panel {
            fields,
            styles: [left, right],
        }));
    }
}

pub(super) fn paint(editor: &Editor, cr: &Context, canvas: Rect) {
    let time = editor.preview_time();
    for cue in &editor.project.cues {
        if cue.start <= time && time < cue.end {
            crate::export::subtitle::paint(
                cr,
                &editor.project.subtitle,
                &cue.text,
                canvas,
                time - cue.start,
                cue.end - cue.start,
            );
        }
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/SubtitleInspectorTests.rs"]
mod tests;
