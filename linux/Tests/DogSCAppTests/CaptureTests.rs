use super::*;
use crate::hotkeys::{Hotkey, Hotkeys};
use tempfile::TempDir;
use x11rb::protocol::xtest::ConnectionExt as _;

fn package() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in ["media", "events", "recovery"] {
        fs::create_dir(dir.path().join(name)).unwrap();
    }
    dir
}

fn streams(path: &Path) -> Vec<serde_json::Value> {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-show_streams", "-of", "json"])
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    result["streams"].as_array().unwrap().clone()
}

#[test]
fn check_capture_options() {
    let mut config = Capture {
        camera_only: true,
        ..Capture::default()
    };
    assert!(validate(&config).is_err());
    config.camera = Some("/dev/null".to_owned());
    assert!(validate(&config).is_err());
    config.camera = Some("/dev/video0".to_owned());
    config.mic = Some("mic".to_owned());
    config.system = Some("out.monitor".to_owned());
    let media = Path::new("media");
    // Exercise device selection without ever opening a physical camera.
    let (_, outputs) = command(&config, media, None, 1.0).unwrap();
    assert_eq!(
        outputs,
        [
            (media.join("screen-0001.mov"), 2),
            (media.join("microphone.m4a"), 1)
        ]
    );
    config.camera_only = false;
    config.camera_mirror = true;
    config.beauty = crate::studio::Beauty {
        smoothing: 0.25,
        whitening: 0.1,
    };
    let (cmd, outputs) = command(&config, media, Some((0, 0, 640, 480)), 1.0).unwrap();
    assert_eq!(
        cmd.get_args()
            .filter(|arg| arg.to_string_lossy().contains("hflip"))
            .count(),
        1
    );
    assert_eq!(outputs[2], (media.join("camera-0001.mov"), 1));
    let filters = cmd
        .get_args()
        .filter_map(|v| v.to_str())
        .filter(|v| v.contains("pad=ceil"))
        .collect::<Vec<_>>();
    assert_eq!(filters.len(), 2);
    assert!(!filters[0].contains("chromakey"));
    assert!(filters[1].contains("smartblur") && filters[1].contains("chromakey"));
    config.camera_only = true;
    let (cmd, _) = command(&config, media, None, 1.).unwrap();
    assert!(cmd
        .get_args()
        .any(|v| v.to_string_lossy().contains("chromakey")));
    config.beauty.smoothing = 2.;
    assert!(validate(&config).is_err());
}

