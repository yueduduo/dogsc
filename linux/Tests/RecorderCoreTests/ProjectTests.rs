use dogsc::{manifest::*, project::*};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::tempdir;

fn demo() -> Project {
    Project::new(
        "测试.dogscproject".into(),
        Source {
            duration: 12.,
            width: 640,
            height: 480,
            fps: 30.,
            kind: "整块屏幕".into(),
            ..Source::default()
        },
    )
}

fn clip(root: &Path) -> PathBuf {
    let video = root.join("media/screen-0001.mov");
    let output = Command::new("ffmpeg")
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
        .arg(&video)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    video
}

#[test]
fn ripple_reorder_and_speed_move_each_lane() {
    let mut p = demo();
    p.cues.push(Cue {
        start: 1.,
        end: 10.,
        text: "跨片字幕".into(),
    });
    p.masks.push(Mask {
        start: 8.,
        end: 10.,
        x: 0.1,
        y: 0.2,
        width: 0.4,
        height: 0.3,
        spotlight: false,
    });
    p.zooms.push(Zoom {
        start: 2.,
        end: 4.,
        x: 0.4,
        y: 0.8,
        scale: 1.5,
        automatic: false,
    });
    p.markers.push(Marker {
        id: uuid::Uuid::new_v4(),
        number: p.markers.len() + 1,
        duration: Some(2.),
        time: 9.,
        name: "重说".into(),
    });
    p.split(4.).unwrap();
    p.split(8.).unwrap();
    p.delete(1).unwrap();
    assert_eq!(p.duration(), 8.);
    assert_eq!(p.markers[0].time, 5.);
    assert_eq!(p.masks[0].start, 4.);
    assert_eq!(p.locate(4.), (1, 8.));
    p.speed(1, 2.).unwrap();
    p.move_segment(1, 0).unwrap();
    assert_eq!(p.duration(), 6.);
    assert_eq!(p.markers[0].time, 0.5);
    assert_eq!(p.markers[0].duration, Some(2.));
    assert_eq!((p.masks[0].start, p.masks[0].end), (0., 1.));
    assert_eq!(p.zooms[0].start, 4.);
    p.trim(1, 1., 3.).unwrap();
    assert_eq!(p.duration(), 4.);
    assert_eq!(p.cues[1].start, 2.);
    assert_eq!(p.zooms[0].end, 4.);
    assert_eq!(p.locate(4.), (1, 3.));
    assert!(p.split(2.).is_err());
    assert!(p.trim(0, 0., 9.).is_err());
    assert!(p.speed(0, f64::NAN).is_err());
    assert!(p.delete(5).is_err());
    p.delete(0).unwrap();
    assert!(p.delete(0).is_err());
    p.validate().unwrap();
}

#[test]
fn automatic_zooms_respect_manual_clips_and_cuts() {
    let mut p = demo();
    p.sources[0].clicks = vec![
        (1., 0.5, 0.5),
        (1.2, 0.55, 0.5),
        (3.9, 0.9, 0.8),
        (4.2, 0.1, 0.2),
        (10., 0.5, 0.5),
    ];
    p.split(4.).unwrap();
    p.speed(1, 2.).unwrap();
    p.zooms.push(Zoom {
        start: 6.,
        end: 7.,
        x: 0.2,
        y: 0.2,
        scale: 1.2,
        automatic: false,
    });
    p.auto_zoom();
    p.auto_zoom();
    assert_eq!(p.zooms.len(), 4);
    assert_eq!(p.zooms[1].end, 4.);
    assert_eq!(p.zooms[2].start, 4.);
    assert!(!p.zooms[3].automatic);
    p.validate().unwrap();
}

#[test]
fn srt_import_is_transactional_and_clips_overhang() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("中文.srt");
    fs::write(
        &path,
        "\u{feff}1\r\n00:00:01,020 --> 00:00:13,010\r\n字幕\r\nSubtitle\r\n",
    )
    .unwrap();
    let mut p = demo();
    p.import_srt(&path).unwrap();
    assert_eq!(
        p.srt(),
        "1\n00:00:01,020 --> 00:00:12,000\n字幕\nSubtitle\n\n"
    );
    fs::write(&path, "1\n00:00:01,020 --> 00:00:01,000\noops").unwrap();
    assert!(p.import_srt(&path).is_err());
    assert_eq!(p.cues.len(), 1);
}

#[test]
fn package_roundtrip_recovery_and_source_isolation() {
    let tmp = tempdir().unwrap();
    let root = create_package(tmp.path(), Some("测试 录屏")).unwrap();
    assert_ne!(root, create_package(tmp.path(), Some("测试 录屏")).unwrap());
    let video = clip(&root);
    fs::write(
        root.join("events/pointer.jsonl"),
        r#"{"time":0.4,"kind":"leftClick","location":{"x":0.3,"y":0.7}}"#,
    )
    .unwrap();
    let mut p = finish(&root, "自选区域", &[1.]).unwrap();
    assert!(finish(&root, "自选区域", &[]).is_err());
    p.append(&video).unwrap();
    p.move_segment(1, 0).unwrap();
    p.markers.push(Marker {
        id: uuid::Uuid::new_v4(),
        number: p.markers.len() + 1,
        duration: Some(1.1),
        time: 0.2,
        name: "标记".into(),
    });
    p.cues.push(Cue {
        start: 0.,
        end: 0.5,
        text: "测试".into(),
    });
    p.masks.push(Mask {
        start: 0.2,
        end: 0.8,
        x: 0.,
        y: 0.,
        width: 0.3,
        height: 0.4,
        spotlight: true,
    });
    p.save().unwrap();
    let reopened = Project::load(&root).unwrap();
    assert_eq!(p.segments, reopened.segments);
    assert_eq!(p.markers, reopened.markers);
    assert_eq!(p.sources[0].clicks, reopened.sources[0].clicks);
    assert_eq!(p.zooms, reopened.zooms);
    assert_eq!(p.masks, reopened.masks);
    assert_eq!(p.cues, reopened.cues);
    assert_ne!(reopened.sources[1].video, video);
    let before = fs::read(p.manifest_path()).unwrap();
    p.sources[0].video = tmp.path().join("bad");
    assert!(p.save().is_err());
    assert_eq!(fs::read(p.manifest_path()).unwrap(), before);
}

