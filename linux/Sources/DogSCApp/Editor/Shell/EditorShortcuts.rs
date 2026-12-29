//! Window-local editor commands. No X11 grabs. Keyboard events from editable
//! controls are left to GTK and its input method by EditorWorkspace.
use super::{Editor, Propagation, Response, Tab};
use crate::{localization::text, project::Result};
use gdk::{
    keys::{constants as key, Key},
    ModifierType as Mods,
};
use gtk::{
    prelude::*,
    Orientation::{Horizontal, Vertical},
};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
    rc::Rc,
};

const CTRL: u8 = 1;
const SHIFT: u8 = 2;
const ALT: u8 = 4;

#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, Serialize, Deserialize)]
struct Chord {
    key: u32,
    modifiers: u8,
}

impl Chord {
    fn new(key: Key, modifiers: u8) -> Self {
        Self {
            key: *key,
            modifiers,
        }
    }

    fn read(key: Key, state: Mods) -> Option<Self> {
        if state.intersects(
            Mods::SUPER_MASK
                | Mods::HYPER_MASK
                | Mods::META_MASK
                | Mods::MOD4_MASK
                | Mods::MOD5_MASK,
        ) {
            return None;
        }
        let mut flags = 0;
        for (source, target) in [
            (Mods::SHIFT_MASK, SHIFT),
            (Mods::CONTROL_MASK, CTRL),
            (Mods::MOD1_MASK, ALT),
        ] {
            if state.contains(source) {
                flags |= target;
            }
        }
        let mut key = key.to_lower();
        if key == key::plus && flags & CTRL != 0 {
            flags &= !SHIFT;
            key = key::equal;
        }
        Some(Self::new(key, flags))
    }

    fn allowed(self) -> bool {
        let key = Key::from(self.key);
        let supported = (key::space..=key::asciitilde).contains(&key)
            || (key::F1..=key::F12).contains(&key)
            || matches!(
                key,
                key::Left
                    | key::Right
                    | key::Up
                    | key::Down
                    | key::Home
                    | key::End
                    | key::Page_Up
                    | key::Page_Down
                    | key::Delete
                    | key::BackSpace
            );
        supported
            && self.modifiers <= CTRL | ALT | SHIFT
            && key.to_lower() == key
            && !matches!(
                (self.modifiers, key),
                (CTRL, key::slash | key::space | key::plus | key::w | key::q)
                    | (SHIFT, key::space)
                    | (ALT, key::F4)
                    | (3, key::question | key::plus)
                    | (5, key::s | key::m)
            )
    }

    fn label(self) -> String {
        let mut label = String::new();
        for (flag, name) in [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")] {
            if self.modifiers & flag != 0 {
                label.push_str(name);
            }
        }
        let key = Key::from(self.key);
        match key {
            key::Left => label.push('←'),
            key::Right => label.push('→'),
            key::Up => label.push('↑'),
            key::Down => label.push('↓'),
            key::space => label.push_str(&text("空格")),
            key::equal if self.modifiers == CTRL => label.push('+'),
            key::BackSpace => label.push_str("Backspace"),
            key::Delete => label.push_str("Delete"),
            _ => match key.to_unicode() {
                Some(c) if !c.is_control() => label.push(c.to_ascii_uppercase()),
                _ => label.push_str(&key.name().unwrap_or_default()),
            },
        }
        label
    }
}

struct Action {
    id: &'static str,
    title: &'static str,
    key: Key,
    modifiers: u8,
    run: fn(&mut Editor),
}

impl Action {
    fn standard(&self) -> Chord {
        Chord::new(self.key, self.modifiers)
    }
    fn alias(&self) -> Option<Chord> {
        match self.id {
            "remove" => Some(Chord::new(key::Delete, 0)),
            "redo" => Some(Chord::new(key::y, CTRL)),
            _ => None,
        }
    }
}

