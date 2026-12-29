//! Regression harness for the shipping GPUI executable in a private X server.
use dogsc::project::{Cue, Project};
use gdk_pixbuf::Pixbuf;
use std::{
    env,
    path::{Path, PathBuf},
    process::{Child, Command},
    thread::sleep,
    time::Duration,
};
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, xtest::ConnectionExt as _},
    rust_connection::RustConnection,
};
#[path = "../Tests/DogSCAppTests/KeyboardHintProbe.rs"]
mod hints;
#[path = "../Tests/DogSCAppTests/EditorIconLayoutTests.rs"]
mod layout;
#[path = "../Tests/DogSCAppTests/CaptureGpuiScaleProbe.rs"]
mod recorder;
#[path = "../Tests/DogSCAppTests/AppSettingsProbe.rs"]
mod settings;
fn sample(dir: &Path, motion: bool) -> PathBuf {
    let root = dogsc::manifest::create_package(
        dir,
        Some(if motion {
            "动效示例"
        } else {
            "字幕示例"
        }),
    )
    .unwrap();
    let path = root.join("media/screen-0001.mov");
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-nostdin"]);
    if let Some(sample) = env::var_os("DOGSC_STYLE_SAMPLE") {
        ffmpeg.args(["-stream_loop", "-1", "-i"]).arg(sample);
    } else {
        ffmpeg.args(["-f", "lavfi", "-i", "testsrc2=s=960x540:r=15"]);
    }
    assert!(ffmpeg
        .args([
            "-t",
            "9",
            "-an",
            "-r",
            "15",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-preset",
            "ultrafast"
        ])
        .arg(&path)
        .status()
        .unwrap()
        .success());
    let mut p = Project::new(root.clone(), dogsc::project::probe(&path).unwrap());
    p.title = "DogSC · 录屏入门".into();
    p.padding = 28;
    p.scene.corner_radius = 14.;
    p.scene.shadow = 0.3;
    p.scene.aspect = "16:9".into();
    p.scene.pattern = "gradient".into();
    p.scene.pattern_color = "#08788B".into();
    p.background = "#081D3E".into();
    p.subtitle.font_scale = 0.04;
    p.subtitle.bottom_margin = 0.08;
    p.subtitle.background_opacity = 0.81;
    for (start, end, line) in [
        (0.05, 1.82, "打开录制条"),
        (1.82, 4.32, "选择录制范围\nChoose what to record"),
        (4.44, 6.50, "点「开始」就可以了"),
        (6.70, 8.95, "录完进入剪辑台"),
    ] {
        p.cues.push(Cue {
            start,
            end,
            text: line.into(),
        });
    }
    for t in [1.8, 5.12, 7.2] {
        p.split(t).unwrap();
    }
    if motion {
        p.cues.clear();
        let card = dogsc::title::TitleCard {
            text: "选择录制范围".into(),
            ink: "#10203C".into(),
            face: dogsc::title::Face::Bold,
        };
        let index = p.add_title(card.clone(), 0.36).unwrap();
        let s = &mut p.stickers[index];
        s.x = 0.20;
        s.y = 0.35;
        s.html = Some(dogsc::project::MotionTitle {
            style: Default::default(),
            name: "录屏步骤.html".into(),
            original: card,
            duration: 3.,
            width: s.width,
        });
    }

    p.save().unwrap();
    root
}
struct Editor(Child);
impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Display {
    conn: RustConnection,
    root: u32,
    win: u32,
    scale: i16,
}
impl Display {
    fn locate(pid: u32, scale: i16) -> Self {
        Self::locate_except(pid, scale, None)
    }
    fn locate_except(pid: u32, scale: i16, except: Option<u32>) -> Self {
        let (conn, screen) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[screen].root;
        let atom = |name: &[u8]| conn.intern_atom(false, name).unwrap().reply().unwrap().atom;
        let list = atom(b"_NET_CLIENT_LIST");
        let prop = atom(b"_NET_WM_PID");
        for _ in 0..160 {
            let ids = conn
                .get_property(false, root, list, AtomEnum::WINDOW, 0, 256)
                .unwrap()
                .reply()
                .unwrap();
            if let Some(ids) = ids.value32() {
                for win in ids {
                    if Some(win) == except {
                        continue;
                    }
                    let Ok(owner) = conn
                        .get_property(false, win, prop, AtomEnum::CARDINAL, 0, 1)
                        .unwrap()
                        .reply()
                    else {
                        continue;
                    };
                    if owner.value32().and_then(|mut v| v.next()) == Some(pid) {
                        return Display {
                            conn,
                            root,
                            win,
                            scale,
                        };
                    }
                }
            }
            wait(80)
        }
        panic!("GPUI window did not appear");
    }
    fn check_minimum_size(&self) {
        let hints = self
            .conn
            .get_property(
                false,
                self.win,
                AtomEnum::WM_NORMAL_HINTS,
                AtomEnum::WM_SIZE_HINTS,
                0,
                18,
            )
            .unwrap()
            .reply()
            .unwrap();
        let values: Vec<_> = hints.value32().expect("WM_NORMAL_HINTS").collect();
        assert_ne!(values[0] & (1 << 4), 0, "missing PMinSize");
        let scale = self.scale as u32;
        assert_eq!(
            values[5..7],
            [600 * scale, 390 * scale],
            "X11 minimum in physical pixels"
        );
    }
    fn move_pointer(&self, x: i16, y: i16) {
        let origin = self
            .conn
            .translate_coordinates(self.win, self.root, 0, 0)
            .unwrap()
            .reply()
            .unwrap();
        self.conn
            .xtest_fake_input(
                MOTION_NOTIFY_EVENT,
                0,
                0,
                self.root,
                origin.dst_x + x * self.scale,
                origin.dst_y + y * self.scale,
                0,
            )
            .unwrap();
    }
    fn mouse(&self, x: i16, y: i16, click: bool) {
        self.move_pointer(x, y);
        if click {
            for event in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
                self.conn
                    .xtest_fake_input(event, 1, 30, self.root, 0, 0, 0)
                    .unwrap();
            }
        }
        self.conn.flush().unwrap();
        wait(230)
    }
    fn scroll(&self, x: i16, y: i16, ticks: i32) {
        self.move_pointer(x, y);
        let button = if ticks > 0 { 5 } else { 4 };
        for _ in 0..ticks.unsigned_abs() {
            for event in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
                self.conn
                    .xtest_fake_input(event, button, 10, self.root, 0, 0, 0)
                    .unwrap();
            }
            self.conn.flush().unwrap();
            wait(45);
        }
        wait(200);
    }
    fn drag(&self, (x, y): (i16, i16), (to_x, to_y): (i16, i16)) {
        self.mouse(x, y, false);
        self.conn
            .xtest_fake_input(BUTTON_PRESS_EVENT, 1, 0, self.root, 0, 0, 0)
            .unwrap();
        self.conn.flush().unwrap();
        wait(180);
        self.mouse(to_x, to_y, false);
        self.conn
            .xtest_fake_input(BUTTON_RELEASE_EVENT, 1, 0, self.root, 0, 0, 0)
            .unwrap();
        self.conn.flush().unwrap();
        wait(250);
    }
    // Queue all events without waiting for a redraw of the drag overlay.
    fn fast_drag(&self, x: i16, end: i16) {
        self.mouse(x, 220, false);
        self.conn
            .xtest_fake_input(BUTTON_PRESS_EVENT, 1, 0, self.root, 0, 0, 0)
            .unwrap();
        self.move_pointer(end, 220);
        self.conn
            .xtest_fake_input(BUTTON_RELEASE_EVENT, 1, 0, self.root, 0, 0, 0)
            .unwrap();
        self.conn.flush().unwrap();
        wait(300);
    }
    fn keycode(&self, sym: u32) -> u8 {
        let setup = self.conn.setup();
        let keys = self
            .conn
            .get_keyboard_mapping(setup.min_keycode, setup.max_keycode - setup.min_keycode + 1)
            .unwrap()
            .reply()
            .unwrap();
        setup.min_keycode
            + keys
                .keysyms
                .chunks(usize::from(keys.keysyms_per_keycode))
                .position(|row| row[0] == sym)
                .expect("Xvfb keyboard mapping") as u8
    }
    fn ctrl(&self, key: u8) {
        self.chord(&[0xffe3, u32::from(key)]);
    }
    fn chord(&self, symbols: &[u32]) {
        for (event, &sym) in symbols
            .iter()
            .map(|key| (KEY_PRESS_EVENT, key))
            .chain(symbols.iter().rev().map(|key| (KEY_RELEASE_EVENT, key)))
        {
            self.conn
                .xtest_fake_input(event, self.keycode(sym), 15, self.root, 0, 0, 0)
                .unwrap();
        }
        self.conn.flush().unwrap();
        wait(330)
    }
    fn check_pinyin(&self, project: &Path) {
        assert!(env::var("IBUS_ADDRESS")
            .unwrap()
            .contains(&env::var("HOME").unwrap()));
        let mut ready = false;
        for _ in 0..30 {
            let _ = Command::new("ibus").args(["engine", "pinyin"]).status();
            wait(120);
            if Command::new("ibus")
                .arg("engine")
                .output()
                .unwrap()
                .stdout
                .starts_with(b"pinyin")
            {
                ready = true;
                break;
            }
        }
        assert!(ready, "private IBus pinyin engine missing");
        // The sample name differs from an imported movie. Get the edit
        // button from the test window using the sample's title width.
        self.mouse(203, 19, true);
        for sym in b"nihao ".iter().map(|&k| u32::from(k)).chain([0xff0d]) {
            let code = self.keycode(sym);
            for event in [KEY_PRESS_EVENT, KEY_RELEASE_EVENT] {
                self.conn
                    .xtest_fake_input(event, code, 20, self.root, 0, 0, 0)
                    .unwrap();
            }
            self.conn.flush().unwrap();
            wait(180);
        }
        wait(400);
        self.capture("ibus-commit");
        assert_eq!(Project::load(project).unwrap().title, "你好");
        println!("GPUI IBus pinyin preedit, commit and project reload passed");
    }
    fn check_layout(&self) {
        let path =
            PathBuf::from(env::var_os("XDG_CONFIG_HOME").unwrap()).join("dogsc/editor-layout.json");
        let expect = |key: &str, want: f64| {
            let json: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let got = json[key].as_f64().unwrap();
            assert!(
                (want - got).abs() < 0.05,
                "{key} expected {want}, found {got}"
            );
        };
        self.mouse(853, 59, true); // restore light mode
        self.mouse(22, 150, true); // leave the assistant
        self.fast_drag(267, 347);
        expect("left", 302.);
        expect("assistant", 286.);
        self.drag((929, 220), (880, 220));
        expect("right", 290.);
        self.drag((615, 525), (615, 445));
        expect("timeline", 320.);
        self.mouse(580, 338, false);
        self.capture("resized");
        self.ctrl(b'=');
        expect("requested", 1.1);
        // The divider tracks the zoomed location, but distances are stored
        // in original design units, including after reopening this project.
        self.drag((382, 220), (404, 220));
        expect("left", 322.);
        self.ctrl(b'-');
        expect("requested", 1.);
        self.ctrl(b'-');
        expect("requested", 0.9);
        self.ctrl(b'0');
        expect("requested", 1.);
        println!("GPUI layout: left, right, timeline, scaled drag, Ctrl+=/-/0 passed");
    }
    fn check_crop(&self, project: &Path) {
        let suffix = if self.scale == 2 { "@2x" } else { "" };
        let original = Project::load(project).unwrap();
        let source = &original.sources[0];
        let scale = (640. / source.width as f64).min(380. / source.height as f64);
        let w = source.width as f64 * scale;
        let h = source.height as f64 * scale;
        let corner = (
            (599. - w / 2.).round() as i16,
            (241. - h / 2.).round() as i16,
        );
        let drag = ((w * 0.2).round() as i16, (h * 0.2).round() as i16);
        let manifest = project.join("project.json");
        let bytes = std::fs::read(&manifest).unwrap();
        let open = || {
            self.mouse(348, 501, true);
            wait(400);
            self.drag(corner, (corner.0 + drag.0, corner.1 + drag.1));
        };
        open();
        self.chord(&[0xff1b]);
        assert_eq!(
            std::fs::read(&manifest).unwrap(),
            bytes,
            "cancel must not save a draft"
        );
        open();
        self.mouse(871, 465, true); // only this occurrence of the recording
        self.mouse(110, 410, false);
        self.capture(&format!("crop{suffix}"));
        self.chord(&[0x20]);
        self.capture(&format!("crop-preview{suffix}"));
        assert_eq!(
            std::fs::read(&manifest).unwrap(),
            bytes,
            "preview must not edit the document"
        );
        self.chord(&[0xff0d]);
        let edited = Project::load(project).unwrap();
        let target = edited.segments[1]
            .crop
            .expect("second clip should have its own crop");
        let expected_x = ((drag.0 as f64 / w) * source.width as f64).round() / source.width as f64;
        let expected_y =
            ((drag.1 as f64 / h) * source.height as f64).round() / source.height as f64;
        for (value, want) in
            target
                .into_iter()
                .zip([expected_x, expected_y, 1. - expected_x, 1. - expected_y])
        {
            assert!(
                (value - want).abs() < 1e-6,
                "wrong crop at {}x: {target:?}",
                self.scale
            );
        }
        assert!(edited
            .segments
            .iter()
            .enumerate()
            .all(|(i, s)| i == 1 || s.crop.is_none()));
        assert_eq!(edited.scene.crop, original.scene.crop);
        self.ctrl(b'z');
        let undone = Project::load(project).unwrap();
        assert_eq!(undone.segments, original.segments);
        assert_eq!(undone.scene.crop, original.scene.crop);
        println!(
            "GPUI raw crop, drag, scope, preview, save, cancel and undo passed at {}x",
            self.scale
        );
    }
    fn check_monitor_modes(&self, original: &Pixbuf) {
        #[derive(Clone, Copy, PartialEq, Debug)]
        enum Mode {
            Editor,
            Wide,
            Focus,
        }
        let suffix = if self.scale == 2 { "@2x" } else { "" };
        // Sample both side panels as well as the title bar and the space
        // occupied by the timeline. Positions are logical in both modes.
        let mode = |shot: &Pixbuf| {
            let scale = self.scale as usize;
            let pixels = shot.read_pixel_bytes();
            let green = |x: usize, y: usize| {
                pixels[y * scale * shot.rowstride() as usize + x * scale * 4 + 1]
            };
            let ink = |left: usize| {
                (70..410)
                    .flat_map(|y| (left..left + 200).map(move |x| (x, y)))
                    .filter(|&(x, y)| green(x, y) < 190)
                    .count()
            };
            let title = green(310, 20);
            let timeline = green(4, 595);
            match (title, timeline, ink(8), ink(950)) {
                (0..=55, 0..=55, 5000.., 5000..) => Some(Mode::Focus),
                (210.., 210.., 0..=20, 0..=20) => Some(Mode::Wide),
                (210.., 210.., 150.., 150..) => Some(Mode::Editor),
                _ => None,
            }
        };
        // A software Vulkan renderer can still be presenting the previous
        // frame at 2x. Don't advance to the next action until it has changed.
        let expect = |want: Mode| {
            let until = std::time::Instant::now() + Duration::from_secs(4);
            loop {
                let got = mode(&self.pixels());
                if got == Some(want) {
                    return;
                }
                assert!(
                    std::time::Instant::now() < until,
                    "expected {want:?}, saw {got:?}"
                );
                wait(120);
            }
        };
        assert_eq!(mode(original), Some(Mode::Editor));
        self.mouse(880, 501, true);
        self.mouse(580, 338, false);
        expect(Mode::Wide);
        self.capture(&format!("editor-wide{suffix}"));
        self.chord(&[0xffe3, 0xffe1, u32::from(b'f')]);
        expect(Mode::Focus);
        self.capture(&format!("editor-focused{suffix}"));
        self.chord(&[0xff1b]);
        expect(Mode::Wide);
        self.chord(&[0xff1b]);
        expect(Mode::Editor);
        self.mouse(902, 501, true);
        self.mouse(580, 338, false);
        expect(Mode::Focus);
        self.chord(&[0xff1b]);
        expect(Mode::Editor);
        println!(
            "GPUI wide view, focused preview and Esc restoration passed at {}x",
            self.scale
        );
    }
    fn pixels(&self) -> Pixbuf {
        self.pixels_at(1170, 765)
    }
    fn pixels_at(&self, width: u16, height: u16) -> Pixbuf {
        let geom = self.conn.get_geometry(self.win).unwrap().reply().unwrap();
        let (w, h) = (width * self.scale as u16, height * self.scale as u16);
        assert_eq!((geom.width, geom.height), (w, h), "GPUI viewport size");
        let mut data = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, self.win, 0, 0, w, h, u32::MAX)
            .unwrap()
            .reply()
            .unwrap()
            .data;
        assert!(data.iter().any(|&c| c > 210));
        for p in data.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        Pixbuf::from_mut_slice(
            data,
            gdk_pixbuf::Colorspace::Rgb,
            true,
            8,
            w.into(),
            h.into(),
            4 * i32::from(w),
        )
    }
    fn capture(&self, name: &str) -> Pixbuf {
        self.save(self.pixels(), name)
    }
    fn save(&self, image: Pixbuf, name: &str) -> Pixbuf {
        let file =
            PathBuf::from(env::var_os("DOGSC_GPUI_OUT").unwrap()).join(format!("{name}.png"));
        image.savev(&file, "png", &[]).unwrap();
        println!("GPUI snapshot {file:?}");
        image
    }
}
/// User-reported regressions. A tooltip with a black rectangular backing,
/// a low-contrast preferences menu and an off-centre play triangle.
fn check_menu(p: &Pixbuf, dark: bool) {
    let bytes = p.read_pixel_bytes();
    let luma = |x: usize, y: usize| bytes[y * p.rowstride() as usize + x * 4 + 1];
    let background = luma(963, 61);
    let ink = (835..890).flat_map(|x| (49..69).map(move |y| luma(x, y)));
    if dark {
        assert!(
            background < 90 && ink.max().unwrap() > 175,
            "unreadable dark menu"
        );
    } else {
        assert!(
            background > 210 && ink.min().unwrap() < 110,
            "unreadable light menu"
        );
    }
}
fn check_tip(p: &Pixbuf) {
    let bytes = p.read_pixel_bytes();
    let stride = p.rowstride() as usize;
    let count = (5..62)
        .flat_map(|y| (4..165).map(move |x| y * stride + x * 4))
        .filter(|&n| bytes[n + 1] < 10)
        .count();
    assert!(count < 80, "black tooltip border ({count} pixels)");
}
fn check_play(p: &Pixbuf) {
    let b = p.read_pixel_bytes();
    let stride = p.rowstride() as usize;
    let mut point = (0i32, 0i32, 0i32);
    for x in 590..606 {
        for y in 462..476 {
            if b[y * stride + x * 4 + 1] > 190 {
                point.0 += x as i32;
                point.1 += y as i32;
                point.2 += 1;
            }
        }
    }
    let (x, y, n) = point;
    assert!(
        n > 18 && (x - 598 * n).abs() <= n && (y - 469 * n).abs() <= n,
        "off-centre play icon: {point:?}"
    );
}
fn wait(ms: u64) {
    sleep(Duration::from_millis(ms))
}
fn main() {
    if let Some(dir) = env::args_os().nth(1) {
        let root = if env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new("--hints")) {
            hints::sample_project(Path::new(&dir))
        } else {
            sample(Path::new(&dir), false)
        };
        println!("{}", root.display());
        return;
    }
    assert_eq!(
        env::var("DOGSC_TEST_XVFB").unwrap(),
        env::var("DISPLAY").unwrap(),
        "use Tools/check-gpui.sh"
    );
    let scale = env::var("GPUI_X11_SCALE_FACTOR")
        .unwrap()
        .parse::<f32>()
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let bin = env::var_os("DOGSC_GPUI_BIN").unwrap();
    if env::var("DOGSC_TEST_PINYIN").as_deref() == Ok("1") {
        let project = sample(tmp.path(), false);
        let editor = Editor(Command::new(&bin).arg("gui").arg(&project).spawn().unwrap());
        let display = Display::locate(editor.0.id(), 1);
        wait(1400);
        display.check_pinyin(&project);
        return;
    }
    if env::var("DOGSC_TEST_HINTS").as_deref() == Ok("1") {
        if scale.fract() == 0. {
            hints::run(&bin, scale as i16);
        }
        return;
    }
    if env::var("DOGSC_TEST_CURSOR").as_deref() == Ok("1") {
        let project = sample(tmp.path(), false);
        let events = project.join("events/pointer.jsonl");
        std::fs::write(
            &events,
            r#"{"time":0.0,"kind":"move","location":{"x":0.42,"y":0.42}}
{"time":0.05,"kind":"move","location":{"x":0.50,"y":0.48}}
{"time":0.10,"kind":"leftClick","location":{"x":0.50,"y":0.48}}
{"time":0.50,"kind":"move","cursorAssetID":"system.pointing-hand","location":{"x":0.62,"y":0.52}}
"#,
        )
        .unwrap();
        let mut p = Project::load(&project).unwrap();
        p.sources[0].events = Some(events);
        p.cursor.asset_id = "dogsc.rounded-arrow".into();
        p.cursor.size = 2.4;
        p.save().unwrap();
        let editor = Editor(Command::new(&bin).arg("gui").arg(&project).spawn().unwrap());
        let display = Display::locate(editor.0.id(), scale as i16);
        wait(1500);
        // Switch left rail to 全片设置 (Tab::Style) or stay on Clip and scroll right inspector.
        display.mouse(23, 476, true);
        wait(400);
        display.scroll(1050, 260, 7);
        display.capture("cursor-panel-top");
        display.scroll(1050, 260, 7);
        display.capture("cursor-panel-1");
        display.scroll(1050, 260, 10);
        display.capture("cursor-panel-2");
        return;
    }
    if env::var("DOGSC_TEST_SETTINGS").as_deref() == Ok("1") {
        if scale.fract() == 0. {
            settings::run(&bin, scale as i16);
        }
        return;
    }
    recorder::run(&bin, scale);
    if scale.fract() != 0. {
        return;
    }
    let scale = scale as i16;
    settings::run(&bin, scale);
    hints::run(&bin, scale);
    for motion in [false, true] {
        let project = sample(tmp.path(), motion);
        let editor = Editor(Command::new(&bin).arg("gui").arg(&project).spawn().unwrap());
        let display = Display::locate(editor.0.id(), scale);
        wait(1400);
        display.check_minimum_size();
        if motion {
            display.mouse(212, 605, true)
        } else {
            display.mouse(424, 601, true)
        }
        display.mouse(580, 338, false);
        wait(850);
        if motion {
            display.capture("motion");
        } else {
            let shot = display.capture(if scale == 2 { "editor@2x" } else { "editor" });
            display.check_monitor_modes(&shot);
            display.check_crop(&project);
            if scale == 2 {
                layout::compare(&shot, 0, 0., 0.95)
            } else {
                check_play(&shot);
                display.mouse(21, 248, true);
                display.mouse(580, 338, false);
                display.capture("assistant");
                display.mouse(44, 20, false);
                wait(650);
                check_tip(&display.capture("tooltip"));
                display.mouse(136, 286, true);
                display.mouse(580, 338, false);
                display.capture("assistant-plan");
                assert!(Project::load(&project).unwrap().markers.is_empty());
                display.mouse(85, 310, true);
                display.mouse(580, 338, false);
                display.capture("assistant-applied");
                assert_eq!(Project::load(&project).unwrap().markers.len(), 1);
                display.mouse(144, 350, true);
                assert!(Project::load(&project).unwrap().markers.is_empty());
                display.mouse(992, 20, true);
                display.mouse(580, 338, false);
                check_menu(&display.capture("settings"), false);
                display.mouse(853, 59, true);
                display.mouse(992, 20, true);
                display.mouse(580, 338, false);
                check_menu(&display.capture("settings-dark"), true);
                display.check_layout();
            }
        }
        if scale == 1 {
            break;
        }
    }
}
