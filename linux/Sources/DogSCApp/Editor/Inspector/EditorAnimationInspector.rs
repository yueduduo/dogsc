//! The editable motion subset consists of one text element. Artwork, rectangle,
//! and animation are committed together; toolbar chrome never enters exports.
use super::title_inspector::{CURVES, FACES, PRESETS};
use super::*;
use crate::{icons::icon, project::MotionTextStyle, title::TitleCard};
use std::cell::Cell;

fn style(s: &Sticker) -> &MotionTextStyle {
    &s.html.as_ref().unwrap().style
}
fn style_mut(s: &mut Sticker) -> &mut MotionTextStyle {
    &mut s.html.as_mut().unwrap().style
}
fn card(s: &Sticker) -> &TitleCard {
    s.title.as_ref().unwrap()
}
fn card_mut(s: &mut Sticker) -> &mut TitleCard {
    s.title.as_mut().unwrap()
}

fn place(s: &mut Sticker, cx: f64, cy: f64) {
    s.x = (cx - s.width / 2.).clamp(0., (1. - s.width).max(0.));
    s.y = (cy - s.height / 2.).clamp(0., (1. - s.height).max(0.));
}

fn resize(s: &mut Sticker, width: f64) {
    let (cx, cy) = (s.x + s.width / 2., s.y + s.height / 2.);
    let ratio = s.height / s.width;
    s.width = width.clamp(0.02, (1. / ratio).clamp(0.02, 1.));
    s.height = (s.width * ratio).min(1.);
    place(s, cx, cy);
}

fn base_width(s: &Sticker) -> f64 {
    s.html.as_ref().unwrap().width * style(s).scale
}
fn restore_layout(s: &mut Sticker, duration: f64) {
    s.end = (s.start + s.html.as_ref().unwrap().duration).min(duration);
    resize(s, base_width(s));
    place(s, 0.5, 0.5);
}
fn restore_style(s: &mut Sticker) {
    let original = &s.html.as_ref().unwrap().original;
    let mut reset = original.clone();
    reset.text = card(s).text.clone();
    s.title = Some(reset);
    resize(s, s.width / style(s).scale);
    *style_mut(s) = MotionTextStyle {
        hidden_opacity: style(s).hidden_opacity,
        ..Default::default()
    };
}
fn toggle_hidden(s: &mut Sticker) {
    if let Some(alpha) = style_mut(s).hidden_opacity.take() {
        s.opacity = alpha;
    } else {
        style_mut(s).hidden_opacity = Some(s.opacity);
        s.opacity = 0.;
    }
}

impl Editor {
    fn change_motion(
        &mut self,
        index: usize,
        key: &'static str,
        edit: impl FnOnce(&mut Sticker, f64),
    ) -> Result<()> {
        if self.selected_motion() != Some(index) {
            return Err("请先选择动效".into());
        }
        if self.locked_tracks.contains(&Tab::Sticker) {
            return Err("贴图轨已锁定，请先解锁再编辑动效。".into());
        }
        let old = &self.project.stickers[index];
        let mut next = old.clone();
        edit(&mut next, self.project.duration());
        if &next == old {
            return Ok(());
        }
        let a = style(old);
        let b = style(&next);
        // Pure layout and motion changes do not touch disk. Project::edit_title
        // uses immutable, content-keyed artwork, preserving the undo snapshot.
        if old.title != next.title || a.fill != b.fill || a.bold != b.bold || a.family != b.family {
            let mut draft = self.project.as_ref().clone();
            let title = card(&next).clone().normalized()?;
            draft.stickers[index] = next;
            draft.edit_title(index, title)?;
            next = draft.stickers.swap_remove(index);
        }
        if &next != old {
            self.pause();
            self.scene_change(key, |project| project.stickers[index] = next);
            self.timeline.queue_draw();
            self.note("动效已更新 · Ctrl+Z 撤销 · Ctrl+S 保存");
        }
        Ok(())
    }

