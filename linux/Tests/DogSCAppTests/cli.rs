//! Exercise the installed interface as a separate process, without a real
//! display server, microphones, cameras or an inherited desktop session.
use serde_json::{json, Value};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, xtest::ConnectionExt as _},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn cli(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = isolated(dir, env!("CARGO_BIN_EXE_dogsc"));
    cmd.args(args);
    cmd
}

fn isolated(dir: &Path, executable: &str) -> Command {
    // CI repeats these tests against both binaries from the installed package.
    let binary = match env::var_os("DOGSC_TEST_BIN_DIR") {
        Some(path) => {
            let path = PathBuf::from(path);
            assert!(path.is_absolute(), "DOGSC_TEST_BIN_DIR must be absolute");
            path.join(Path::new(executable).file_name().unwrap())
        }
        None => PathBuf::from(executable),
    };
    let mut cmd = Command::new(binary);
    cmd.current_dir(dir)
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_RUNTIME_DIR", dir)
        .env("PULSE_SERVER", format!("unix:{}/no-pulse", dir.display()))
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY");
    if env::var_os("DOGSC_CLI_XVFB").as_deref() == Some(dir.as_os_str()) {
        cmd.env("DISPLAY", env::var("DISPLAY").unwrap())
            .env("XDG_SESSION_TYPE", "x11");
    }
    cmd
}

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "status {}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn rejected(cmd: &mut Command) {
    let out = cmd.output().unwrap();
    assert!(!out.status.success(), "{cmd:?}");
    assert!(!out.stderr.is_empty(), "{cmd:?}");
    assert!(out.stdout.is_empty(), "{cmd:?}");
}

fn manifest(dir: &Path) -> Value {
    serde_json::from_slice(&fs::read(dir.join("project.json")).unwrap()).unwrap()
}

fn single_stream(path: &Path) -> Value {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-of", "json", "-show_streams"])
        .arg(path)
        .output()
        .unwrap();
    let doc: Value = serde_json::from_str(&success(out)).unwrap();
    assert_eq!(doc["streams"].as_array().unwrap().len(), 1);
    doc["streams"][0].clone()
}

#[test]
fn invalid_options_and_missing_inputs_exit_with_errors() -> TestResult {
    let tmp = tempfile::tempdir()?;
    for args in [
        &["--region", "0,0,320,240", "--monitor", "X11"][..],
        &["--region", "0,0,1,20"],
        &["--region", "a,b,c,d"],
        &["--camera-only"],
        &["--hide-dock", "--window", "1"],
        &["--hide-desktop", "--camera-only", "--camera", "/dev/video0"],
        &["--mirror"],
        &["--seconds", "NaN"],
        &["--seconds", "0"],
        &["--name", "../escape"],
        &["--fps", "121"],
        &["--fps", "0"],
    ] {
        rejected(cli(tmp.path(), &["record", "--folder", "."]).args(args));
    }
    for args in [
        &["export", "unknown", "result.mp4", "--codec", "vp8"][..],
        &["recover", "unknown"],
        &["mcp", "unknown"],
        &["import", "missing.mp4", "--folder", "."],
    ] {
        rejected(&mut cli(tmp.path(), args));
    }
    assert!(!tmp.path().join("result.mp4").exists());
    assert!(!fs::read_dir(tmp.path())?
        .flatten()
        .any(|item| item.path().extension().is_some_and(|e| e == "dogscproject")));
    Ok(())
}

// Reap the recorder even if XTEST or a filesystem assertion fails mid-take.
struct Recording(Option<Child>);

