use super::*;
use crate::{
    capture::{Capture, Recorder},
    project::Project,
    session::Session,
};
use serde_json::json;
use std::{
    env, fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

#[test]
fn encoding_limits_match_capture_dimensions() {
    let mut e = CaptureEncoding::default();
    assert_eq!(e.dimensions(5120, 2880), (4096, 2304));
    assert_eq!(e.dimensions(2880, 5120), (1296, 2304));
    assert_eq!(e.dimensions(1919, 1079), (1920, 1080));
    assert_eq!(e.dimensions(320, 180), (320, 180));
    for codec in [CaptureCodec::Hevc, CaptureCodec::ProRes422] {
        e.codec = codec;
        assert_eq!(e.dimensions(5120, 2880), (5120, 2880));
    }
    for codec in CaptureCodec::ALL {
        e.codec = codec;
        e.resolution = CaptureResolution::Uhd;
        assert_eq!(e.dimensions(5120, 2880), (3840, 2160));
        assert_eq!(
            e.dimensions(2880, 5120),
            if codec == CaptureCodec::H264 {
                (1296, 2304)
            } else {
                (2160, 3840)
            }
        );
        e.resolution = CaptureResolution::FullHd;
        assert_eq!(e.dimensions(2880, 5120), (1080, 1920));
        assert_eq!(e.dimensions(3440, 1440), (1920, 802));
        assert_eq!(e.dimensions(1600, 1600), (1080, 1080));
        assert_eq!(e.dimensions(320, 240), (320, 240));
        assert!(e.scale(Some((0, 0, 320, 240))).is_empty());
        assert!(e
            .scale(Some((0, 0, 2560, 1440)))
            .starts_with("scale=1920:1080:"));
    }
}

#[test]
fn swift_settings_and_old_projects_round_trip() {
    let settings = CaptureEncoding {
        codec: CaptureCodec::Hevc,
        resolution: CaptureResolution::Uhd,
        compact_window: true,
    };
    assert_eq!(
        serde_json::to_value(settings).unwrap(),
        json!({"captureCodec":"HEVC","captureResolutionLimit":"最高 4K","compactHEVCWindow":true})
    );
    assert_eq!(settings.with_manifest(&json!({})), settings);
    let full_hd = settings
        .with_manifest(&json!({"captureCodec":"ProRes 422","captureResolutionLimit":"最高 1080p"}));
    assert_eq!(
        full_hd,
        CaptureEncoding {
            codec: CaptureCodec::ProRes422,
            resolution: CaptureResolution::FullHd,
            compact_window: false
        }
    );
    assert_eq!(
        serde_json::from_value::<CaptureEncoding>(json!({})).unwrap(),
        CaptureEncoding::default()
    );
    let format =
        json!({"tags":{"comment":format!("{PREFIX}{}",serde_json::to_string(&settings).unwrap())}});
    assert_eq!(
        CaptureEncoding::from_probe(&json!({"codec_name":"hevc"}), &format),
        settings
    );
    // The media stream has priority over a stale copied container comment.
    assert_eq!(
        CaptureEncoding::from_probe(&json!({"codec_name":"h264"}), &format),
        CaptureEncoding {
            resolution: CaptureResolution::Uhd,
            ..Default::default()
        }
    );
    assert_eq!(
        CaptureEncoding::from_probe(
            &json!({"codec_name":"prores"}),
            &json!({"tags":{"comment":"other application"}})
        )
        .codec,
        CaptureCodec::ProRes422
    );
}

#[test]
fn compact_mode_only_compresses_hevc_window() {
    for codec in CaptureCodec::ALL {
        let encoding = CaptureEncoding {
            codec,
            compact_window: true,
            ..Default::default()
        };
        assert!(!encoding.for_target(false).compact_window);
        assert_eq!(
            encoding.for_target(true).compact_window,
            codec == CaptureCodec::Hevc
        );
        if codec == CaptureCodec::Hevc {
            for window in [false, true] {
                let mut cmd = Command::new("ffmpeg");
                codec.settings(
                    &mut cmd,
                    "libx265",
                    30,
                    encoding.for_target(window).compact_window,
                );
                let args: Vec<_> = cmd.get_args().collect();
                assert!(args
                    .windows(2)
                    .any(|a| a[0] == "-crf" && a[1] == if window { "25" } else { "18" }));
            }
        }
    }
}

type Test = Result<(), Box<dyn std::error::Error + Send + Sync>>;

#[test]
fn camera_filter_uses_negotiated_size_without_opening_a_device() -> Test {
    let encoding = CaptureEncoding {
        resolution: CaptureResolution::FullHd,
        ..Default::default()
    };
    for (w, h) in [(2048, 1152), (1152, 2048), (320, 240)] {
        let filter = format!("{}format=gray", encoding.scale(None));
        let out = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                &format!("color=size={w}x{h}:rate=1"),
            ])
            .args([
                "-vf",
                &filter,
                "-frames:v",
                "1",
                "-threads",
                "1",
                "-f",
                "yuv4mpegpipe",
                "pipe:1",
            ])
            .output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let (width, height) = encoding.dimensions(w, h);
        assert!(out
            .stdout
            .starts_with(format!("YUV4MPEG2 W{width} H{height} ").as_bytes()));
    }
    Ok(())
}