#[test]
fn swift_subset_preserves_mac_document_and_rejects_unsafe_edits() {
    let tmp = tempdir().unwrap();
    let root = create_package(tmp.path(), None).unwrap();
    clip(&root);
    let path = root.join("project.json");
    let mut data = json!({"version":28,"title":"Mac 录制","exportSettings":{"frameRate":30},
        "media":{"screen":{"relativePath":"media/screen-0001.mov"}},
        "audio":{"systemVolume":0.7,"isSystemMuted":true},
        "timeline":{"sourceSequence":{"kind":"fullRecording"},"subtitleCues":[
            {"timing":{"startTime":0.01,"duration":1.2},"text":"中文","secondaryText":"English"}]}});
    let write = |d: &Value| fs::write(&path, d.to_string()).unwrap();
    write(&data);
    let p = Project::load(&path).unwrap();
    assert!(p.imported);
    assert!(p.system_muted);
    assert_eq!(p.system_volume, 0.7);
    assert_eq!(p.segments[0].audio.levels(&p), (0., 1.));
    assert_eq!(p.cues[0].text, "中文\nEnglish");
    p.save().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), data.to_string());
    assert!(Project::load(&root).unwrap().imported);
    fs::remove_file(root.join("linux.json")).unwrap();
    data["version"] = json!(29);
    write(&data);
    assert!(Project::load(&root).is_err());
    data["version"] = json!(28);
    data["timeline"]["stickerClips"] = json!([{}]);
    write(&data);
    assert!(Project::load(&root).is_err());
    data["timeline"]["stickerClips"] = json!([]);
    let external = tmp.path().join("external.mov");
    fs::rename(root.join("media/screen-0001.mov"), &external).unwrap();
    std::os::unix::fs::symlink(&external, root.join("media/screen-0001.mov")).unwrap();
    write(&data);
    assert!(Project::load(&root).is_err());
}

#[test]
fn scene_artwork_and_duplicate_markers_roundtrip_with_backup() {
    let temp = tempdir().unwrap();
    let root = create_package(temp.path(), Some("画布")).unwrap();
    clip(&root);
    let mut p = finish(&root, "自选区域", &[0.4]).unwrap();
    let previous = fs::read(p.manifest_path()).unwrap();
    p.segments.push(p.segments[0].clone());
    p.markers.push(Marker {
        id: uuid::Uuid::new_v4(),
        number: p.markers.len() + 1,
        duration: None,
        time: 2.4,
        name: "第二遍".into(),
    });
    p.scene.aspect = "5:2".into();
    p.scene.camera_width = 0.41;
    p.scene.camera_x = 0.01;
    p.scene.shadow = 0.7;
    p.scene.frame = "browserDark".into();
    p.scene.crop = [0.1, 0.1, 0.8, 0.8];
    p.scene.content_scale = 1.25;
    p.scene.frame_title = "窗口 2".into();
    p.scene.border_color = "#BEEAFE".into();
    p.set_background_image(Path::new("Resources/AppIconMaster.png"))
        .unwrap();
    p.save().unwrap();
    assert_eq!(
        fs::read(root.join("project.previous.json")).unwrap(),
        previous
    );
    let reopened = Project::load(&root).unwrap();
    assert_eq!(p.scene, reopened.scene);
    assert_eq!(p.markers, reopened.markers);
    let mut mac: Value = serde_json::from_slice(&fs::read(p.manifest_path()).unwrap()).unwrap();
    assert_eq!(mac["canvas"]["aspectRatio"], "自定义");
    mac.as_object_mut().unwrap().remove("dogscLinux");
    fs::write(p.manifest_path(), mac.to_string()).unwrap();
    let imported = Project::load(&root).unwrap();
    assert!(imported.imported);
    assert_eq!(imported.scene.ratio(), Some(2.5));
    assert_eq!(imported.scene.camera_width, 0.41);
    assert_eq!(imported.scene.crop, p.scene.crop);
    assert_eq!(imported.scene.background_image, p.scene.background_image);
    assert_eq!(imported.scene.frame, "browserDark");
    mac["canvas"]["crop"]["width"] = json!(4.);
    fs::write(p.manifest_path(), mac.to_string()).unwrap();
    assert!(Project::load(&root).is_err());
}

