use super::*;
use std::process::Command;

fn wait(state: &mut ExportState) -> String {
    let started = Instant::now();
    loop {
        if let Some(result) = state.poll() {
            return result;
        }
        assert!(state.fraction < 1.);
        assert!(started.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(12));
    }
}

#[::core::prelude::v1::test]
fn gpui_delivery_checks_files_snapshots_cancellation_and_background() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let input = root.join("input.mov");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=30",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=channel_layout=stereo:sample_rate=48000",
            "-c:a",
            "aac",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-t",
            "2",
            "-preset",
            "ultrafast"
        ])
        .arg(&input)
        .status()
        .unwrap()
        .success());
    let mut p = Project::new(root.to_owned(), crate::project::probe(&input).unwrap());
    p.title = "导出测试".into();
    p.split(1.).unwrap();
    let mut state = ExportState {
        dir: root.to_owned(),
        ..Default::default()
    };
    state.show(p.clone(), None, 0.);
    assert!(state.visible && state.mix);
    state.name = "../no".into();
    state.start();
    assert!(state.job.is_none());
    state.name = "taken".into();
    fs::write(root.join("taken.mp4"), b"keep").unwrap();
    state.start();
    assert!(state.job.is_none());
    assert_eq!(fs::read(root.join("taken.mp4")).unwrap(), b"keep");
    state.name = "cancel".into();
    state.start();
    state
        .job
        .as_ref()
        .unwrap()
        .stop
        .store(true, Ordering::Relaxed);
    assert!(wait(&mut state).contains("取消"));
    assert!(!root.join("cancel.mp4").exists());
    p.rebuild(vec![(1, p.segments[1].clone())]);
    state.show(p.clone(), Some(1), 1.);
    let target = state.destination().unwrap();
    state.start();
    state.dismiss();
    assert!(!state.visible && state.job.is_some());
    let result = wait(&mut state);
    assert!(result.contains("导出完成"), "{result}");
    assert_eq!(state.finished.as_ref(), Some(&target));
    assert_eq!(state.fraction, 1.);
    let exported = crate::project::probe(&target).unwrap();
    assert!(exported.has_audio && (exported.duration - 1.).abs() < 0.1);
    state.show(p.clone(), None, 0.);
    assert!(state.visible && state.finished.is_some() && state.selected == Some(1));
    state.dismiss();
    state.options.codec = "aac".into();
    state.show(p, None, 0.);
    state.start();
    let result = wait(&mut state);
    assert!(result.contains("导出完成"), "{result}");
    let info = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "csv=p=0",
        ])
        .arg(state.finished.as_ref().unwrap())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(info.stdout).unwrap().trim(), "audio");
}

#[::core::prelude::v1::test]
fn gpui_delivery_frame_keeps_bgra_and_limits_upload_size() {
    let src = cairo::ImageSurface::create(cairo::Format::Rgb24, 1600, 900).unwrap();
    let cr = cairo::Context::new(&src).unwrap();
    cr.set_source_rgb(1., 0., 0.);
    cr.paint().unwrap();
    let frame = preview_image(src).unwrap();
    let raw = frame.as_bytes(0).unwrap();
    assert!(raw.len() <= 788 * 444 * 4);
    assert_eq!(&raw[0..4], &[0, 0, 255, 255]);
}

#[::core::prelude::v1::test]
fn gpui_delivery_sheet_keeps_controls_reachable_at_each_scale() {
    for (width, height) in [
        (850., 555.),
        (1024., 600.),
        (1280., 720.),
        (1920., 1080.),
        (3840., 2160.),
    ] {
        for scale in [0.7, 1., 1.25, 1.5, 1.75, 2.] {
            let sheet = SheetLayout::new(width / scale, height / scale);
            assert!(sheet.width * scale <= width);
            assert!(sheet.height * scale <= height);
            assert!(sheet.body() >= 120.);
            assert!((300. ..=394.).contains(&sheet.preview));
            if sheet.stacked {
                assert!(sheet.scrollable());
                assert_eq!(sheet.preview + 44., sheet.width);
            } else {
                assert_eq!(sheet.preview + 366., sheet.width);
            }
            if !sheet.scrollable() {
                assert!(sheet.body() >= SheetLayout::OPTIONS + 2. * sheet.padding());
            }
        }
    }
    // On the minimum supported desktop the full options column is visible.
    let minimum = SheetLayout::new(850., 555.);
    assert!(!minimum.stacked && !minimum.scrollable());
    let original = SheetLayout::new(1170., 765.);
    assert_eq!((original.width, original.height), (760., 562.));
    assert_eq!((original.preview, original.padding()), (394., 16.));
}

#[::core::prelude::v1::test]
fn gpui_delivery_uses_measured_bounds_for_both_hover_and_scrubbing() {
    for scale in [0.7, 1., 1.25, 1.5, 2.] {
        for width in [276., 357., 394.] {
            let left = px(42.5 * scale);
            let width = px(width * scale);
            let bounds = Bounds::new(point(left, px(-50.)), size(width, px(16.)));
            assert_eq!(pointer_fraction(bounds, left - px(1.)), 0.);
            assert_eq!(pointer_fraction(bounds, left + width + px(1.)), 1.);
            let quarter = pointer_fraction(bounds, left + width * 0.25);
            assert!((quarter - 0.25).abs() < 1e-6);
        }
    }
}

#[::core::prelude::v1::test]
fn gpui_delivery_window_close_reaps_running_ffmpeg_and_removes_partial_export() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let input = root.join("input.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=12",
            "-t",
            "10",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-preset",
            "ultrafast",
        ])
        .arg(&input)
        .status()
        .unwrap()
        .success());
    let p = Project::new(root.clone(), crate::project::probe(&input).unwrap());
    let mut state = ExportState {
        dir: root.clone(),
        ..Default::default()
    };
    state.show(p, None, 0.);
    state.name = "interrupted".into();
    state.options.height = 1080;
    state.options.fps = 60;
    let output = state.destination().unwrap();
    state.start();
    state.dismiss();

    // Scope inspection to our own direct children and the unique workspace.
    // Other cargo tests can have independent FFmpeg processes running.
    let started = Instant::now();
    let (child, workspace) = loop {
        let encoder = fs::read_dir("/proc/self/task")
            .unwrap()
            .flatten()
            .filter_map(|task| fs::read_to_string(task.path().join("children")).ok())
            .find_map(|children| {
                children.split_whitespace().find_map(|pid| {
                    let child = PathBuf::from("/proc").join(pid);
                    let cwd = fs::read_link(child.join("cwd")).ok()?;
                    (cwd.parent() == Some(&root)
                        && cwd.file_name()?.to_str()?.starts_with(".dogsc-")
                        && fs::read_to_string(child.join("comm")).ok()?.trim() == "ffmpeg")
                        .then_some((child, cwd))
                })
            });
        if let Some(encoder) = encoder {
            break encoder;
        }
        assert!(state.job.is_some(), "{}", state.error);
        assert_eq!(state.poll(), None);
        assert!(started.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(5));
    };
    // Closing the editor must synchronously cancel even a hidden job.
    drop(state);
    assert!(!child.exists(), "FFmpeg still running or not reaped");
    assert!(!workspace.exists());
    assert!(!output.exists());
}