#[test]
fn isolated_capture() -> Fallible<()> {
    // Always spawn a private X server, even if the developer has a desktop open.
    // Put PulseAudio on its own socket, with no physical sources or sinks loaded.
    if env::var_os("DOGSC_TEST_XVFB").is_none() {
        let tmp = tempfile::tempdir()?;
        let status = Command::new("xvfb-run")
            .args(["-a", "-s", "-screen 0 640x480x24 -nolisten tcp"])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .arg("--exact")
            .arg(thread::current().name().unwrap())
            .arg("--nocapture")
            .env("DOGSC_TEST_XVFB", "1")
            .env("XDG_SESSION_TYPE", "x11")
            .env("XDG_RUNTIME_DIR", tmp.path())
            .env("PULSE_RUNTIME_PATH", tmp.path().join("pulse"))
            .env("PULSE_STATE_PATH", tmp.path().join("state"))
            .env(
                "PULSE_SERVER",
                format!("unix:{}/socket", tmp.path().display()),
            )
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .status()?;
        assert!(status.success(), "Xvfb capture test failed");
        return Ok(());
    }
    assert_eq!(desktop()?, (0, 0, 640, 480));
    assert_eq!(monitors()?[0].1, desktop()?);
    let (conn, root) = display()?;
    let id = conn.generate_id()?;
    conn.create_window(
        0,
        id,
        root,
        10,
        20,
        320,
        240,
        0,
        xproto::WindowClass::INPUT_OUTPUT,
        0,
        &xproto::CreateWindowAux::new().background_pixel(0xffffff),
    )?
    .check()?;
    conn.change_property(
        xproto::PropMode::REPLACE,
        id,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        8,
        4,
        b"Test",
    )?
    .check()?;
    conn.map_window(id)?.check()?;
    assert_eq!(windows()?[0].1, (10, 20, 320, 240));
    assert!(validate(&Capture {
        rect: Some((1, 1, u32::MAX, 2)),
        ..Capture::default()
    })
    .is_err());

    let package_dir = package();
    let settings = Capture {
        rect: Some((10, 20, 320, 240)),
        cursor: false,
        ..Capture::default()
    };
    let mut rec = Recorder::start(settings, package_dir.path())?;
    thread::sleep(Duration::from_millis(350));
    for (x, y, button) in [
        (170, 140, 1),
        (10, 20, 3),
        (9, 20, 1),
        (330, 200, 1),
        (200, 200, 4),
    ] {
        conn.xtest_fake_input(xproto::MOTION_NOTIFY_EVENT, 0, 0, root, x, y, 0)?
            .check()?;
        for evt in [xproto::BUTTON_PRESS_EVENT, xproto::BUTTON_RELEASE_EVENT] {
            conn.xtest_fake_input(evt, button, 0, root, 0, 0, 0)?
                .check()?;
        }
    }
    check_hotkeys(&conn, root)?;
    thread::sleep(Duration::from_millis(500));
    assert!(rec.running());
    rec.stop()?;
    assert!(!rec.running());
    rec.stop()?;
    assert_eq!(rec.clicks.len(), 2);
    assert_eq!((rec.clicks[0].1, rec.clicks[0].2), (0.5, 0.5));
    assert_eq!((rec.clicks[1].1, rec.clicks[1].2), (0.0, 0.0));
    let events = fs::read_to_string(package_dir.path().join("events/pointer.jsonl"))?;
    assert_eq!(events.lines().count(), 2);
    assert!(events.contains("leftClick") && events.contains("rightClick"));
    let media = streams(&package_dir.path().join("media/screen-0001.mov"));
    assert_eq!(media[0]["codec_name"], "h264");
    assert_eq!(media[0]["width"], 320);
    assert_eq!(media[0]["height"], 240);

    let dir = package();
    let settings = Capture {
        fps: 60,
        cursor: false,
        clicks: false,
        ..Capture::default()
    };
    let mut rec = Recorder::start(settings, dir.path())?;
    thread::sleep(Duration::from_millis(750));
    rec.stop()?;
    assert!(!dir.path().join("events/pointer.jsonl").exists());
    let media = streams(&dir.path().join("media/screen-0001.mov"));
    assert_eq!(media[0]["width"], 640);
    assert_eq!(media[0]["r_frame_rate"], "60/1");

    check_movement_only(&conn, root)?;
    check_window(&conn, root, id)?;
    check_session(&conn, root)?;
    check_audio()
}

fn check_movement_only(conn: &RustConnection, root: u32) -> Fallible<()> {
    let dir = package();
    let settings = Capture {
        rect: Some((10, 20, 320, 240)),
        cursor: true,
        clicks: false,
        ..Capture::default()
    };
    let mut rec = Recorder::start(settings, dir.path())?;
    for (x, y) in [(170, 140), (90, 80), (400, 200)] {
        conn.xtest_fake_input(xproto::MOTION_NOTIFY_EVENT, 0, 0, root, x, y, 0)?
            .check()?;
        for button in [1, 3] {
            for event in [xproto::BUTTON_PRESS_EVENT, xproto::BUTTON_RELEASE_EVENT] {
                conn.xtest_fake_input(event, button, 0, root, 0, 0, 0)?
                    .check()?;
            }
        }
        thread::sleep(Duration::from_millis(160));
    }
    rec.stop()?;
    assert!(rec.clicks.is_empty());
    let path = dir.path().join("events/pointer.jsonl");
    let events = fs::read_to_string(&path)?;
    assert!(!events.contains("Click") && events.contains("system.hidden"));
    let samples = crate::cursor::read(&path)?;
    assert!(samples.iter().any(|s| (s.x, s.y) == (0.5, 0.5)));
    assert!(samples.iter().all(|s| !s.click));
    assert_eq!(samples.last().map(|s| (s.x, s.y)), Some((0.25, 0.25)));
    Ok(())
}