#[test]
fn append_project_owns_every_reference_and_retimes_all_tracks() {
    let source_dir = tempdir().unwrap();
    let target_dir = tempdir().unwrap();
    let source = create_package(source_dir.path(), None).unwrap();
    let dest = create_package(target_dir.path(), None).unwrap();
    clip(&source);
    clip(&dest);
    fs::write(
        source.join("events/pointer.jsonl"),
        r#"{"time":0.6,"kind":"leftClick","location":{"x":0.4,"y":0.8}}"#,
    )
    .unwrap();
    let mut part = finish(&source, "单个窗口", &[1.1]).unwrap();
    part.cues.push(Cue {
        start: 0.2,
        end: 0.6,
        text: "追加".into(),
    });
    part.add_sticker(Path::new("Resources/AppIconMaster.png"), 0.1, 0.8)
        .unwrap();
    part.stickers[0].motion.animation = dogsc::title::Preset::Fade;
    part.stickers[0].motion.enter_duration = 0.3;
    part.masks.push(Mask {
        start: 0.1,
        end: 0.9,
        spotlight: false,
        x: 0.,
        y: 0.,
        width: 0.4,
        height: 0.25,
    });
    let wav = source.join("media/test.wav");
    assert!(Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "sine=440:d=1"])
        .arg(&wav)
        .status()
        .unwrap()
        .success());
    part.add_audio(&wav, 0.25, "music").unwrap();
    part.save().unwrap();
    let mut p = finish(&dest, "整块屏幕", &[]).unwrap();
    assert!(p.append(&dest).is_err());
    p.append(&source.join("project.json")).unwrap();
    p.save().unwrap();
    drop(source_dir);
    let p = Project::load(&dest).unwrap();
    assert_eq!(p.segments[1].source, 1);
    assert_eq!(p.duration(), 4.);
    assert_eq!(p.audio_clips[0].start, 2.25);
    assert_eq!(p.cues[0].start, 2.2);
    assert_eq!(p.stickers[0].motion, part.stickers[0].motion);
    assert_eq!(p.stickers[0].start, 2.1);
    assert_eq!(p.markers[0].time, 3.1);
    assert_eq!(p.masks[0].start, 2.1);
    assert_eq!(p.zooms[0].start, 2. + part.zooms[0].start);
    assert_eq!(p.sources[1].clicks, part.sources[0].clicks);
    for path in [
        &p.sources[1].video,
        &p.stickers[0].image,
        &p.audio_clips[0].path,
    ] {
        assert!(path.starts_with(&dest) && path.is_file());
    }
}

#[test]
fn recover_unpublished_takes_once_and_keep_markers() {
    let tmp = tempdir().unwrap();
    let root = create_package(tmp.path(), None).unwrap();
    let second = create_package(&root.join("media"), Some("take-0002")).unwrap();
    for dir in [&root, &second] {
        clip(dir);
        fs::write(
            dir.join("recovery/recording.json"),
            r#"{"kind":"单个窗口","markers":[0.7]}"#,
        )
        .unwrap();
    }
    let mut p = finish(&root, "单个窗口", &[0.6]).unwrap();
    p.title = "中断前的工程".into();
    p.scene.crop = [0., 0., 0.5, 0.5];
    p.save().unwrap();
    let p = dogsc::recovery::recover(&root).unwrap();
    assert_eq!(p.title, "中断前的工程");
    assert_eq!(p.sources.len(), 2);
    assert_eq!(p.sources[1].crop, Some([0., 0., 1., 1.]));
    assert_eq!(p.markers[1].time, 2.7);
    assert_eq!(p.markers[1].name, "标记 2");
    assert!(dogsc::recovery::recover(&root).is_err());
    assert_eq!(Project::load(&root).unwrap().duration(), 4.);
}

#[test]
fn directory_layout_matches_all_upstream_source_folders() {
    fn compare(mac: &Path, linux: &Path) {
        assert!(linux.is_dir(), "缺少目录 {}", linux.display());
        let entries = fs::read_dir(mac)
            .unwrap()
            .map(|entry| entry.unwrap())
            .collect::<Vec<_>>();
        if entries.iter().any(|e| e.file_type().unwrap().is_file()) {
            assert!(
                fs::read_dir(linux)
                    .unwrap()
                    .flatten()
                    .any(|e| e.path().extension().is_some_and(|ext| ext == "rs")),
                "{} 没有 Rust 实现",
                linux.display()
            );
        }
        for e in entries {
            if e.file_type().unwrap().is_dir() {
                compare(&e.path(), &linux.join(e.file_name()));
            }
        }
    }
    compare(Path::new("../Sources"), Path::new("Sources"));
    assert!(Path::new("Resources/Fonts/LICENSE.txt").is_file());
}

#[test]
fn freeze_holds_current_image_and_privacy_and_merge_checks_continuity() {
    let tmp = tempdir().unwrap();
    let root = create_package(tmp.path(), None).unwrap();
    clip(&root);
    let mut p = finish(&root, "整块屏幕", &[1.4]).unwrap();
    let crop = Some([0.25, 0., 0.5, 1.]);
    p.segments[0].crop = crop;
    p.split(0.5).unwrap();
    assert_eq!(p.segments[1].crop, crop);
    p.segments[1].crop = None;
    assert!(p.merge(0).is_err());
    p.segments[1].crop = crop;
    p.merge(0).unwrap();
    assert_eq!(p.segments.len(), 1);
    p.masks.push(Mask {
        start: 0.4,
        end: 1.6,
        x: 0.2,
        y: 0.25,
        width: 0.4,
        height: 0.4,
        spotlight: false,
    });
    p.freeze(1., 0.8).unwrap();
    assert_eq!(p.segments.len(), 3);
    assert_eq!(p.sources[p.segments[1].source].crop, crop);
    assert!((p.duration() - 2.8).abs() < 1e-5);
    assert!(p.merge(0).is_err());
    assert!(
        p.masks
            .iter()
            .any(|m| m.start <= 1. + 1e-7 && m.end >= 1.8 - 1e-7),
        "{:?}",
        p.masks
    );
    assert!((p.markers[0].time - 2.2).abs() < 1e-5);
    p.save().unwrap();
    let p = Project::load(&root).unwrap();
    assert!(p.segments.iter().all(|segment| segment.crop == crop));
    assert_eq!(p.sources[1].crop, crop);
    let cropped_frames = |source: &Source| {
        let info = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&source.video)
            // The central half of the 160 × 96 synthetic recording.
            .args(["-vf", "crop=80:96:40:0", "-f", "framemd5", "-"])
            .output()
            .unwrap();
        assert!(info.status.success());
        String::from_utf8(info.stdout)
            .unwrap()
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| line.split(',').next_back().unwrap().trim().to_owned())
            .collect::<Vec<_>>()
    };
    let source = cropped_frames(&p.sources[0]);
    let sums = cropped_frames(&p.sources[1]);
    assert_eq!(source.len(), 60);
    assert_eq!(sums.len(), 24);
    assert!(sums.iter().all(|sum| *sum == source[30]));
}

