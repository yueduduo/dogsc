//! The editor toolbar exposes the same actions as the menus and key bindings.
use super::*;
use crate::icons::icon;

// Sizes in the 1170-point reference window. The rail, timeline and header
// use different Swift glyph families, even when two actions have the same name.
fn glyph(name: &str) -> gtk::Image {
    let size = match name {
        "chevron-down" => 8,
        "chevron-left" => 10,
        "prev" | "next" => 10,
        "pencil" | "timeline-minus" => 11,
        "microphone" | "ai" | "dot-circle" => 13,
        "folder" | "crop" | "keyboard" => 13,
        "layers" | "bolt-circle" => 14,
        "shelf-media" | "shelf-title" | "shelf-subtitle" | "shelf-music" | "shelf-ai" => 16,
        _ => 12,
    };
    icon(name, size)
}

fn tool(h: &Handle, name: &str, hint: &str, action: impl Fn(&mut Editor) + 'static) -> gtk::Button {
    let b = button(h, "", action);
    b.set_image(Some(&glyph(name)));
    b.set_always_show_image(true);
    b.set_tooltip_text(Some(hint));
    b.style_context().add_class("icon-button");
    b.style_context().add_class(name);
    b
}

fn toggle(
    h: &Handle,
    name: &str,
    hint: &str,
    initial: bool,
    action: impl Fn(&mut Editor, bool) + 'static,
) -> gtk::ToggleButton {
    let b = gtk::ToggleButton::new();
    b.set_image(Some(&glyph(name)));
    b.set_always_show_image(true);
    b.set_tooltip_text(Some(hint));
    b.set_focus_on_click(false);
    b.style_context().add_class("icon-button");
    b.style_context().add_class(name);
    b.set_active(initial);
    let weak = h.clone();
    b.connect_toggled(move |b| apply(&weak, |e| action(e, b.is_active())));
    b
}

fn separator() -> gtk::Separator {
    gtk::Separator::new(Vertical)
}

fn labeled_icon(button: &gtk::Button, name: &str, title: &str) {
    if let Some(old) = button.child() {
        button.remove(&old);
    }
    let content = gtk::Box::new(Horizontal, 5);
    content.add(&glyph(name));
    content.add(&label(title));
    button.add(&content);
}

type Action = fn(&mut Editor);

// DogMark.swift uses a transparent, even-odd knockout below 25 pt.
// Keep this separate from the full-color desktop application icon.
fn dog_mark() -> gtk::DrawingArea {
    let mark = gtk::DrawingArea::new();
    mark.set_size_request(16, 16);
    mark.set_valign(gtk::Align::Center);
    mark.style_context().add_class("dog-mark");
    mark.connect_draw(|area, cr| {
        let ink = area.style_context().color(area.state_flags());
        let side = f64::from(area.allocated_width().min(area.allocated_height()));
        cr.scale(side / 912., side / 912.);
        cr.translate(-56., -44.);
        let quad = |a: f64, b: f64, x: f64, y: f64| {
            if let Ok((u, v)) = cr.current_point() {
                cr.curve_to(
                    (u + 2. * a) / 3.,
                    (v + 2. * b) / 3.,
                    (x + 2. * a) / 3.,
                    (y + 2. * b) / 3.,
                    x,
                    y,
                );
            }
        };
        cr.move_to(146., 246.);
        cr.curve_to(146., 163., 181., 130., 260., 130.);
        cr.line_to(477., 130.);
        cr.curve_to(718., 130., 879., 275., 879., 498.);
        cr.curve_to(879., 723., 717., 870., 477., 870.);
        cr.line_to(260., 870.);
        cr.curve_to(181., 870., 146., 837., 146., 754.);
        cr.close_path();
        cr.move_to(351., 403.);
        cr.curve_to(329., 331., 331., 277., 342., 248.);
        quad(349., 227., 370., 237.);
        cr.curve_to(410., 257., 466., 313., 489., 356.);
        cr.curve_to(541., 361., 573., 378., 609., 437.);
        quad(618., 453., 638., 457.);
        cr.line_to(718., 469.);
        quad(752., 475., 744., 505.);
        cr.curve_to(723., 588., 672., 618., 595., 618.);
        cr.line_to(552., 618.);
        quad(548., 704., 620., 750.);
        cr.curve_to(516., 796., 244., 819., 146., 742.);
        cr.curve_to(256., 708., 274., 610., 294., 536.);
        quad(272., 560., 245., 569.);
        cr.curve_to(293., 509., 289., 462., 351., 403.);
        cr.close_path();
        cr.set_fill_rule(cairo::FillRule::EvenOdd);
        cr.set_source_rgba(ink.red(), ink.green(), ink.blue(), ink.alpha());
        let _ = cr.fill();
        cr.arc(550., 463., 42., 0., std::f64::consts::TAU);
        rgb(cr, 0x155fc5);
        let _ = cr.fill();
        Propagation::Stop
    });
    mark
}