fn check_hotkeys(conn: &RustConnection, root: u32) -> Fallible<()> {
    let mut keys = Hotkeys::new()?;
    assert!(Hotkeys::new().is_err());
    // Standard Xvfb keycodes: left Ctrl, left Alt, M and S.
    for code in [58, 39] {
        for (event, combo) in [
            (xproto::KEY_PRESS_EVENT, [37, 64, code]),
            (xproto::KEY_RELEASE_EVENT, [code, 64, 37]),
        ] {
            for key in combo {
                conn.xtest_fake_input(event, key, 0, root, 0, 0, 0)?
                    .check()?;
            }
        }
    }
    assert_eq!(keys.poll(), [Hotkey::Mark, Hotkey::Stop]);
    drop(keys);
    let _again = Hotkeys::new()?;
    Ok(())
}

fn check_audio() -> Fallible<()> {
    let socket = env::var("PULSE_SERVER")?;
    let mut daemon = Command::new("pulseaudio")
        .args([
            "--daemonize=no",
            "--log-level=error",
            "--use-pid-file=no",
            "--exit-idle-time=-1",
            "-n",
            "-L",
            &format!(
                "module-native-protocol-unix socket={} auth-anonymous=1",
                &socket[5..]
            ),
            "-L",
            "module-null-sink sink_name=test",
            "-L",
            "module-sine sink=test frequency=664",
            "-L",
            "module-remap-source source_name=demo master=test.monitor",
        ])
        .spawn()?;
    let result = record_virtual_audio();
    let _ = daemon.kill();
    daemon.wait()?;
    result
}

