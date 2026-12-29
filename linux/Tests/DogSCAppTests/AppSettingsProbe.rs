//! Exercise the actual standalone GPUI settings window in the private X server.
use super::*;
use std::fs;

fn origin(view: &Display) -> (i16, i16) {
    let p = view
        .conn
        .translate_coordinates(view.win, view.root, 0, 0)
        .unwrap()
        .reply()
        .unwrap();
    (p.dst_x, p.dst_y)
}

fn green(p: &Pixbuf, x: usize, y: usize) -> u8 {
    p.read_pixel_bytes()[y * p.rowstride() as usize + x * 4 + 1]
}

fn backdrop_matches(editor: &Display, dark: bool, dimmed: bool) -> (bool, u8) {
    let scale = editor.scale as usize;
    let frame = editor.pixels();
    let g = green(&frame, 220 * scale, 15 * scale);
    let ok = match (dark, dimmed) {
        (true, _) => g < 70,
        (false, true) => (175..230).contains(&g),
        (false, false) => g > 235,
    };
    (ok, g)
}

fn backdrop(editor: &Display, dark: bool, dimmed: bool) {
    let mut last = 0;
    for _ in 0..40 {
        let (ok, g) = backdrop_matches(editor, dark, dimmed);
        last = g;
        if ok {
            return;
        }
        wait(50);
    }
    panic!("unexpected editor header {last} · dark {dark} · dimmed {dimmed}");
}

fn wait_closed(view: &Display) {
    for _ in 0..50 {
        if view.conn.get_geometry(view.win).unwrap().reply().is_err() {
            return;
        }
        wait(40)
    }
    panic!("settings window stayed open")
}