    pub(super) fn move_motion(&mut self, index: usize, rect: [f64; 4]) {
        if let Err(err) = self.change_motion(index, "动效拖移", |s, _| {
            let [x, y, w, h] = rect;
            s.width = w.clamp(0.02, 1.);
            s.height = h.clamp(0.001, 1.);
            place(s, x + w / 2., y + h / 2.);
        }) {
            self.note(&err);
        } else {
            self.refresh();
        }
    }

    pub(super) fn motion_toolbar(&self, overlay: &gtk::Overlay) {
        let bar = gtk::Box::new(Horizontal, 0);
        bar.set_widget_name("motion-toolbar");
        bar.set_halign(gtk::Align::Start);
        bar.set_valign(gtk::Align::Start);
        bar.set_no_show_all(true);
        overlay.add_overlay(&bar);
    }

    fn motion_bar(&self) -> Option<gtk::Box> {
        let overlay = self.viewer.parent()?.downcast::<gtk::Overlay>().ok()?;
        overlay
            .children()
            .into_iter()
            .find(|c| c.widget_name() == "motion-toolbar")?
            .downcast()
            .ok()
    }

    fn selection_rect(&self) -> Option<Rect> {
        let s = &self.project.stickers[self.selected_motion()?];
        let t = self.preview_time();
        if self.preview.playing || self.region_drag.is_some() || !(s.start..s.end).contains(&t) {
            return None;
        }
        let (x, y, w, h) = self.content().0;
        let pose = crate::title::pose(s, t);
        Some((
            x + pose.x * w,
            y + pose.y * h,
            pose.width * w,
            pose.height * h,
        ))
    }

    pub(super) fn draw_motion_selection(&self, cr: &Context) {
        if self.selected_motion().is_none() {
            return;
        }
        let Some(bar) = self.motion_bar() else { return };
        let rect = self.selection_rect();
        let Some((left, top, width, height)) = rect else {
            if bar.is_visible() {
                glib::idle_add_local_once(move || bar.hide());
            }
            return;
        };
        let (x, y, w, h) = self.content().0;
        let blue = 0x155fc5;
        let _ = cr.save();
        cr.set_line_width(1.);
        rounded(cr, (x + 0.5, y + 0.5, w - 1., h - 1.), 8.);
        rgb(cr, blue);
        let _ = cr.stroke();
        for px in [x + 5., x + w - 5.] {
            for py in [y + 5., y + h - 5.] {
                rounded(cr, (px - 3.25, py - 3.25, 6.5, 6.5), 0.8);
                rgb(cr, 0xffffff);
                let _ = cr.fill_preserve();
                rgb(cr, blue);
                let _ = cr.stroke();
            }
        }
        rounded(cr, (left, top, width, height), 4.);
        rgb(cr, blue);
        let _ = cr.stroke();
        let title = self.viewer.create_pango_layout(Some("文字"));
        let mut font = pango::FontDescription::from_string("Alibaba PuHuiTi 3.0 Bold");
        font.set_absolute_size(8. * f64::from(pango::SCALE));
        title.set_font_description(Some(&font));
        let (tw, th) = title.pixel_size();
        let tag_y = if top >= 18. {
            top - 17.
        } else {
            top + height + 3.
        };
        fill(cr, (left, tag_y, tw as f64 + 9., 13.), blue, 3.);
        rgb(cr, 0xffffff);
        cr.move_to(left + 4.5, tag_y + (13. - th as f64) / 2.);
        pangocairo::functions::show_layout(cr, &title);
        let _ = cr.restore();

        let bx = (left.round() as i32).clamp(0, (self.viewer.allocated_width() - 126).max(0));
        let by = if top >= 42. {
            top - 41.
        } else {
            top + height + 18.
        };
        let by = (by.round() as i32).clamp(0, (self.viewer.allocated_height() - 26).max(0));
        if !bar.is_visible() || bar.margin_start() != bx || bar.margin_top() != by {
            // GtkOverlay allocates children after drawing. Move only on changes,
            // and never mutate the allocation during the current paint.
            let bar = bar.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(bar) = bar.upgrade() {
                    bar.set_margin_start(bx);
                    bar.set_margin_top(by);
                    if !bar.children().is_empty() {
                        bar.show();
                    }
                }
            });
        }
    }
}

