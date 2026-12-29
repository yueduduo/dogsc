//! Project media and a per-window collection of explicitly selected files.
use super::*;
use crate::icons::icon;
use media::Item;

#[derive(Default)]
pub(super) struct Shelf {
    pub files: Vec<Item>,
    pub external: bool,
    pub filter: usize,
    pub search: String,
    pub searching: bool,
    pub list: bool,
    pub zoom: usize,
    pub clips: bool,
}

pub(super) fn icon_button(
    h: &Handle,
    name: &str,
    tooltip: &str,
    action: impl Fn(&mut Editor) + 'static,
) -> gtk::Button {
    let b = button(h, "", action);
    b.set_image(Some(&icon(name, 12)));
    b.set_always_show_image(true);
    b.set_tooltip_text(Some(tooltip));
    b.style_context().add_class("asset-tool");
    b
}

impl Editor {
    fn collect_files(&mut self, folder: bool) {
        self.pause();
        let chooser = gtk::FileChooserDialog::with_buttons(
            Some(if folder {
                "添加素材文件夹"
            } else {
                "导入素材"
            }),
            self.window.upgrade().as_ref(),
            if folder {
                gtk::FileChooserAction::SelectFolder
            } else {
                gtk::FileChooserAction::Open
            },
            &[("取消", Response::Cancel), ("导入", Response::Ok)],
        );
        chooser.set_local_only(true);
        chooser.set_select_multiple(!folder);
        let paths = if chooser.run() == Response::Ok {
            chooser.filenames()
        } else {
            vec![]
        };
        chooser.close();
        if paths.is_empty() {
            return;
        }
        let files = if folder {
            match fs::read_dir(&paths[0]) {
                Ok(entries) => entries
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|f| f.is_file()))
                    .map(|e| e.path())
                    .collect(),
                Err(err) => {
                    self.note(&err.to_string());
                    return;
                }
            }
        } else {
            paths
        };
        let mut incoming: Vec<_> = files.into_iter().filter_map(Item::local).collect();
        incoming.sort_by(|a, b| a.name.cmp(&b.name));
        if incoming.is_empty() {
            self.note("未找到可添加的视频、图片、音频或 HTML 动效文件。");
            return;
        }
        for item in incoming {
            if !self.shelf.files.iter().any(|s| s.path == item.path) {
                self.shelf.files.push(item)
            }
        }
        self.shelf.external = true;
        self.shelf.filter = 0;
        self.shelf.search.clear();
        self.refresh();
    }

    fn paint_cards(&self, body: &gtk::Box) {
        for child in body.children() {
            body.remove(&child)
        }
        let items = if self.shelf.external {
            self.shelf.files.clone()
        } else {
            media::project_items(&self.project)
        };
        let grid = gtk::Grid::new();
        grid.set_row_spacing(9);
        grid.set_column_spacing(10);
        let cols = if self.shelf.list {
            1
        } else {
            [2, 3, 4, 5][self.shelf.zoom]
        };
        let width = (201 - (cols - 1) * 10) / cols;
        let mut count = 0;
        for item in items {
            if !item.matches(self.shelf.filter, &self.shelf.search) {
                continue;
            }
            let card = media_card::card(&self.handle, item, width, self.shelf.list);
            grid.attach(&card, count % cols, count / cols, 1, 1);
            count += 1;
        }
        if count == 0 {
            let msg = label(if self.shelf.external && self.shelf.files.is_empty() {
                "导入本地文件或选取素材文件夹"
            } else {
                "没有匹配的素材"
            });
            msg.style_context().add_class("dim-label");
            msg.set_line_wrap(true);
            msg.set_xalign(0.5);
            body.add(&msg);
        } else {
            body.add(&grid)
        }
        body.show_all();
    }

    pub(super) fn library_panel(&self) {
        let (h, panel) = (&self.handle, &self.panel);
        let group = gtk::Box::new(Vertical, 7);
        group.style_context().add_class("asset-shelf");
        panel.pack_start(&group, true, true, 0);
        let row = gtk::Box::new(Horizontal, 5);
        let title = label("素材");
        title.style_context().add_class("panel-title");
        row.pack_start(&title, true, true, 0);
        row.add(&icon_button(h, "search", "搜索素材", |e| {
            e.shelf.searching = !e.shelf.searching;
            if !e.shelf.searching {
                e.shelf.search.clear()
            }
            e.refresh()
        }));
        let import = button(h, "导入", |e| e.collect_files(false));
        import.style_context().add_class("asset-import");
        import.set_image(Some(&icon("plus", 10)));
        import.set_always_show_image(true);
        row.add(&import);
        row.add(&icon_button(h, "panel-left", "收起面板", |e| {
            e.rail_panel.hide()
        }));
        group.add(&row);
        group.add(&gtk::Separator::new(Horizontal));
        let results = gtk::Box::new(Vertical, 4);
        let search = gtk::SearchEntry::new();
        if self.shelf.searching {
            search.set_placeholder_text(Some("搜索素材"));
            search.set_text(&self.shelf.search);
            let handle = h.clone();
            let body = results.downgrade();
            search.connect_search_changed(move |input| {
                apply(&handle, |e| {
                    if let Some(body) = body.upgrade() {
                        e.shelf.search = input.text().into();
                        e.paint_cards(&body)
                    }
                })
            });
            group.add(&search);
        }
        let switch = gtk::Box::new(Horizontal, 5);
        let segmented = gtk::Box::new(Horizontal, 0);
        segmented.style_context().add_class("segmented");
        segmented.set_homogeneous(true);
        for (ext, name, count) in [
            (false, "本项目", media::project_items(&self.project).len()),
            (true, "素材库", self.shelf.files.len()),
        ] {
            let b = button(h, &format!("{name}  {count}"), move |e| {
                e.shelf.external = ext;
                e.shelf.clips = false;
                e.refresh()
            });
            if self.shelf.external == ext {
                b.style_context().add_class("asset-active")
            }
            segmented.pack_start(&b, true, true, 0);
        }
        switch.pack_start(&segmented, true, true, 0);
        switch.add(&icon_button(
            h,
            "folder-plus",
            "添加素材文件夹",
            |e| e.collect_files(true),
        ));
        group.add(&switch);
        let filters = gtk::Box::new(Horizontal, 1);
        filters.set_homogeneous(true);
        for (i, name) in ["全部", "录制", "视频", "图片", "音频", "动效"]
            .into_iter()
            .enumerate()
        {
            let b = button(h, name, move |e| {
                e.shelf.filter = i;
                e.shelf.clips = false;
                e.refresh()
            });
            b.style_context().add_class("asset-filter");
            if self.shelf.filter == i {
                b.style_context().add_class("selected")
            }
            filters.add(&b);
        }
        group.add(&filters);
        if self.shelf.clips {
            self.clip_list(&results);
        } else {
            self.paint_cards(&results)
        }
        let viewport = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        viewport.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        viewport.set_min_content_height(80);
        viewport.add(&results);
        group.pack_start(&viewport, true, true, 0);
        group.add(&gtk::Separator::new(Horizontal));
        let bottom = gtk::Box::new(Horizontal, 2);
        for (list, symbol, label) in [(false, "grid", "网格"), (true, "list", "列表")] {
            let b = icon_button(h, symbol, label, move |e| {
                e.shelf.list = list;
                e.shelf.clips = false;
                e.refresh()
            });
            if self.shelf.list == list {
                b.style_context().add_class("selected")
            }
            bottom.add(&b);
        }
        let smaller = icon_button(h, "minus", "缩小缩略图", |e| {
            e.shelf.zoom = (e.shelf.zoom + 1).min(3);
            e.refresh()
        });
        bottom.add(&smaller);
        let size = gtk::Scale::with_range(Horizontal, 0., 3., 1.);
        size.set_draw_value(false);
        size.set_value((3 - self.shelf.zoom) as f64);
        size.set_sensitive(!self.shelf.list);
        let handle = h.clone();
        let body = results.downgrade();
        size.connect_value_changed(move |s| {
            apply(&handle, |e| {
                e.shelf.zoom = 3 - (s.value().round() as usize).min(3);
                if let Some(body) = body.upgrade() {
                    if !e.shelf.clips {
                        e.paint_cards(&body)
                    }
                }
            })
        });
        bottom.pack_start(&size, true, true, 0);
        bottom.add(&icon_button(h, "plus", "放大缩略图", |e| {
            e.shelf.zoom = e.shelf.zoom.saturating_sub(1);
            e.refresh()
        }));
        let more = gtk::MenuButton::new();
        more.set_image(Some(&icon("more", 12)));
        more.set_always_show_image(true);
        more.style_context().add_class("asset-tool");
        more.set_tooltip_text(Some("更多素材操作"));
        let pop = gtk::Popover::new(Some(&more));
        let actions = gtk::Box::new(Vertical, 4);
        actions.set_margin(6);
        for (name, action) in [
            (
                "片段与标记",
                (|e: &mut Editor| {
                    e.shelf.clips = !e.shelf.clips;
                    e.refresh()
                }) as fn(&mut Editor),
            ),
            ("添加视频", Self::append),
            ("导入工程片段", Self::append_project),
            ("导入 HTML 标题…", Self::import_html_motion),
        ] {
            let weak = pop.downgrade();
            actions.add(&button(h, name, move |e| {
                if let Some(p) = weak.upgrade() {
                    p.popdown()
                }
                action(e)
            }));
        }
        actions.show_all();
        pop.add(&actions);
        more.set_popover(Some(&pop));
        bottom.add(&more);
        group.add(&bottom);
        if self.shelf.searching {
            let weak = search.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(s) = weak.upgrade() {
                    s.grab_focus();
                }
            });
        }
    }
}