#[test]
fn auxiliary_clocks_align_camera_mic_and_clicks_without_rewriting_originals() {
    let temp = tempdir().unwrap();
    let root = create_package(temp.path(), Some("主时钟")).unwrap();
    clip(&root);
    let wav = root.join("media/mic.wav");
    assert!(Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "sine=frequency=880:d=2"])
        .arg(&wav)
        .status()
        .unwrap()
        .success());
    fs::write(
        root.join("events/pointer.jsonl"),
        r#"{"time":0.75,"kind":"leftClick","location":{"x":0.3,"y":0.1}}"#,
    )
    .unwrap();
    let reference = json!({"relativePath":"media/mic.wav","startOffset":0.25,"sourceStartTime":0.5,"sourceEndTime":1.5,"sourceTimeScale":1.25});
    let data = json!({"version":28,"media":{"screen":{"relativePath":"media/screen-0001.mov"},
        "camera":{"relativePath":"media/screen-0001.mov","startOffset":0.2,"sourceStartTime":0.2,
        "syncAnchors":[{"sourceTime":0.8,"offset":0.03},{"sourceTime":1.4,"offset":0.0}]},
        "microphone":reference,
        "pointerEvents":{"relativePath":"events/pointer.jsonl","startOffset":0.25,"sourceStartTime":0.5}},
        "timeline":{"sourceSequence":{"kind":"fullRecording"}}});
    let original = root.join("project.json");
    fs::write(&original, data.to_string()).unwrap();
    let p = Project::load(&root).unwrap();
    let src = &p.sources[0];
    let mic = src.mic.clone().unwrap();
    assert!(!mic.starts_with(&root));
    assert!((probe_audio(&mic).unwrap() - 1.05).abs() < 0.002);
    assert!((src.clicks[0].0 - 0.5).abs() < 1e-5);
    assert!((probe(src.camera.as_ref().unwrap()).unwrap().duration - 2.).abs() < 0.12);
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&mic)
        .args(["-ar", "48000", "-ac", "1", "-f", "s16le", "-"])
        .output()
        .unwrap();
    assert!(decoded.status.success());
    assert!(decoded.stdout[..23990].iter().all(|&b| b == 0));
    assert!(decoded.stdout[24000..].iter().any(|&b| b != 0));
    p.save().unwrap();
    let sidecar: Value = serde_json::from_slice(&fs::read(p.manifest_path()).unwrap()).unwrap();
    assert_eq!(sidecar["media"]["microphone"], reference);
    assert_eq!(fs::read_to_string(original).unwrap(), data.to_string());
    drop(p);
    assert!(!mic.exists());
}

#[test]
fn video_layers_follow_ripple_delete_and_speed_with_their_own_source_clock() {
    let temp = tempdir().unwrap();
    let root = create_package(temp.path(), Some("叠加")).unwrap();
    let recording = clip(&root);
    let mut p = finish(&root, "整块屏幕", &[]).unwrap();
    let n = p.add_video_clip(&recording, 0.).unwrap();
    p.video_clips[n].end = 2.;
    p.split(0.5).unwrap();
    p.split(1.).unwrap();
    p.delete(1).unwrap();
    p.speed(1, 2.).unwrap();
    assert_eq!(p.video_clips.len(), 2);
    let layer = &p.video_clips[1];
    assert_eq!(
        (layer.start, layer.end, layer.source_start, layer.speed),
        (0.5, 1., 1., 2.)
    );
    assert_eq!(layer.source_time(0.75), 1.5);
    p.save().unwrap();
    let restored = Project::load(&root).unwrap();
    assert_eq!(restored.video_clips.len(), 2);
    assert_eq!(restored.video_clips[1].source_start, 1.);
    assert_eq!(restored.video_clips[1].speed, 2.);
}

#[test]
fn segment_levels_and_screen_motion_survive_speed_and_swift_roundtrip() {
    let temp = tempdir().unwrap();
    let root = create_package(temp.path(), None).unwrap();
    clip(&root);
    let mut p = finish(&root, "自选区域", &[]).unwrap();
    p.screen_motions.push(dogsc::scene::ScreenMotion {
        start: 1.1,
        end: 1.7,
        rotation_y: -20.,
        slow_push: true,
        lead_in: 0.4,
        return_duration: 0.2,
        ..Default::default()
    });
    p.split(1.).unwrap();
    p.segments[1].audio = SegmentAudio {
        system_volume: Some(0.75),
        is_microphone_muted: Some(true),
        ..Default::default()
    };
    assert!(p.merge(0).is_err());
    p.speed(1, 2.).unwrap();
    p.save().unwrap();
    let p = Project::load(&root).unwrap();
    assert_eq!(p.segments[0].audio.levels(&p), (1., 1.));
    assert_eq!(p.segments[1].audio.levels(&p), (0.75, 0.));
    assert_eq!(p.screen_motions.len(), 1);
    let shot = &p.screen_motions[0];
    assert!((shot.start - 1.05).abs() < 1e-8);
    assert!((shot.end - 1.35).abs() < 1e-8);
    assert!((shot.return_duration - 0.1).abs() < 1e-8);
    assert!(shot.slow_push);
    assert_eq!(shot.rotation_y, -20.);
}