// All controls, including the floating ones, read the same selection. Only
// the inspector owns this binding list. Signal callbacks hold weak references
// so a pending font dialog cannot edit another clip after selection changes.
type Binding = Box<dyn Fn(&Sticker)>;
struct MotionForm {
    handle: Handle,
    index: usize,
    bindings: RefCell<Vec<Binding>>,
    syncing: Cell<bool>,
}

impl MotionForm {
    fn bind(&self, show: impl Fn(&Sticker) + 'static) {
        self.bindings.borrow_mut().push(Box::new(show));
    }
    fn sync(&self, s: &Sticker) {
        self.syncing.set(true);
        for show in self.bindings.borrow().iter() {
            show(s);
        }
        self.syncing.set(false);
    }
    fn action<T: 'static>(
        self: &Rc<Self>,
        key: &'static str,
        edit: impl Fn(&T, &mut Sticker, f64) + 'static,
    ) -> impl Fn(&T) + 'static {
        let weak = Rc::downgrade(self);
        move |w| {
            let Some(form) = weak.upgrade() else { return };
            if form.syncing.get() {
                return;
            }
            apply(&form.handle, |e| {
                if e.selected_motion() != Some(form.index) {
                    return;
                }
                if let Err(err) = e.change_motion(form.index, key, |s, d| edit(w, s, d)) {
                    e.note(&err);
                }
                form.sync(&e.project.stickers[form.index]);
            });
        }
    }

    fn percentage(
        self: &Rc<Self>,
        panel: &gtk::Box,
        title: &str,
        key: &'static str,
        limits: (f64, f64),
        read: fn(&Sticker) -> f64,
        set: fn(&mut Sticker, f64),
    ) {
        let row = property(panel, title);
        let (min, max) = limits;
        let scale = gtk::Scale::with_range(Horizontal, min, max, 0.1);
        scale.set_draw_value(false);
        scale.set_margin_end(6);
        scale.set_digits(2);
        scale.connect_value_changed(
            self.action(key, move |scale: &gtk::Scale, s, _| set(s, scale.value())),
        );
        row.pack_start(&scale, true, true, 0);
        let entry = number_entry();
        entry.style_context().add_class("cue-number");
        let target = scale.downgrade();
        commit(&entry, move |input| {
            if let Some(scale) = target.upgrade() {
                if let Some(value) = percent(input) {
                    scale.set_value(value.clamp(min, max));
                }
                display_percent(input, scale.value());
            }
        });
        row.add(&entry);
        self.bind(move |s| {
            let value = read(s);
            scale.set_value(value.clamp(min, max));
            display_percent(&entry, value);
        });
    }

    fn layout(self: &Rc<Self>, panel: &gtk::Box) {
        let row = property(panel, "位置");
        let pad = gtk::DrawingArea::new();
        pad.style_context().add_class("motion-anchor");
        pad.set_size_request(42, 42);
        pad.set_tooltip_text(Some("对齐到画布的九个位置"));
        let selected = Rc::new(Cell::new(4));
        let pos = selected.clone();
        pad.connect_draw(move |w, cr| {
            let color = w.style_context().color(w.state_flags());
            cr.set_source_rgba(color.red(), color.green(), color.blue(), 0.095);
            rounded(cr, (0., 0., 42., 42.), 6.);
            let _ = cr.fill();
            for i in 0..9 {
                let x = 8. + (i % 3) as f64 * 13.;
                let y = 8. + (i / 3) as f64 * 13.;
                let active = pos.get() == i;
                if active {
                    fill(cr, (x - 5., y - 5., 10., 10.), 0xffffff, 3.);
                    rgb(cr, 0x181c24);
                } else {
                    cr.set_source_rgba(color.red(), color.green(), color.blue(), 1.);
                }
                cr.arc(
                    x,
                    y,
                    if active { 2.25 } else { 1.5 },
                    0.,
                    std::f64::consts::TAU,
                );
                let _ = cr.fill();
            }
            Propagation::Stop
        });
        pad.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
        let align = self.action("动效对齐", |p: &(f64, f64), s, _| {
            s.x = (1. - s.width) * (p.0 / 14.).floor().clamp(0., 2.) / 2.;
            s.y = (1. - s.height) * (p.1 / 14.).floor().clamp(0., 2.) / 2.;
        });
        pad.connect_button_press_event(move |_, ev| {
            if ev.button() == 1 {
                align(&ev.position());
            }
            Propagation::Stop
        });
        row.add(&pad);
        self.bind(move |s| {
            let anchor = |x: f64, w: f64| {
                if w >= 0.9999 {
                    1.
                } else {
                    (x * 2. / (1. - w)).round()
                }
            };
            selected.set((anchor(s.x, s.width) + 3. * anchor(s.y, s.height)) as i32);
            pad.queue_draw();
        });
        let coordinates = gtk::Box::new(Horizontal, 5);
        coordinates.set_homogeneous(true);
        coordinates.set_valign(gtk::Align::Center);
        row.pack_start(&coordinates, true, true, 0);
        for (i, axis) in ["X", "Y"].into_iter().enumerate() {
            let well = gtk::Box::new(Horizontal, 0);
            well.style_context().add_class("motion-coordinate");
            well.add(&gtk::Label::new(Some(axis)));
            let input = number_entry();
            commit(
                &input,
                self.action(
                    if i == 0 { "动效 X" } else { "动效 Y" },
                    move |input: &gtk::Entry, s, _| {
                        if let Some(v) = percent(input) {
                            let mut center = [s.x + s.width / 2., s.y + s.height / 2.];
                            center[i] = v / 100.;
                            place(s, center[0], center[1]);
                        }
                    },
                ),
            );
            well.pack_start(&input, true, true, 0);
            coordinates.add(&well);
            self.bind(move |s| {
                display_percent(&input, [s.x + s.width / 2., s.y + s.height / 2.][i] * 100.);
            });
        }
        self.percentage(
            panel,
            "大小",
            "动效大小",
            (5., 200.),
            |s| 100. * s.width / base_width(s),
            |s, v| resize(s, base_width(s) * v / 100.),
        );
        let reset = link("恢复模板布局与时长");
        reset.connect_clicked(self.action("模板布局", |_, s, d| restore_layout(s, d)));
        panel.add(&reset);
    }

    fn color(self: &Rc<Self>, panel: &gtk::Box, fill_color: bool, floating: bool) {
        let row = gtk::Box::new(Horizontal, 1);
        row.style_context().add_class("motion-color");
        let picker = gtk::ColorButton::new();
        // GtkColorButton requests a 36-point swatch even in compact toolbars.
        // Draw a 14 pt square at the editor's 0.75 layout scale instead.
        if let Some(swatch) = picker.child() {
            swatch.set_size_request(11, 11);
            swatch.set_valign(gtk::Align::Center);
            let weak = picker.downgrade();
            swatch.connect_draw(move |w, cr| {
                let Some(picker) = weak.upgrade() else {
                    return Propagation::Proceed;
                };
                let color = picker.rgba();
                let x = (w.allocated_width() as f64 - 10.5) / 2.;
                let y = (w.allocated_height() as f64 - 10.5) / 2.;
                rounded(cr, (x, y, 10.5, 10.5), 3.);
                cr.set_source_rgb(color.red(), color.green(), color.blue());
                let _ = cr.fill_preserve();
                cr.set_source_rgba(0., 0., 0., 0.12);
                cr.set_line_width(0.5);
                let _ = cr.stroke();
                Propagation::Stop
            });
        }
        picker.set_title(if fill_color {
            "填充颜色"
        } else {
            "文字颜色"
        });
        picker.set_tooltip_text(Some(if fill_color {
            "填充颜色"
        } else {
            "文字颜色"
        }));
        picker.connect_color_set(self.action(
            if fill_color {
                "动效填色"
            } else {
                "动效颜色"
            },
            move |w: &gtk::ColorButton, s, _| {
                let color = subtitles::hex(w);
                if fill_color {
                    style_mut(s).fill = Some(color);
                } else {
                    card_mut(s).ink = color;
                }
            },
        ));
        row.add(&picker);
        let value = gtk::Entry::new();
        if !floating {
            value.set_width_chars(7);
            value.set_max_length(7);
            commit(
                &value,
                self.action(
                    if fill_color {
                        "动效填色"
                    } else {
                        "动效颜色"
                    },
                    move |w: &gtk::Entry, s, _| {
                        let color = format!(
                            "#{}",
                            w.text().trim().trim_start_matches('#').to_ascii_uppercase()
                        );
                        if color.len() == 7 && color.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
                        {
                            if fill_color {
                                style_mut(s).fill = Some(color);
                            } else {
                                card_mut(s).ink = color;
                            }
                        }
                    },
                ),
            );
            row.pack_start(&value, true, true, 0);
        }
        if fill_color {
            let clear = icon_button("close", 10, "移除填充");
            clear.connect_clicked(self.action("清除填色", |_, s, _| style_mut(s).fill = None));
            row.add(&clear);
            let add = gtk::Button::new();
            add.style_context().add_class("motion-add");
            let text = gtk::Box::new(Horizontal, 4);
            text.add(&icon("plus", 12));
            text.add(&label("无填充"));
            add.add(&text);
            add.connect_clicked(self.action("添加填色", |_, s, _| {
                style_mut(s).fill = Some(
                    if card(s).ink == "#FFFFFF" {
                        "#10203C"
                    } else {
                        "#FFFFFF"
                    }
                    .into(),
                );
            }));
            let switch = gtk::Stack::new();
            switch.add_named(&add, "empty");
            switch.add_named(&row, "color");
            panel.pack_start(&switch, true, true, 0);
            self.bind(move |s| {
                switch.set_visible_child_name(if style(s).fill.is_some() {
                    "color"
                } else {
                    "empty"
                })
            });
        } else {
            panel.pack_start(&row, true, true, 0);
        }
        self.bind(move |s| {
            let color = if fill_color {
                style(s).fill.as_deref().unwrap_or("#FFFFFF")
            } else {
                &card(s).ink
            };
            if let Ok(rgb) = gdk::RGBA::parse(color) {
                picker.set_rgba(&rgb);
            }
            value.set_text(color);
        });
    }
    fn bold(self: &Rc<Self>) -> gtk::ToggleButton {
        let bold = gtk::ToggleButton::new();
        bold.set_focus_on_click(false);
        bold.add(&icon("bold", 12));
        bold.set_tooltip_text(Some("粗体"));
        bold.style_context().add_class("motion-bold");
        bold.connect_toggled(self.action("动效粗体", |b: &gtk::ToggleButton, s, _| {
            style_mut(s).bold = (!b.is_active()).then_some(false);
        }));
        let target = bold.clone();
        self.bind(move |s| target.set_active(style(s).bold.unwrap_or(true)));
        bold
    }

    fn font(self: &Rc<Self>, floating: bool) -> gtk::Button {
        let button = gtk::Button::new();
        button.style_context().add_class("motion-font");
        let name = label("字体");
        name.set_max_width_chars(12);
        button.add(&name);
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |sender| {
            let Some(form) = weak.upgrade() else { return };
            let Some(window) = sender
                .toplevel()
                .and_then(|w| w.downcast::<gtk::Window>().ok())
            else {
                return;
            };
            let dialog = gtk::FontChooserDialog::new(Some("字体"), Some(&window));
            dialog.set_modal(true);
            dialog.set_level(gtk::FontChooserLevel::FAMILY);
            dialog.add_button("原始字体", Response::Other(1));
            apply(&form.handle, |e| {
                let s = &e.project.stickers[form.index];
                dialog.set_preview_text(&card(s).text);
                if !style(s).family.is_empty() {
                    dialog.set_font(&style(s).family);
                }
            });
            let change = form.action("动效字体", |family: &String, s, _| {
                style_mut(s).family.clone_from(family)
            });
            dialog.connect_response(move |d, response| {
                if response == Response::Ok {
                    if let Some(family) = d.font_desc().and_then(|f| f.family()) {
                        change(&family.to_string());
                    }
                } else if response == Response::Other(1) {
                    change(&String::new());
                }
                d.close();
            });
            dialog.show();
        });
        if !floating {
            self.bind(move |s| {
                let family = &style(s).family;
                name.set_text(if family.is_empty() {
                    "原始字体"
                } else {
                    family
                });
            });
        }
        button
    }

    fn eye(self: &Rc<Self>) -> gtk::Button {
        let eye = gtk::Button::new();
        eye.set_tooltip_text(Some("显示或隐藏文字"));
        eye.connect_clicked(self.action("动效显隐", |_, s, _| toggle_hidden(s)));
        let icons = gtk::Stack::new();
        icons.add_named(&icon("eye", 12), "on");
        icons.add_named(&icon("eye-off", 12), "off");
        eye.add(&icons);
        self.bind(move |s| {
            icons.set_visible_child_name(if style(s).hidden_opacity.is_some() {
                "off"
            } else {
                "on"
            })
        });
        eye
    }
}

