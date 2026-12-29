use super::*;
use std::{env, process::Command, time::Instant};

fn example() -> Project {
    Project::new(
        PathBuf::new(),
        Source {
            width: 1280,
            height: 720,
            duration: 12.,
            fps: 30.,
            ..Default::default()
        },
    )
}

#[test]
fn restore_gap_expands_intervals_and_moves_existing_content_in_output_seconds() {
    let mut p = example();
    p.split(4.).unwrap();
    p.trim(1, 6., 12.).unwrap();
    p.speed(0, 2.).unwrap();
    p.segments[0].audio.microphone_volume = Some(0.4);
    p.cues.push(Cue {
        start: 1.,
        end: 3.,
        text: "跨越缺口".into(),
    });
    p.cues.push(Cue {
        start: 4.,
        end: 6.,
        text: "之后".into(),
    });
    p.markers.push(Marker {
        time: 2.,
        name: "剪点".into(),
    });
    p.video_clips.push(crate::video::VideoClip {
        start: 1.,
        end: 3.,
        source_start: 0.5,
        source_file_end: 10.,
        speed: 2.,
        x: 0.,
        y: 0.,
        width: 0.4,
        height: 0.4,
        opacity: 1.,
        path: "fixture".into(),
    });
    apply_junction(&mut p, 1).unwrap();
    assert_eq!(p.duration(), 10.);
    assert_eq!(p.segments.len(), 3);
    assert_eq!(p.segments[1].start, 4.);
    assert_eq!(p.segments[1].duration, 2.);
    assert_eq!(p.segments[1].speed, 1.);
    assert_eq!(p.segments[1].audio.microphone_volume, Some(0.4));
    assert_eq!((p.cues[0].start, p.cues[0].end), (1., 5.));
    assert_eq!((p.cues[1].start, p.cues[1].end), (6., 8.));
    assert_eq!(p.markers[0].time, 4.);
    assert_eq!(p.video_clips.len(), 2);
    assert_eq!((p.video_clips[0].end, p.video_clips[1].start), (2., 4.));
    assert_eq!(p.video_clips[1].source_start, 2.5);
}

#[test]
fn edge_restore_and_merge_never_collapse_different_sources_rates_or_audio_levels() {
    let mut p = example();
    p.trim(0, 2., 9.).unwrap();
    apply_junction(&mut p, 0).unwrap();
    apply_junction(&mut p, 2).unwrap();
    assert_eq!(p.duration(), 12.);
    assert!(junction(&p, 0).is_none());
    assert!(junction(&p, 3).is_none());
    p.segments[1].audio.is_system_muted = Some(true);
    assert!(apply_junction(&mut p, 1).is_err());
    p.segments[1].audio = Default::default();
    p.segments[1].speed = 2.;
    assert!(apply_junction(&mut p, 1).is_err());
    p.segments[1].speed = 1.;
    p.segments[1].source = 1;
    assert!(junction(&p, 1).is_none());
    p.segments[1].source = 0;
    apply_junction(&mut p, 1).unwrap();
    apply_junction(&mut p, 1).unwrap();
    assert_eq!(p.segments, example().segments);
}

#[test]
fn free_speed_drag_keeps_source_footage_and_limits_rate() {
    let mut p = example();
    p.split(6.).unwrap();
    let mut drag = Drag {
        index: 0,
        tab: Tab::Clip,
        action: Action::Speed(6.),
        start: 0.,
        end: 6.,
        press_time: 5.9,
        delta: -4.,
    };
    drag.apply(&mut p).unwrap();
    assert_eq!(p.segments[0].duration, 6.);
    assert_eq!(p.segments[0].speed, 3.);
    assert_eq!(p.duration(), 8.);
    drag.delta = -10.;
    drag.apply(&mut p).unwrap();
    assert_eq!(p.segments[0].speed, 100.);
    drag.delta = 8.;
    drag.apply(&mut p).unwrap();
    assert_eq!(p.segments[0].speed, 1.);
    assert_eq!(rates(3.), [1., 1.5, 2., 3., 4., 8., 12., 20., 50., 100.]);
}

fn recording(dir: &Path) -> Project {
    let root = crate::manifest::create_package(dir, Some("时间线")).unwrap();
    let path = root.join("media/screen-0001.mov");
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=15:d=6",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:r=48000:d=6",
            "-af",
            "volume='if(lt(t,1),0,3+2*sin(22*t))':eval=frame",
            "-threads",
            "2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-c:a",
            "aac"
        ])
        .arg(&path)
        .status()
        .unwrap()
        .success());
    let mut p = Project::new(root, crate::project::probe(&path).unwrap());
    p.split(2.).unwrap();
    p.split(4.).unwrap();
    p.trim(0, 0., 1.64).unwrap();
    p.trim(2, 4.38, 6.).unwrap();
    p
}