#[test]
fn imported_mixer_preserves_inherited_mute_and_explicit_clip_overrides() {
    let tmp = tempdir().unwrap();
    let src = create_package(tmp.path(), Some("source")).unwrap();
    let dst = create_package(tmp.path(), Some("target")).unwrap();
    clip(&src);
    clip(&dst);
    let mut part = finish(&src, "屏幕", &[]).unwrap();
    part.system_muted = true;
    part.system_volume = 0.5;
    part.mic_volume = 0.8;
    part.split(1.).unwrap();
    part.segments[0].audio.system_volume = Some(0.3);
    part.segments[1].audio.is_system_muted = Some(false);
    part.segments[1].audio.is_microphone_muted = Some(false);
    part.save().unwrap();
    let mut target = finish(&dst, "屏幕", &[]).unwrap();
    target.mic_muted = true;
    target.append(&src).unwrap();
    target.save().unwrap();
    let p = Project::load(&dst).unwrap();
    assert_eq!(p.segments[0].audio.levels(&p), (1., 0.));
    assert_eq!(p.segments[1].audio.levels(&p), (0., 0.));
    assert_eq!(p.segments[2].audio.levels(&p), (0.5, 0.));
    assert_eq!(p.segments[1].audio.system_volume, Some(0.3));
    assert_eq!(p.segments[1].audio.microphone_volume, Some(0.8));
}

#[test]
fn append_keeps_primary_additional_and_segment_crops_independent() {
    let tmp = tempdir().unwrap();
    let src = create_package(tmp.path(), Some("source")).unwrap();
    let dst = create_package(tmp.path(), Some("target")).unwrap();
    let video = clip(&src);
    clip(&dst);
    let mut part = finish(&src, "屏幕", &[]).unwrap();
    let full = [0., 0., 1., 1.];
    let primary = [0.25, 0., 0.5, 1.];
    let extra = [0., 0.25, 1., 0.5];
    let local = [0.5, 0., 0.5, 0.5];
    part.scene.crop = primary;
    part.append(&video).unwrap();
    assert_eq!(part.sources[1].crop, Some(full));
    assert_eq!(part.segments[1].crop, None);
    part.sources[1].crop = Some(extra);
    part.split(1.).unwrap();
    part.split(3.).unwrap();
    part.segments[1].crop = Some(full);
    part.segments[3].crop = Some(local);
    part.speed(3, 2.).unwrap();
    part.save().unwrap();

    // Read the same Swift fields without the Linux extension, edit via
    // linux.json, then append the package and remove the source entirely.
    let mut mac: Value = serde_json::from_slice(&fs::read(part.manifest_path()).unwrap()).unwrap();
    mac.as_object_mut().unwrap().remove("dogscLinux");
    assert_eq!(
        mac["additionalSources"][0]["crop"],
        json!({"x":0., "y":0.25, "width":1., "height":0.5})
    );
    let seq = &mac["timeline"]["sourceSequence"]["segments"];
    assert_eq!(seq[3]["sourceID"], mac["additionalSources"][0]["id"]);
    assert_eq!(
        seq[3]["crop"],
        json!({"x":0.5,"y":0.,"width":0.5,"height":0.5})
    );
    let original = mac.to_string();
    fs::write(part.manifest_path(), &original).unwrap();
    let mut imported = Project::load(&src).unwrap();
    assert_eq!(imported.segments, part.segments);
    imported.move_segment(3, 0).unwrap();
    imported.save().unwrap();
    assert_eq!(fs::read_to_string(part.manifest_path()).unwrap(), original);

    let mut target = finish(&dst, "屏幕", &[]).unwrap();
    target.append(&src.join("linux.json")).unwrap();
    fs::remove_dir_all(src).unwrap();
    target.scene.crop = [0., 0., 0.5, 1.];
    target.save().unwrap();
    let loaded = Project::load(&dst).unwrap();
    assert_eq!(loaded.scene.crop, target.scene.crop);
    assert_eq!(loaded.sources[0].crop, None);
    assert_eq!(loaded.sources[1].crop, Some(primary));
    assert_eq!(loaded.sources[2].crop, Some(extra));
    let crops: Vec<_> = loaded.segments.iter().map(|s| (s.source, s.crop)).collect();
    assert_eq!(
        crops,
        [
            (0, None),
            (2, Some(local)),
            (1, None),
            (1, Some(full)),
            (2, None)
        ]
    );
}

#[test]
fn missing_additional_crop_preserves_legacy_linux_and_swift_defaults() {
    let tmp = tempdir().unwrap();
    let root = create_package(tmp.path(), None).unwrap();
    let video = clip(&root);
    let mut p = finish(&root, "屏幕", &[]).unwrap();
    p.scene.crop = [0.25, 0., 0.5, 1.];
    p.append(&video).unwrap();
    p.save().unwrap();
    let path = p.manifest_path();
    let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    data["additionalSources"][0]
        .as_object_mut()
        .unwrap()
        .remove("crop");
    fs::write(&path, data.to_string()).unwrap();
    let legacy = Project::load(&root).unwrap();
    assert_eq!(
        legacy.sources[1].crop.unwrap_or(legacy.scene.crop),
        p.scene.crop
    );
    legacy.save().unwrap();
    let updated: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    // Swift treats null or absent additional crops as full frame. Saving an
    // older Linux project must never expose the previously cropped region.
    assert_eq!(
        updated["additionalSources"][0]["crop"],
        updated["canvas"]["crop"]
    );
    data.as_object_mut().unwrap().remove("dogscLinux");
    fs::write(path, data.to_string()).unwrap();
    let swift = Project::load(&root).unwrap();
    assert_eq!(swift.scene.crop, p.scene.crop);
    assert_eq!(swift.sources[1].crop, Some([0., 0., 1., 1.]));
}