fn icon_button(name: &str, size: i32, hint: &str) -> gtk::Button {
    let b = gtk::Button::new();
    b.set_tooltip_text(Some(hint));
    b.style_context().add_class("icon-button");
    b.style_context().add_class(name);
    b.set_focus_on_click(false);
    b.add(&icon(name, size));
    b
}
fn number_entry() -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_width_chars(3);
    entry.set_max_width_chars(4);
    entry.set_valign(gtk::Align::Center);
    gtk::prelude::EntryExt::set_alignment(&entry, 1.);
    entry
}
fn commit(input: &gtk::Entry, edit: impl Fn(&gtk::Entry) + 'static) {
    // A displayed percentage is rounded. Merely tabbing through an input
    // must not quantize the actual coordinate, duration, or opacity.
    let original = Rc::new(RefCell::new(input.text()));
    let before = original.clone();
    input.connect_focus_in_event(move |entry, _| {
        before.replace(entry.text());
        Propagation::Proceed
    });
    let apply = move |e: &gtk::Entry| {
        if *original.borrow() != e.text() {
            edit(e);
            original.replace(e.text());
        }
    };
    let apply = Rc::new(apply);
    let activate = apply.clone();
    input.connect_activate(move |e| activate(e));
    input.connect_focus_out_event(move |e, _| {
        apply(e);
        Propagation::Proceed
    });
}
fn display_percent(entry: &gtk::Entry, v: f64) {
    entry.set_text(&format!("{v:.0}%"));
}
fn percent(entry: &gtk::Entry) -> Option<f64> {
    entry
        .text()
        .trim()
        .trim_end_matches('%')
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}
fn link(text: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.set_halign(gtk::Align::Start);
    b.style_context().add_class("motion-link");
    b
}
fn property(panel: &gtk::Box, text: &str) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 7);
    row.style_context().add_class("cue-property");
    row.set_height_request(22);
    let caption = label(text);
    caption.style_context().add_class("cue-caption");
    caption.set_width_request(48);
    caption
        .connect_label_notify(|l| l.set_width_request(if l.text().is_ascii() { 66 } else { 48 }));
    row.add(&caption);
    panel.add(&row);
    row
}
fn section(body: &gtk::Box, name: &str, title: &str) -> (gtk::Box, gtk::ToggleButton) {
    let header = gtk::ToggleButton::new();
    header.style_context().add_class("cue-disclosure");
    let row = gtk::Box::new(Horizontal, 5);
    row.add(&icon(name, 12));
    row.pack_start(&label(title), true, true, 0);
    let arrow = gtk::Stack::new();
    arrow.style_context().add_class("cue-chevron");
    arrow.add_named(&icon("chevron-down", 9), "open");
    arrow.add_named(&icon("chevron-right", 9), "closed");
    row.add(&arrow);
    header.add(&row);
    body.add(&header);
    let controls = gtk::Box::new(Vertical, 7);
    body.add(&controls);
    body.add(&gtk::Separator::new(Horizontal));
    header.set_active(true);
    let target = controls.clone();
    header.connect_toggled(move |b| {
        let open = b.is_active();
        arrow.set_visible_child_name(if open { "open" } else { "closed" });
        target.set_no_show_all(!open);
        target.set_visible(open);
    });
    (controls, header)
}