#[test]
fn detached_audio_and_silent_overlay_survive_save_and_export_without_double_mix() {
    let tmp = tempfile::tempdir().unwrap();
    let mut p = recording(tmp.path());
    p.speed(1, 2.).unwrap();
    p.segments[1].audio.system_volume = Some(0.45);
    assert!(has_audio(&p, 1));
    overlay(&mut p, 1).unwrap();
    detach(&mut p, 1).unwrap();
    assert!(!has_audio(&p, 1));
    assert!(detach(&mut p, 1).is_err());
    assert!(has_audio(&p, 0));
    p.save().unwrap();
    let p = Project::load(&p.root).unwrap();
    let audio = &p.audio_clips[0];
    let video = &p.video_clips[0];
    assert_eq!(
        (audio.start, audio.source_start, audio.speed, audio.volume),
        (1.64, 2., 2., 0.45)
    );
    assert_eq!(
        (video.start, video.source_start, video.speed),
        (audio.start, audio.source_start, audio.speed)
    );
    assert_eq!(p.segments[1].audio.levels(&p).0, 0.);
    let sel = selection(&p, 1);
    let export_path = tmp.path().join("clip.mp4");
    export(
        &sel,
        &export_path,
        &ExportOptions::default(),
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let probe = crate::project::probe(&export_path).unwrap();
    assert!(probe.has_audio);
    assert!((probe.duration - 1.).abs() < 0.1);
}

fn spin_until(check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        if check() {
            return;
        }
        assert!(Instant::now() < deadline, "GTK 时间线未就绪");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn primary_context_menu_and_waveform_in_a_real_gtk_window() {
    if env::var_os("DOGSC_TIMELINE_XVFB").is_none() {
        let home = tempfile::tempdir().unwrap();
        let status = Command::new("xvfb-run")
            .args([
                "-a",
                "-s",
                "-screen 0 1366x820x24 -nolisten tcp",
                "timeout",
                "25s",
            ])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
            .env("DOGSC_TIMELINE_XVFB", "1")
            .env("GTK_THEME", "Adwaita")
            .env("GDK_BACKEND", "x11")
            .env("XDG_CONFIG_HOME", home.path())
            .env("NO_AT_BRIDGE", "1")
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
        return;
    }
    gtk::init().unwrap();
    gst::init().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let (window, state) = build(recording(tmp.path()));
    window.show_all();
    state.borrow_mut().seek(2.65, false);
    spin_until(|| {
        let e = state.borrow();
        e.thumbnails.count() >= 5 && e.thumbnails.waves.ready()
    });
    let menu = state.borrow().primary_menu(1);
    let items = menu.children();
    assert!(!items[2].is_sensitive());
    assert!(items[7].is_sensitive());
    menu.popup(
        gtk::Widget::NONE,
        gtk::Widget::NONE,
        |_, x, y| {
            *x = 604;
            *y = 336;
            false
        },
        3,
        0,
    );
    spin_until(|| menu.is_mapped());
    let now = Instant::now();
    spin_until(|| now.elapsed() >= Duration::from_millis(160));
    if let Some(path) = env::var_os("DOGSC_TIMELINE_SNAPSHOT") {
        gdk::Screen::default()
            .unwrap()
            .root_window()
            .unwrap()
            .pixbuf(0, 0, 1170, 765)
            .unwrap()
            .savev(path, "png", &[])
            .unwrap();
    }
    menu.popdown();
    gtk::prelude::GtkMenuItemExt::emit_activate(
        &items[7].clone().downcast::<gtk::MenuItem>().unwrap(),
    );
    assert_eq!(state.borrow().project.audio_clips.len(), 1);
    state.borrow_mut().undo();
    assert!(state.borrow().project.audio_clips.is_empty());
    state.borrow_mut().toggle_lock(Tab::Clip);
    assert!(!state.borrow().primary_menu(1).children()[7].is_sensitive());
    window.close();
}

#[test]
fn independent_audio_envelope_follows_source_offset_and_playback_rate() {
    let tmp = tempfile::tempdir().unwrap();
    let mut p = recording(tmp.path());
    detach(&mut p, 0).unwrap();
    let mut audio = p.audio_clips.remove(0);
    audio.end = 1.;
    audio.source_start = 0.5;
    audio.speed = 2.;
    let mut cache = thumbnails::Thumbnails::new();
    let canvas = ImageSurface::create(Format::ARgb32, 400, 24).unwrap();
    let cr = Context::new(&canvas).unwrap();
    let draw = |cache: &mut thumbnails::waveform::Waveforms| {
        cache.sound_band(&cr, &audio, (0., 0., 400., 24.), 400., 0xffffff);
    };
    draw(&mut cache.waves);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !cache.poll() {
        assert!(Instant::now() < deadline, "等待旁白音频包络超时");
        thread::sleep(Duration::from_millis(10));
    }
    draw(&mut cache.waves);
    canvas
        .with_data(|data| {
            let height = |x: usize| {
                data.chunks(400 * 4)
                    .filter(|row| row[4 * x + 3] > 10)
                    .count()
            };
            // Source silence at 0.5..1s spans a quarter of this 2x clip.
            assert!(height(60) <= 2);
            assert!((125..300).map(height).max().unwrap() > 9);
        })
        .unwrap();
}