macro_rules! action {
    ($id:literal,$title:literal,$key:ident,$flags:expr,$run:expr) => {
        Action {
            id: $id,
            title: $title,
            key: key::$key,
            modifiers: $flags,
            run: $run,
        }
    };
}

const ACTIONS: &[Action] = &[
    action!("split", "在播放头切开片段", s, 0, Editor::split),
    action!("marker", "添加标记", m, 0, Editor::mark),
    action!("remove", "删除当前选中项", d, 0, Editor::delete),
    action!(
        "trimBefore",
        "向前修剪，移除播放头前的部分",
        q,
        0,
        |e| e.trim(true)
    ),
    action!(
        "trimAfter",
        "向后修剪，移除播放头后的部分",
        w,
        0,
        |e| e.trim(false)
    ),
    action!("undo", "撤销", z, CTRL, Editor::undo),
    action!("redo", "重做", z, CTRL | SHIFT, Editor::redo),
    action!("copy", "复制所选片段", c, CTRL, Editor::copy),
    action!("cut", "剪切所选片段", x, CTRL, |e| {
        e.copy();
        e.delete();
    }),
    action!("paste", "粘贴片段", v, CTRL, Editor::paste),
    action!(
        "pasteAttributes",
        "粘贴同类片段属性",
        v,
        CTRL | SHIFT,
        Editor::paste_attributes
    ),
    action!(
        "duplicate",
        "在所选片段后制作副本",
        d,
        CTRL,
        |e| {
            let clipboard = e.clipboard.take();
            e.clipboard = Some(super::clipboard::Selection::Clip(Box::new(
                e.current_segment(),
            )));
            e.paste();
            e.clipboard = clipboard;
        }
    ),
    action!("play", "播放 / 暂停", space, 0, Editor::toggle),
    action!("previousFrame", "后退 1 帧", Left, 0, |e| e.step(-1.)),
    action!("nextFrame", "前进 1 帧", Right, 0, |e| e.step(1.)),
    action!("backFive", "后退 5 帧", Left, SHIFT, |e| e.step(-5.)),
    action!("forwardFive", "前进 5 帧", Right, SHIFT, |e| e.step(5.)),
    action!("previousCut", "上一个剪辑点", Up, 0, |e| e
        .seek_cut(false)),
    action!("nextCut", "下一个剪辑点", Down, 0, |e| e
        .seek_cut(true)),
    action!("prevMark", "上一个标记", bracketleft, 0, |e| e
        .jump_to_marker(false)),
    action!("nextMark", "下一个标记", bracketright, 0, |e| e
        .jump_to_marker(true)),
    action!("zoom", "缩放运镜", z, 0, |e| e.tab(Tab::Zoom, None)),
    action!("fit", "显示完整时间线", _0, CTRL, |e| e
        .zoom_timeline(-7., e.position)),
    action!("zoomIn", "放大时间线", equal, CTRL, |e| e
        .zoom_timeline(0.5, e.position)),
    action!("zoomOut", "缩小时间线", minus, CTRL, |e| e
        .zoom_timeline(-0.5, e.position)),
    action!("save", "保存工程", s, CTRL, |e| {
        e.save();
    }),
    action!("export", "导出成片", e, CTRL, Editor::render),
    action!(
        "exportSelection",
        "导出选中的主片段范围",
        x,
        ALT,
        |e| e.render_video(true)
    ),
    action!("assistant", "AI 剪辑", k, CTRL, Editor::assist),
];

#[derive(Clone, Default)]
struct Map(BTreeMap<String, Chord>);

impl Map {
    fn chord(&self, a: &Action) -> Chord {
        self.0.get(a.id).copied().unwrap_or_else(|| a.standard())
    }

