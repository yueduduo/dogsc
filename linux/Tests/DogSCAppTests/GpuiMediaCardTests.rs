use super::{
    duration_label, insert_primary, preview_stream, thumbnail_at, Drag, Excerpt, MediaState, Skim,
    FRAME_BYTES,
};
use crate::project::{Cue, Marker, Project, Source};
use std::{path::PathBuf, process::Command, time::Duration};

fn trim(zoom: f32) -> Drag {
    Drag {
        path: PathBuf::new(),
        leading: true,
        duration: 10.,
        width: 100.,
        zoom,
        x: 50.,
        selection: Excerpt::full(10.),
    }
}

#[test]
fn shared_folder_refresh_preserves_manual_files_and_avoids_hidden_or_linked_media() {
    use super::super::{scan_shared_folder, SharedFolder};
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for entry in ["a.PNG", "b.mp4", "c.txt", ".ignored.jpg"] {
        fs::write(dir.join(entry), []).unwrap();
    }
    fs::create_dir(dir.join("directory.mov")).unwrap();
    std::os::unix::fs::symlink(dir.join("a.PNG"), dir.join("link.png")).unwrap();
    let shared = scan_shared_folder(dir).unwrap();
    assert_eq!(shared, [dir.join("a.PNG"), dir.join("b.mp4")]);
    let manual = vec![dir.join("a.PNG"), dir.join("manual.mp3")];
    let mut files = manual.clone();
    let mut folder = SharedFolder::default();
    folder.replace(&mut files, shared.clone());
    folder.replace(&mut files, shared);
    assert_eq!(files.len(), 3);
    folder.replace(&mut files, vec![]);
    assert_eq!(files, manual);
}

#[test]
fn trim_bounds_are_identical_across_zoom_and_fine_mode_is_incremental() {
    for zoom in [0.7, 1., 1.25, 1.5, 2.] {
        let mut drag = trim(zoom);
        drag.adjust(50. + zoom * 20., false);
        assert!((drag.edge() - 2.).abs() < 1e-5);
        drag.adjust(50. + zoom * 40., true);
        assert!((drag.edge() - 2.2).abs() < 1e-5);
        drag.adjust(50. + zoom * 41., false);
        assert!((drag.edge() - 2.3).abs() < 1e-5);
        drag.leading = false;
        drag.adjust(50., false);
        assert!((drag.edge() - 5.9).abs() < 1e-5);
        drag.adjust(-500., false);
        assert!((drag.selection.length() - 0.05).abs() < 1e-6);
        drag.adjust(500., false);
        assert_eq!(drag.edge(), 10.);
    }
}

#[test]
fn skim_coalesces_pointer_events_without_aliasing_different_movies() {
    let point = Skim {
        path: "a.mov".into(),
        duration: 8.,
        fraction: 0.75,
    };
    assert_eq!(point.step(), 30);
    assert_eq!(point.time(), 6.);
    let mut media = MediaState {
        cursor: Some(point.clone()),
        decoded: Some((point, None)),
        ..Default::default()
    };
    media.cursor.as_mut().unwrap().fraction = 0.76;
    assert!(media.pending().is_none());
    media.cursor.as_mut().unwrap().path = "b.mov".into();
    assert_eq!(media.pending().unwrap().step(), 30);
    media.cursor.as_mut().unwrap().fraction = 1.;
    assert_eq!(media.pending().unwrap().step(), 39);
    assert_eq!(duration_label(3605.), "1:00:05");
}

fn project() -> Project {
    let mut p = Project::new(
        "/tmp".into(),
        Source {
            video: "video.mp4".into(),
            duration: 10.,
            fps: 30.,
            width: 640,
            height: 360,
            ..Default::default()
        },
    );
    p.cues.push(Cue {
        text: "跟随片段".into(),
        start: 7.,
        end: 8.,
    });
    p.markers.push(Marker {
        id: uuid::Uuid::new_v4(),
        number: p.markers.len() + 1,
        duration: None,
        name: "机位".into(),
        time: 9.,
    });
    p
}

#[test]
fn adding_an_excerpt_at_playhead_splits_the_source_and_moves_later_edits() {
    let mut p = project();
    p.scene.crop = [0.1, 0.1, 0.8, 0.8];
    let override_crop = Some([0.2, 0.3, 0.5, 0.4]);
    p.segments[0].crop = override_crop;
    let original = p.segments[0].clone();
    let i = insert_primary(
        &mut p,
        original,
        Some(Excerpt {
            start: 1.,
            end: 3.5,
        }),
        4.,
    )
    .unwrap();
    assert_eq!(i, 1);
    assert_eq!(p.duration(), 12.5);
    assert_eq!(p.segments.len(), 3);
    assert_eq!(p.segments[0].crop, override_crop);
    assert_eq!(p.segments[2].crop, override_crop);
    assert_eq!(p.segments[1].crop, None);
    assert_eq!(p.segment_scene(&p.segments[1]).crop, p.scene.crop);
    assert_eq!((p.segments[0].start, p.segments[0].duration), (0., 4.));
    assert_eq!((p.segments[1].start, p.segments[1].duration), (1., 2.5));
    assert_eq!((p.segments[2].start, p.segments[2].duration), (4., 6.));
    assert_eq!((p.cues[0].start, p.cues[0].end), (9.5, 10.5));
    assert_eq!(p.markers[0].time, 11.5);
}

#[test]
fn splice_preserves_boundaries_and_rejects_stale_source_bounds() {
    for (at, index) in [(0., 0), (10., 1)] {
        let mut p = project();
        let clip = p.segments[0].clone();
        assert_eq!(
            insert_primary(&mut p, clip, Some(Excerpt { start: 3., end: 4. }), at).unwrap(),
            index
        );
        assert_eq!(p.segments.len(), 2);
        assert_eq!(p.segments[index].duration, 1.);
    }
    for (start, end) in [(-1., 2.), (0., 0.04), (2., 1.), (2., 11.), (f64::NAN, 3.)] {
        let mut p = project();
        let clip = p.segments[0].clone();
        assert!(insert_primary(&mut p, clip, Some(Excerpt { start, end }), 2.).is_err());
        assert_eq!(p.segments.len(), 1);
    }
}

#[test]
fn muted_preview_decodes_distinct_original_frames_without_seeking_the_editor() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("frames.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x100:rate=10:duration=1",
            "-c:v",
            "libx264",
            "-threads",
            "1",
            "-preset",
            "ultrafast"
        ])
        .arg(&path)
        .status()
        .unwrap()
        .success());
    let start = thumbnail_at(&path, 0.).unwrap();
    let later = thumbnail_at(&path, 0.6).unwrap();
    assert_eq!(start.as_bytes(0).unwrap().len(), FRAME_BYTES);
    assert_ne!(start.as_bytes(0).unwrap(), later.as_bytes(0).unwrap());
    let frames = preview_stream(path);
    let first = frames.recv_timeout(Duration::from_secs(5)).unwrap();
    let next = frames.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_ne!(first.as_bytes(0).unwrap(), next.as_bytes(0).unwrap());
}