#[test]
fn invalid_additional_or_segment_crops_cannot_be_saved_or_appended() {
    let tmp = tempdir().unwrap();
    let src = create_package(tmp.path(), Some("source")).unwrap();
    let dst = create_package(tmp.path(), Some("target")).unwrap();
    let video = clip(&src);
    clip(&dst);
    let mut p = finish(&src, "屏幕", &[]).unwrap();
    p.append(&video).unwrap();
    p.save().unwrap();
    let mut target = finish(&dst, "屏幕", &[]).unwrap();
    let before = target.segments.clone();
    let media_count = || fs::read_dir(dst.join("media")).unwrap().count();
    let count = media_count();
    let original = fs::read(p.manifest_path()).unwrap();
    for additional in [true, false] {
        let mut invalid = p.clone();
        let crop = if additional {
            &mut invalid.sources[1].crop
        } else {
            &mut invalid.segments[1].crop
        };
        *crop = Some([0., f64::NAN, 1., 0.25]);
        assert!(invalid.save().is_err());
        assert_eq!(fs::read(p.manifest_path()).unwrap(), original);
        let mut data: Value = serde_json::from_slice(&original).unwrap();
        let item = if additional {
            &mut data["additionalSources"][0]
        } else {
            &mut data["timeline"]["sourceSequence"]["segments"][1]
        };
        item["crop"] = json!({"x":0.75,"y":0.,"width":0.5,"height":1.});
        fs::write(p.manifest_path(), data.to_string()).unwrap();
        assert!(target.append(&src).is_err());
        assert_eq!(target.segments, before);
        assert_eq!(target.sources.len(), 1);
        assert_eq!(media_count(), count);
        fs::write(p.manifest_path(), &original).unwrap();
    }
}

const INSERT_ID: &str = "02020202-2222-4444-8888-1234567890AB";

#[path = "InsertedMediaStyleTests.rs"]
mod inserted_styles;

fn swift_insert_fixture(root: &Path) -> Value {
    clip(root);
    let movie = root.join("media/插入.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=160x96:r=30:d=2,drawbox=x=80:w=80:h=96:c=blue:t=fill",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=880:duration=2",
            "-c:v",
            "libx264",
            "-threads",
            "1",
            "-c:a",
            "aac"
        ])
        .arg(movie)
        .status()
        .unwrap()
        .success());
    json!({"version":28,"title":"含主轨视频的工程",
        "media":{"screen":{"relativePath":"media/screen-0001.mov"}},
        "timeline":{"sourceSequence":{"kind":"edited","segments":[
            {"id":"00000000-0000-4000-8000-000000000009","sourceStart":0.,"sourceDuration":0.5},
            {"id":INSERT_ID,"sourceStart":0.25,"sourceDuration":1.,"playbackRate":2.,
             "media":{"name":"示例","path":"media/插入.mp4","fileDuration":2.,
                "sourceAspectRatio":160./96.,"usesFrameStyle":false,
                "properties":{},"elementEdits":{},"opaqueMetadata":{"key":"原始数据"},
                "screenAppearance":{"borderColor":"#EEAA22","borderWidth":4.,"cornerRadius":16.}}}
        ]}},
        "recordingMarkers":[{"id":"01010101-1111-4111-8111-ABCDEF012345","name":"插入时钟","number":1,
            "sourceTime":0.625,"insertedSourceID":INSERT_ID,"duration":0.125}]})
}