    fn find(&self, chord: Chord) -> Option<&'static Action> {
        ACTIONS.iter().find(|a| {
            self.chord(a) == chord || (a.alias() == Some(chord) && !self.0.contains_key(a.id))
        })
    }

    fn assign(&mut self, a: &Action, chord: Chord) -> Result<()> {
        if !chord.allowed() {
            return Err(text("这个按键由系统或菜单使用，请换一个组合"));
        }
        if let Some(other) = self.find(chord).filter(|other| other.id != a.id) {
            return Err(format!("{} · {}", text("快捷键冲突"), text(other.title)));
        }
        if chord == a.standard() {
            if let Some(other) = a
                .alias()
                .and_then(|c| self.find(c))
                .filter(|other| other.id != a.id)
            {
                return Err(format!("{} · {}", text("快捷键冲突"), text(other.title)));
            }
            self.0.remove(a.id);
        } else {
            self.0.insert(a.id.into(), chord);
        }
        Ok(())
    }

    fn load(path: &Path) -> Self {
        let Some(map) = fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
        else {
            return Self::default();
        };
        let mut map = Self(map);
        map.0
            .retain(|id, c| ACTIONS.iter().any(|a| a.id == id && *c != a.standard()));
        let mut seen = HashSet::new();
        for action in ACTIONS {
            let chord = map.chord(action);
            if !chord.allowed()
                || !seen.insert(chord)
                || (chord == action.standard() && action.alias().is_some_and(|c| !seen.insert(c)))
            {
                return Self::default();
            }
        }
        map
    }

    fn save(&self, path: &Path) -> Result<()> {
        let dir = path.parent().ok_or("无效配置路径")?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&file, &self.0).map_err(|e| e.to_string())?;
        file.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn label(&self, a: &Action) -> String {
        let primary = self.chord(a);
        if let Some(c) = a.alias().filter(|_| primary == a.standard()) {
            format!("{} / {}", primary.label(), c.label())
        } else {
            primary.label()
        }
    }
}

fn path() -> std::path::PathBuf {
    glib::user_config_dir().join("dogsc/editor-shortcuts.json")
}
thread_local! {
    static CURRENT:RefCell<Map>=RefCell::new(Map::load(&path()));
}

pub(crate) fn hint(value: &str) -> String {
    let Some((name, key)) = value.rsplit_once("  ") else {
        return value.into();
    };
    if let Some(a) = ACTIONS
        .iter()
        .find(|a| a.standard().label() == key || (a.id == "play" && key == "空格"))
    {
        return CURRENT.with(|m| format!("{name}  {}", m.borrow().chord(a).label()));
    }
    value.into()
}

impl Editor {
    pub(super) fn key(&mut self, event: &gdk::EventKey) -> Propagation {
        let Some(chord) = Chord::read(event.keyval(), event.state()) else {
            return Propagation::Proceed;
        };
        if chord == Chord::new(key::slash, CTRL) {
            self.show_shortcuts();
        } else if chord == Chord::new(key::Escape, 0) {
            self.camera_drag = None;
            self.timeline_drag = None;
            self.region_drag = None;
            self.viewer.queue_draw();
            self.timeline.queue_draw();
        } else if let Some(action) = CURRENT.with(|m| m.borrow().find(chord)) {
            (action.run)(self);
        } else {
            return Propagation::Proceed;
        }
        Propagation::Stop
    }

    fn seek_cut(&mut self, next: bool) {
        let start = self.clip_start();
        let i = self.index();
        let target = if next {
            start + self.project.segments[i].length()
        } else if (self.position - start).abs() < 1e-6 && i > 0 {
            start - self.project.segments[i - 1].length()
        } else {
            start
        };
        self.seek(target, false);
    }