#[test]
fn no_silent_fallback_when_encoder_writes_no_video() -> Test {
    // Probe results are cached for a process. Give this test its own PATH
    // with a tool that reports success but does not produce a MOV fragment.
    if env::var_os("DOGSC_TEST_EMPTY_ENCODERS").is_none() {
        let tmp = tempfile::tempdir()?;
        std::os::unix::fs::symlink("/bin/true", tmp.path().join("ffmpeg"))?;
        std::os::unix::fs::symlink("/usr/bin/timeout", tmp.path().join("timeout"))?;
        let status = Command::new(env::current_exe()?)
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
            .env("PATH", tmp.path())
            .env("DOGSC_TEST_EMPTY_ENCODERS", "1")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .status()?;
        assert!(status.success());
    } else {
        for codec in CaptureCodec::ALL {
            assert!(codec.encoder().unwrap_err().contains(codec.label()));
        }
    }
    Ok(())
}

fn verify(root: &Path, encoding: CaptureEncoding, size: (u32, u32)) -> Test {
    let project = Project::load(root)?;
    let master = &project.sources[0];
    assert_eq!(master.encoding, encoding);
    assert_eq!((master.width, master.height), size);
    let manifest: Value = serde_json::from_slice(&fs::read(root.join("project.json"))?)?;
    for key in [
        "captureCodec",
        "captureResolutionLimit",
        "compactHEVCWindow",
    ] {
        assert_eq!(manifest["capture"][key], json!(encoding)[key]);
    }
    let output = Command::new("ffprobe")
        .args([
            "-loglevel",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(&master.video)
        .output()?;
    assert!(output.status.success());
    let meta: Value = serde_json::from_slice(&output.stdout)?;
    let v = &meta["streams"][0];
    let (name, tag, pixel) = match encoding.codec {
        CaptureCodec::H264 => ("h264", "avc1", "yuv420p"),
        CaptureCodec::Hevc => ("hevc", "hvc1", "yuv420p"),
        CaptureCodec::ProRes422 => ("prores", "apcn", "yuv422p10le"),
    };
    assert_eq!(v["codec_name"], name);
    assert_eq!(v["codec_tag_string"], tag);
    assert_eq!(v["pix_fmt"], pixel);
    if encoding.codec == CaptureCodec::ProRes422 {
        assert_eq!(v["profile"], "Standard");
    }
    let comment = meta["format"]["tags"]["comment"].as_str().unwrap();
    // Do not leak paths, device names, or other preferences to MOV readers.
    let fields: Value = serde_json::from_str(comment.strip_prefix(PREFIX).unwrap())?;
    assert_eq!(fields, json!(encoding));
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-xerror", "-threads", "2", "-i"])
        .arg(&master.video)
        .args(["-f", "null", "-"])
        .output()?;
    assert!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    Ok(())
}

fn compact_hevc_window(parent: &Path) -> Test {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ConnectionExt, CreateWindowAux, WindowClass},
    };
    let (conn, screen) = crate::capture::display()?;
    let target = conn.generate_id()?;
    conn.create_window(
        0,
        target,
        screen,
        32,
        24,
        319,
        239,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().background_pixel(0x2a5ee8),
    )?
    .check()?;
    conn.map_window(target)?.check()?;
    let encoding = CaptureEncoding {
        codec: CaptureCodec::Hevc,
        resolution: CaptureResolution::Native,
        compact_window: true,
    };
    let cfg = Capture {
        window: Some(target),
        encoding,
        fps: 24,
        cursor: false,
        clicks: false,
        ..Default::default()
    };
    let (root, mut rec) = Session::create(cfg, parent, Some("HEVC 窗口"), "单个窗口")?;
    thread::sleep(Duration::from_millis(650));
    rec.toggle_pause()?;
    rec.toggle_pause()?;
    thread::sleep(Duration::from_millis(650));
    rec.stop()?;
    let project = Project::load(&root)?;
    assert_eq!(project.sources.len(), 2);
    assert!(project
        .sources
        .iter()
        .all(|source| source.encoding == encoding));
    verify(&root, encoding, (320, 240))
}

