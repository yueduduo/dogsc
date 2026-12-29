use super::*;
use crate::{
    export::{export, prepared::Fingerprint, Batch, ExportOptions},
    keyboard::{Event, Style},
    project::Source,
};
use std::{path::Path, process::Command, sync::atomic::AtomicBool};

fn hint(activity: Activity, phase: f64) -> Frame {
    Frame {
        activity,
        visibility: 1.,
        typing_phase: phase,
        style: Style::default(),
    }
}

fn project(root: &Path) -> Project {
    let mut p = Project::new(
        root.to_path_buf(),
        Source {
            video: root.join("white.mov"),
            duration: 3.,
            fps: 30.,
            width: 640,
            height: 360,
            keyboard: [
                Event {
                    time: 0.20,
                    activity: Activity::Typing,
                },
                Event {
                    time: 1.6,
                    activity: Activity::Copy,
                },
            ]
            .into(),
            ..Default::default()
        },
    );
    p.show_keyboard = true;
    p
}

#[test]
fn phase_only_moves_keys_and_every_shortcut_fits() {
    let canvas = (0., 0., 1920., 1080.);
    let pose = |t| plate(hint(Activity::Typing, t), canvas).unwrap();
    let a = pose(0.);
    assert_eq!(a.height, 80.);
    let as_png = |p: Plate| {
        let mut data = vec![];
        p.image.write_to_png(&mut data).unwrap();
        data
    };
    assert_eq!(as_png(a.clone()), as_png(pose(0.02)));
    assert_ne!(as_png(a.clone()), as_png(pose(0.51)));
    assert_eq!(a.width, pose(0.66).width);
    for activity in [
        Activity::Command,
        Activity::Copy,
        Activity::Cut,
        Activity::Paste,
        Activity::Undo,
        Activity::Redo,
        Activity::SelectAll,
        Activity::Find,
        Activity::Save,
    ] {
        let frame = hint(activity, 0.);
        let card = plate(frame, canvas).unwrap();
        assert!(card.width >= 1.52 * 80. && card.width < 80. * 5.);
        assert_eq!(
            as_png(card),
            as_png(plate(hint(activity, 0.3), canvas).unwrap())
        );
    }
}

#[test]
fn resting_geometry_avoids_high_caption_but_not_a_bottom_subtitle() {
    let canvas = (0., 0., 1920., 1080.);
    let mut f = hint(Activity::Typing, 0.);
    let rect = |f, c| Placement::new(f, canvas, c).unwrap().rect;
    let (x, y, w, h) = rect(f, None);
    assert_eq!((x + w, y, h), (1843., 54., 80.));
    assert_eq!(rect(f, Some((130., 900., 1700., 100.))), (x, y, w, h));
    let moved = rect(f, Some((300., 70., 1490., 122.)));
    assert_eq!(moved.1, 216.);
    f.visibility = 0.5;
    let entering = rect(f, None);
    assert!(entering.0 > x && entering.2 < w);
    assert!((entering.1 + 0.5 * entering.3 - (y + 0.5 * h)).abs() < 1e-6);
    f.style.background_opacity = 0.;
    assert_eq!(Placement::new(f, canvas, None).unwrap().glass, 0.);
}

#[test]
fn picture_fingerprint_tracks_only_visible_local_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = project(dir.path());
    std::fs::write(&p.sources[0].video, b"metadata-only").unwrap();
    let key = |p: &Project, start, end| {
        let b = Batch {
            segments: &p.segments,
            start,
            end,
            mux_duration: end - start,
        };
        Fingerprint::new(p, &ExportOptions::default(), 30)
            .unwrap()
            .key(p, &b)
            .unwrap()
    };
    let first = key(&p, 0., 1.5);
    let next = key(&p, 1.5, 3.);
    p.edit_keyboard(0, false, true, false).unwrap();
    assert_eq!(first, key(&p, 0., 1.5));
    p.edit_keyboard(0, true, false, false).unwrap();
    assert_ne!(first, key(&p, 0., 1.5));
    assert_eq!(next, key(&p, 1.5, 3.));
    let empty = key(&p, 0., 1.5);
    p.keyboard_style.background_opacity = 0.3;
    assert_eq!(empty, key(&p, 0., 1.5));
    assert_ne!(next, key(&p, 1.5, 3.));
    p.keyboard_style.opacity = 0.;
    let none = key(&p, 1.5, 3.);
    p.show_keyboard = false;
    p.keyboard_style.opacity = 1.;
    assert_eq!(none, key(&p, 1.5, 3.));
}