impl Recording {
    fn finish(mut self) -> std::io::Result<Output> {
        self.0.take().unwrap().wait_with_output()
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn recording(dir: &Path, name: &str, args: &[&str]) -> Recording {
    let mut child = cli(dir, &["record", "--folder", ".", "--name", name])
        .args(["--fps", "30", "--seconds", "12", "--no-cursor"])
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Wait until FFmpeg has opened the MOV before injecting any input.
    let path = dir.join(format!("{name}.dogscproject/media/screen-0001.mov"));
    let deadline = Instant::now() + Duration::from_secs(8);
    while !path.exists() {
        if child.try_wait().unwrap().is_some() || Instant::now() >= deadline {
            let _ = child.kill();
            panic!("no capture: {:?}", child.wait_with_output().unwrap());
        }
        thread::sleep(Duration::from_millis(30));
    }
    Recording(Some(child))
}

#[test]
fn private_x11_record_mark_export_interrupt_and_recover() -> TestResult {
    // Re-enter only this test inside a fresh X server. Never inject input on
    // the developer's active DISPLAY, even under an outer xvfb-run from CI.
    let Some(tmp) = env::var_os("DOGSC_CLI_XVFB") else {
        let tmp = tempfile::tempdir()?;
        let status = Command::new("xvfb-run")
            .args(["-a", "-s", "-screen 0 640x480x24 -nolisten tcp"])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
            .env_remove("DISPLAY")
            .env("DOGSC_CLI_XVFB", tmp.path())
            .status()?;
        assert!(status.success());
        return Ok(());
    };
    let dir = Path::new(&tmp);
    let (conn, index) = x11rb::connect(None)?;
    let screen = &conn.setup().roots[index];
    assert_eq!(
        (screen.width_in_pixels, screen.height_in_pixels),
        (640, 480)
    );
    let root = screen.root;
    let id = conn.generate_id()?;
    conn.create_window(
        0,
        id,
        root,
        12,
        20,
        320,
        240,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().background_pixel(0xffffff),
    )?
    .check()?;
    conn.change_property(
        PropMode::REPLACE,
        id,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        8,
        4,
        b"Demo",
    )?
    .check()?;
    conn.map_window(id)?.check()?;
    let window = format!("0x{id:x}");
    let list = success(cli(dir, &["list"]).output()?);
    assert!(list
        .lines()
        .any(|l| l.starts_with("12,20,320,240\tDemo") && l.contains(&window)));
    rejected(&mut cli(
        dir,
        &[
            "record",
            "--region",
            "600,400,320,240",
            "--folder",
            ".",
            "--seconds",
            "1",
        ],
    ));

    let child = recording(dir, "录屏 A", &["--window", &window]);
    thread::sleep(Duration::from_millis(400));
    conn.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, 0, root, 172, 140, 0)?
        .check()?;
    for event in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
        conn.xtest_fake_input(event, 1, 0, root, 0, 0, 0)?.check()?;
    }
    // The default Xvfb keyboard uses keycodes 37, 64, 58 and 39 for
    // left Control, left Alt, M (mark) and S (stop).
    let hotkey = |code| -> TestResult {
        for (event, keys) in [
            (KEY_PRESS_EVENT, [37, 64, code]),
            (KEY_RELEASE_EVENT, [code, 64, 37]),
        ] {
            for key in keys {
                conn.xtest_fake_input(event, key, 0, root, 0, 0, 0)?
                    .check()?;
            }
        }
        Ok(())
    };
    hotkey(58)?;
    thread::sleep(Duration::from_millis(150));
    // Black out the entire desktop after moving the white test window.
    // A fixed rectangle or a desktop fallback would leak the occluder.
    conn.configure_window(id, &ConfigureWindowAux::new().x(152).y(48))?
        .check()?;
    conn.clear_area(false, id, 0, 0, 0, 0)?.check()?;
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
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().background_pixel(0),
    )?
    .check()?;
    conn.map_window(cover)?.check()?;
    thread::sleep(Duration::from_millis(650));
    hotkey(39)?;
    let project = PathBuf::from(success(child.finish()?));
    assert_eq!(project, dir.join("录屏 A.dogscproject"));
    let data = manifest(&project);
    assert_eq!(data["capture"]["source"], "单个窗口");
    assert_eq!(data["recordingMarkers"].as_array().unwrap().len(), 1);
    assert!(data["recordingMarkers"][0]["sourceTime"].as_f64().unwrap() > 0.);
    let zoom = &data["timeline"]["zoomClips"][0];
    assert_eq!(zoom["focus"], json!({"x":0.5,"y":0.5}));
    assert_eq!(zoom["origin"], "automatic");
    let src = single_stream(&project.join("media/screen-0001.mov"));
    assert_eq!(
        (src["width"].as_u64(), src["height"].as_u64()),
        (Some(320), Some(240))
    );
    let duration = src["duration"].as_str().unwrap().parse::<f64>()?;
    assert!(
        (0.8..10.).contains(&duration),
        "stop hotkey duration {duration}"
    );

    let out = dir.join("成片 A.mp4");
    let mut export = cli(dir, &["export"]);
    export
        .arg(&project)
        .arg(&out)
        .args(["--height", "180", "--fps", "24", "--crf", "20"]);
    assert_eq!(success(export.output()?), out.to_string_lossy());
    let stream = single_stream(&out);
    assert_eq!(stream["codec_name"], "h264");
    assert_eq!(stream["height"], 180);
    assert_eq!(stream["r_frame_rate"], "24/1");
    assert!((stream["duration"].as_str().unwrap().parse::<f64>()? - duration).abs() < 0.1);
    // Decode the whole result and verify that the requested white test
    // window, rather than the black Xvfb root, reached the final file.
    let frames = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(&out)
        .args([
            "-vf",
            "scale=1:1",
            "-pix_fmt",
            "gray",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()?;
    assert!(frames.status.success(), "{frames:?}");
    assert!(
        frames.stdout.len() > 10 && frames.stdout.iter().all(|v| *v > 235),
        "window luminance by frame: {:?}",
        frames.stdout
    );
    let saved = fs::read(&out)?;
    rejected(&mut export);
    assert_eq!(fs::read(&out)?, saved);
    rejected(
        cli(dir, &["export"])
            .arg(&project)
            .args(["silent.m4a", "--codec", "aac"]),
    );
    assert!(!dir.join("silent.m4a").exists());
    assert_eq!(manifest(&project), data);

    let region = ["--region", "12,20,320,240", "--no-clicks"];
    let graceful = recording(dir, "stop", &region);
    thread::sleep(Duration::from_millis(500));
    let status = Command::new("sh")
        .args([
            "-c",
            "kill -TERM \"$1\"",
            "test",
            &graceful.0.as_ref().unwrap().id().to_string(),
        ])
        .status()?;
    assert!(status.success());
    let project = PathBuf::from(success(graceful.finish()?));
    assert_eq!(manifest(&project)["capture"]["source"], "自选区域");
    assert!(!project.join("events/pointer.jsonl").exists());

    let mut abrupt = recording(dir, "crash", &region);
    let project = dir.join("crash.dogscproject");
    let mut recover = cli(dir, &["recover"]);
    recover.arg(&project);
    thread::sleep(Duration::from_millis(300));
    hotkey(58)?;
    thread::sleep(Duration::from_millis(2200)); // one complete 2 s MOV fragment
    rejected(&mut recover); // The capture still owns its package lock.
    abrupt.0.as_mut().unwrap().kill()?;
    assert!(!abrupt.finish()?.status.success());
    assert!(!project.join("project.json").exists());
    let source = project.join("media/screen-0001.mov");
    // The orphaned FFmpeg process receives SIGTERM via setpriv --pdeathsig.
    let deadline = Instant::now() + Duration::from_secs(5);
    while fs::metadata(&source)?.len() == 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(success(recover.output()?), project.to_string_lossy());
    let recovered = manifest(&project);
    assert_eq!(recovered["capture"]["source"], "自选区域");
    assert_eq!(recovered["recordingMarkers"].as_array().unwrap().len(), 1);
    assert_eq!(
        recovered["media"]["screen"]["relativePath"],
        "media/screen-0001.mov"
    );
    assert!(
        recovered["timeline"]["sourceSequence"]["segments"][0]["sourceDuration"]
            .as_f64()
            .unwrap()
            > 1.
    );
    rejected(&mut recover);
    assert_eq!(manifest(&project), recovered);
    Ok(())
}

#[test]
fn import_mcp_stdio_edit_undo_and_reopen() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let source = dir.join("素材 A.mp4");
    success(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=160x96:r=30:d=2",
                "-c:v",
                "libx264",
                "-threads",
                "2",
            ])
            .arg(&source)
            .output()?,
    );
    let mut import = cli(dir, &["import"]);
    import.arg(&source).args(["--folder", "."]);
    let project = PathBuf::from(success(import.output()?));
    assert_ne!(PathBuf::from(success(import.output()?)), project);
    fs::remove_file(source)?;
    let call = |id, name: &str, args| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}});
    let exchange = |mut mcp: Command, messages: &[Value]| -> Vec<Value> {
        let mut child = mcp
            .arg(&project)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "invalid-json").unwrap();
        for message in messages {
            writeln!(stdin, "{message}").unwrap();
        }
        drop(stdin);
        let out = success(child.wait_with_output().unwrap());
        let replies: Vec<Value> = out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies[0]["error"]["code"], -32700);
        let ids = messages.iter().filter_map(|m| m.get("id"));
        assert!(ids.eq(replies.iter().skip(1).map(|r| &r["id"])));
        replies
    };
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}});
    let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
    let replies = exchange(
        cli(dir, &["mcp"]),
        &[
            init.clone(),
            ready.clone(),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            call(3, "marker_add", json!({"start":0.8,"name":"重说"})),
            call(4, "marker_add", json!({"start":0.4,"revision":"stale"})),
            call(
                5,
                "subtitles_set",
                json!({"cues":[{"start":0.1,"end":0.9,"text":"中文","secondary":"English"}]}),
            ),
            call(
                6,
                "timeline_cut",
                json!({"ranges":[{"start":1.0,"end":1.5}]}),
            ),
            call(7, "timeline_undo", json!({})),
            json!({"jsonrpc":"2.0","id":8,"method":"unknown"}),
        ],
    );
    let content = |reply: &Value| -> Value {
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    assert_eq!(replies[1]["result"]["protocolVersion"], "2024-11-05");
    assert!(replies[2]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["name"] == "timeline_get"));
    assert_eq!(content(&replies[3])["ok"], true);
    assert_eq!(replies[4]["result"]["isError"], true);
    assert_eq!(content(&replies[5])["ok"], true);
    assert_eq!(content(&replies[6])["outputDuration"], 1.5);
    assert_eq!(content(&replies[7])["outputDuration"], 2.);
    assert_eq!(replies[8]["error"]["code"], -32601);
    let reopened = exchange(
        isolated(dir, env!("CARGO_BIN_EXE_dogsc-mcp")),
        &[
            init,
            ready,
            call(2, "timeline_get", json!({})),
            call(3, "subtitles_get", json!({})),
        ],
    );
    let timeline = content(&reopened[2]);
    assert_eq!(timeline["markers"].as_array().unwrap().len(), 1);
    assert_eq!(timeline["markers"][0]["name"], "重说");
    assert_eq!(timeline["outputDuration"], 2.);
    assert_eq!(content(&reopened[3])[0]["text"], "中文\nEnglish");
    Ok(())
}