    pub(super) fn show_shortcuts(&mut self) {
        self.pause();
        let dialog = gtk::Dialog::with_buttons(
            Some("键盘快捷键"),
            self.window.upgrade().as_ref(),
            gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
            &[
                ("恢复默认", Response::Other(1)),
                ("取消", Response::Cancel),
                ("应用", Response::Apply),
            ],
        );
        dialog.set_default_size(530, 560);
        let area = dialog.content_area();
        area.set_margin(16);
        area.set_spacing(9);
        let search = gtk::SearchEntry::new();
        search.set_placeholder_text(Some("搜索快捷键或操作"));
        area.add(&search);
        let help = gtk::Label::new(Some("点击快捷键，再按新的组合。Esc 取消录入。"));
        help.set_xalign(0.);
        help.set_line_wrap(true);
        area.add(&help);
        let rows = gtk::Box::new(Vertical, 4);
        let scrolled = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        scrolled.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scrolled.add(&rows);
        area.pack_start(&scrolled, true, true, 0);
        let shortcuts = Rc::new(Sheet {
            map: RefCell::new(CURRENT.with(|m| m.borrow().clone())),
            buttons: ACTIONS.iter().map(|_| gtk::Button::new()).collect(),
            listening: Cell::new(None),
            help,
        });
        for (i, (action, b)) in ACTIONS.iter().zip(&shortcuts.buttons).enumerate() {
            let row = gtk::Box::new(Horizontal, 8);
            let title = gtk::Label::new(Some(&text(action.title)));
            title.set_xalign(0.);
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            row.pack_start(&title, true, true, 4);
            b.set_size_request(165, -1);
            row.add(b);
            rows.add(&row);
            let weak = Rc::downgrade(&shortcuts);
            b.connect_clicked(move |b| {
                if let Some(sheet) = weak.upgrade() {
                    b.grab_focus();
                    sheet.listening.set(Some(i));
                    sheet.refresh();
                    sheet.help.set_text("请按新的快捷键，Esc 取消录入。");
                }
            });
        }
        let weak = Rc::downgrade(&shortcuts);
        search.connect_search_changed(move |entry| {
            let Some(sheet) = weak.upgrade() else { return };
            let query = entry.text().trim().to_lowercase();
            for (i, row) in rows.children().iter().enumerate() {
                let a = &ACTIONS[i];
                let words = format!(
                    "{} {} {} {}",
                    a.title,
                    text(a.title),
                    a.id,
                    sheet.map.borrow().label(a)
                );
                row.set_visible(words.to_lowercase().contains(&query));
            }
        });
        let weak = Rc::downgrade(&shortcuts);
        dialog.connect_key_press_event(move |_, event| {
            let Some(sheet) = weak.upgrade() else {
                return Propagation::Proceed;
            };
            let Some(i) = sheet.listening.get() else {
                return Propagation::Proceed;
            };
            if !sheet.buttons[i].has_focus() {
                sheet.listening.set(None);
                sheet.refresh();
                return Propagation::Proceed;
            }
            if event.is_modifier() {
                return Propagation::Stop;
            }
            if event.keyval() == key::Escape {
                sheet.help.set_text("已取消");
            } else {
                let Some(chord) = Chord::read(event.keyval(), event.state()) else {
                    return Propagation::Stop;
                };
                let result = sheet.map.borrow_mut().assign(&ACTIONS[i], chord);
                match result {
                    Ok(()) => sheet.help.set_text("点击应用保存快捷键。"),
                    Err(e) => sheet.help.set_text(&e),
                }
            }
            sheet.listening.set(None);
            sheet.refresh();
            Propagation::Stop
        });
        shortcuts.refresh();
        dialog.connect_response(move |d, response| match response {
            Response::Other(1) => {
                shortcuts.map.replace(Map::default());
                shortcuts.listening.set(None);
                shortcuts.refresh();
                shortcuts.help.set_text("点击应用保存快捷键。");
            }
            Response::Apply => {
                let map = shortcuts.map.borrow();
                if let Err(e) = map.save(&path()) {
                    shortcuts.help.set_text(&e);
                    return;
                }
                CURRENT.with(|m| m.replace(map.clone()));
                crate::localization::refresh();
                d.close();
            }
            Response::DeleteEvent => (),
            _ => d.close(),
        });
        dialog.show_all();
    }
}

