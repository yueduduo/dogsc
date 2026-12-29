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

#[::core::prelude::v1::test]
fn gpui_delivery_presets_use_native_pixels_and_respect_portrait_and_custom_ratios() {
    let root = tempfile::tempdir().unwrap();
    let mut p = Project::new(
        root.path().into(),
        crate::project::Source {
            width: 5120,
            height: 2880,
            fps: 30.,
            duration: 1.,
            ..Default::default()
        },
    );
    p.padding = 100;
    let mut opts = VideoSettings::default().options();
    assert_eq!(opts.fps, 60);
    assert_eq!(dimensions(&p, &opts), (4096, 2304));
    opts.codec = "hevc".into();
    assert_eq!(dimensions(&p, &opts), (5120, 2880));
    p.scene.crop = [0.25, 0., 0.5, 1.];
    assert_eq!(dimensions(&p, &opts), (2560, 2880));
    opts.height = 1080;
    assert_eq!(dimensions(&p, &opts), (1706, 1920));
    for (aspect, wh) in [
        ("16:9", (1920, 1080)),
        ("4:3", (1440, 1080)),
        ("3:4", (1080, 1440)),
        ("9:16", (1080, 1920)),
        ("1:1", (1080, 1080)),
        ("2:1", (1920, 960)),
        ("1:2", (960, 1920)),
    ] {
        p.scene.aspect = aspect.into();
        assert_eq!(dimensions(&p, &opts), wh, "{aspect}");
    }
    p.scene.aspect = "9:16".into();
    opts.height = 1440;
    assert_eq!(dimensions(&p, &opts), (1440, 2560));
    opts.height = 2160;
    assert_eq!(dimensions(&p, &opts), (2160, 3840));
}

fn two_color_project(root: &Path) -> Project {
    let media = root.join("media");
    fs::create_dir(&media).unwrap();
    let input = media.join("screen-0001.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=red:size=320x180:rate=30,drawbox=x=160:y=0:w=160:h=180:color=blue:t=fill",
            "-t",
            "1",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-preset",
            "ultrafast"
        ])
        .arg(&input)
        .status()
        .unwrap()
        .success());
    let mut p = Project::new(root.into(), crate::project::probe(&input).unwrap());
    p.export_settings = VideoSettings::default();
    p
}

#[::core::prelude::v1::test]
fn gpui_delivery_reopened_segment_and_source_crops_render_different_pixels() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut p = two_color_project(root);
    let mut source = p.sources[0].clone();
    let second = root.join("media/screen-0002.mp4");
    fs::copy(&source.video, &second).unwrap();
    source.video = second;
    source.crop = Some([0., 0., 0.5, 1.]);
    p.sources.push(source);
    p.segments[0].source = 1;
    p.split(0.5).unwrap();
    p.segments[1].crop = Some([0.5, 0., 0.5, 1.]);
    p.export_settings.frame_rate = 30;
    p.export_settings.crf = 14;
    p.save().unwrap();
    let p = Project::load(root).unwrap();
    assert_eq!(p.export_settings.frame_rate, 30);
    assert_eq!(p.export_settings.crf, 14);
    let path = root.join("cropped.mp4");
    export(
        &p,
        &path,
        &p.export_settings.options(),
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&path)
        .args([
            "-vf",
            "crop=2:2:160:90",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout.len(), 30 * 12);
    for (index, frame) in out.stdout.as_chunks::<12>().0.iter().enumerate() {
        let (red, blue) = (frame[0], frame[2]);
        assert!(
            if index < 15 {
                red > 220 && blue < 30
            } else {
                blue > 220 && red < 30
            },
            "frame {index}: red {red}, blue {blue}"
        );
    }
}

#[::core::prelude::v1::test]
fn gpui_delivery_preferences_roundtrip_legacy_rates_and_encode_both_codecs() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut p = two_color_project(root);
    p.segments[0].duration = 0.1;
    p.scene.aspect = "9:16".into();
    for fps in [90, 120] {
        let s = VideoSettings::decode(&serde_json::json!({"frameRate":fps}));
        assert!(!s.can_remember());
        assert_eq!(Choice::Rate.values(s, fps, true).1.len(), 3);
        assert_eq!(Choice::Rate.apply(s, fps, 2), s);
        assert_eq!(VideoSettings::decode(&s.encode()), s);
    }
    assert_eq!(
        Choice::Rate.values(VideoSettings::default(), 60, false).1,
        ["30", "60"]
    );
    for (index, (codec, fps, crf)) in [("h264", 30, 25), ("hevc", 60, 14)].into_iter().enumerate() {
        let mut settings = VideoSettings::default();
        for (choice, value) in [
            (Choice::Resolution, 1),
            (Choice::Rate, index),
            (Choice::Codec, index),
            (Choice::Quality, index * 2),
        ] {
            settings = choice.apply(settings, 60, value);
        }
        p.export_settings = settings;
        p.save().unwrap();
        let reopened = Project::load(root).unwrap();
        assert_eq!(reopened.export_settings, settings);
        let options = reopened.export_settings.options();
        assert_eq!(
            (options.codec.as_str(), options.fps, options.crf),
            (codec, fps, crf)
        );
        let path = root.join(format!("encoded-{codec}.mp4"));
        export(&reopened, &path, &options, |_| {}, &AtomicBool::new(false)).unwrap();
        let info = crate::project::probe(&path).unwrap();
        assert_eq!(
            (info.width, info.height, info.fps),
            (1080, 1920, f64::from(fps))
        );
        let out = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=codec_name",
                "-of",
                "csv=p=0",
            ])
            .arg(path)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), codec);
    }
}
