//! Editor actions use one canonical chord even after reassignment. This keeps
//! existing handlers and their modal/selection checks in one place.
use gpui::{KeyDownEvent, Keystroke, Modifiers};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Copy)]
pub struct Entry {
    pub id: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub default: &'static str,
}
macro_rules! entries {
    ($($group:literal => [$($id:literal,$title:literal,$default:literal;)*])*) => {
        pub const ENTRIES: &[Entry] = &[$($(Entry{id:$id,group:$group,title:$title,default:$default},)*)*];
    };
}
entries! {
    "时间线" => [
        "split","在播放头切开片段","S";
        "marker","在播放头添加或移除录制标记","M";
        "remove","删除当前选中项","D";
        "trim_before","向前修剪，移除播放头前的部分","Q";
        "trim_after","向后修剪，移除播放头后的部分","W";
        "select","选择工具","A";
        "blade","切割工具","B";
        "hand","平移时间线","H";
        "snap","开启或关闭吸附","N";
        "fit","显示完整时间线","F";
    ]
    "播放与导航" => [
        "play","播放 / 暂停","空格";
        "focus","专注预览，按 Esc 返回","Ctrl+Shift+F";
        "left","后退 1 帧","←";
        "right","前进 1 帧","→";
        "back5","后退 5 帧","Shift+←";
        "forward5","前进 5 帧","Shift+→";
        "prev","上一个剪辑点","↑";
        "next","下一个剪辑点","↓";
        "home","回到开头","Home";
        "end","跳至结尾","End";
    ]
    "片段编辑" => [
        "select_all","全选可编辑片段","Ctrl+A";
        "duplicate","在所选片段后制作副本","Ctrl+D";
        "copy","复制所选片段","Ctrl+C";
        "cut","剪切所选片段","Ctrl+X";
        "paste","在指针或播放头位置粘贴片段","Ctrl+V";
        "attributes","选择要粘贴的属性","Ctrl+Shift+V";
        "undo","撤销","Ctrl+Z";
        "redo","重做","Ctrl+Shift+Z";
    ]
    "项目与导出" => [
        "save","保存项目","Ctrl+S";
        "assistant","打开剪辑助手","Ctrl+K";
        "export","导出成片","Ctrl+E";
        "export_clip","导出选中的主片段范围","Alt+X";
    ]
}

fn entry(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.id == id)
}

fn special(key: &str) -> Option<&'static str> {
    Some(match key {
        "space" | " " => "空格",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        "home" => "Home",
        "end" => "End",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "slash" => "/",
        "comma" => ",",
        "period" => ".",
        "minus" => "-",
        "equal" => "=",
        "bracketleft" => "[",
        "bracketright" => "]",
        "semicolon" => ";",
        "apostrophe" => "'",
        "backslash" => "\\",
        "grave" => "`",
        _ => return None,
    })
}
fn chord(ev: &KeyDownEvent) -> Option<String> {
    let m = ev.keystroke.modifiers;
    let key = ev.keystroke.key.to_ascii_lowercase();
    let label = if let Some(k) = special(&key) {
        k.to_owned()
    } else if (key.len() == 1
        && (key.as_bytes()[0].is_ascii_alphanumeric() || "-=[];'/.,\\`".contains(&key)))
        || key
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=12).contains(&n))
    {
        key.to_ascii_uppercase()
    } else {
        return None;
    };
    let mut result = String::new();
    if m.control || m.platform {
        result.push_str("Ctrl+");
    }
    if m.alt {
        result.push_str("Alt+");
    }
    if m.shift {
        result.push_str("Shift+");
    }
    result.push_str(&label);
    Some(result)
}
fn decode(label: &str, held: bool) -> KeyDownEvent {
    let mut modifiers = Modifiers::default();
    let mut parts = label.split('+');
    let name = parts.next_back().unwrap_or_default();
    for p in parts {
        match p {
            "Ctrl" => modifiers.control = true,
            "Alt" => modifiers.alt = true,
            "Shift" => modifiers.shift = true,
            _ => {}
        }
    }
    let key = match name {
        "空格" => "space".into(),
        "←" => "left".into(),
        "→" => "right".into(),
        "↑" => "up".into(),
        "↓" => "down".into(),
        _ => name.to_ascii_lowercase(),
    };
    KeyDownEvent {
        keystroke: Keystroke {
            key,
            modifiers,
            key_char: None,
        },
        is_held: held,
    }
}
fn reserved(label: &str) -> bool {
    let ev = decode(label, false);
    let k = &ev.keystroke;
    let m = k.modifiers;
    chord(&ev).as_deref() != Some(label)
        || (m.control
            && matches!(
                k.key.as_str(),
                "," | "/" | "=" | "-" | "0" | "w" | "q" | "space"
            ))
        || (m.alt && k.key == "f4")
        || matches!(
            label,
            "Ctrl+Alt+Delete" | "Alt+Tab" | "Ctrl+Alt+S" | "Ctrl+Alt+M"
        )
}