#[test]
fn isolated_master_recording_and_recovery() -> Test {
    if env::var_os("DOGSC_TEST_CAPTURE_CODECS").is_none() {
        let tmp = tempfile::tempdir()?;
        let status = Command::new("xvfb-run")
            .args(["-a", "-s", "-screen 0 2080x1200x24 -nolisten tcp"])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
            .env("DOGSC_TEST_CAPTURE_CODECS", "1")
            .env("HOME", tmp.path())
            .env("XDG_RUNTIME_DIR", tmp.path())
            .env("XDG_SESSION_TYPE", "x11")
            .env_remove("WAYLAND_DISPLAY")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .env("PULSE_SERVER", "unix:/nonexistent")
            .status()?;
        assert!(status.success(), "private codec capture failed");
        return Ok(());
    }
    assert_eq!(crate::capture::desktop()?, (0, 0, 2080, 1200));
    let tmp = tempfile::tempdir()?;
    CaptureCodec::H264.encoder()?;
    let list = Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output()?;
    let advertised = String::from_utf8_lossy(&list.stdout);
    for codec in CaptureCodec::ALL {
        if !codec
            .candidates()
            .iter()
            .any(|encoder| advertised.split_whitespace().any(|v| v == *encoder))
        {
            assert!(codec.encoder().is_err());
            continue;
        }
        eprintln!("{} => {}", codec.label(), codec.encoder()?);
        let resolution = if codec == CaptureCodec::H264 {
            CaptureResolution::FullHd
        } else {
            CaptureResolution::Uhd
        };
        let encoding = CaptureEncoding {
            codec,
            resolution,
            compact_window: false,
        };
        let (w, h) = if codec == CaptureCodec::H264 {
            (2048, 1152)
        } else {
            (320, 240)
        };
        let cfg = Capture {
            rect: Some((10, 8, w, h)),
            fps: 12,
            cursor: false,
            clicks: false,
            encoding,
            ..Default::default()
        };
        let (root, mut rec) = Session::create(cfg, tmp.path(), Some(codec.label()), "自选区域")?;
        thread::sleep(Duration::from_millis(800));
        assert!(rec.running());
        let project = rec.stop()?;
        assert_eq!(project.sources[0].encoding, encoding);
        verify(&root, encoding, encoding.dimensions(w, h))?;
    }
    if CaptureCodec::Hevc.encoder().is_ok() {
        compact_hevc_window(tmp.path())?;
    }

    // Kill the encoder in the middle of a take, without running Session::stop.
    // Wait for at least one real fragment to reach disk, not just an empty moov.
    let root = crate::manifest::create_package(tmp.path(), Some("interrupted"))?;
    let encoding = CaptureEncoding {
        codec: if CaptureCodec::ProRes422.encoder().is_ok() {
            CaptureCodec::ProRes422
        } else {
            CaptureCodec::H264
        },
        resolution: CaptureResolution::FullHd,
        compact_window: false,
    };
    let cfg = Capture {
        rect: Some((20, 18, 320, 240)),
        fps: 12,
        cursor: false,
        clicks: false,
        encoding,
        ..Default::default()
    };
    let mut rec = Recorder::start(cfg, &root)?;
    crate::recovery::save(&root, "自选区域", &[0.1], &["留存".to_owned()])?;
    let until = Instant::now() + Duration::from_secs(9);
    let path = root.join("media/screen-0001.mov");
    while !fs::read(&path).is_ok_and(|buf| buf.windows(4).any(|w| w == b"mdat")) {
        assert!(
            rec.running() && Instant::now() < until,
            "no fragment produced"
        );
        thread::sleep(Duration::from_millis(100));
    }
    thread::sleep(Duration::from_millis(350));
    rec.child.kill()?;
    rec.child.wait()?;
    drop(rec);
    let project = crate::recovery::recover(&root)?;
    assert_eq!(project.markers[0].name, "留存");
    assert_eq!(project.sources[0].encoding, encoding);
    verify(&root, encoding, (320, 240))?;
    Ok(())
}