#[test]
fn export_synthetic_schema28_scene_and_audio_without_modifying_source() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let project = dir.join("原版样例.dogscproject");
    fs::create_dir_all(project.join("media"))?;
    // Build synthetic media and a compact Swift-style document directly.
    // No Rust project writer is involved in the compatibility check.
    success(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=white:s=320x240:r=30:d=2",
            ])
            .args([
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=2",
            ])
            .args(["-c:v", "libx264", "-threads", "2", "-c:a", "aac"])
            .arg(project.join("media/screen-0001.mov"))
            .output()?,
    );
    let mut data = json!({
        "version":28, "title":"方画布", "createdAt":"2026-01-01T00:00:00Z",
        "media":{"screen":{"relativePath":"media/screen-0001.mov"}},
        "canvas":{"aspectRatio":"1:1","padding":0,"cornerRadius":0,"shadowStrength":0},
        "capture":{"source":"整块屏幕","captureFrameRate":30,"recordsSystemAudio":true},
        "exportSettings":{"frameRate":30, "videoCodec":"h264"},
        "timeline":{"sourceSequence":{"kind":"fullRecording"},"mosaicClips":[{
            "id":"45D394AB-2BA9-46EB-B9E9-D21CA9504906",
            "timing":{"startTime":0.,"duration":0.8},
            "sourceRect":{"x":0.,"y":0.,"width":0.5,"height":1.},
            "style":"spotlight","spotlightDimming":0.62,"transitionStyle":"none"
        }]}
    });
    let path = project.join("project.json");
    fs::write(&path, data.to_string())?;
    let mut export = cli(dir, &["export"]);
    export
        .arg(&project)
        .args(["square.mp4", "--height", "240", "--fps", "30"]);
    success(export.output()?);
    let decoded = Command::new("ffmpeg")
        .current_dir(dir)
        .args([
            "-v",
            "error",
            "-xerror",
            "-i",
            "square.mp4",
            "-an",
            "-vf",
            "crop=iw:ih/2:0:ih/4,scale=2:1",
            "-pix_fmt",
            "gray",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()?;
    assert!(decoded.status.success(), "{decoded:?}");
    let samples = decoded.stdout;
    assert_eq!(samples.len(), 60 * 2);
    // Sample half-frame luminance on each side, before and after the spotlight.
    assert!(samples[20] > 225 && samples[21] < 155, "{samples:?}");
    assert!(samples[80] > 225 && samples[81] > 225, "{samples:?}");
    let frame = success(
        Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height",
                "-of",
                "csv=p=0",
            ])
            .arg(dir.join("square.mp4"))
            .output()?,
    );
    assert_eq!(frame, "240,240");
    success(
        cli(dir, &["export"])
            .arg(&project)
            .args(["audio.m4a", "--codec", "aac"])
            .output()?,
    );
    let audio = single_stream(&dir.join("audio.m4a"));
    assert_eq!(audio["codec_name"], "aac");
    assert_eq!(audio["sample_rate"], "48000");
    assert_eq!(fs::read_to_string(&path)?, data.to_string());
    assert!(!project.join("linux.json").exists());

    // A partial export of a document containing unsupported tracks could
    // expose private pixels. Reject it before creating the destination.
    data["timeline"]["animationClips"] = json!([{"motionPath":"missing.html"}]);
    fs::write(&path, data.to_string())?;
    rejected(cli(dir, &["export"]).arg(&project).arg("unsafe.mp4"));
    assert!(!dir.join("unsafe.mp4").exists());
    assert_eq!(fs::read_to_string(path)?, data.to_string());
    Ok(())
}

