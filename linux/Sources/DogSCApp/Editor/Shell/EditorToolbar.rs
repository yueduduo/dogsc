//! The editor toolbar exposes the same actions as the menus and key bindings.
use super::*;
use crate::icons::icon;

fn tool(h: &Handle, name: &str, hint: &str, action: impl Fn(&mut Editor) + 'static) -> gtk::Button {
    let b = button(h, "", action);
    b.set_image(Some(&icon(name, 14)));
    b.set_always_show_image(true);
    b.set_tooltip_text(Some(hint));
    b.style_context().add_class("icon-button");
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
    b.set_image(Some(&icon(name, 14)));
    b.set_always_show_image(true);
    b.set_tooltip_text(Some(hint));
    b.set_focus_on_click(false);
    b.style_context().add_class("icon-button");
    b.set_active(initial);
    let weak = h.clone();
    b.connect_toggled(move |b| apply(&weak, |e| action(e, b.is_active())));
    b
}

fn separator() -> gtk::Separator {
    let div = gtk::Separator::new(Vertical);
    div.set_margin(5);
    div
}

type Action = fn(&mut Editor);

fn menu(h: &Handle, symbol: &str, hint: &str, entries: &[(&str, Action)]) -> gtk::MenuButton {
    let b = gtk::MenuButton::new();
    b.set_image(Some(&icon(symbol, 14)));
    b.set_always_show_image(true);
    b.set_tooltip_text(Some(hint));
    b.style_context().add_class("icon-button");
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
            b.set_image(Some(&icon(name, 14)));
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

    pub(super) fn build_header(&self, window: &gtk::Window) {
        let h = &self.handle;
        let header = gtk::HeaderBar::new();
        header.set_show_close_button(false);
        header.set_decoration_layout(Some(":"));
        header.set_has_subtitle(false);
        header.set_spacing(5);
        let traffic = gtk::Box::new(Horizontal, 6);
        traffic.set_widget_name("traffic");
        traffic.set_valign(gtk::Align::Center);
        traffic.set_margin_end(7);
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
            let small = image.scale_simple(17, 17, gdk_pixbuf::InterpType::Bilinear);
            header.pack_start(&gtk::Image::from_pixbuf(small.as_ref()));
        }
        self.title.set_max_width_chars(28);
        self.title.set_margin_start(3);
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
        export.set_image(Some(&icon("export", 13)));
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
        prefs.set_image(Some(&icon("bolt", 14)));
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
        header.pack_end(&tool(h, "trash", "删除当前选中项", Self::delete));
        header.pack_end(&toggle(h, "sun", "深色外观", false, |e, dark| {
            if let Some(w) = e.window.upgrade() {
                if dark {
                    w.style_context().add_class("dark");
                } else {
                    w.style_context().remove_class("dark");
                }
                e.timeline.queue_draw();
            }
        }));
        let presets = button(h, "场景预设  ⌄", |e| e.open_tab(Tab::Style));
        presets.set_image(Some(&icon("layers", 14)));
        presets.set_always_show_image(true);
        header.pack_end(&presets);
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
            ("素材", "media", Some(Tab::Clip), None),
            ("标题", "title", None, Some(Self::add_title as Action)),
            ("字幕", "subtitle", Some(Tab::Subtitle), None),
            ("配乐", "music", Some(Tab::Sound), None),
            ("助手", "ai", None, Some(Self::assist)),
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
            b.set_image(Some(&icon(symbol, 17)));
            b.set_image_position(gtk::PositionType::Top);
            b.set_always_show_image(true);
            rail.add(&b);
            if let Some(tab) = tab {
                self.rail.borrow_mut().push((tab, b));
            }
        }
        let layers = menu(
            h,
            "layers",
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
        let transport = gtk::Box::new(Horizontal, 5);
        transport.add(&tool(h, "prev", "上一帧  ←", |e| e.step(-1.)));
        self.play.set_widget_name("play");
        self.play.set_tooltip_text(Some("播放 / 暂停  空格"));
        let play_icon = gtk::DrawingArea::new();
        play_icon.set_size_request(14, 14);
        let weak = h.clone();
        play_icon.connect_draw(move |area, cr| {
            apply(&weak, |e| {
                cr.set_source_rgb(1., 1., 1.);
                crate::icons::draw(
                    cr,
                    if e.preview.playing { "pause" } else { "play" },
                    (area.allocated_width() as f64 - 13.) / 2.,
                    (area.allocated_height() as f64 - 13.) / 2.,
                    13.,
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
        monitor.set_size_request(59, -1);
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
                b.set_image(Some(&icon(if v == 0. { "mute" } else { "volume" }, 14)));
            }
            apply(&weak, |e| e.set_monitor(v));
        });
        stage.add(&controls);
        let settings = gtk::Box::new(Horizontal, 1);
        settings.set_widget_name("preview-tools");
        let fit = button(h, "适应", |e| e.open_tab(Tab::Style));
        fit.set_image(Some(&icon("fit", 14)));
        fit.set_always_show_image(true);
        fit.style_context().add_class("global");
        fit.set_tooltip_text(Some("画布比例与布局"));
        settings.add(&fit);
        settings.add(&tool(
            h,
            "crop",
            "裁切 · 在画布面板按 Shift 拖动选区",
            |e| e.open_tab(Tab::Style),
        ));
        settings.add(&tool(h, "plus", "添加运镜", |e| e.open_tab(Tab::Zoom)));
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
        bar.add(&separator());
        for (name, hint, action) in [
            ("edit-undo-symbolic", "撤销  Ctrl+Z", Self::undo as Action),
            ("edit-redo-symbolic", "重做  Ctrl+Shift+Z", Self::redo),
            ("split", "分割  S", Self::split),
            ("edit-copy-symbolic", "复制片段  Ctrl+C", Self::copy),
            ("trash", "删除  D", Self::delete),
            ("bookmark-new-symbolic", "添加标记  M", Self::mark),
            ("plus", "添加视频", Self::append),
            ("microphone", "补录旁白", audio::voiceover),
        ] {
            if name == "split" {
                bar.add(&separator());
            }
            bar.add(&tool(h, name, hint, action));
        }
        bar.add(&separator());
        let assist = tool(h, "ai", "AI 剪辑  Ctrl+K", Self::assist);
        assist.set_label("AI 剪辑");
        assist.style_context().add_class("ai");
        bar.add(&assist);
        self.status.set_widget_name("hint");
        self.status.set_max_width_chars(43);
        bar.pack_start(&self.status, true, true, 4);
        let right = gtk::Box::new(Horizontal, 1);
        right.add(&group(
            h,
            &[
                ("image-x-generic-symbolic", "主轨画面"),
                ("waveform", "配乐轨道"),
            ],
            0,
            |e, i| e.open_tab(if i == 0 { Tab::Clip } else { Tab::Sound }),
        ));
        right.add(&toggle(h, "magnet", "按帧吸附", false, |e, b| {
            e.snap = b
        }));
        let visibility = tool(h, "eye", "显示全部轨道", |e| e.reset_tracks());
        visibility.style_context().add_class("track-visibility");
        right.add(&visibility);
        right.add(&separator());
        right.add(&tool(h, "fit", "显示全部  Ctrl+0", |e| {
            e.zoom_timeline(-7., e.position)
        }));
        right.add(&tool(h, "minus", "缩小时间线  Ctrl+-", |e| {
            e.zoom_timeline(-0.5, e.position)
        }));
        self.timeline_zoom.set_size_request(82, -1);
        self.timeline_zoom.set_draw_value(false);
        self.timeline_zoom
            .set_tooltip_text(Some("时间线缩放  Ctrl+滚轮"));
        right.add(&self.timeline_zoom);
        right.add(&tool(h, "plus", "放大时间线  Ctrl++", |e| {
            e.zoom_timeline(0.5, e.position)
        }));
        let shortcut = tool(h, "keyboard", "快捷键  Ctrl+/", Self::show_shortcuts);
        shortcut.style_context().add_class("shortcut");
        right.add(&shortcut);
        bar.pack_end(&right, false, false, 0);
        root.add(&bar);
    }
}
