//! Exercise the shipping recorder in Tools/check-gpui.sh's private X server.
//! Coordinates passed to XTEST for desktop drags are always physical pixels.
use dogsc::{
    capture::{CaptureCodec, CaptureResolution},
    project::Project,
};
use std::{
    env,
    ffi::OsStr,
    fs,
    path::PathBuf,
    process::{Child, Command},
    thread::sleep,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        shape::{self, SK},
        xproto::*,
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

struct Client(Child);
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Probe {
    con: RustConnection,
    root: Window,
    win: Window,
    scale: f32,
}
fn wait(ms: u64) {
    sleep(Duration::from_millis(ms))
}
impl Probe {
    fn locate(client: &mut Client, scale: f32, except: Option<Window>) -> Self {
        let (con, screen) = x11rb::connect(None).unwrap();
        let root = con.setup().roots[screen].root;
        let atom = |s: &[u8]| con.intern_atom(false, s).unwrap().reply().unwrap().atom;
        let clients = atom(b"_NET_CLIENT_LIST");
        let pid = atom(b"_NET_WM_PID");
        let limit = Instant::now() + Duration::from_secs(15);
        loop {
            assert!(
                client.0.try_wait().unwrap().is_none(),
                "recorder quit at startup"
            );
            let list = con
                .get_property(false, root, clients, AtomEnum::WINDOW, 0, 256)
                .unwrap()
                .reply()
                .unwrap();
            for win in list.value32().into_iter().flatten() {
                if Some(win) == except {
                    continue;
                }
                let Ok(owner) = con
                    .get_property(false, win, pid, AtomEnum::CARDINAL, 0, 1)
                    .unwrap()
                    .reply()
                else {
                    continue;
                };
                if owner.value32().and_then(|mut v| v.next()) == Some(client.0.id()) {
                    return Self {
                        con,
                        root,
                        win,
                        scale,
                    };
                }
            }
            assert!(Instant::now() < limit, "DogSC window did not open");
            wait(80);
        }
    }
    fn px(&self, n: i16) -> i16 {
        (f32::from(n) * self.scale).round() as i16
    }
    fn origin(&self) -> (i16, i16) {
        let p = self
            .con
            .translate_coordinates(self.win, self.root, 0, 0)
            .unwrap()
            .reply()
            .unwrap();
        (p.dst_x, p.dst_y)
    }
    fn visible(&self, expected: bool) {
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            let attrs = self
                .con
                .get_window_attributes(self.win)
                .unwrap()
                .reply()
                .unwrap();
            if (attrs.map_state == MapState::VIEWABLE) == expected {
                wait(180);
                return;
            }
            assert!(
                Instant::now() < until,
                "expected window {} visibility {expected}, got {:?}",
                self.win,
                attrs.map_state
            );
            wait(60);
        }
    }
    fn editor_toggle(&self, child: &mut Client) {
        // Enter from the saved banner. All subsequent interactions refer to
        // the same recorder XID, including after the editor has taken focus.
        self.click(250, 28);
        let editor = Self::locate(child, self.scale, Some(self.win));
        editor.panel("editor", 1170, 765);
        self.visible(false);
        for expected in [true, false, true] {
            editor.click(22, 477);
            self.visible(expected);
        }
        self.click(178, 84);
        self.visible(false);
        editor.click(22, 477);
        self.visible(true);
        self.click(308, 28);
        let root = self.con.get_geometry(self.root).unwrap().reply().unwrap();
        self.expect("area from editor", root.width, root.height);
        self.input(MOTION_NOTIFY_EVENT, 361, 289);
        self.input(BUTTON_PRESS_EVENT, 0, 0);
        self.input(MOTION_NOTIFY_EVENT, 41, 49);
        self.input(BUTTON_RELEASE_EVENT, 0, 0);
        self.panel("live from editor", 300, 48);
        editor.click(22, 477);
        wait(300);
        self.visible(true);
        self.panel("still recording", 300, 48);
        self.click(258, 24);
        self.panel("review from editor", 358, 324);
        editor.click(22, 477);
        wait(300);
        self.visible(true);
        self.panel("still reviewing", 358, 324);
        self.click(185, 296);
        self.panel("saved second recording", 288, 60);
        println!("GPUI reused recorder window during editor toggles, recording and review");
    }
    fn expect(&self, label: &str, width: u16, height: u16) {
        let limit = Instant::now() + Duration::from_secs(12);
        loop {
            let r = self.con.get_geometry(self.win).unwrap().reply().unwrap();
            let actual = (r.width, r.height);
            if actual == (width, height) {
                wait(220);
                return;
            }
            assert!(
                Instant::now() < limit,
                "{label} at {}x: got {actual:?}, expected {width} × {height}",
                self.scale
            );
            wait(50);
        }
    }
    fn panel(&self, label: &str, width: i16, height: i16) {
        self.expect(label, self.px(width) as u16, self.px(height) as u16);
    }
    fn input(&self, kind: u8, x: i16, y: i16) {
        self.con
            .xtest_fake_input(
                kind,
                u8::from(kind != MOTION_NOTIFY_EVENT),
                0,
                self.root,
                x,
                y,
                0,
            )
            .unwrap()
            .check()
            .unwrap();
        wait(50);
    }
    fn click(&self, x: i16, y: i16) {
        let (left, top) = self.origin();
        self.input(MOTION_NOTIFY_EVENT, left + self.px(x), top + self.px(y));
        self.input(BUTTON_PRESS_EVENT, 0, 0);
        self.input(BUTTON_RELEASE_EVENT, 0, 0);
    }
    fn source(&self) {
        // Synthetic X11 swatches. The recorder sees them before starting the
        // physical-pixel reverse drag, and GStreamer decodes them in review.
        for (x, y, w, h, color) in [
            (41, 49, 320, 240, 0x1b2542),
            (100, 88, 42, 42, 0x26c274),
            (260, 208, 42, 42, 0x387dff),
        ] {
            let id = self.con.generate_id().unwrap();
            self.con
                .create_window(
                    x11rb::COPY_DEPTH_FROM_PARENT,
                    id,
                    self.root,
                    x,
                    y,
                    w,
                    h,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    x11rb::COPY_FROM_PARENT,
                    &CreateWindowAux::new()
                        .override_redirect(1)
                        .background_pixel(color),
                )
                .unwrap()
                .check()
                .unwrap();
            self.con.map_window(id).unwrap().check().unwrap();
        }
    }
    fn await_review(&self, poster: i16) {
        let pixel = |x, y| {
            self.con
                .get_image(
                    ImageFormat::Z_PIXMAP,
                    self.win,
                    self.px(x),
                    self.px(y),
                    1,
                    1,
                    u32::MAX,
                )
                .unwrap()
                .reply()
                .unwrap()
                .data
        };
        let limit = Instant::now() + Duration::from_secs(6);
        loop {
            // The 320x240 crop fits a 338pt poster with letterboxing. Its
            // two markers are centred at the first and last quarter points.
            let green = pixel(179 - poster / 3, 43 + poster / 4);
            let blue = pixel(179 + poster / 3, 43 + 3 * poster / 4);
            if green[1] > 145 && green[2] < 96 && blue[0] > 180 && blue[2] < 96 {
                return;
            }
            assert!(
                Instant::now() < limit,
                "incorrect preview pixels (BGR) at {}x: {green:?}, {blue:?}",
                self.scale
            );
            wait(60);
        }
    }
    fn snapshot(&self, name: &str) {
        let g = self.con.get_geometry(self.win).unwrap().reply().unwrap();
        let (w, h) = (g.width, g.height);
        let clips = shape::get_rectangles(&self.con, self.win, SK::BOUNDING)
            .unwrap()
            .reply()
            .unwrap()
            .rectangles;
        let mut raw = self
            .con
            .get_image(ImageFormat::Z_PIXMAP, self.win, 0, 0, w, h, u32::MAX)
            .unwrap()
            .reply()
            .unwrap()
            .data;
        assert_eq!(raw.len(), usize::from(w) * usize::from(h) * 4);
        for p in raw.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 0;
        }
        for clip in clips {
            let x = clip.x as usize;
            let y = clip.y as usize;
            for row in y..(y + usize::from(clip.height)).min(h.into()) {
                for col in x..(x + usize::from(clip.width)).min(w.into()) {
                    raw[(row * usize::from(w) + col) * 4 + 3] = 255;
                }
            }
        }
        let sample = |x: i16, y: i16| {
            let at = (self.px(y) as usize * usize::from(w) + self.px(x) as usize) * 4;
            &raw[at..at + 4]
        };
        if name == "recorder" {
            assert_eq!(sample(179, 61)[3], 0, "gap between XShape cards");
            assert_eq!(sample(179, 84)[3], 255, "project shortcut hit area");
            assert_eq!(sample(56, 28)[3], 255, "source switch hit area");
        }
        let (x, y) = match name {
            "recorder" => (296, 28),
            "recording" => (248, 24),
            "compact" => (116, 20),
            _ => (254, (f32::from(h) / self.scale).round() as i16 - 34),
        };
        let color = sample(x, y);
        assert!(
            color[3] == 255 && color[2] > color[0].saturating_add(48),
            "{name} primary action at {}x: {color:?}",
            self.scale
        );
        let path = PathBuf::from(env::var_os("DOGSC_GPUI_OUT").unwrap())
            .join(format!("{name}@{}x.png", self.scale));
        image::save_buffer(&path, &raw, w.into(), h.into(), image::ColorType::Rgba8).unwrap();
        println!(
            "GPUI recorder {name} @{}x {:?} {w} × {h}",
            self.scale,
            self.origin()
        );
    }
}
pub fn run(bin: &OsStr, scale: f32) {
    assert_eq!(
        env::var("DOGSC_TEST_XVFB").unwrap(),
        env::var("DISPLAY").unwrap()
    );
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("dogsc");
    let folder = tmp.path().join("captures");
    fs::create_dir_all(&config).unwrap();
    let prefs =
        serde_json::json!({"directory":folder,"delay":0,"fps":30,"source_mode":2,"minimize":false});
    fs::write(config.join("recorder.json"), prefs.to_string()).unwrap();
    let mut child = Client(
        Command::new(bin)
            .arg("gui")
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("PULSE_SERVER", "unix:/nonexistent")
            .env("GPUI_X11_SCALE_FACTOR", scale.to_string())
            .spawn()
            .unwrap(),
    );
    let t = Probe::locate(&mut child, scale, None);
    let screen = t.con.get_geometry(t.root).unwrap().reply().unwrap();
    let (width, height) = (screen.width, screen.height);
    let bounded = |name, width, h| {
        t.expect(name, t.px(width) as u16, (t.px(h) as u16).min(height));
    };
    t.panel("setup", 358, 102);
    wait(600);
    let start = t.origin();
    assert!((2 * i32::from(start.0) + i32::from(t.px(358)) - i32::from(width)).abs() <= 1);
    assert!((2 * i32::from(start.1) + i32::from(t.px(102)) - i32::from(height)).abs() <= 1);
    t.snapshot("recorder");
    // No PulseAudio socket in this sandbox. The empty device popover must
    // stay usable at every scale and cannot enable a default input.
    t.click(125, 28);
    t.panel("empty microphone list", 358, 164);
    t.click(251, 96);
    t.panel("disabled microphone", 358, 164);
    t.click(292, 96);
    t.panel("setup", 358, 102);
    if start.0 < 361 && start.1 < 289 {
        // Keep the control strip outside the test crop on 1024x600 displays.
        t.con
            .configure_window(t.win, &ConfigureWindowAux::new().y(300))
            .unwrap()
            .check()
            .unwrap();
        wait(200);
    }
    t.source();
    t.click(256, 28);
    bounded("menu", 358, 422);
    let settings_test = scale == 1. && width >= 1206 && height >= 821;
    if settings_test {
        // Exercise the second settings window and verify the existing strip
        // applies a new default to the actual take without being restarted.
        t.click(130, 335);
        let settings = Probe::locate(&mut child, scale, Some(t.win));
        settings.panel("preferences", 490, 490);
        settings.click(60, 414);
        wait(260);
        settings.click(433, 365);
        wait(180);
        let updated: serde_json::Value =
            serde_json::from_slice(&fs::read(config.join("recorder.json")).unwrap()).unwrap();
        assert_eq!(updated["fps"], 60);
        settings.click(452, 30);
        t.panel("returned strip", 358, 102);
        t.click(256, 28);
        bounded("menu", 358, 422);
    }
    t.click(150, 124);
    bounded("quality", 358, 451);
    // Exercise the expandable block on both short and high-density displays.
    // On 1.25× and 1.5×, also decode frames from a non-default master.
    t.click(170, 171);
    bounded("expanded quality", 358, 553);
    t.click(125, 235);
    bounded("selected 4K", 358, 451);
    let (mut codec, x) = if scale == 1.25 {
        (CaptureCodec::ProRes422, 272)
    } else if scale == 1.5 {
        (CaptureCodec::Hevc, 87)
    } else {
        (CaptureCodec::H264, 178)
    };
    if codec.encoder().is_err() {
        codec = CaptureCodec::H264;
    }
    let limit = Instant::now() + Duration::from_secs(6);
    loop {
        let prefs: serde_json::Value =
            serde_json::from_slice(&fs::read(config.join("recorder.json")).unwrap()).unwrap();
        assert_eq!(prefs["encoding"]["captureResolutionLimit"], "最高 4K");
        if prefs["encoding"]["captureCodec"] == codec.label() {
            break;
        }
        assert!(Instant::now() < limit, "codec chooser failed at {scale}x");
        t.click(x, 132);
        wait(160);
    }
    t.click(308, 90);
    t.panel("setup", 358, 102);
    t.click(308, 28);
    t.expect("full desktop", width, height);
    assert_eq!(t.origin(), (0, 0));
    t.input(MOTION_NOTIFY_EVENT, 361, 289);
    t.input(BUTTON_PRESS_EVENT, 0, 0);
    t.input(MOTION_NOTIFY_EVENT, 41, 49);
    t.input(BUTTON_RELEASE_EVENT, 0, 0);
    t.panel("live", 300, 48);
    wait(380);
    let live = t.origin();
    t.snapshot("recording");
    t.click(50, 24);
    t.panel("compact", 162, 40);
    assert_eq!(t.origin(), (live.0 + t.px(14), live.1 + t.px(4)));
    t.input(MOTION_NOTIFY_EVENT, 1, 1);
    t.snapshot("compact");
    t.click(32, 20);
    t.panel("expanded", 300, 48);
    assert_eq!(t.origin(), live, "compact round trip must not drift");
    t.click(258, 24);
    bounded("review", 358, 324);
    let margin = t.px(28);
    let (x, y) = t.origin();
    assert_eq!(x, (width as i16 - t.px(358) - margin).max(0));
    assert_eq!(y, (height as i16 - t.px(324) - margin).max(0));
    let h = 324.min((f32::from(height) / scale).round() as i16);
    t.await_review(h - 134);
    t.snapshot("review");
    let root = folder.read_dir().unwrap().next().unwrap().unwrap().path();
    let project = Project::load(&root).unwrap();
    if settings_test {
        assert!((project.sources[0].fps - 60.).abs() < 0.1);
    }
    assert_eq!(project.sources[0].encoding.codec, codec);
    assert_eq!(
        project.sources[0].encoding.resolution,
        CaptureResolution::Uhd
    );
    assert_eq!(
        (project.sources[0].width, project.sources[0].height),
        (320, 240)
    );
    t.click(185, h - 28);
    t.panel("saved", 288, 60);
    assert_eq!(
        t.origin(),
        (
            width as i16 - t.px(288) - margin,
            height as i16 - t.px(60) - margin
        )
    );
    assert!(root.is_dir());
    if scale == 1. && width >= 1206 && height >= 821 {
        t.editor_toggle(&mut child);
        assert!(root.is_dir());
        let other = folder
            .read_dir()
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path != &root && path.is_dir())
            .expect("the editor and the second recording must have distinct projects");
        let take = Project::load(&other).unwrap();
        assert!(take.duration() > 0.);
    }
}