#[derive(Clone, Default, PartialEq, Debug)]
struct Map(BTreeMap<String, String>);
impl Map {
    fn current(&self, e: &Entry) -> &str {
        self.0.get(e.id).map(String::as_str).unwrap_or(e.default)
    }
    fn action(&self, label: &str) -> Option<&'static Entry> {
        ENTRIES
            .iter()
            .find(|e| self.current(e) == label)
            .or_else(|| {
                let id = match label {
                    "Ctrl+Y" => "redo",
                    "Delete" | "Backspace" => "remove",
                    _ => return None,
                };
                (!self.0.contains_key(id)).then(|| entry(id)).flatten()
            })
    }
    fn set(&mut self, id: &str, label: &str) -> Result<(), String> {
        let e = entry(id).ok_or("未知编辑命令")?;
        if reserved(label) {
            return Err("这个按键由系统或菜单使用，请换一个组合".into());
        }
        if let Some(other) = self.action(label).filter(|other| other.id != id) {
            return Err(format!("已用于「{}」，请换一个组合", other.title));
        }
        if label == e.default {
            self.0.remove(id);
        } else {
            self.0.insert(id.into(), label.into());
        }
        Ok(())
    }
    fn translate(&self, ev: &KeyDownEvent) -> Option<KeyDownEvent> {
        let k = &ev.keystroke;
        if k.key == "escape"
            || ((k.modifiers.control || k.modifiers.platform)
                && matches!(k.key.as_str(), "/" | "slash"))
        {
            return Some(ev.clone());
        }
        let action = self.action(&chord(ev)?)?;
        Some(decode(action.default, ev.is_held))
    }
    fn read(path: &Path) -> Self {
        let Some(mut map) = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<BTreeMap<String, String>>(&b).ok())
        else {
            return Self::default();
        };
        map.retain(|id, v| entry(id).is_some_and(|e| v != e.default) && !reserved(v));
        let map = Self(map);
        // Check the entire final assignment so swaps survive a restart.
        if ENTRIES.iter().all(|e| {
            map.action(map.current(e))
                .is_some_and(|found| found.id == e.id)
        }) {
            map
        } else {
            Self::default()
        }
    }
    fn write(&self, path: &Path) -> Result<(), String> {
        let parent = path.parent().ok_or("缺少偏好设置目录")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&mut tmp, &self.0).map_err(|e| e.to_string())?;
        tmp.as_file().sync_all().map_err(|e| e.to_string())?;
        tmp.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