fn menu(h: &Handle, symbol: &str, hint: &str, entries: &[(&str, Action)]) -> gtk::MenuButton {
    let b = gtk::MenuButton::new();
    b.set_image(Some(&glyph(symbol)));
    b.set_always_show_image(true);
    b.set_tooltip_text(Some(hint));
    b.style_context().add_class("icon-button");
    b.style_context().add_class(symbol);
    let popover = gtk::Popover::new(Some(&b));
    let content = gtk::Box::new(Vertical, 3);
    content.set_margin(6);
    for &(title, action) in entries {
        let popup = popover.downgrade();
        let item = button(h, title, move |e| {
            if let Some(p) = popup.upgrade() {
                p.popdown();
            }
            action(e);
        });
        item.style_context().add_class("item");
        content.add(&item);
    }
    content.show_all();
    popover.add(&content);
    b.set_popover(Some(&popover));
    b
}

fn group(
    h: &Handle,
    entries: &[(&str, &str)],
    index: usize,
    action: fn(&mut Editor, usize),
) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 0);
    row.style_context().add_class("group");
    let mut base = None;
    for (i, &(name, hint)) in entries.iter().enumerate() {
        let b = if let Some(first) = &base {
            gtk::RadioButton::from_widget(first)
        } else {
            let first = gtk::RadioButton::builder().build();
            base = Some(first.clone());
            first
        };
        b.set_mode(false);
        b.set_focus_on_click(false);
        b.set_tooltip_text(Some(hint));
        if name == "原画" || name == "流畅" {
            b.set_label(name);
        } else {
            b.set_image(Some(&glyph(name)));
            b.set_always_show_image(true);
        }
        b.set_active(i == index);
        let weak = h.clone();
        b.connect_toggled(move |b| {
            if b.is_active() {
                apply(&weak, |e| action(e, i))
            }
        });
        row.add(&b);
    }
    row
}

impl Editor {
    pub(super) fn ask_name(&mut self, title: &str, initial: &str) -> Option<String> {
        self.pause();
        let dialog = gtk::Dialog::with_buttons(
            Some(title),
            self.window.upgrade().as_ref(),
            gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
            &[("取消", Response::Cancel), ("确定", Response::Ok)],
        );
        let entry = gtk::Entry::new();
        entry.set_max_length(100);
        entry.set_width_chars(30);
        entry.set_margin(18);
        entry.set_text(initial);
        entry.set_activates_default(true);
        dialog.set_default_response(Response::Ok);
        dialog.content_area().add(&entry);
        dialog.show_all();
        let ok = dialog.run() == Response::Ok;
        let value = entry.text().trim().to_string();
        dialog.close();
        if !ok {
            return None;
        }
        if value.is_empty() || value.contains('/') || value == "." || value == ".." {
            self.note("名称不能为空，也不能包含路径。");
            return None;
        }
        Some(value)
    }

    fn rename(&mut self) {
        let initial = self.project.title.clone();
        if let Some(name) = self.ask_name("修改工程名称", &initial) {
            if name != initial {
                self.edit(self.position, |p| {
                    p.title = name;
                    Ok(())
                })
            }
        }
    }

    // Project deletion is a separate command from removing a timeline clip.
    // A loose recording or a scratch document must never trash its parent.
    fn can_trash_project(&self) -> bool {
        self.job.is_none()
            && self
                .project
                .root
                .extension()
                .is_some_and(|s| s == "dogscproject")
            && !self.project.root.is_symlink()
            && self.project.root.join("project.json").is_file()
    }