impl MotionForm {
    fn choice<T: PartialEq + Copy + 'static>(
        self: &Rc<Self>,
        panel: &gtk::Box,
        title: &'static str,
        entries: &'static [(T, &str)],
        read: fn(&Sticker) -> T,
        write: fn(&mut Sticker, T),
    ) {
        let menu = gtk::ComboBoxText::new();
        for (_, text) in entries {
            menu.append_text(text);
        }
        menu.connect_changed(self.action(title, move |c: &gtk::ComboBoxText, s, _| {
            if let Some(i) = c.active() {
                write(s, entries[i as usize].0);
            }
        }));
        property(panel, title).pack_start(&menu, true, true, 0);
        self.bind(move |s| {
            menu.set_active(
                entries
                    .iter()
                    .position(|(v, _)| *v == read(s))
                    .map(|i| i as u32),
            )
        });
    }
    fn animation(self: &Rc<Self>, panel: &gtk::Box) {
        self.choice(
            panel,
            "入场",
            PRESETS,
            |s| s.motion.animation,
            |s, v| s.motion.animation = v,
        );
        let exit = gtk::ComboBoxText::new();
        exit.append_text("跟随入场");
        for (_, text) in PRESETS {
            exit.append_text(text);
        }
        exit.connect_changed(self.action("动效退场", |menu: &gtk::ComboBoxText, s, _| {
            s.motion.exit_animation = menu
                .active()
                .and_then(|i| i.checked_sub(1))
                .map(|i| PRESETS[i as usize].0);
        }));
        property(panel, "退场").pack_start(&exit, true, true, 0);
        self.bind(move |s| {
            let index = PRESETS
                .iter()
                .position(|(v, _)| Some(*v) == s.motion.exit_animation)
                .map_or(0, |i| i + 1);
            exit.set_active(Some(index as u32));
        });
        self.choice(
            panel,
            "曲线",
            CURVES,
            |s| s.motion.animation_curve,
            |s, v| s.motion.animation_curve = v,
        );
        for (i, title) in ["入场时长 (秒)", "退场时长 (秒)"].into_iter().enumerate() {
            let spin = spin(panel, title, 0., 0., 3600., 0.05, 2);
            spin.connect_value_changed(self.action(title, move |w: &gtk::SpinButton, s, _| {
                if i == 0 {
                    s.motion.enter_duration = w.value()
                } else {
                    s.motion.exit_duration = w.value()
                }
            }));
            self.bind(move |s| {
                spin.set_value([s.motion.enter_duration, s.motion.exit_duration][i])
            });
        }
    }
    fn elements(self: &Rc<Self>, panel: &gtk::Box) -> gtk::Entry {
        let text = gtk::Entry::new();
        text.set_max_length(96);
        text.set_placeholder_text(Some("输入标题"));
        text.set_tooltip_text(Some("回车确认修改"));
        let group = gtk::Box::new(Vertical, 1);
        group.style_context().add_class("motion-text");
        group.add(&label("文字"));
        group.add(&text);
        panel.add(&group);
        commit(
            &text,
            self.action("动效文字", |input: &gtk::Entry, s, _| {
                card_mut(s).text = input.text().to_string()
            }),
        );
        let input = text.clone();
        self.bind(move |s| {
            if input.text() != card(s).text {
                input.set_text(&card(s).text);
            }
        });
        self.color(&property(panel, "文字颜色"), false, false);
        let font = property(panel, "字体");
        let buttons = gtk::Box::new(Horizontal, 0);
        buttons.add(&self.bold());
        buttons.add(&self.font(false));
        font.pack_end(&buttons, false, false, 0);
        self.color(&property(panel, "填充颜色"), true, false);
        self.percentage(
            panel,
            "大小",
            "动效字号",
            (50., 250.),
            |s| style(s).scale * 100.,
            |s, v| {
                let factor = v / 100.;
                resize(s, s.width * factor / style(s).scale);
                style_mut(s).scale = factor;
            },
        );
        self.choice(
            panel,
            "字形",
            FACES,
            |s| card(s).face,
            |s, v| card_mut(s).face = v,
        );
        let row = gtk::Box::new(Horizontal, 4);
        let restore = link("恢复文字样式");
        restore.connect_clicked(self.action("动效复原", |_, s, _| restore_style(s)));
        row.add(&restore);
        row.pack_end(&self.eye(), false, false, 0);
        panel.add(&row);
        text
    }
    fn attach_toolbar(
        self: &Rc<Self>,
        bar: gtk::Box,
        body: &gtk::Box,
        input: gtk::Entry,
        disclosure: gtk::ToggleButton,
    ) {
        let controls = gtk::Box::new(Horizontal, 0);
        let pencil = icon_button("pencil", 11, "编辑文字");
        let handle = self.handle.clone();
        pencil.connect_clicked(move |_| {
            apply(&handle, |e| {
                e.right_panel.show();
                disclosure.set_active(true);
                input.grab_focus();
                input.select_region(0, -1);
            })
        });
        controls.add(&pencil);
        controls.add(&self.bold());
        controls.add(&self.font(true));
        self.color(&controls, false, true);
        controls.add(&self.eye());
        controls.show_all();
        bar.add(&controls);
        // Release widgets on selection changes without retaining the editor.
        let weak = bar.downgrade();
        body.connect_parent_notify(move |body| {
            if body.parent().is_none() {
                if let Some(bar) = weak.upgrade() {
                    bar.hide();
                    bar.remove(&controls);
                }
            }
        });
    }
}

