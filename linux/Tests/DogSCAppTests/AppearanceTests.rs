//! Open the real GTK editor with a deterministic nine-second timeline and
//! compare the main regions with docs/images/editor.png at 1x logical scale.
use super::*;
#[path = "../../Sources/DogSCApp/DesignSystem/AppTypography.rs"]
mod typography;

#[test]
fn editor_at_mac_reference_size() {
    if env::var_os("DOGSC_STYLE_XVFB").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new("xvfb-run")
            .args(["-a", "-s", "-screen 0 1440x900x24 -nolisten tcp"])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .arg("--exact")
            .arg(thread::current().name().unwrap())
            .arg("--nocapture")
            .env("DOGSC_STYLE_XVFB", "1")
            .env("XDG_CONFIG_HOME", dir.path())
            .env("GDK_BACKEND", "x11")
            .env("GDK_SCALE", "1")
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
    let (window, state) = build(p);
    window.show_all();
    {
        let mut e = state.borrow_mut();
        e.seek(2.82, false);
        e.tab(Tab::Subtitle, Some(1));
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
    if let Some(path) = env::var_os("DOGSC_STYLE_SNAPSHOT") {
        window
            .window()
            .unwrap()
            .pixbuf(0, 0, w, h)
            .unwrap()
            .savev(path, "png", &[])
            .unwrap();
    }
    assert!(
        (1160..=1182).contains(&w) && (750..=775).contains(&h),
        "{w} × {h}"
    );
    assert!(vw >= 595 && vh >= 316, "{vw} × {vh}");
}
