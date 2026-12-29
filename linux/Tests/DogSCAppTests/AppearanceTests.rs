//! Open the real GTK editor with a deterministic nine-second timeline and
//! compare the main regions with docs/images/editor.png at 1x logical scale.
use super::*;
#[path = "../../Sources/DogSCApp/DesignSystem/AppTypography.rs"]
pub(crate) mod typography;

#[test]
fn editor_at_mac_reference_size() {
    appearance(1);
}

#[test]
fn editor_at_mac_reference_scale() {
    appearance(2);
}

#[test]
fn motion_at_mac_reference_scale() {
    appearance(2);
}

fn appearance(scale: i32) {
    let motion = thread::current().name().unwrap().contains("motion_at_");
    if env::var_os("DOGSC_STYLE_XVFB").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new("xvfb-run")
            .args(["-a", "-s", "-screen 0 2880x1800x24 -nolisten tcp"])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .arg("--exact")
            .arg(thread::current().name().unwrap())
            .arg("--nocapture")
            .env("DOGSC_STYLE_XVFB", "1")
            .env("XDG_CONFIG_HOME", dir.path())
            .env("GDK_BACKEND", "x11")
            .env("GDK_SCALE", scale.to_string())
            .env("GDK_DPI_SCALE", "1")
            .env("GTK_THEME", "Adwaita")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    typography::register();
    gtk::init().unwrap();
    gstreamer::init().unwrap();
    let style = gtk::CssProvider::new();
    style
        .load_from_data(CSS.as_bytes())
        .expect("Invalid editor CSS");
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("screen-0001.mov");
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
    let mut p = Project::new(tmp.path().into(), crate::project::probe(&path).unwrap());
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
        let card = crate::title::TitleCard {
            text: "选择录制范围".into(),
            ink: "#10203C".into(),
            face: crate::title::Face::Bold,
        };
        let index = p.add_title(card.clone(), 0.36).unwrap();
        let s = &mut p.stickers[index];
        s.x = 0.20;
        s.y = 0.35;
        s.html = Some(crate::project::MotionTitle {
            style: Default::default(),
            name: "录屏步骤.html".into(),
            original: card,
            duration: 3.,
            width: s.width,
        });
    }
    let (window, state) = build(p);
    window.show_all();
    {
        let mut e = state.borrow_mut();
        if motion {
            e.seek(1.08, false);
            e.tab(Tab::Sticker, Some(0));
        } else {
            e.seek(2.82, false);
            e.tab(Tab::Subtitle, Some(1));
        }
    }
    wait_until(&state, |e| {
        e.preview.frame(Role::Main).is_some() && e.thumbnails.count() >= 4
    });
    let deadline = Instant::now() + Duration::from_millis(350);
    while Instant::now() < deadline {
        gtk::main_iteration_do(false);
        thread::sleep(Duration::from_millis(5));
    }
    let (w, h) = (window.allocated_width(), window.allocated_height());
    let e = state.borrow();
    let (vw, vh) = (e.viewer.allocated_width(), e.viewer.allocated_height());
    println!("DogSC GTK window {w} × {h} · viewer {vw} × {vh}");
    let snapshot = capture_window(&window, w * scale, h * scale);
    println!("backing image = {}x{}", snapshot.width(), snapshot.height());
    if let Some(path) = env::var_os(if motion {
        "DOGSC_STYLE_MOTION"
    } else if scale == 2 {
        "DOGSC_STYLE_RETINA"
    } else {
        "DOGSC_STYLE_SNAPSHOT"
    }) {
        snapshot.savev(path, "png", &[]).unwrap();
    }
    assert!(
        (1160..=1182).contains(&w) && (750..=775).contains(&h),
        "{w} × {h}"
    );
    if !motion && scale == 2 {
        layout::compare(&snapshot, 2, 2., 0.92);
    }
    assert!(vw >= 595 && vh >= 316, "{vw} × {vh}");
}

#[path = "EditorIconLayoutTests.rs"]
mod layout;

// Read the actual X11 window at device resolution. GTK 3.24's shared Cairo
// backing surface can still have MIME data on asynchronous thumbnail redraw.
fn capture_window(window: &gtk::Window, width: i32, height: i32) -> Pixbuf {
    use glib::translate::ToGlibPtr;
    use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};
    #[link(name = "gdk-3")]
    extern "C" {
        fn gdk_x11_window_get_xid(window: *mut gdk::ffi::GdkWindow) -> std::ffi::c_ulong;
    }
    let drawable = window.window().unwrap();
    drawable.display().sync();
    // SAFETY: the isolated test runs with GDK_BACKEND=x11 and owns the
    // realized window for the duration of this synchronous FFI call.
    let xid = unsafe { gdk_x11_window_get_xid(drawable.to_glib_none().0) } as u32;
    let (conn, _) = x11rb::connect(None).unwrap();
    let reply = conn
        .get_image(
            ImageFormat::Z_PIXMAP,
            xid,
            0,
            0,
            width as u16,
            height as u16,
            u32::MAX,
        )
        .unwrap()
        .reply()
        .unwrap();
    assert_eq!(reply.data.len(), (width * height * 4) as usize);
    let mut data = reply.data;
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    Pixbuf::from_mut_slice(
        data,
        gdk_pixbuf::Colorspace::Rgb,
        true,
        8,
        width,
        height,
        width * 4,
    )
}
