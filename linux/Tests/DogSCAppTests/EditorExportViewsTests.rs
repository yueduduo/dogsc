use super::super::tests::appearance::typography;
use super::*;
use std::{env, process::Command};

#[test]
fn export_sizes_rates_and_names() {
    let tmp = tempfile::tempdir().unwrap();
    let mut p = Project::new(
        tmp.path().into(),
        Source {
            duration: 1172.83,
            width: 1920,
            height: 1080,
            fps: 30.,
            ..Default::default()
        },
    );
    p.padding = 0;
    let mut options = ExportOptions {
        codec: "h264".into(),
        fps: 60,
        height: 2160,
        crf: 25,
    };
    assert_eq!(dimensions(&p, &options), (3840, 2160));
    assert_eq!(bytes(estimate(&p, &options, true)), "4.87 GB");
    options.codec = "hevc".into();
    assert!(estimate(&p, &options, true) < 4_500_000_000);
    options.codec = "aac".into();
    assert_eq!(estimate(&p, &options, false), 0);
    assert!(!has_mix(&p));
    assert_eq!(stamp(1172.83), "19:32");
    assert_eq!(stamp(0.045), "0:00.1");
    for invalid in ["..", "/.", "x/y", "a:b", "abc\n123", "a\\b", " .mp4 "] {
        assert!(destination(tmp.path(), invalid, "mp4").is_err());
    }
    let file = destination(tmp.path(), "  My Clip.M4A ", "mp4").unwrap();
    assert_eq!(file, tmp.path().join("My Clip.mp4"));
    std::os::unix::fs::symlink(tmp.path().join("absent"), &file).unwrap();
    assert!(destination(tmp.path(), "My Clip", "mp4").is_err());
    assert_eq!(suggest(tmp.path(), "My Clip", "mp4"), "My Clip 2");
}

fn until(ready: impl Fn() -> bool) {
    let start = Instant::now();
    loop {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        if ready() {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "export sheet timeout"
        );
        thread::sleep(Duration::from_millis(8));
    }
}
fn settle() {
    let start = Instant::now();
    until(|| start.elapsed() > Duration::from_millis(160));
}

fn inspect(p: &Panel, name: &str) {
    settle();
    let (w, h) = (p.dialog.allocated_width(), p.dialog.allocated_height());
    eprintln!(
        "{name} {w} × {h}, preview {} × {}, right {} × {}",
        p.preview.allocated_width(),
        p.preview.allocated_height(),
        p.right.allocated_width(),
        p.right.allocated_height()
    );
    if let Some(dir) = env::var_os("DOGSC_EXPORT_SNAPSHOTS") {
        let path = PathBuf::from(dir).join(format!("dogsc-export-{name}.png"));
        p.dialog
            .window()
            .unwrap()
            .pixbuf(0, 0, w, h)
            .unwrap()
            .savev(path, "png", &[])
            .unwrap();
    }
    assert!((760..=778).contains(&w) && (558..=585).contains(&h));
    assert_eq!(
        (p.preview.allocated_width(), p.preview.allocated_height()),
        (394, 222)
    );
}