// Only load on explicit UI initialization. Rendering hints, tests, and
// background work never trigger filesystem reads.
static MAP: Mutex<Option<Map>> = Mutex::new(None);
fn path() -> PathBuf {
    glib::user_config_dir().join("dogsc/editor-bindings.json")
}
pub fn load() {
    let mut map = MAP.lock().unwrap();
    map.get_or_insert_with(|| Map::read(&path()));
}
pub fn label(id: &str) -> String {
    let Some(e) = entry(id) else {
        return String::new();
    };
    MAP.lock()
        .unwrap()
        .as_ref()
        .map_or(e.default, |m| m.current(e))
        .to_owned()
}
pub fn customized(id: &str) -> bool {
    MAP.lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.0.contains_key(id))
}
fn change(f: impl FnOnce(&mut Map) -> Result<(), String>) -> Result<(), String> {
    let mut current = MAP.lock().unwrap();
    let mut next = current.clone().unwrap_or_else(|| Map::read(&path()));
    f(&mut next)?;
    next.write(&path())
        .map_err(|e| format!("快捷键保存失败 · {e}"))?;
    *current = Some(next);
    Ok(())
}
pub fn assign(id: &str, ev: &KeyDownEvent) -> Result<(), String> {
    let label =
        chord(ev).ok_or("请按字母、数字、符号、方向键或 F1–F12，可组合 Ctrl、Alt 和 Shift")?;
    change(|m| m.set(id, &label))
}
pub fn reset(id: &str) -> Result<(), String> {
    change(|m| m.set(id, entry(id).ok_or("未知编辑命令")?.default))
}
pub fn reset_all() -> Result<(), String> {
    change(|m| {
        m.0.clear();
        Ok(())
    })
}
pub fn translate(ev: &KeyDownEvent) -> Option<KeyDownEvent> {
    MAP.lock()
        .unwrap()
        .as_ref()
        .unwrap_or(&Map::default())
        .translate(ev)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_is_available_unique_and_round_trips() {
        let m = Map::default();
        let mut ids = std::collections::HashSet::new();
        for e in ENTRIES {
            assert!(ids.insert(e.id));
            assert!(!reserved(e.default), "{}", e.default);
            let ev = decode(e.default, true);
            assert_eq!(m.action(e.default).unwrap().id, e.id);
            assert_eq!(m.translate(&ev).as_ref(), Some(&ev));
        }
    }
    #[test]
    fn playback_assistant_and_export_dispatch_once_and_release_old_keys() {
        let mut m = Map::default();
        for (id, new) in [
            ("play", "J"),
            ("assistant", "Ctrl+Alt+8"),
            ("export", "Shift+F10"),
            ("split", "Alt+←"),
            ("back5", "U"),
        ] {
            let old = entry(id).unwrap().default;
            m.set(id, new).unwrap();
            assert_eq!(m.translate(&decode(new, true)), Some(decode(old, true)));
            assert!(m.translate(&decode(old, false)).is_none());
        }
        assert!(m.set("marker", "J").is_err());
        m.set("marker", "空格").unwrap();
        assert_eq!(
            m.translate(&decode("空格", false)),
            Some(decode("M", false))
        );
        assert!(m.set("play", "空格").is_err());
        assert_eq!(m.current(entry("play").unwrap()), "J");
    }
    #[test]
    fn restore_main_and_secondary_chords_without_modifier_fallthrough() {
        let mut m = Map::default();
        for (id, alias) in [
            ("redo", "Ctrl+Y"),
            ("remove", "Delete"),
            ("remove", "Backspace"),
        ] {
            let old = entry(id).unwrap().default;
            assert_eq!(m.translate(&decode(alias, false)), Some(decode(old, false)));
            m.set(id, "F7").unwrap();
            assert!(m.translate(&decode(alias, false)).is_none());
            m.set(id, old).unwrap();
            assert_eq!(m.translate(&decode(alias, false)), Some(decode(old, false)));
        }
        assert_eq!(m, Map::default());
        // The downstream timeline router historically ignored Alt and Shift.
        for label in ["Alt+S", "Shift+D", "Ctrl+Alt+K"] {
            assert!(m.translate(&decode(label, false)).is_none());
        }
    }
    #[test]
    fn reject_menu_chords_normalize_key_aliases_and_preserve_esc_and_help() {
        let mut m = Map::default();
        for label in [
            "Ctrl+/",
            "Ctrl+W",
            "Ctrl+,",
            "Ctrl+0",
            "Ctrl+=",
            "Ctrl+-",
            "Ctrl+Shift+W",
            "Escape",
            "Ctrl+Alt+M",
            "Ctrl+Alt+S",
            "Alt+F4",
            "F13",
            "Tab",
            "Ctrl+Alt+Delete",
        ] {
            assert!(m.set("split", label).is_err(), "{label}");
        }
        for label in ["Escape", "Ctrl+/"] {
            let ev = decode(label, false);
            assert_eq!(m.translate(&ev).as_ref(), Some(&ev));
        }
        let mut ev = decode("Ctrl+Shift+K", false);
        ev.keystroke.modifiers.control = false;
        ev.keystroke.modifiers.platform = true;
        ev.keystroke.key = "K".into();
        assert_eq!(chord(&ev).unwrap(), "Ctrl+Shift+K");
    }
    #[test]
    fn private_store_supports_swaps_recovery_and_reset() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("private/bindings.json");
        let mut m = Map::read(&p);
        m.set("play", "L").unwrap();
        m.set("split", "空格").unwrap();
        m.set("play", "S").unwrap();
        m.write(&p).unwrap();
        assert_eq!(Map::read(&p), m);
        fs::write(&p, br#"{"play":"Q","split":"T"}"#).unwrap();
        assert_eq!(Map::read(&p), Map::default());
        fs::write(&p, br#"{"obsolete":"A","play":"Ctrl+W","split":"Alt+F10"}"#).unwrap();
        let loaded = Map::read(&p);
        assert_eq!(loaded.0.len(), 1);
        assert_eq!(loaded.0["split"], "Alt+F10");
        Map::default().write(&p).unwrap();
        assert_eq!(Map::read(&p), Map::default());
        fs::write(&p, b"{").unwrap();
        assert_eq!(Map::read(&p), Map::default());
    }
}