fn record_virtual_audio() -> Fallible<()> {
    for _ in 0..50 {
        if !audio_sources().0.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(
        audio_sources(),
        (vec!["demo".to_owned()], vec!["test.monitor".to_owned()])
    );
    let dir = package();
    let settings = Capture {
        rect: Some((10, 20, 319, 239)),
        clicks: false,
        system: Some("default".to_owned()),
        mic: Some("default".to_owned()),
        ..Capture::default()
    };
    let mut rec = Recorder::start(settings, dir.path())?;
    // Each dormant PulseAudio null device can take 2 seconds to initialize.
    thread::sleep(Duration::from_millis(5400));
    let live = rec.health();
    assert!(
        live.written_frames > 0 && live.warning.is_none(),
        "{live:?}"
    );
    assert!(
        live.microphone_level > 0.1 && !live.microphone_interrupted,
        "{live:?}"
    );
    rec.stop()?;
    let log = fs::read_to_string(dir.path().join("recovery/ffmpeg.log"))?;
    assert!(!log.contains("RMS_level") && !log.contains("progress="));
    let media = streams(&dir.path().join("media/screen-0001.mov"));
    let mic = streams(&dir.path().join("media/microphone.m4a"));
    assert_eq!(media[0]["width"], 320);
    assert_eq!(media[0]["height"], 240);
    assert_eq!(media[1]["codec_name"], "aac");
    assert_eq!(mic[0]["codec_name"], "aac");
    for stream in media.iter().chain(&mic) {
        let duration: f64 = stream["duration"].as_str().unwrap().parse()?;
        assert!((duration - rec.elapsed()).abs() < 0.35, "{duration}");
    }
    Ok(())
}

fn check_session(conn: &RustConnection, root: u32) -> Fallible<()> {
    use crate::{manifest, project::Project, session::Session};

    let folder = tempfile::tempdir()?;
    let project_dir = manifest::create_package(folder.path(), Some("暂停测试"))?;
    let mut session = Session::start(Capture::default(), &project_dir, "整块屏幕")?
        .with_desktop_style()
        .show_pointer(false);
    for take in 1..=2 {
        assert!(session.running() && !session.paused());
        thread::sleep(Duration::from_millis(350));
        if take == 2 {
            assert!(session.mark_named("  第二段开头  "));
            assert!(!session.mark_named("重复按下"));
        } else {
            session.mark();
        }
        for evt in [xproto::BUTTON_PRESS_EVENT, xproto::BUTTON_RELEASE_EVENT] {
            conn.xtest_fake_input(evt, 1, 0, root, 0, 0, 0)?.check()?;
        }
        thread::sleep(Duration::from_millis(350));
        session.toggle_pause()?;
        assert!(session.running() && session.paused());
        let frozen = session.elapsed();
        thread::sleep(Duration::from_millis(120));
        session.mark(); // ignored while paused
        assert_eq!(session.marks(), take);
        assert_eq!(frozen, session.elapsed());
        let on_disk = Project::load(&project_dir)?;
        assert_eq!(on_disk.cursor.asset_id, "system.hidden");
        assert_eq!(
            on_disk.cursor.hidden_style.as_deref(),
            Some("system.automatic")
        );
        assert!(
            !on_disk.sources[0].pointer.is_empty(),
            "hiding the pointer preserves its editable track"
        );
        assert_eq!(on_disk.sources.len(), take);
        assert_eq!(on_disk.zooms.len(), take);
        assert_eq!(on_disk.duration(), frozen);
        if take == 1 {
            session.toggle_pause()?;
        }
    }
    let project = session.stop()?;
    assert_eq!(project.segments.len(), 2);
    assert_eq!(project.segments[1].source, 1);
    assert_eq!(project.markers[0].name, "标记 1");
    assert_eq!(project.markers[1].name, "第二段开头");
    // Simulate an unfinished package without invoking any desktop devices.
    let backup = package();
    fs::copy(
        &project.sources[1].video,
        backup.path().join("media/screen-0001.mov"),
    )?;
    crate::recovery::save(
        backup.path(),
        "整块屏幕",
        &[0.1, 0.2],
        &["".into(), "带名称标记".into()],
    )?;
    let recovered = crate::recovery::recover(backup.path())?;
    assert_eq!(recovered.markers[0].name, "标记 1");
    assert_eq!(recovered.markers[1].name, "带名称标记");
    let cut = project.sources[0].duration;
    assert!(project.markers[0].time < cut && project.markers[1].time > cut);
    assert!(project.zooms[0].end <= cut && project.zooms[1].start >= cut);
    Ok(())
}
fn check_window(conn: &RustConnection, root: u32, id: u32) -> Fallible<()> {
    let shape = |x, y, w, h| {
        xproto::ConfigureWindowAux::new()
            .x(x)
            .y(y)
            .width(w)
            .height(h)
    };
    let paint = |color: u32| -> Fallible<()> {
        conn.change_window_attributes(
            id,
            &xproto::ChangeWindowAttributesAux::new().background_pixel(color),
        )?
        .check()?;
        conn.clear_area(false, id, 0, 0, 0, 0)?.check()?;
        Ok(())
    };
    let click = |x, y| -> Fallible<()> {
        conn.xtest_fake_input(xproto::MOTION_NOTIFY_EVENT, 0, 0, root, x, y, 0)?
            .check()?;
        for evt in [xproto::BUTTON_PRESS_EVENT, xproto::BUTTON_RELEASE_EVENT] {
            conn.xtest_fake_input(evt, 1, 0, root, 0, 0, 0)?.check()?;
        }
        thread::sleep(Duration::from_millis(100));
        Ok(())
    };
    let settings = Capture {
        window: Some(id),
        cursor: true,
        ..Capture::default()
    };
    assert_eq!(window_id(&windows()?[0].0), Some(id));
    let dir = package();
    paint(0x00ff00)?;
    let mut rec = Recorder::start(settings, dir.path())?;
    thread::sleep(Duration::from_millis(400));
    let cover = conn.generate_id()?;
    conn.create_window(
        0,
        cover,
        root,
        0,
        0,
        640,
        480,
        0,
        xproto::WindowClass::INPUT_OUTPUT,
        0,
        &xproto::CreateWindowAux::new().background_pixel(0xff0000),
    )?
    .check()?;
    conn.map_window(cover)?.check()?;
    conn.configure_window(id, &shape(210, 120, 320, 240))?
        .check()?;
    // Even an entirely covered window must update independently.
    paint(0x0000ff)?;
    click(370, 240)?;
    thread::sleep(Duration::from_millis(350));
    conn.unmap_window(cover)?.check()?;
    click(370, 240)?;
    conn.configure_window(id, &shape(200, 100, 160, 60))?
        .check()?;
    paint(0x00ff00)?;
    click(280, 115)?;
    thread::sleep(Duration::from_millis(300));
    conn.unmap_window(id)?.check()?;
    thread::sleep(Duration::from_millis(120));
    conn.map_window(id)?.check()?;
    paint(0x0000ff)?;
    thread::sleep(Duration::from_millis(300));
    assert!(rec.running());
    rec.stop()?;
    assert_eq!(rec.clicks.len(), 2, "{:?}", rec.clicks);
    assert_eq!((rec.clicks[0].1, rec.clicks[0].2), (0.5, 0.5));
    assert_eq!((rec.clicks[1].1, rec.clicks[1].2), (0.5, 0.375));
    let events = fs::read_to_string(dir.path().join("events/pointer.jsonl"))?;
    assert!(events.contains("system.hidden"));
    assert!(!events.contains("keyboard"));
    let track = crate::cursor::read(&dir.path().join("events/pointer.jsonl"))?;
    assert!(track.iter().any(|s| !s.click && (s.x, s.y) == (0.5, 0.375)));
    assert!(track.windows(2).all(|s| s[0].time <= s[1].time));
    let video = dir.path().join("media/screen-0001.mov");
    let meta = streams(&video);
    assert_eq!(meta[0]["width"], 320);
    assert_eq!(meta[0]["height"], 240);
    let duration: f64 = meta[0]["duration"].as_str().unwrap().parse()?;
    assert!(
        (duration - rec.elapsed()).abs() < 0.28,
        "{duration} / {}",
        rec.elapsed()
    );
    let frames = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(video)
        .args(["-an", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()?;
    assert!(frames.status.success());
    let mut green = 0;
    let mut blue = 0;
    let mut letterbox = 0;
    for frame in frames.stdout.as_chunks::<{ 320 * 240 * 3 }>().0 {
        let midpoint = (120 * 320 + 160) * 3;
        let pixel = &frame[midpoint..midpoint + 3];
        assert!(pixel[0] < 30, "occluding window leaked: {pixel:?}");
        green += usize::from(pixel[1] > 210);
        blue += usize::from(pixel[2] > 210);
        letterbox += usize::from(frame[0..3].iter().all(|c| *c < 30));
    }
    assert!(
        green >= 5 && blue >= 5 && letterbox >= 5,
        "{green} green, {blue} blue, {letterbox} resized"
    );
    conn.destroy_window(cover)?.check()?;
    Ok(())
}

// Exercise the actual FFmpeg maps, filter ordering, H.264 and MOV output
// with a generated camera source. No /dev/video path is ever opened.
#[test]
fn camera_beauty_records_only_on_the_camera_stream() -> Fallible<()> {
    let encode = |camera_only: bool, enabled: bool| -> Fallible<(Vec<u8>, Option<Vec<u8>>)> {
        let dir = package();
        let media = dir.path().join("media");
        let config = Capture {
            camera: Some("generated-camera".into()),
            camera_only,
            camera_mirror: true,
            beauty: if enabled {
                crate::studio::Beauty {
                    smoothing: 0.75,
                    whitening: 1.,
                }
            } else {
                Default::default()
            },
            ..Default::default()
        };
        let (production, files) = command(
            &config,
            &media,
            (!camera_only).then_some((0, 0, 160, 90)),
            0.,
        )?;
        let mut cmd = Command::new(production.get_program());
        // Retain output arguments exactly, replacing only the input section.
        let args: Vec<_> = production.get_args().collect();
        let first = args
            .iter()
            .position(|x| *x == "-thread_queue_size")
            .unwrap();
        let last = args.iter().position(|x| *x == "-map").unwrap();
        cmd.args(&args[..first]);
        if !camera_only {
            cmd.args(["-f", "lavfi", "-i", "color=c=0xd69779:s=160x90:r=30:d=0.8"]);
        }
        cmd.args([
            "-f",
            "lavfi",
            "-i",
            "color=c=0xd69779:s=160x90:r=30:d=0.8,drawbox=x=0:y=0:w=74:h=90:color=blue:t=fill",
        ]);
        cmd.args(&args[last..]);
        let result = cmd.output()?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let frame = |i: usize| -> Fallible<Vec<u8>> {
            let path = &files[i].0;
            let meta = streams(path);
            assert_eq!(meta[0]["codec_name"], "h264");
            assert_eq!(meta[0]["width"], 160);
            let out = Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(path)
                .args(["-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
                .output()?;
            assert_eq!(out.stdout.len(), 160 * 90 * 3);
            Ok(out.stdout)
        };
        if camera_only {
            Ok((frame(0)?, None))
        } else {
            Ok((frame(1)?, Some(frame(0)?)))
        }
    };
    let (original, screen) = encode(false, false)?;
    let (filtered, other_screen) = encode(false, true)?;
    let (alone, _) = encode(true, true)?;
    assert!(
        screen == other_screen,
        "camera effects leaked into the screen stream"
    );
    assert!(alone == filtered, "camera and camera-only output disagree");
    let left = (45 * 160 + 40) * 3;
    let right = (45 * 160 + 120) * 3;
    assert!(
        original[left] > 150 && original[right + 2] > 220,
        "mirror was not applied"
    );
    assert!(filtered[left + 1] > original[left + 1] + 5);
    for c in right..right + 3 {
        assert!(filtered[c].abs_diff(original[c]) < 6);
    }
    Ok(())
}

#[test]
fn camera_preview_shares_the_encoder_input() -> Fallible<()> {
    for camera_only in [true, false] {
        let cfg = Capture {
            camera_only,
            camera: Some("synthetic".into()),
            window: (!camera_only).then_some(1),
            camera_mirror: true,
            beauty: crate::studio::Beauty {
                smoothing: 0.2,
                whitening: 0.1,
            },
            ..Default::default()
        };
        let mut command = Command::new("timeout");
        command.args([
            "6",
            "ffmpeg",
            "-v",
            "error",
            "-nostdin",
            "-copyts",
            "-n",
            "-filter_threads",
            "1",
        ]);
        if !camera_only {
            command.args([
                "-f",
                "rawvideo",
                "-video_size",
                "96x64",
                "-pixel_format",
                "bgr0",
                "-framerate",
                "12",
                "-i",
                "pipe:1",
            ]);
        }
        command.args([
            "-f",
            "lavfi",
            "-i",
            if camera_only {
                "color=red:size=192x108:rate=12:d=1,drawbox=x=0:y=0:w=96:h=108:color=blue:t=fill"
            } else {
                "color=red:size=192x144:rate=12:d=1,drawbox=x=0:y=0:w=96:h=144:color=blue:t=fill"
            },
            "-map",
            "0:v:0",
            "-f",
            "null",
            "-",
        ]);
        let frames = camera_preview::Frames::default();
        let (fd, writer) = frames.connect(&cfg, &mut command)?;
        let child = command.stdout(fd).stderr(Stdio::piped()).spawn()?;
        drop(command);
        let send = writer
            .map(|mut writer| thread::spawn(move || writer.write_all(&vec![0; 96 * 64 * 4 * 12])));
        let output = child.wait_with_output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if let Some(t) = send {
            t.join().unwrap()?;
        }
        let end = Instant::now() + Duration::from_secs(1);
        let frame = loop {
            if let Some(frame) = frames.take() {
                break frame;
            }
            assert!(Instant::now() < end, "missing BGRA camera frame");
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(frame.len(), 320 * 180 * 4);
        // Mirrored preview has red on the left and blue on the right.
        assert!(frame[80 * 4 + 2] > 200 && frame[240 * 4] > 200);
        assert_eq!(frame[3], if camera_only { 255 } else { 0 });
        assert_eq!(frame[40 * 4 + 3], 255);
    }
    Ok(())
}