fn exported_frame_colors(p: &Project, path: &Path) -> Vec<[u8; 3]> {
    dogsc::export::export(
        p,
        path,
        &dogsc::export::ExportOptions {
            fps: 30,
            crf: 14,
            ..Default::default()
        },
        |_| {},
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let out = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-threads", "1", "-i"])
        .arg(path)
        .args([
            "-vf", "crop=2:2", "-pix_fmt", "rgb24", "-threads", "1", "-f", "rawvideo", "-",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
        .as_chunks::<12>()
        .0
        .iter()
        .map(|p| [p[0], p[1], p[2]])
        .collect()
}

#[test]
fn swift_insert_clock_split_and_per_occurrence_appearance_survive_export() {
    let tmp = tempdir().unwrap();
    let root = create_package(tmp.path(), None).unwrap();
    let original = swift_insert_fixture(&root).to_string();
    fs::write(root.join("project.json"), &original).unwrap();
    let mut p = Project::load(&root).unwrap();
    assert_eq!(p.sources.len(), 2);
    assert_eq!(p.locate(0.6875), (1, 0.625));
    assert_eq!(p.markers[0].time, 0.6875);
    assert_eq!(p.markers[0].duration, Some(0.125));
    assert!(p.sources[1].has_audio);
    let media = p.sources[1].inserted.as_ref().unwrap();
    assert_eq!(media.name(), "示例");
    assert_eq!(media.origin(), INSERT_ID);
    assert_eq!(media.screen_appearance().unwrap().border_width, 4.);
    p.split(0.75).unwrap();
    p.segments[1].crop = Some([0., 0., 0.5, 1.]);
    p.segments[2].crop = Some([0.5, 0., 0.5, 1.]);
    p.set_inserted_appearance(
        2,
        true,
        Some(ScreenCardAppearance {
            corner_radius: 3.,
            shadow_strength: 0.,
            border_width: 1.,
            border_color: "#993322".into(),
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(!p.sources[p.segments[1].source]
        .inserted
        .as_ref()
        .unwrap()
        .uses_frame_style());
    assert!(p.sources[p.segments[2].source]
        .inserted
        .as_ref()
        .unwrap()
        .uses_frame_style());
    p.save().unwrap();
    assert_eq!(
        fs::read_to_string(root.join("project.json")).unwrap(),
        original
    );
    let data: Value = serde_json::from_slice(&fs::read(root.join("linux.json")).unwrap()).unwrap();
    assert_eq!(data["additionalSources"], json!([]));
    let seq = &data["timeline"]["sourceSequence"]["segments"];
    for i in [1, 2] {
        assert!(seq[i]["sourceID"].is_null());
        assert_eq!(seq[i]["media"]["markerOriginID"], INSERT_ID);
        assert_eq!(seq[i]["media"]["opaqueMetadata"]["key"], "原始数据");
        assert_eq!(seq[i]["playbackRate"], 2.);
    }
    assert_eq!(seq[2]["sourceStart"], 0.75);
    assert_eq!(seq[2]["media"]["screenAppearance"]["cornerRadius"], 3.);
    assert_eq!(data["recordingMarkers"][0]["insertedSourceID"], INSERT_ID);
    assert!(data["recordingMarkers"][0]["sourceID"].is_null());
    let mut loaded = Project::load(&root).unwrap();
    assert_eq!(loaded.markers, p.markers);
    assert_eq!(loaded.segments, p.segments);
    let output = tmp.path().join("movie.mp4");
    let frames = exported_frame_colors(&loaded, &output);
    assert!(probe(&output).unwrap().has_audio);
    assert_eq!(frames.len(), 30);
    assert!(
        frames[18][0] > 220 && frames[18][2] < 30,
        "{:?}",
        frames[18]
    );
    assert!(
        frames[26][2] > 220 && frames[26][0] < 30,
        "{:?}",
        frames[26]
    );
    loaded.move_segment(1, 0).unwrap();
    loaded.speed(0, 1.).unwrap();
    loaded.trim(0, 0.375, 0.75).unwrap();
    assert_eq!(loaded.markers[0].time, 0.25);
    loaded.save().unwrap();
    let saved = Project::load(&root).unwrap();
    assert_eq!(saved.markers, loaded.markers);
    assert_eq!(saved.locate(saved.markers[0].time), (0, 0.625));
}

#[test]
fn swift_insert_images_and_freezes_rebuild_from_owned_originals() {
    let tmp = tempdir().unwrap();
    let src = create_package(tmp.path(), Some("source")).unwrap();
    let dst = create_package(tmp.path(), Some("destination")).unwrap();
    let mut data = swift_insert_fixture(&src);
    let image = src.join("media/card.png");
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=lime:s=160x96:d=1",
            "-frames:v",
            "1",
            "-threads",
            "1"
        ])
        .arg(&image)
        .status()
        .unwrap()
        .success());
    let seq = &mut data["timeline"]["sourceSequence"]["segments"];
    let mut still = seq[1].clone();
    still["id"] = json!("00000000-0000-4000-8000-000000000333");
    still["media"]["stillRole"] = json!("freeze");
    still["media"]["fileDuration"] = json!(0.04);
    still["sourceStart"] = json!(2.5);
    still["crop"] = json!({"x":0.,"y":0.,"width":0.5,"height":1.});
    seq[1]["media"]["imagePath"] = json!("media/card.png");
    seq.as_array_mut().unwrap().push(still);
    fs::write(src.join("project.json"), data.to_string()).unwrap();
    clip(&dst);
    let mut project = finish(&dst, "屏幕", &[]).unwrap();
    project.append(&src).unwrap();
    let proxy = project.sources[2].video.clone();
    assert!(!proxy.starts_with(&src) && !proxy.starts_with(&dst));
    assert!(proxy.is_file());
    project.save().unwrap();
    drop(project);
    assert!(!proxy.exists());
    fs::remove_dir_all(src).unwrap();
    let data: Value = serde_json::from_slice(&fs::read(dst.join("project.json")).unwrap()).unwrap();
    assert_eq!(data["additionalSources"].as_array().unwrap().len(), 1);
    let seq = &data["timeline"]["sourceSequence"]["segments"];
    assert_eq!(seq[3]["media"]["fileDuration"], 0.04);
    assert_eq!(seq[3]["media"]["stillRole"], "freeze");
    for path in [
        &seq[2]["media"]["path"],
        &seq[2]["media"]["imagePath"],
        &seq[3]["media"]["path"],
    ] {
        assert!(dst.join(path.as_str().unwrap()).is_file());
    }
    let loaded = Project::load(&dst).unwrap();
    let frames = exported_frame_colors(&loaded, &tmp.path().join("stills.mp4"));
    assert_eq!(frames.len(), 105);
    assert!(
        frames[82][1] > 220 && frames[82][0] < 30,
        "{:?}",
        frames[82]
    );
    assert!(
        frames[97][0] > 220 && frames[97][2] < 30,
        "{:?}",
        frames[97]
    );
}

#[test]
fn swift_insert_appended_twice_has_distinct_clocks_but_preserves_splits() {
    let tmp = tempdir().unwrap();
    let src = create_package(tmp.path(), Some("source")).unwrap();
    let dst = create_package(tmp.path(), Some("target")).unwrap();
    let original = swift_insert_fixture(&src).to_string();
    fs::write(src.join("project.json"), &original).unwrap();
    let mut part = Project::load(&src).unwrap();
    part.split(0.75).unwrap();
    part.set_inserted_appearance(2, true, None).unwrap();
    assert_ne!(part.segments[1].source, part.segments[2].source);
    part.segments.push(part.segments[1].clone());
    part.refresh_markers();
    assert_eq!(part.markers.len(), 2);
    part.save().unwrap();

    clip(&dst);
    let mut target = finish(&dst, "屏幕", &[]).unwrap();
    target.append(&src).unwrap();
    target.append(&src).unwrap();
    let clock = |i: usize| {
        target.sources[target.segments[i].source]
            .inserted
            .as_ref()
            .unwrap()
            .origin()
    };
    for first in [2, 6] {
        assert_ne!(clock(first), INSERT_ID);
        assert!(uuid::Uuid::parse_str(clock(first)).is_ok());
        assert_eq!(clock(first), clock(first + 1));
        assert_eq!(clock(first), clock(first + 2));
    }
    assert_ne!(clock(2), clock(6));
    target.refresh_markers();
    assert_eq!(target.markers.len(), 4);
    assert_eq!(target.markers[0].id, target.markers[1].id);
    assert_ne!(target.markers[0].id, target.markers[2].id);
    target.rename_marker(0, "仅第一次追加".into());
    assert_eq!(target.markers[1].name, "仅第一次追加");
    assert_eq!(target.markers[2].name, "插入时钟");
    let note = target.new_marker(2.5625, None, "新增".into());
    let id = note.id;
    target.put_marker(note);
    let positions: Vec<_> = target
        .markers
        .iter()
        .filter(|m| m.id == id)
        .map(|m| m.time)
        .collect();
    assert_eq!(positions, [2.5625, 3.0625]);
    target.save().unwrap();
    assert_eq!(
        fs::read_to_string(src.join("project.json")).unwrap(),
        original
    );
    assert_eq!(Project::load(&dst).unwrap().markers, target.markers);
    // Exercise Swift's clock projection without Linux's output-time hints.
    let mut data: Value =
        serde_json::from_slice(&fs::read(target.manifest_path()).unwrap()).unwrap();
    assert_eq!(data["recordingMarkers"].as_array().unwrap().len(), 3);
    data.as_object_mut().unwrap().remove("dogscLinux");
    fs::write(target.manifest_path(), data.to_string()).unwrap();
    assert_eq!(Project::load(&dst).unwrap().markers, target.markers);
}

#[test]
fn swift_insert_rejects_missing_external_and_unsupported_media_before_saving() {
    let tmp = tempdir().unwrap();
    let root = create_package(tmp.path(), None).unwrap();
    let original = swift_insert_fixture(&root);
    let outside = tmp.path().join("outside.mov");
    fs::copy(root.join("media/插入.mp4"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("media/link.mov")).unwrap();
    for (key, value) in [
        ("path", json!(outside)),
        ("path", json!("media/missing.mov")),
        ("path", json!("media/link.mov")),
        ("imagePath", json!("../outside.mov")),
        ("fileDuration", json!(0.25)),
        ("motionPath", json!("media/motion.html")),
        ("soundPath", json!("media/sound.wav")),
        ("screenAppearance", json!({"borderWidth":-1.})),
        ("stillRole", json!("newEffect")),
    ] {
        let mut data = original.clone();
        data["timeline"]["sourceSequence"]["segments"][1]["media"][key] = value;
        let text = data.to_string();
        fs::write(root.join("project.json"), &text).unwrap();
        assert!(Project::load(&root).is_err(), "{key}");
        assert!(!root.join("linux.json").exists());
        assert_eq!(fs::read_to_string(root.join("project.json")).unwrap(), text);
    }
}

#[test]
fn source_marker_follows_repeated_trimmed_segments_and_saved_swift_anchor() {
    let temp = tempdir().unwrap();
    let root = create_package(temp.path(), Some("重复标记")).unwrap();
    clip(&root);
    let mut p = finish(&root, "整块屏幕", &[]).unwrap();
    let mut repeat = p.segments[0].clone();
    repeat.start = 0.25;
    repeat.duration = 1.5;
    repeat.speed = 2.;
    p.segments.push(repeat);
    p.split(0.5).unwrap();
    let marker = p.new_marker(2.125, Some(0.875), " 二次出现 ".into());
    let id = marker.id;
    let i = p.put_marker(marker);
    assert_eq!(i, 1);
    assert_eq!(p.markers.len(), 2);
    assert_eq!(p.markers[0].time, 0.5);
    assert_eq!(p.markers[0].end(p.duration()), 1.375);
    assert_eq!(p.markers[1].end(p.duration()), 2.75);
    p.rename_marker(1, " 复核 ".into());
    assert!(p
        .markers
        .iter()
        .all(|m| m.id == id && m.number == 1 && m.label() == "复核"));
    p.save().unwrap();
    assert_eq!(p.markers, Project::load(&root).unwrap().markers);
    let mut data: Value = serde_json::from_slice(&fs::read(p.manifest_path()).unwrap()).unwrap();
    assert_eq!(data["recordingMarkers"].as_array().unwrap().len(), 1);
    let mark = data["recordingMarkers"][0].as_object_mut().unwrap();
    assert_eq!(mark["sourceTime"], 0.5);
    mark.remove("linuxTimes");
    mark.remove("linuxTime");
    data.as_object_mut().unwrap().remove("dogscLinux");
    fs::write(p.manifest_path(), data.to_string()).unwrap();
    let mut from_swift = Project::load(&root).unwrap();
    assert_eq!(from_swift.markers, p.markers);
    from_swift.remove_marker(0);
    assert!(from_swift.markers.is_empty());
    p.delete(1).unwrap();
    assert_eq!(p.markers.len(), 1);
    assert_eq!(p.markers[0].time, 0.625);
    assert_eq!(p.markers[0].id, id);
    assert_eq!(p.markers[0].duration, Some(0.875));
}