#[test]
fn sparse_overlay_tracks_timeline_pixels_and_clears_the_tail() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = project(dir.path());
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=white:s=640x360:d=3:r=30",
            "-c:v",
            "libx264",
            "-threads",
            "1"
        ])
        .arg(&p.sources[0].video)
        .status()
        .unwrap()
        .success());
    p.split(0.86).unwrap();
    for (index, fill) in [0.81, 1.].into_iter().enumerate() {
        p.keyboard_style.background_opacity = fill;
        let output = dir.path().join(format!("render-{index}.mp4"));
        let options = ExportOptions {
            fps: 30,
            crf: 15,
            ..Default::default()
        };
        export(&p, &output, &options, |_| {}, &AtomicBool::new(false)).unwrap();
        let data = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-threads", "1", "-i"])
            .arg(&output)
            .args([
                "-vf",
                "crop=160:80:480:0,format=gray",
                "-f",
                "rawvideo",
                "-",
            ])
            .output()
            .unwrap();
        assert!(data.status.success());
        let frames = data.stdout.as_chunks::<12800>().0;
        assert_eq!(frames.len(), 90);
        for n in [0, 6, 9, 14, 24, 29, 37, 44, 47, 55, 66, 75, 81, 89] {
            let at = n as f64 / 30.;
            let (mut image, cr) = surface(640, 360).unwrap();
            cr.set_source_rgb(1., 1., 1.);
            cr.paint().unwrap();
            let preview_rect = preview(&cr, &p, at, (0., 0., 640., 360.));
            drop(cr);
            let bytes = image.data().unwrap();
            let mut error = 0_f64;
            let mut dark = 0;
            for (i, &v) in frames[n].iter().enumerate() {
                let k = (i / 160 * 640 + 480 + i % 160) * 4;
                let lum = 0.114 * f64::from(bytes[k])
                    + 0.587 * f64::from(bytes[k + 1])
                    + 0.299 * f64::from(bytes[k + 2]);
                error += (lum - f64::from(v)).abs();
                dark += usize::from(v < 148);
            }
            assert!(
                error / 12800. < 2.5,
                "frame {n} coverage mismatch: {} ({preview_rect:?})",
                error / 12800.
            );
            if matches!(n, 24 | 29 | 66) {
                assert!(dark > 450, "missing hint on frame {n}");
            }
            if matches!(n, 0 | 44 | 47 | 81 | 89) {
                assert_eq!(dark, 0, "stale hint on frame {n}");
            }
        }
    }
}
#[test]
fn a_high_caption_moves_the_hint_across_an_encoder_batch_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = project(dir.path());
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=white:s=640x360:d=3:r=30",
            "-c:v",
            "libx264",
            "-threads",
            "1"
        ])
        .arg(&p.sources[0].video)
        .status()
        .unwrap()
        .success());
    let mut clip = p.segments[0].clone();
    clip.duration = 0.2;
    p.segments = (0..15)
        .map(|i| {
            let mut item = clip.clone();
            item.start = f64::from(i) / 5.;
            item
        })
        .collect();
    assert_eq!(crate::export::batches(&p, 60, None).len(), 2);
    p.cues = vec![crate::project::Cue {
        start: 2.1,
        end: 2.5,
        text: "A long subtitle that overlaps the resting keycap".into(),
    }];
    p.subtitle.font_scale = 0.12;
    p.subtitle.bottom_margin = 0.8;
    let output = dir.path().join("crossing.mp4");
    let options = ExportOptions {
        fps: 60,
        crf: 15,
        ..Default::default()
    };
    export(&p, &output, &options, |_| {}, &AtomicBool::new(false)).unwrap();
    let data = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-threads", "1", "-i"])
        .arg(&output)
        .args([
            "-vf",
            "crop=100:36:540:76,format=gray",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .unwrap();
    assert!(data.status.success());
    let frames = data.stdout.as_chunks::<3600>().0;
    assert_eq!(frames.len(), 180);
    for i in [115, 125, 126, 136, 143, 144, 145, 149, 150, 151, 159, 179] {
        let at = i as f64 / 60.;
        let (_, cr) = surface(640, 360).unwrap();
        let pos = preview(&cr, &p, at, (0., 0., 640., 360.));
        let moved = (126..150).contains(&i);
        assert_eq!(
            pos.is_some_and(|(rect, _)| rect.1 > 75.),
            moved,
            "preview frame {i}"
        );
        let dark = frames[i].iter().filter(|x| **x < 170).count();
        assert_eq!(dark > 400, moved, "export frame {i}: {dark}");
    }
}