pub(super) fn run(bin: &std::ffi::OsStr, scale: i16) {
    let tmp = tempfile::tempdir().unwrap();
    let package = sample(tmp.path(), false);
    let config = tmp.path().join("cfg");
    let launch = || {
        Editor(
            Command::new(bin)
                .env("XDG_CONFIG_HOME", &config)
                .env("LC_ALL", "zh_CN.UTF-8")
                .arg("gui")
                .arg(&package)
                .spawn()
                .unwrap(),
        )
    };
    let editor = launch();
    let pid = editor.0.id();
    let main = Display::locate(pid, scale);
    wait(1100);
    main.ctrl(b',');
    let view = Display::locate_except(pid, scale, Some(main.win));
    wait(600);
    let (ox, oy) = origin(&main);
    let (x, y) = origin(&view);
    assert!(
        (x - ox - 340 * scale).abs() <= 2 && (y - oy - 138 * scale).abs() <= 2,
        "off-center settings {x} {y}, editor {ox} {oy}"
    );
    backdrop(&main, false, true);
    // A shaped window on an opaque parent can still look fine in its own
    // backing store. Read the root framebuffer to catch black outside corners.
    let side = 490 * scale;
    for (x, y) in [
        (x, y),
        (x + side - 1, y),
        (x, y + side - 1),
        (x + side - 1, y + side - 1),
    ] {
        let px = view
            .conn
            .get_image(ImageFormat::Z_PIXMAP, view.root, x, y, 1, 1, u32::MAX)
            .unwrap()
            .reply()
            .unwrap()
            .data;
        assert!(px[1] > 225, "black corner at {x} {y} {px:?}");
    }
    let shot = |name: &str| {
        view.mouse(240, 46, false);
        let frame = view.pixels_at(490, 490);
        view.save(
            frame,
            &format!("experience-{name}{}", if scale == 2 { "@2x" } else { "" }),
        )
    };
    let overview = shot("overview");
    let original = overview.read_pixel_bytes();
    for (name, x, y) in [
        ("recording", 60, 418),
        ("editor", 156, 418),
        ("shortcuts", 263, 418),
        ("general", 38, 461),
        ("ai", 78, 461),
        ("about", 166, 461),
        ("permissions", 119, 461),
    ] {
        view.mouse(x, y, true);
        if name == "permissions" {
            wait(650)
        }
        let mut frame = shot(name);
        for _ in 0..30 {
            if frame.read_pixel_bytes().as_ref() != original.as_ref() {
                break;
            }
            wait(50);
            frame = shot(name);
        }
        assert!(
            frame.read_pixel_bytes().as_ref() != original.as_ref(),
            "failed to open {name}"
        );
        if name == "recording" {
            view.chord(&[0xff57]); // End
            for y in [94, 354, 408] {
                view.mouse(451, y, true);
            }
            let detail = shot("filters");
            let prefs: serde_json::Value =
                serde_json::from_slice(&fs::read(config.join("dogsc/recorder.json")).unwrap())
                    .unwrap();
            for key in ["recordsKeyboardHints", "hidesDesktopFiles", "hidesDock"] {
                assert_eq!(prefs[key], true, "{key} failed to persist");
            }
            assert!(detail.read_pixel_bytes().as_ref() != frame.read_pixel_bytes().as_ref());
        }
        if name == "editor" {
            view.chord(&[0xff57]); // End
            let end = shot("cache");
            assert_ne!(green(&end, 23 * scale as usize, 90 * scale as usize), 0);
            assert!(
                end.read_pixel_bytes().as_ref() != frame.read_pixel_bytes().as_ref(),
                "page did not scroll"
            );
        }
        view.mouse(35, 30, true);
        wait(220);
    }
    let prefs = |name: &str| -> serde_json::Value {
        let bytes = fs::read(config.join("dogsc").join(name)).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    };
    for (x, y) in [
        (430, 169),
        (323, 219),
        (451, 265),
        (451, 309),
        (451, 361),
        (412, 30),
    ] {
        view.mouse(x, y, true);
    }
    let p = prefs("preferences.json");
    for flag in ["fast", "dark", "snap", "skimming"] {
        assert_eq!(p[flag], true, "{flag} was not persisted")
    }
    let r = prefs("recorder.json");
    assert_eq!(r["delay"], 5);
    assert_eq!(r["open_editor"], true);
    let dark = shot("dark");
    assert!(green(&dark, 217 * scale as usize, 20 * scale as usize) < 70);
    backdrop(&main, true, true);
    view.mouse(413, 30, true);
    main.mouse(222, 24, true);
    wait_closed(&view);
    backdrop(&main, false, false);
    main.ctrl(b'/');
    let shortcuts = Display::locate_except(pid, scale, Some(main.win));
    wait(400);
    assert!(shortcuts.pixels_at(490, 490).read_pixel_bytes().as_ref() != original.as_ref());
    shortcuts.chord(&[0xff1b]);
    shortcuts
        .conn
        .configure_window(
            shortcuts.win,
            &ConfigureWindowAux::new()
                .width(462 * scale as u32)
                .height(396 * scale as u32),
        )
        .unwrap()
        .check()
        .unwrap();
    wait(400);
    shortcuts.save(
        shortcuts.pixels_at(462, 396),
        if scale == 2 {
            "experience-compact@2x"
        } else {
            "experience-compact"
        },
    );
    shortcuts.chord(&[0xff1b]);
    wait_closed(&shortcuts);
    // A new process must reload the saved switches without a second click.
    drop(editor);
    let reopened = launch();
    let host = Display::locate(reopened.0.id(), scale);
    wait(950);
    host.ctrl(b',');
    let settings = Display::locate_except(reopened.0.id(), scale, Some(host.win));
    wait(480);
    let restored = settings.pixels_at(490, 490);
    for y in [265, 310, 362] {
        let x = 441 * scale as usize;
        let y = y * scale as usize;
        assert!(
            green(&overview, x, y) > 195 && green(&restored, x, y) < 160,
            "switch did not survive restart at height {y}"
        );
    }
    settings.ctrl(b'w');
    wait_closed(&settings);
    println!(
        "GPUI settings @{}x · all sections, keyboard, resize, theme, owner and persistence",
        scale
    );
}