#[test]
fn uhd_60fps_cli_roundtrip_decodes_all_frames() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    // 15 native UHD frames exercise both sides of the 60 fps path without
    // requiring a 4K display, sustained real-time encoding or physical input.
    success(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "smptebars=s=3840x2160:r=60:d=0.25",
                "-c:v",
                "libx264",
                "-threads",
                "2",
                "-preset",
                "ultrafast",
            ])
            .arg(dir.join("UHD.mov"))
            .output()?,
    );
    let root = success(cli(dir, &["import", "UHD.mov", "--folder", "."]).output()?);
    success(
        cli(
            dir,
            &[
                "export", &root, "UHD.mp4", "--height", "2160", "--fps", "60", "--codec", "h264",
                "--crf", "26",
            ],
        )
        .output()?,
    );
    let movie = dir.join("UHD.mp4");
    let meta = single_stream(&movie);
    assert_eq!(meta["codec_name"], "h264");
    assert_eq!(meta["width"], 3840);
    assert_eq!(meta["height"], 2160);
    assert_eq!(meta["avg_frame_rate"], "60/1");
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-threads", "2", "-i"])
        .arg(movie)
        .args([
            "-vf",
            "scale=2:1",
            "-pix_fmt",
            "gray",
            "-vsync",
            "0",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()?;
    assert!(decoded.status.success(), "{decoded:?}");
    assert_eq!(decoded.stdout.len(), 30);
    assert!(decoded
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .all(|pair| pair[0].saturating_sub(pair[1]) > 20));
    Ok(())
}