#[test]
fn gtk_export_sheet_selection_cancel_background_playback_and_audio() {
    let tmp = tempfile::tempdir().unwrap();
    if env::var_os("DOGSC_EXPORT_XVFB").is_none() {
        let status = Command::new("xvfb-run")
            .args([
                "-a",
                "-s",
                "-screen 0 2880x1800x24 -nolisten tcp",
                "timeout",
                "40s",
            ])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .arg("--exact")
            .arg(thread::current().name().unwrap())
            .arg("--nocapture")
            .env("DOGSC_EXPORT_XVFB", "1")
            .env("GTK_THEME", "Adwaita")
            .env("GDK_BACKEND", "x11")
            .env("HOME", tmp.path())
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("PULSE_SERVER", "unix:/nonexistent")
            .env("GSETTINGS_BACKEND", "memory")
            .env("NO_AT_BRIDGE", "1")
            .env("GDK_SCALE", "2")
            .env("GDK_DPI_SCALE", "1")
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
        return;
    }
    typography::register();
    gtk::init().unwrap();
    gst::init().unwrap();
    gtk::CssProvider::new()
        .load_from_data(CSS.as_bytes())
        .unwrap();
    let path = tmp.path().join("screen.mov");
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-nostdin"]);
    if let Some(sample) = env::var_os("DOGSC_EXPORT_SAMPLE") {
        ffmpeg.args(["-stream_loop", "-1", "-i"]).arg(sample);
    } else {
        ffmpeg.args(["-f", "lavfi", "-i", "testsrc2=s=480x270:r=30"]);
    }
    assert!(ffmpeg
        .args([
            "-f",
            "lavfi",
            "-i",
            "anullsrc=channel_layout=stereo:sample_rate=48000",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-c:a",
            "aac",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-r",
            "30",
            "-t",
            "3",
            "-preset",
            "ultrafast"
        ])
        .arg(&path)
        .status()
        .unwrap()
        .success());
    let mut project = Project::new(tmp.path().into(), crate::project::probe(&path).unwrap());
    project.title = "屏幕 · 2026-12-12 05-12-32-60fps".into();
    project.split(1.).unwrap();
    let (window, e) = build(project);
    window.show_all();
    e.borrow_mut().seek(1.5, false);
    until(|| e.borrow().preview.frame(Role::Main).is_some());
    let p = Panel::new(&e.borrow(), &window, false);
    let c = &p.controls;
    c.dir.replace(tmp.path().into());
    c.resolution.entries[3].1.set_active(true);
    c.fps.entries[1].1.set_active(true);
    c.quality.entries[0].1.set_active(true);
    assert_eq!(c.read().height, 2160);
    assert_eq!(c.read().fps, 60);
    inspect(&p, "options");
    c.audio.set_active(true);
    assert_eq!(c.read().codec, "aac");
    assert_eq!(c.suffix.text(), ".m4a");
    inspect(&p, "audio");
    c.video.set_active(true);
    c.file.set_text("../no");
    assert!(!c.start.is_sensitive());
    fs::write(tmp.path().join("existing.mp4"), b"keep").unwrap();
    c.file.set_text("existing");
    assert!(!c.start.is_sensitive());
    p.start();
    assert_eq!(fs::read(tmp.path().join("existing.mp4")).unwrap(), b"keep");
    c.file.set_text("cancel");
    c.start.emit_clicked();
    p.stop.emit_clicked();
    assert!(p.cancellation().load(Ordering::Relaxed));
    until(|| e.borrow().job.is_none());
    assert_eq!(p.phase.get() as u8, Phase::Options as u8);
    assert!(!tmp.path().join("cancel.mp4").exists());
    p.dismiss();
    until(|| existing(&window).is_none());

    e.borrow_mut().export_preferences = None;
    let p = Panel::new(&e.borrow(), &window, true);
    let c = &p.controls;
    assert_eq!(p.start_time, 1.);
    assert!((p.project.duration() - 2.).abs() < 0.05);
    c.dir.replace(tmp.path().into());
    c.file.set_text("片段");
    inspect(&p, "selection");
    c.start.emit_clicked();
    assert!(e.borrow().job.is_some());
    assert!(p.phase.get() == Phase::Running);
    p.progress(1.);
    assert_eq!(p.percent.text(), "99%");
    p.background();
    assert!(!p.dialog.is_visible());
    e.borrow_mut().render();
    assert!(p.dialog.is_visible());
    until(|| e.borrow().job.is_none());
    assert!(p.phase.get() == Phase::Done, "{}", p.notice.text());
    assert_eq!(p.percent.text(), "100%");
    let media = crate::project::probe(&tmp.path().join("片段.mp4")).unwrap();
    assert!(media.has_audio && (media.duration - 2.).abs() < 0.15);
    until(|| p.player.borrow().as_ref().and_then(Player::frame).is_some());
    inspect(&p, "done");
    p.play.emit_clicked();
    until(|| p.slider.value() > 0.1);
    p.play.emit_clicked();
    assert!(!p.player.borrow().as_ref().unwrap().playing);
    assert!((e.borrow().position - 1.5).abs() < 0.01);
    p.options();
    c.audio.set_active(true);
    c.file.set_text("声音");
    c.start.emit_clicked();
    p.background();
    until(|| e.borrow().job.is_none());
    assert!(p.phase.get() == Phase::Done && !p.dialog.is_visible());
    let info = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "csv=p=0",
        ])
        .arg(tmp.path().join("声音.m4a"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(info.stdout).unwrap().trim(), "audio");
    e.borrow_mut().render();
    assert!(p.dialog.is_visible());
    p.dismiss();
    until(|| existing(&window).is_none());
    window.close();
}
