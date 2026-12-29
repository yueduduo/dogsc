//! Load a portable event track in the packaged editor, with no global hooks.
use super::*;
use dogsc::keyboard::Activity;
use std::fs;

pub(super) fn sample_project(dir: &Path) -> PathBuf {
    let package = sample(dir, false);
    let mut p = Project::load(&package).unwrap();
    p.cues.clear();
    let path = package.join("events/pointer.jsonl");
    let mut data = String::new();
    for (time, action) in [
        (0.2, "copy"),
        (1.98, "typing"),
        (2.21, "typing"),
        (2.48, "typing"),
        (2.63, "typing"),
        (2.98, "typing"),
        (3.33, "typing"),
        (4.02, "save"),
        (5.35, "paste"),
        (7.49, "undo"),
    ] {
        data.push_str(&format!("{{\"time\":{time},\"location\":{{\"x\":0.5,\"y\":0.5}},\"kind\":\"move\",\"modifiers\":[],\"keyboardActivity\":\"{action}\"}}\n"));
    }
    fs::write(&path, data).unwrap();
    p.sources[0].events = Some(path);
    p.show_keyboard = true;
    p.interaction.typing_sounds = true;
    p.save().unwrap();
    package
}

pub(super) fn run(bin: &std::ffi::OsStr, scale: i16) {
    let tmp = tempfile::tempdir().unwrap();
    let package = sample_project(tmp.path());
    let read = || Project::load(&package).unwrap();
    assert_eq!(
        read().keyboard_hint(2.65).unwrap().activity,
        Activity::Typing
    );
    let cfg = tmp.path().join("cfg/dogsc");
    fs::create_dir_all(&cfg).unwrap();
    let folder = tmp.path().join("captures");
    let prefs = serde_json::json!({"directory":folder, "fps":30, "delay":0, "source_mode":0,
        "minimize":true, "recordsKeyboardHints":true, "cursor":false, "clicks":false});
    fs::write(cfg.join("recorder.json"), prefs.to_string()).unwrap();
    let editor = Editor(
        Command::new(bin)
            .env("XDG_CONFIG_HOME", tmp.path().join("cfg"))
            .env("LC_ALL", "zh_CN.UTF-8")
            .arg("gui")
            .arg(&package)
            .spawn()
            .unwrap(),
    );
    let view = Display::locate(editor.0.id(), scale);
    wait(1300);
    // The lane is collapsed on open. Seek on the ruler, then select the
    // visible overlay itself to expose its timeline and inspector.
    view.mouse(408, 573, true);
    wait(480);
    view.mouse(845, 96, true);
    view.mouse(580, 338, false);
    wait(650);
    view.capture(if scale == 1 {
        "keyboard"
    } else {
        "keyboard@2x"
    });
    view.mouse(1102, 97, true);
    assert!(read().keyboard_clips()[1].hidden);
    assert!(read().keyboard_hint(2.37).is_none());
    assert!(read()
        .keyboard_sounds()
        .iter()
        .any(|event| event.activity == Activity::Typing));
    view.mouse(1125, 97, true);
    assert!(read().keyboard_clips()[1].muted);
    assert!(!read()
        .keyboard_sounds()
        .iter()
        .any(|event| event.activity == Activity::Typing));
    view.mouse(1148, 97, true);
    assert_eq!(read().keyboard_clips().len(), 4);
    for _ in 0..3 {
        view.ctrl(b'z');
    }
    let clip = read().keyboard_clips()[1];
    assert!(!clip.hidden && !clip.muted && clip.activity == Activity::Typing);
    view.mouse(172, 599, true);
    view.mouse(580, 338, false);
    wait(450);
    view.capture(if scale == 1 {
        "shortcut"
    } else {
        "shortcut@2x"
    });
    if scale == 1 {
        view.mouse(23, 476, true);
        let strip = Display::locate_except(editor.0.id(), scale, Some(view.win));
        wait(400);
        strip.mouse(308, 28, true);
        wait(300);
        strip.mouse(137, 128, true);
        wait(1350);
        view.mouse(410, 22, true);
        view.ctrl(b's');
        view.mouse(203, 20, true);
        view.chord(&[u32::from(b'q')]);
        view.chord(&[0xff1b]);
        view.chord(&[0xffe3, 0xffe9, u32::from(b's')]);
        wait(650);
        let mut dirs = fs::read_dir(&folder).unwrap();
        let path = dirs.next().unwrap().unwrap().path();
        assert!(dirs.next().is_none());
        let events = fs::read_to_string(path.join("events/pointer.jsonl")).unwrap();
        let actions: Vec<Activity> = events
            .lines()
            .map(|line| {
                let row: serde_json::Value = serde_json::from_str(line).unwrap();
                assert_eq!(row.as_object().unwrap().len(), 5);
                assert!(!line.contains('q'));
                serde_json::from_value(row["keyboardActivity"].clone()).unwrap()
            })
            .collect();
        assert_eq!(actions, [Activity::Save, Activity::Typing]);
        for _ in 0..60 {
            if path.join("project.json").is_file() {
                break;
            }
            wait(80);
        }
        let recorded = Project::load(&path).unwrap();
        assert!(recorded.show_keyboard);
        assert_eq!(recorded.keyboard_clips().len(), 2);
    }
    println!("GPUI keyboard hints @{scale}x · capture, timeline, inspector and undo");
}