struct Sheet {
    map: RefCell<Map>,
    listening: Cell<Option<usize>>,
    buttons: Vec<gtk::Button>,
    help: gtk::Label,
}

impl Sheet {
    fn refresh(&self) {
        for (i, button) in self.buttons.iter().enumerate() {
            let value = if self.listening.get() == Some(i) {
                "…".into()
            } else {
                self.map.borrow().label(&ACTIONS[i])
            };
            button.set_label(&value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env,
        process::Command,
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn assignment_validates_all_bindings_and_saves_only_explicit_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keys.json");
        let mut map = Map::default();
        for a in ACTIONS {
            assert!(a.standard().allowed(), "{}", a.id);
            assert_eq!(map.find(a.standard()).unwrap().id, a.id);
        }
        let split = &ACTIONS[0];
        assert!(map.assign(split, Chord::new(key::e, CTRL)).is_err());
        assert!(map.assign(split, Chord::new(key::Delete, 0)).is_err());
        for chord in [
            Chord::new(key::slash, CTRL),
            Chord::new(key::space, CTRL),
            Chord::new(key::s, CTRL | ALT),
            Chord::new(key::Escape, 0),
        ] {
            assert!(map.assign(split, chord).is_err());
        }
        assert_eq!(
            Chord::read(key::Z, Mods::CONTROL_MASK | Mods::SHIFT_MASK),
            Some(Chord::new(key::z, CTRL | SHIFT))
        );
        assert_eq!(
            Chord::read(key::plus, Mods::CONTROL_MASK | Mods::SHIFT_MASK),
            Some(Chord::new(key::equal, CTRL))
        );
        assert!(Chord::read(key::a, Mods::SUPER_MASK).is_none());
        let change = Chord::new(key::F7, 0);
        map.assign(split, change).unwrap();
        map.save(&path).unwrap();
        let map = Map::load(&path);
        assert_eq!(map.0.len(), 1);
        assert_eq!(map.find(change).unwrap().id, "split");
        assert!(map.find(split.standard()).is_none());
        Map::default().save(&path).unwrap();
        assert!(Map::load(&path).0.is_empty());
        fs::write(&path, r#"{"split":{"key":109,"modifiers":0}}"#).unwrap();
        assert!(Map::load(&path).0.is_empty());
        fs::write(&path, b"{").unwrap();
        assert!(Map::load(&path).0.is_empty());
    }

    fn wait(done: impl Fn() -> bool) {
        let now = Instant::now();
        while !done() {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            assert!(now.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(8));
        }
    }

    fn press(keys: &[Key]) {
        use x11rb::{
            connection::Connection,
            protocol::{xproto, xtest::ConnectionExt},
        };
        let keymap = gdk::Keymap::for_display(&gdk::Display::default().unwrap()).unwrap();
        let (conn, screen) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[screen].root;
        for &kind in &[xproto::KEY_PRESS_EVENT, xproto::KEY_RELEASE_EVENT] {
            for i in 0..keys.len() {
                let index = if kind == xproto::KEY_PRESS_EVENT {
                    i
                } else {
                    keys.len() - i - 1
                };
                let code = keymap.entries_for_keyval(*keys[index])[0].keycode();
                conn.xtest_fake_input(kind, code as u8, 0, root, 0, 0, 0)
                    .unwrap()
                    .check()
                    .unwrap();
            }
        }
    }

    fn find_button(widget: &gtk::Widget, title: &str) -> Option<gtk::Button> {
        if let Some(button) = widget.downcast_ref::<gtk::Button>() {
            if button.label().as_deref() == Some(title) {
                return Some(button.clone());
            }
        }
        widget
            .downcast_ref::<gtk::Container>()?
            .children()
            .into_iter()
            .find_map(|w| find_button(&w, title))
    }

    #[test]
    fn window_routing_record_change_reset_and_text_input() {
        let dir = tempfile::tempdir().unwrap();
        if env::var_os("DOGSC_SHORTCUT_XVFB").is_none() {
            assert!(Command::new("xvfb-run")
                .arg("-a")
                .arg(format!("/proc/{}/exe", std::process::id()))
                .arg("--exact")
                .arg(thread::current().name().unwrap())
                .arg("--nocapture")
                .env("DOGSC_SHORTCUT_XVFB", "1")
                .env("GDK_BACKEND", "x11")
                .env("XDG_CONFIG_HOME", dir.path())
                .env("GSETTINGS_BACKEND", "memory")
                .status()
                .unwrap()
                .success());
            return;
        }
        gtk::init().unwrap();
        crate::localization::install(1);
        let file = dir.path().join("clip.mp4");
        assert!(Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=s=128x96:r=15:d=3"
            ])
            .arg(&file)
            .status()
            .unwrap()
            .success());
        let p =
            crate::project::Project::new(dir.path().into(), crate::project::probe(&file).unwrap());
        let (win, state) = super::super::build(p);
        win.show_all();
        let focus = |w: &gtk::Window| {
            w.window().unwrap().focus(0);
            gdk::Display::default().unwrap().flush();
            wait(|| w.is_active());
        };
        let open = || {
            focus(&win);
            win.set_focus(gtk::Widget::NONE);
            press(&[key::Control_L, key::slash]);
            let dialog = || {
                gtk::Window::list_toplevels()
                    .into_iter()
                    .filter_map(|w| w.downcast::<gtk::Dialog>().ok())
                    .find(|w| w.is_visible() && w.title().as_deref() == Some("键盘快捷键"))
            };
            wait(|| dialog().is_some());
            let d = dialog().unwrap();
            focus(d.upcast_ref());
            d
        };
        let dialog = open();
        let button = find_button(dialog.upcast_ref(), "M").unwrap();
        button.emit_clicked();
        wait(|| button.has_focus());
        press(&[key::F7]);
        wait(|| button.label().as_deref() == Some("F7"));
        dialog.response(Response::Apply);
        wait(|| !dialog.is_visible());
        assert_eq!(
            Map::load(&path()).find(Chord::new(key::F7, 0)).unwrap().id,
            "marker"
        );
        focus(&win);
        press(&[key::F7]);
        wait(|| state.borrow().project.markers.len() == 1);
        state.borrow_mut().undo();
        let dialog = open();
        dialog.response(Response::Other(1));
        dialog.response(Response::Apply);
        wait(|| !dialog.is_visible());
        assert!(Map::load(&path()).0.is_empty());
        focus(&win);
        {
            let mut e = state.borrow_mut();
            e.edit(0., |p| {
                p.split(1.)?;
                p.segments[0].audio.system_volume = Some(0.25);
                Ok(())
            });
            e.tab(Tab::Clip, None);
            e.copy();
            e.seek(1.5, false);
            e.toggle_lock(Tab::Clip);
            e.paste_attributes();
            assert_eq!(e.project.segments[1].audio.system_volume, None);
            e.toggle_lock(Tab::Clip);
        }
        win.set_focus(gtk::Widget::NONE);
        press(&[key::Control_L, key::Shift_L, key::v]);
        wait(|| state.borrow().project.segments[1].audio.system_volume == Some(0.25));
        state.borrow_mut().undo();
        assert_eq!(state.borrow().project.segments[1].audio.system_volume, None);
        let entry = gtk::Entry::new();
        entry.set_text("字幕");
        state.borrow().panel.add(&entry);
        entry.show();
        entry.grab_focus();
        entry.set_position(-1);
        wait(|| entry.has_focus());
        press(&[key::Control_L, key::Shift_L, key::v]);
        press(&[key::m]);
        wait(|| entry.text() == "字幕m");
        assert_eq!(state.borrow().project.segments[1].audio.system_volume, None);
        assert!(state.borrow().project.markers.is_empty());
        state.borrow_mut().undo(); // Remove the split before closing a clean document.
        win.close();
        wait(|| !win.is_visible());
    }
}