    fn trash_project(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if !self.can_trash_project() {
            return;
        }
        self.pause();
        let dialog = gtk::MessageDialog::new(
            Some(&window),
            gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
            gtk::MessageType::Warning,
            gtk::ButtonsType::None,
            "将整个项目移到回收站？",
        );
        dialog.set_secondary_text(Some(&format!(
            "将先保存当前编辑，再将项目及其包含的素材移到系统回收站。\n{}",
            self.project.root.display()
        )));
        dialog.add_buttons(&[("取消", Response::Cancel), ("移到回收站", Response::Accept)]);
        dialog.set_default_response(Response::Cancel);
        let confirmed = dialog.run() == Response::Accept;
        dialog.close();
        if !confirmed || !self.can_trash_project() || (self.dirty() && !self.save()) {
            return;
        }
        match gio::File::for_path(&self.project.root).trash(gio::Cancellable::NONE) {
            // Dispatch after the command releases the editor's mutable borrow.
            Ok(()) => {
                glib::idle_add_local_once(move || window.close());
            }
            Err(error) => {
                self.note(&format!("未能移到回收站，已保留原项目 · {error}"));
            }
        };
    }

    pub(super) fn build_header(&self, window: &gtk::Window) {
        let h = &self.handle;
        let header = gtk::HeaderBar::new();
        header.set_show_close_button(false);
        header.set_decoration_layout(Some(":"));
        header.set_has_subtitle(false);
        header.set_spacing(4);
        let traffic = gtk::Box::new(Horizontal, 6);
        traffic.set_widget_name("traffic");
        traffic.set_valign(gtk::Align::Center);
        traffic.set_margin_end(9);
        for (i, name, hint) in [
            (0, "close", "关闭"),
            (1, "minimize", "最小化"),
            (2, "maximize", "最大化或还原"),
        ] {
            let light = gtk::Button::new();
            light.set_tooltip_text(Some(hint));
            light.set_focus_on_click(false);
            light.style_context().add_class("traffic");
            light.style_context().add_class(name);
            light.set_size_request(10, 10);
            let window = window.downgrade();
            light.connect_clicked(move |_| {
                if let Some(window) = window.upgrade() {
                    match i {
                        0 => window.close(),
                        1 => window.iconify(),
                        _ if window.is_maximized() => window.unmaximize(),
                        _ => window.maximize(),
                    }
                }
            });
            traffic.add(&light);
        }
        header.pack_start(&traffic);
        if let Ok(image) = Pixbuf::from_read(std::io::Cursor::new(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../Resources/AppIconMaster.png"
        )))) {
            window.set_icon(Some(&image));
        }
        header.pack_start(&dog_mark());
        self.title.set_max_width_chars(28);
        self.title.set_margin_start(5);
        self.title.style_context().add_class("project-title");
        self.title
            .set_tooltip_text(Some(&self.project.root.display().to_string()));
        header.pack_start(&self.title);
        header.pack_start(&menu(
            h,
            "chevron-down",
            "工程",
            &[
                ("保存工程  Ctrl+S", |e| {
                    e.save();
                }),
                ("添加视频", Self::append),
                ("导入工程片段", Self::append_project),
                ("导出片段  Alt+X", |e| e.render_video(true)),
                ("快捷键  Ctrl+/", Self::show_shortcuts),
            ],
        ));
        header.pack_start(&tool(h, "pencil", "修改工程名称", Self::rename));
        header.pack_start(&tool(h, "folder", "打开工程文件夹", |e| {
            let uri = gio::File::for_path(&e.project.root).uri();
            if let Err(err) =
                gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE)
            {
                e.note(&err.to_string());
            }
        }));
        let export = button(h, "导出", Self::render);
        export.style_context().add_class("primary");
        export.set_image(Some(&glyph("export")));
        export.set_always_show_image(true);
        export.set_tooltip_text(Some("导出整条时间线  Ctrl+E"));
        header.pack_end(&export);
        let prefs = button(h, "导出偏好", |e| {
            e.pause();
            if let Some(window) = e.window.upgrade() {
                if let Some(opts) = options(&window, e.export_preferences.as_ref(), true) {
                    e.export_preferences = Some(opts);
                    e.note("已更新本次会话的导出偏好");
                }
            }
        });
        prefs.set_image(Some(&glyph("bolt-circle")));
        prefs.style_context().add_class("export-preferences");
        prefs.set_always_show_image(true);
        header.pack_end(&prefs);
        header.pack_end(&separator());
        header.pack_end(&menu(
            h,
            "settings",
            "剪辑设置",
            &[
                ("快捷键  Ctrl+/", Self::show_shortcuts),
                ("显示左侧面板", |e| e.rail_panel.show()),
                ("显示右侧面板", |e| e.right_panel.show()),
                ("显示全部轨道", |e| e.reset_tracks()),
                ("解除全部锁定", |e| {
                    e.locked_tracks.clear();
                    e.timeline.queue_draw();
                }),
            ],
        ));
        let trash = tool(h, "trash", "删除当前项目…", Self::trash_project);
        trash.set_sensitive(self.can_trash_project());
        header.pack_end(&trash);
        let appearance = toggle(h, "sun", "深色外观", false, |e, dark| {
            if let Some(w) = e.window.upgrade() {
                if dark {
                    w.style_context().add_class("dark");
                } else {
                    w.style_context().remove_class("dark");
                }
                e.timeline.queue_draw();
            }
        });
        appearance.connect_toggled(|b| {
            b.set_image(Some(&glyph(if b.is_active() { "moon" } else { "sun" })));
            b.set_tooltip_text(Some(if b.is_active() {
                "浅色外观"
            } else {
                "深色外观"
            }));
        });
        header.pack_end(&appearance);
        let presets = button(h, "", |e| e.open_tab(Tab::Style));
        if let Some(child) = presets.child() {
            presets.remove(&child);
        }
        let row = gtk::Box::new(Horizontal, 4);
        row.add(&glyph("layers"));
        row.add(&label("场景预设"));
        row.add(&glyph("chevron-down"));
        presets.add(&row);
        presets.style_context().add_class("scene-presets");
        header.pack_end(&presets);
        let inspector = tool(h, "panel-right", "显示检查器", |e| {
            e.right_panel.show()
        });
        inspector.set_no_show_all(true);
        header.pack_end(&inspector);
        self.right_panel
            .connect_visible_notify(move |panel| inspector.set_visible(!panel.is_visible()));
        window.set_titlebar(Some(&header));
    }

    fn open_tab(&mut self, tab: Tab) {
        self.rail_panel.show();
        self.right_panel.show();
        self.tab(tab, None)
    }

    pub(super) fn build_rail(&self, main: &gtk::Box) {
        let rail = gtk::Box::new(Vertical, 5);
        rail.set_widget_name("rail");
        rail.set_size_request(46, -1);
        main.add(&rail);
        let h = &self.handle;
        for (name, symbol, tab, action) in [
            ("素材", "shelf-media", Some(Tab::Clip), None),
            ("标题", "shelf-title", None, Some(Self::add_title as Action)),
            ("字幕", "shelf-subtitle", Some(Tab::Subtitle), None),
            ("配乐", "shelf-music", Some(Tab::Sound), None),
            ("助手", "shelf-ai", None, Some(Self::assist)),
        ] {
            let b = button(h, name, move |e| {
                if let Some(tab) = tab {
                    e.open_tab(tab);
                }
                if let Some(action) = action {
                    action(e);
                }
            });
            b.style_context().add_class("rail-button");
            b.set_image(Some(&glyph(symbol)));
            b.set_image_position(gtk::PositionType::Top);
            b.set_always_show_image(true);
            rail.add(&b);
            if let Some(tab) = tab {
                self.rail.borrow_mut().push((tab, b));
            }
        }
        let layers = menu(
            h,
            "projects",
            "图层",
            &[
                ("缩放运镜", |e| e.open_tab(Tab::Zoom)),
                ("3D 运镜", |e| e.open_tab(Tab::Motion)),
                ("遮罩", |e| e.open_tab(Tab::Mask)),
                ("贴图和标题", |e| e.open_tab(Tab::Sticker)),
                ("视频叠加", |e| e.open_tab(Tab::Video)),
                ("导入 HTML 标题…", Self::import_html_motion),
            ],
        );
        rail.pack_end(&layers, false, false, 0);
        let global = tool(h, "dot-circle", "全片设置", |e| e.open_tab(Tab::Style));
        global.style_context().add_class("global");
        rail.pack_end(&global, false, false, 0);
        self.rail.borrow_mut().push((Tab::Style, global));
    }

    pub(super) fn subtitle_headers(&self) {
        for (panel, side) in [(&self.panel, false), (&self.inspector, true)] {
            let row = gtk::Box::new(Horizontal, 4);
            row.style_context().add_class("panel-heading");
            if side {
                row.add(&tool(&self.handle, "chevron-left", "返回素材", |e| {
                    e.open_tab(Tab::Clip)
                }));
            }
            let title = label("字幕");
            title.style_context().add_class("panel-title");
            row.pack_start(&title, true, true, 0);
            row.pack_end(
                &tool(
                    &self.handle,
                    if side { "panel-right" } else { "panel-left" },
                    "收起面板",
                    move |e| {
                        if side {
                            e.right_panel.hide()
                        } else {
                            e.rail_panel.hide()
                        }
                    },
                ),
                false,
                false,
                0,
            );
            panel.add(&row);
            panel.add(&gtk::Separator::new(Horizontal));
        }
    }

    pub(super) fn build_transport(&self, stage: &gtk::Box) {
        let h = &self.handle;
        self.seekbar.set_widget_name("seekbar");
        let controls = gtk::Box::new(Horizontal, 3);
        controls.set_widget_name("transport");
        self.clock.style_context().add_class("timecode");
        controls.pack_start(&self.clock, true, true, 0);
        let transport = gtk::Box::new(Horizontal, 4);
        transport.set_margin_start(1);
        transport.add(&tool(h, "prev", "上一帧  ←", |e| e.step(-1.)));
        self.play.set_widget_name("play");
        self.play.set_tooltip_text(Some("播放 / 暂停  空格"));
        let play_icon = gtk::DrawingArea::new();
        play_icon.set_size_request(14, 14);
        let weak = h.clone();
        play_icon.connect_draw(move |area, cr| {
            apply(&weak, |e| {
                let fg = area.style_context().color(area.state_flags());
                cr.set_source_rgba(fg.red(), fg.green(), fg.blue(), fg.alpha());
                crate::icons::draw(
                    cr,
                    if e.preview.playing { "pause" } else { "play" },
                    (area.allocated_width() as f64 - 14.) / 2.,
                    (area.allocated_height() as f64 - 14.) / 2.,
                    14.,
                );
            });
            Propagation::Stop
        });
        self.play.set_image(Some(&play_icon));
        self.play.set_always_show_image(true);
        transport.add(&self.play);
        transport.add(&tool(h, "next", "下一帧  →", |e| e.step(1.)));
        controls.set_center_widget(Some(&transport));
        let monitor = gtk::Scale::with_range(Horizontal, 0., 1., 0.01);
        monitor.set_value(self.monitor);
        monitor.set_size_request(53, -1);
        monitor.set_draw_value(false);
        monitor.set_tooltip_text(Some("监听音量，仅影响预览"));
        let slider = monitor.clone();
        let mute = tool(h, "volume", "静音 / 恢复监听", move |e| {
            let volume = if e.monitor == 0. { e.muted } else { 0. };
            e.set_monitor(volume);
            slider.set_value(volume);
        });
        controls.pack_end(&monitor, false, false, 0);
        controls.pack_end(&mute, false, false, 0);
        let weak = h.clone();
        let mute = mute.downgrade();
        monitor.connect_value_changed(move |slider| {
            let v = slider.value();
            if let Some(b) = mute.upgrade() {
                b.set_image(Some(&glyph(if v == 0. { "mute" } else { "volume" })));
            }
            apply(&weak, |e| e.set_monitor(v));
        });
        stage.add(&controls);
        let settings = gtk::Box::new(Horizontal, 1);
        settings.set_widget_name("preview-tools");
        let fit = button(h, "", |e| e.open_tab(Tab::Style));
        labeled_icon(&fit, "fit-preview", "适应");

        fit.style_context().add_class("fit-aspect");
        fit.set_tooltip_text(Some("画布比例与布局"));
        settings.add(&fit);
        settings.add(&tool(
            h,
            "crop",
            "裁切 · 在画布面板按 Shift 拖动选区",
            |e| e.open_tab(Tab::Style),
        ));
        settings.add(&menu(
            h,
            "plus",
            "添加到画面",
            &[
                ("柔化或突出", |e| e.open_tab(Tab::Mask)),
                ("导入贴图…", Self::add_sticker),
                ("添加标题…", Self::add_title),
                ("添加运镜", |e| e.open_tab(Tab::Zoom)),
            ],
        ));
        settings.add(&toggle(
            h,
            "grid",
            "三分构图参考线，仅在预览显示",
            false,
            |e, v| {
                e.guides = v;
                e.viewer.queue_draw();
            },
        ));
        settings.pack_end(
            &tool(h, "fullscreen", "展开 / 还原预览区", |e| {
                let restore = !(e.rail_panel.is_visible() || e.right_panel.is_visible());
                e.rail_panel.set_visible(restore);
                e.right_panel.set_visible(restore);
            }),
            false,
            false,
            0,
        );
        settings.pack_end(
            &tool(h, "pip", "画中画", |e| e.open_tab(Tab::Video)),
            false,
            false,
            0,
        );
        settings.pack_end(&separator(), false, false, 0);
        settings.pack_end(
            &group(
                h,
                &[("流畅", "流畅预览"), ("原画", "原画预览")],
                1,
                |e, i| {
                    e.fast_preview = i == 0;
                    e.viewer.queue_draw();
                },
            ),
            false,
            false,
            0,
        );
        settings.pack_end(&separator(), false, false, 0);
        settings.pack_end(
            &toggle(h, "repeat", "循环播放", self.looping, |e, v| {
                e.looping = v
            }),
            false,
            false,
            0,
        );
        let speed = gtk::MenuButton::new();
        speed.set_label("1×");
        speed.set_tooltip_text(Some("预览播放速度"));
        let popup = gtk::Popover::new(Some(&speed));
        let rates = gtk::Box::new(Vertical, 2);
        rates.set_margin(5);
        for rate in [0.25, 0.5, 0.75, 1., 1.25, 1.5, 2., 3., 4.] {
            let weak = speed.downgrade();
            let popup = popup.downgrade();
            rates.add(&button(h, &format!("{rate}×"), move |e| {
                e.playback_rate = rate;
                if let Some(s) = weak.upgrade() {
                    s.set_label(&format!("{rate}×"));
                }
                if let Some(pop) = popup.upgrade() {
                    pop.popdown();
                }
                if e.preview.playing {
                    e.seek(e.position, true);
                }
            }));
        }
        rates.show_all();
        popup.add(&rates);
        speed.set_popover(Some(&popup));
        settings.pack_end(&speed, false, false, 0);
        stage.add(&settings);
    }

    pub(super) fn set_monitor(&mut self, value: f64) {
        if value > 0. {
            self.muted = value;
        }
        self.monitor = value;
        self.preview.volume(&self.project, self.index(), value);
    }

    pub(super) fn build_tools(&self, root: &gtk::Box) {
        let h = &self.handle;
        let bar = gtk::Box::new(Horizontal, 1);
        bar.set_widget_name("tools");
        bar.add(&group(
            h,
            &[
                ("cursor", "选择"),
                ("scissors", "分割工具"),
                ("hand", "拖动时间线"),
            ],
            0,
            |e, i| {
                e.timeline_tool = i;
                e.timeline_drag = None;
            },
        ));
        let divider = separator();
        divider.style_context().add_class("history-divider");
        bar.add(&divider);
        let undo = tool(h, "edit-undo-symbolic", "撤销  Ctrl+Z", Self::undo);
        let redo = tool(h, "edit-redo-symbolic", "重做  Ctrl+Shift+Z", Self::redo);
        bar.add(&undo);
        bar.add(&redo);
        bar.add(&separator());
        let split = tool(h, "split", "分割  S", Self::split);
        bar.add(&split);
        bar.add(&tool(
            h,
            "edit-copy-symbolic",
            "复制片段  Ctrl+C",
            Self::copy,
        ));
        let delete = tool(h, "timeline-trash", "删除  D", Self::delete);
        bar.add(&delete);
        bar.add(&tool(h, "bookmark-new-symbolic", "添加标记  M", Self::mark));
        bar.add(&menu(
            h,
            "timeline-plus",
            "添加到时间线",
            &[
                ("在播放头添加字幕", Self::add_subtitle),
                ("在播放头定格", |e| e.freeze_at_playhead(2.)),
                ("添加视频…", Self::append),
            ],
        ));
        bar.add(&tool(h, "microphone", "补录旁白", audio::voiceover));
        bar.add(&separator());
        let assist = button(h, "", Self::assist);
        assist.set_tooltip_text(Some("AI 剪辑  Ctrl+K"));
        labeled_icon(&assist, "ai", "AI 剪辑");
        assist.style_context().add_class("ai");
        bar.add(&assist);
        self.status.set_widget_name("hint");
        self.status.set_max_width_chars(43);
        bar.pack_start(&self.status, true, true, 4);
        let right = gtk::Box::new(Horizontal, 1);
        right.add(&group(
            h,
            &[
                ("image-x-generic-symbolic", "主轨画面和波形"),
                ("waveform", "主轨仅波形"),
            ],
            0,
            |e, i| {
                e.show_thumbnails = i == 0;
                e.timeline.queue_draw();
            },
        ));
        right.add(&toggle(h, "magnet", "按帧吸附", false, |e, b| {
            e.snap = b
        }));
        let visibility = tool(h, "timeline-eye", "显示全部轨道", |e| {
            e.reset_tracks()
        });
        visibility.style_context().add_class("track-visibility");
        right.add(&visibility);
        let divider = separator();
        divider.style_context().add_class("zoom-divider");
        right.add(&divider);
        let fit = tool(h, "fit", "显示全部  Ctrl+0", |e| {
            e.zoom_timeline(-7., e.position)
        });
        right.add(&fit);
        let less = tool(h, "timeline-minus", "缩小时间线  Ctrl+-", |e| {
            e.zoom_timeline(-0.5, e.position)
        });
        right.add(&less);
        self.timeline_zoom.set_size_request(72, -1);
        self.timeline_zoom.set_draw_value(false);
        self.timeline_zoom
            .set_tooltip_text(Some("时间线缩放  Ctrl+滚轮"));
        right.add(&self.timeline_zoom);
        let more = tool(h, "timeline-plus", "放大时间线  Ctrl++", |e| {
            e.zoom_timeline(0.5, e.position)
        });
        more.set_image(Some(&icon("timeline-plus", 11)));
        right.add(&more);
        let scale_changed = move |scale: &gtk::Scale| {
            let level = scale.value();
            fit.set_sensitive(level > 0.);
            less.set_sensitive(level > 0.);
            more.set_sensitive(level < scale.adjustment().upper());
        };
        scale_changed(&self.timeline_zoom);
        self.timeline_zoom.connect_value_changed(scale_changed);
        self.timeline_zoom
            .connect_button_press_event(|scale, event| {
                if event.button() == 1 && event.event_type() == gdk::EventType::DoubleButtonPress {
                    scale.set_value(0.);
                    Propagation::Stop
                } else {
                    Propagation::Proceed
                }
            });
        let shortcut = tool(h, "keyboard", "快捷键  Ctrl+/", Self::show_shortcuts);
        shortcut.style_context().add_class("shortcut");
        right.add(&shortcut);
        bar.pack_end(&right, false, false, 0);
        root.add(&bar);

        // Selection, locks, edits and playback already invalidate the timeline.
        // Keep these controls in step without polling or capturing the editor.
        let sync = move |e: &Editor| {
            undo.set_sensitive(!e.back.is_empty());
            redo.set_sensitive(!e.forward.is_empty());
            let (i, t) = e.project.locate(e.position);
            let segment = &e.project.segments[i];
            let interior = t - segment.start > 1e-6 && segment.start + segment.duration - t > 1e-6;
            split.set_sensitive(interior && !e.locked_tracks.contains(&Tab::Clip));
            let target =
                e.selected.is_some() || (e.active == Tab::Clip && e.project.segments.len() > 1);
            delete.set_sensitive(target && !e.locked_tracks.contains(&e.active));
            let all = e.hidden_tracks.is_empty() && e.show_thumbnails;
            let style = visibility.style_context();
            if style.has_class("track-visibility") != all {
                if all {
                    style.add_class("track-visibility");
                } else {
                    style.remove_class("track-visibility");
                }
                visibility.set_image(Some(&glyph(if all { "timeline-eye" } else { "eye-off" })));
            }
        };
        sync(self);
        let weak = h.clone();
        self.timeline.connect_draw(move |_, _| {
            if let Some(editor) = weak.upgrade() {
                if let Ok(e) = editor.try_borrow() {
                    sync(&e);
                }
            }
            Propagation::Proceed
        });
        let timeline = self.timeline.downgrade();
        self.title.connect_label_notify(move |_| {
            if let Some(timeline) = timeline.upgrade() {
                timeline.queue_draw();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::title_inspector::fixture;
    use super::*;

    fn find(widget: &gtk::Widget, class: &str) -> Option<gtk::Button> {
        if widget.style_context().has_class(class) {
            if let Ok(button) = widget.clone().downcast::<gtk::Button>() {
                return Some(button);
            }
        }
        widget
            .downcast_ref::<gtk::Container>()?
            .children()
            .iter()
            .find_map(|w| find(w, class))
    }

    fn wait(check: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !check() {
            gtk::main_iteration_do(false);
            assert!(
                std::time::Instant::now() < deadline,
                "toolbar state did not update"
            );
            thread::sleep(Duration::from_millis(4));
        }
    }

    #[test]
    fn gtk_toolbar_sensitivity_history_zoom_and_cancel_project_trash() {
        let Some(f) = fixture::open() else {
            return;
        };
        let controls =
            |name| find(f.window.upcast_ref(), name).unwrap_or_else(|| panic!("missing {name}"));
        let undo = controls("edit-undo-symbolic");
        let redo = controls("edit-redo-symbolic");
        let delete = controls("timeline-trash");
        let split = controls("split");
        let fit = controls("fit");
        let less = controls("timeline-minus");
        wait(|| f.window.is_mapped());
        assert!(!undo.is_sensitive() && !redo.is_sensitive());
        assert!(!delete.is_sensitive() && !split.is_sensitive());
        assert!(!fit.is_sensitive() && !less.is_sensitive());
        f.state.borrow_mut().zoom_timeline(0.5, 0.);
        assert!(fit.is_sensitive() && less.is_sensitive());
        fit.emit_clicked();
        assert!(!fit.is_sensitive() && !less.is_sensitive());
        f.state.borrow_mut().seek(0.8, false);
        wait(|| split.is_sensitive());
        split.emit_clicked();
        wait(|| undo.is_sensitive() && delete.is_sensitive());
        assert_eq!(f.state.borrow().project.segments.len(), 2);
        let trash = find(&f.window.titlebar().unwrap(), "trash").unwrap();
        assert!(trash.is_sensitive());
        let shown = Rc::new(std::cell::Cell::new(false));
        let observed = shown.clone();
        glib::timeout_add_local_once(Duration::from_millis(60), move || {
            for w in gtk::Window::list_toplevels() {
                if let Ok(dialog) = w.downcast::<gtk::MessageDialog>() {
                    if dialog.is_visible() {
                        observed.set(true);
                        dialog.response(Response::Cancel);
                    }
                }
            }
        });
        trash.emit_clicked();
        assert!(shown.get());
        assert_eq!(f.state.borrow().project.segments.len(), 2);
        assert!(f.root.join("project.json").exists());
        undo.emit_clicked();
        wait(|| redo.is_sensitive() && !undo.is_sensitive() && !delete.is_sensitive());
        assert_eq!(f.state.borrow().project.segments.len(), 1);
        f.window.close();
    }
}