impl Editor {
    pub(super) fn animation_fields(&self, index: usize) {
        let heading = gtk::Box::new(Horizontal, 4);
        heading.style_context().add_class("panel-heading");
        let back = icon_button("chevron-left", 10, "返回素材");
        let weak = self.handle.clone();
        back.connect_clicked(move |_| apply(&weak, |e| e.tab(Tab::Clip, None)));
        heading.add(&back);
        let title = label("动效");
        title.style_context().add_class("panel-title");
        heading.pack_start(&title, true, true, 0);
        let hide = icon_button("panel-right", 12, "收起面板");
        let weak = self.handle.clone();
        hide.connect_clicked(move |_| apply(&weak, |e| e.right_panel.hide()));
        heading.add(&hide);
        self.inspector.add(&heading);
        self.inspector.add(&gtk::Separator::new(Horizontal));

        let s = &self.project.stickers[index];
        let body = gtk::Box::new(Vertical, 0);
        body.style_context().add_class("motion-inspector");
        body.set_margin_start(2);
        body.set_margin_end(2);
        self.inspector.add(&body);
        let name = label(&s.html.as_ref().unwrap().name);
        name.set_tooltip_text(Some(&name.text()));
        name.style_context().add_class("motion-filename");
        body.add(&name);
        let form = Rc::new(MotionForm {
            index,
            handle: self.handle.clone(),
            bindings: RefCell::default(),
            syncing: Cell::default(),
        });
        form.layout(&section(&body, "layout", "布局").0);
        form.percentage(
            &section(&body, "half-circle", "外观").0,
            "不透明度",
            "动效不透明度",
            (0., 100.),
            |s| style(s).hidden_opacity.unwrap_or(s.opacity) * 100.,
            |s, v| {
                if style(s).hidden_opacity.is_some() {
                    style_mut(s).hidden_opacity = Some(v / 100.)
                } else {
                    s.opacity = v / 100.
                }
            },
        );
        let (elements, disclosure) = section(&body, "stack", "画面元素");
        let input = form.elements(&elements);
        form.animation(&section(&body, "sparkle", "动画").0);
        let remove = button(&self.handle, "删除动效", Self::delete);
        remove.set_image(Some(&icon("trash", 11)));
        remove.set_always_show_image(true);
        remove.style_context().add_class("remove-cue");
        body.add(&remove);
        if let Some(bar) = self.motion_bar() {
            form.attach_toolbar(bar, &body, input, disclosure);
        }
        body.show_all();
        form.sync(s);
        body.connect_parent_notify(move |w| {
            if w.parent().is_none() {
                form.bindings.borrow_mut().clear();
            }
        });
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/EditorAnimationInspectorTests.rs"]
mod tests;
