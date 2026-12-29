use crate::{
    export::{export, ExportOptions},
    manifest,
    project::{probe, Project},
    video::VideoClip,
};
use serde_json::json;
use std::{fs, process::Command, sync::atomic::AtomicBool};

fn scene() -> (tempfile::TempDir, Project) {
    let tmp = tempfile::tempdir().unwrap();
    let root = manifest::create_package(tmp.path(), Some("Picture in picture")).unwrap();
    let target = root.join("media/screen-0001.mov");
    let extra = tmp.path().join("Layer 'A'.mp4");
    let out=Command::new("ffmpeg")
        .args(["-v","error","-f","lavfi","-i","color=black:s=240x180:r=20:d=2",
            "-f","lavfi","-i","color=red:s=160x90:r=20:d=2,drawbox=color=white:t=fill:enable='between(t,0.5,0.99)',drawbox=color=blue:t=fill:enable='gte(t,1)'",
            "-f","lavfi","-i","sine=frequency=500:sample_rate=48000:duration=2",
            "-map","0:v","-c:v","libx264","-threads","2"])
        .arg(target)
        .args(["-map","1:v","-map","2:a","-c:v","libx264","-threads","2","-c:a","aac"])
        .arg(&extra).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut p = manifest::finish(&root, "整块屏幕", &[]).unwrap();
    let index = p.add_video_clip(&extra, 0.25).unwrap();
    fs::remove_file(extra).unwrap();
    let v = &mut p.video_clips[index];
    v.source_start = 0.5;
    v.speed = 1.25;
    v.end = 1.45;
    v.x = 0.25;
    v.y = 0.25;
    v.width = 0.5;
    v.height = 0.5;
    v.opacity = 0.5;
    p.validate().unwrap();
    (tmp, p)
}

#[test]
fn silent_video_overlay_retains_crop_opacity_and_clock_across_export_batches() {
    let (tmp, mut p) = scene();
    for i in 1..20 {
        p.split(f64::from(i) / 10.).unwrap();
    }
    p.save().unwrap();
    let p = Project::load(&p.root).unwrap();
    let output = tmp.path().join("movie.mp4");
    export(
        &p,
        &output,
        &ExportOptions::default(),
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(!probe(&output).unwrap().has_audio);
    let frames = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(&output)
        .args(["-pix_fmt", "rgb24", "-vsync", "0", "-f", "rawvideo", "-"])
        .output()
        .unwrap();
    assert!(frames.status.success());
    assert_eq!(frames.stdout.len(), 240 * 180 * 3 * 40);
    let pixel = |frame: usize, x: usize, y: usize| {
        let at = (frame * 240 * 180 + y * 240 + x) * 3;
        &frames.stdout[at..at + 3]
    };
    for frame in 0..40 {
        assert!(pixel(frame, 12, 90).iter().all(|&v| v < 16));
        let center = pixel(frame, 120, 90);
        if !(5..29).contains(&frame) {
            assert!(center.iter().all(|&v| v < 16), "frame {frame}: {center:?}");
        } else if frame < 12 {
            assert!(
                center.iter().all(|&v| (105..=150).contains(&v)),
                "frame {frame}: {center:?}"
            );
        } else if frame > 14 {
            assert!(
                center[0] < 20 && center[1] < 20 && (105..=150).contains(&center[2]),
                "frame {frame}: {center:?}"
            );
        }
    }
}

#[test]
fn video_overlay_rejects_unsafe_documents_and_renamed_playlists() {
    let (tmp, mut p) = scene();
    let clip = p.video_clips[0].clone();
    let original = clip.encode(&p, 0).unwrap();
    for (key, value) in [
        ("volume", json!(1.)),
        ("sourceStart", json!(10.)),
        ("sourcePath", json!("../outer.mov")),
        ("contentScale", json!(1.8)),
        ("maskShape", json!("圆形")),
        ("opacity", json!(2.)),
    ] {
        let mut row = original.clone();
        row[key] = value;
        assert!(VideoClip::decode(&p, &row).is_err(), "{key}");
    }
    let playlist = tmp.path().join("media.mp4");
    fs::write(
        &playlist,
        format!("ffconcat version 1.0\nfile '{}'\n", clip.path.display()),
    )
    .unwrap();
    assert!(p.add_video_clip(&playlist, 0.).is_err());
    assert_eq!(p.video_clips.len(), 1);
    let external = tmp.path().join("outer.mov");
    fs::rename(&clip.path, &external).unwrap();
    std::os::unix::fs::symlink(&external, &clip.path).unwrap();
    assert!(p.validate().is_err());
    assert!(VideoClip::decode(&p, &original).is_err());
}
