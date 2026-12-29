//! Shared editor preferences. GPUI owns one event loop, so input handlers
//! can read these without disk I/O. Propagate changes after the originating
//! entity has returned to the app, including multiple open projects.
use super::*;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(super) struct Preferences {
    pub(super) dark: bool,
    pub(super) follow_system: bool,
    pub(super) fast: bool,
    pub(super) snap: bool,
    pub(super) skimming: bool,
}
thread_local! { static CURRENT:Cell<Preferences>=Cell::new(Preferences::default()); }
fn path() -> PathBuf {
    glib::user_config_dir().join("dogsc/preferences.json")
}
pub(in crate::workspace) fn load(cx: &App) {
    let mut p: Preferences = fs::read(path())
        .ok()
        .and_then(|s| serde_json::from_slice(&s).ok())
        .unwrap_or_default();
    if p.follow_system {
        p.dark = system_dark(cx.window_appearance());
    }
    CURRENT.set(p);
}
fn system_dark(a: WindowAppearance) -> bool {
    matches!(a, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}
pub(super) fn current() -> Preferences {
    CURRENT.get()
}
pub(in crate::workspace) fn dark() -> bool {
    current().dark
}
pub(in crate::workspace) fn skimming() -> bool {
    current().skimming
}

fn propagate(p: Preferences, cx: &mut App) {
    CURRENT.set(p);
    cx.defer(|cx| {
        let p = current();
        for handle in cx.windows() {
            if let Some(win) = handle.downcast::<Workspace>() {
                let _ = win.update(cx, |view, _, cx| {
                    configure(view);
                    cx.notify();
                });
            } else if let Some(win) = handle.downcast::<SettingsView>() {
                let _ = win.update(cx, |view, _, cx| {
                    view.prefs = p;
                    view.dark = p.dark;
                    cx.notify();
                });
            }
        }
        recorder::sync_preferences(cx);
    })
}
pub(in crate::workspace) fn configure(view: &mut Workspace) {
    let p = current();
    view.dark = p.dark;
    view.controls.fast = p.fast;
    view.timeline.set_snap(p.snap);
    if !p.skimming {
        view.timeline.skim = None;
    }
}
pub(in crate::workspace) fn appearance_changed(a: WindowAppearance, cx: &mut App) {
    let mut p = current();
    if p.follow_system && p.dark != system_dark(a) {
        p.dark = system_dark(a);
        propagate(p, cx);
    }
}
fn store(p: Preferences, cx: &mut App) -> std::io::Result<()> {
    let file = path();
    let dir = file.parent().unwrap();
    fs::create_dir_all(dir)?;
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(tmp.as_file(), &p)?;
    tmp.persist(file)?;
    propagate(p, cx);
    Ok(())
}
fn change(f: impl FnOnce(&mut Preferences), cx: &mut App) {
    let mut p = current();
    f(&mut p);
    if let Err(error) = store(p, cx) {
        eprintln!("无法保存体验设置 · {error}");
    }
}
pub(in crate::workspace) fn set_snap(value: bool, cx: &mut App) {
    change(|p| p.snap = value, cx)
}
pub(in crate::workspace) fn set_fast(value: bool, cx: &mut App) {
    change(|p| p.fast = value, cx)
}
pub(in crate::workspace) fn set_dark(value: bool, cx: &mut App) {
    change(
        |p| {
            p.dark = value;
            p.follow_system = false;
        },
        cx,
    )
}

impl SettingsView {
    pub(super) fn save_preferences(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = store(self.prefs, cx) {
            self.prefs = current();
            self.status = format!("无法保存体验设置 · {e}");
        }
        self.dark = self.prefs.dark;
        cx.notify()
    }
    pub(super) fn toggle_appearance(&mut self, cx: &mut Context<Self>) {
        self.prefs.follow_system = false;
        self.prefs.dark = !self.dark;
        self.save_preferences(cx);
    }
    pub(super) fn save_recorder(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.recorder.save() {
            self.recorder = recorder::Settings::load();
            self.status = format!("无法保存录制偏好 · {e}");
        } else {
            cx.defer(recorder::sync_preferences);
        }
        cx.notify()
    }
    pub(super) fn reset_panels(&mut self, cx: &mut Context<Self>) {
        let mut found = false;
        for win in cx
            .windows()
            .iter()
            .filter_map(|h| h.downcast::<Workspace>())
        {
            if win
                .update(cx, |view, window, cx| {
                    view.reset_panels();
                    window.resize(view.layout.initial_size(desktop::current(cx).bounds.size));
                    cx.notify()
                })
                .is_ok()
            {
                found = true;
            }
        }
        if !found {
            if let Err(e) = layout::restore_default_panels() {
                self.status = format!("无法重置布局 · {e}");
                return;
            }
        }
        self.status = "已恢复默认大小和面板宽度".into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_and_old_preferences_get_safe_defaults() {
        let p: Preferences = serde_json::from_str(r#"{"fast":true,"oldKey":3}"#).unwrap();
        assert!(p.fast && !p.dark && !p.snap && !p.follow_system);
        assert_eq!(
            p,
            serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap()
        );
        assert!(system_dark(WindowAppearance::VibrantDark));
        assert!(!system_dark(WindowAppearance::Light));
    }
}
