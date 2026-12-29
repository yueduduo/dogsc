//! The recorder and its project shortcut are separate windows. Drags,
//! edge-clamping and screen capture bounds refer to the main strip only.
use super::*;

pub(super) struct Shortcut {
    pub window: gtk::Window,
    pub button: gtk::Button,
    label: gtk::Label,
    icon: gtk::Box,
    menu: Cell<bool>,
}

impl Shortcut {
    pub fn new(parent: &gtk::Window) -> Self {
        let window = gtk::Window::new(gtk::WindowType::Popup);
        surface::floating(&window);
        card(&window);
        window.set_widget_name("recorder-shortcut");
        window.set_transient_for(Some(parent));
        window.set_accept_focus(false);
        window.set_title("DogSC · 项目");
        let button = surface::button("打开项目", 94, 36);
        let row = gtk::Box::new(Horizontal, 6);
        row.set_halign(gtk::Align::Center);
        let icon = gtk::Box::new(Horizontal, 0);
        icon.style_context().add_class("accent");
        row.add(&icon);
        let label = gtk::Label::new(None);
        row.add(&label);
        button.add(&row);
        window.add(&button);
        Self {
            window,
            button,
            label,
            icon,
            menu: Cell::new(false),
        }
    }

    pub fn connect(&self, bar: &Rc<Bar>) {
        let owner = &bar.window;
        owner.connect_map(clone!(@weak bar=>move|_|bar.shortcut.place(&bar)));
        owner.connect_unmap(clone!(@weak bar=>move|_|bar.shortcut.window.hide()));
        owner.connect_configure_event(clone!(@weak bar=>@default-return false,move|_,_|{
            bar.shortcut.place(&bar);
            false
        }));
        bar.stack
            .connect_visible_child_name_notify(clone!(@weak bar=>move|_|bar.shortcut.place(&bar)));
        self.button.connect_clicked(clone!(@weak bar=>move|_|{
            let recent=bar.prefs.borrow().recent_project.clone();
            if let Some(path)=recent.filter(|p|p.is_dir()){
                match Project::load(&path){
                    Ok(p)=>bar.edit(p),
                    Err(e)=>{
                        error(&bar.window,&e);
                        bar.choose(true);
                    }
                }
            }else{
                bar.choose(true);
            }
        }));
        self.update(bar);
    }

    pub fn attach(&self, bar: &Rc<Bar>, menu: &gtk::Window) {
        menu.connect_show(clone!(@weak bar=>move|_|{
            bar.shortcut.menu.set(true);
            bar.shortcut.window.hide();
        }));
        menu.connect_hide(clone!(@weak bar=>move|_|{
            bar.shortcut.menu.set(false);
            bar.shortcut.place(&bar);
        }));
    }

    pub fn update(&self, bar: &Bar) {
        let p = bar.prefs.borrow();
        let recent = p.recent_project.as_ref().filter(|path| path.is_dir());
        let title = if recent.is_some() {
            "继续剪辑"
        } else {
            "打开项目…"
        };
        self.label.set_text(title);
        self.button.set_tooltip_text(Some(
            &recent.map_or_else(|| title.to_owned(), |p| p.display().to_string()),
        ));
        for item in self.icon.children() {
            self.icon.remove(&item);
        }
        self.icon.add(&dogsc::icons::icon(
            if recent.is_some() {
                "panel-left"
            } else {
                "folder"
            },
            15,
        ));
        self.button.show_all();
        drop(p);
        self.place(bar);
    }

    fn place(&self, bar: &Bar) {
        let parent = &bar.window;
        if self.menu.get()
            || !parent.is_mapped()
            || bar.finishing.get()
            || bar.stack.visible_child_name().as_deref() != Some("setup")
        {
            self.window.hide();
            return;
        }
        let Some(root) = parent.window() else { return };
        let Some(monitor) = root.display().monitor_at_window(&root) else {
            return;
        };
        let area = monitor.workarea();
        let (x, y) = parent.position();
        let (w, h) = parent.size();
        let width = (self.label.preferred_width().1 + 46).max(94);
        self.button.set_size_request(width, 36);
        let left = (x + (w - width) / 2).clamp(
            area.x() + 8,
            (area.x() + area.width() - 8 - width).max(area.x() + 8),
        );
        let below = y + h + 10;
        let top = if below + 36 <= area.y() + area.height() - 8 {
            below
        } else {
            (y - 46).max(area.y() + 8)
        };
        self.window.move_(left, top);
        self.window.show_all();
    }
}

impl Bar {
    pub(super) fn remember(&self, path: Option<PathBuf>) {
        let mut prefs = self.prefs.borrow_mut();
        if prefs.recent_project != path {
            prefs.recent_project = path;
            if let Err(e) = prefs.save() {
                eprintln!("保存最近项目失败 · {e}")
            }
        }
        drop(prefs);
        self.shortcut.update(self);
    }
}
