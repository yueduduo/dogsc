//! Real GTK in an isolated X server with a silent synthetic source.
use super::*;
use std::{env, os::unix::fs::PermissionsExt, process::Command};
pub struct Fixture {
    pub root: PathBuf,
    pub window: gtk::Window,
    pub state: Rc<RefCell<Editor>>,
    _tmp: tempfile::TempDir,
}
pub fn open() -> Option<Fixture> {
    if env::var_os("DOGSC_TEST_INSPECTOR").is_none() {
        let tmp = tempfile::tempdir().unwrap();
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let status = Command::new("xvfb-run")
            .args([
                "-a",
                "-s",
                "-screen 0 1366x768x24 -nolisten tcp",
                "timeout",
                "25s",
                "dbus-run-session",
                "--",
            ])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
            .env("DOGSC_TEST_INSPECTOR", "1")
            .env("GDK_BACKEND", "x11")
            .env("HOME", tmp.path())
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("XDG_RUNTIME_DIR", tmp.path())
            .env("PULSE_SERVER", "unix:/nonexistent")
            .env("GSETTINGS_BACKEND", "memory")
            .env("GIO_USE_VFS", "local")
            .env("NO_AT_BRIDGE", "1")
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
        return None;
    }
    gtk::init().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let root = crate::manifest::create_package(tmp.path(), Some("Test")).unwrap();
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=black:s=320x180:r=30:d=2",
            "-threads",
            "2",
            "-c:v",
            "libx264",
        ])
        .arg(root.join("media/screen-0001.mov"))
        .status()
        .unwrap();
    assert!(status.success());
    let p = crate::manifest::finish(&root, "整块屏幕", &[]).unwrap();
    let (window, state) = build(p);
    window.show_all();
    Some(Fixture {
        root,
        window,
        state,
        _tmp: tmp,
    })
}
