use super::*;
use crate::{keyboard::Event, project::Source};
use std::prelude::v1::test;

fn fixture() -> Project {
    let mut p = Project::new(
        PathBuf::new(),
        Source {
            width: 1280,
            height: 720,
            duration: 8.,
            fps: 30.,
            keyboard: vec![
                Event {
                    time: 0.6,
                    activity: Activity::Typing,
                },
                Event {
                    time: 1.2,
                    activity: Activity::Typing,
                },
                Event {
                    time: 3.,
                    activity: Activity::Copy,
                },
                Event {
                    time: 5.,
                    activity: Activity::Save,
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
fn keyboard_lane_is_a_separate_session_setting_and_hiding_it_keeps_the_hint() {
    let mut p = fixture();
    let mut t = TimelineState::for_project(&p);
    assert!(!t
        .rows(&p, Tab::Clip)
        .iter()
        .any(|r| r.tab == Track::Keyboard));
    assert!(p.keyboard_hint(0.9).is_some());
    t.toggle_track(Track::Keyboard);
    assert!(t.rows(&p, Tab::Keyboard)[0].tab == Track::Keyboard);
    assert!(lanes(&p, Track::Clip, &[])[0].tab == Track::Keyboard);
    t.toggle_track(Track::Keyboard);
    assert!(!t
        .rows(&p, Tab::Keyboard)
        .iter()
        .any(|r| r.tab == Track::Keyboard));
    assert!(p.keyboard_hint(0.9).is_some());
    t.reset_tracks();
    p.show_keyboard = false;
    assert!(t.rows(&p, Tab::Clip)[0].tab == Track::Keyboard);
    let before = p.keyboard_clips();
    for i in (0..before.len()).rev() {
        apply(&mut p, i, before[i], KeyAction::Remove, 0.).unwrap();
    }
    assert!(p.keyboard_clips().is_empty());
    assert!(t.rows(&p, Tab::Clip)[0].tab == Track::Keyboard);
    p.sources[0].keyboard = Default::default();
    assert!(!t
        .rows(&p, Tab::Keyboard)
        .iter()
        .any(|r| r.tab == Track::Keyboard));
}

#[test]
fn keyboard_timing_seek_and_hit_testing_scale_with_the_timeline() {
    let p = fixture();
    let clips = p.keyboard_clips();
    assert_eq!(clips.len(), 3);
    for clip in &clips {
        let point = (clip.start + clip.end) / 2.;
        assert_eq!(seek_target(*clip, point), point);
        assert_eq!(seek_target(*clip, 0.), clip.start + 0.39);
    }
    for width in [850., 1170., 1920.] {
        for zoom in [0.7, 1., 2.] {
            let mut t = TimelineState {
                ui_scale: Some(zoom),
                ..Default::default()
            };
            t.bounds.set(Bounds::new(
                point(px(11.), px(66.)),
                size(px(width * zoom), px(190. * zoom)),
            ));
            for level in [0., 1., 3.] {
                t.view.zoom(level, 0.4);
                let scale = t.scale(&p);
                let at = 3.2;
                let x = t.view.left() + (at - t.view.start * p.duration()) * scale;
                let (local, _) = t.local(point(px(11. + x as f32 * zoom), px(89.)));
                let observed = t.view.time(local, t.width(), p.duration());
                assert!((observed - at).abs() < 0.00001);
                assert_eq!(keyboard_hit(&clips, observed, scale, None).unwrap().0, 1);
            }
        }
    }
    assert!(keyboard_hit(&clips, 2.8, 10., None).is_none());
    assert_eq!(keyboard_hit(&clips, 2.8, 10., Some(1)).unwrap().0, 1);
}

#[test]
fn keyboard_clip_actions_do_not_modify_media_or_stale_targets() {
    let mut p = fixture();
    let old = p.clone();
    let first = p.keyboard_clips()[0];
    let sounds = p.keyboard_sounds();
    assert_eq!(
        apply(&mut p, 0, first, KeyAction::Show, 0.).unwrap(),
        Some(0)
    );
    assert!(p.keyboard_hint(0.95).is_none());
    assert_eq!(p.keyboard_sounds(), sounds);
    assert!(apply(&mut p, 0, first, KeyAction::Remove, 0.).is_err());
    let hidden = p.keyboard_clips()[0];
    apply(&mut p, 0, hidden, KeyAction::Mute, 0.).unwrap();
    assert!(p
        .keyboard_sounds()
        .iter()
        .all(|s| s.activity != Activity::Typing));
    let shortcut = p.keyboard_clips()[1];
    assert!(apply(&mut p, 1, shortcut, KeyAction::Mute, 3.1).is_err());
    apply(&mut p, 1, shortcut, KeyAction::Remove, 3.1).unwrap();
    assert_eq!(p.keyboard_clips().len(), 2);
    let mut t = TimelineState::default();
    t.locks.push(Track::Clip);
    t.check_tracks(&old, &p).unwrap();
    t.locks.push(Track::Keyboard);
    assert!(t.check_tracks(&old, &p).is_err());
    assert!(t.check_tracks(&p, &old).is_err());
    assert_eq!(old.keyboard_clips()[0], first);
    assert!(old.keyboard_hint(0.95).is_some());
}

#[test]
fn keyboard_split_and_edge_drag_have_one_edit_target_and_keep_main_duration() {
    let mut p = fixture();
    let duration = p.duration();
    let first = p.keyboard_clips()[0];
    assert!(apply(&mut p, 0, first, KeyAction::Split, first.start + 0.01).is_err());
    assert_eq!(
        apply(&mut p, 0, first, KeyAction::Split, 1.).unwrap(),
        Some(1)
    );
    let clips = p.keyboard_clips();
    assert_eq!(clips.len(), 4);
    assert_eq!(clips[0].end, clips[1].start);
    let mut drag = Drag {
        tab: Track::Keyboard,
        index: 1,
        start: clips[1].start,
        end: clips[1].end,
        press_time: clips[1].end,
        action: Action::Out,
        delta: 100.,
    };
    drag.delta = bounded_delta(&p, drag);
    let limits = p.keyboard_limits(1).unwrap();
    assert!((drag.range(duration).1 - limits.1).abs() < 1e-8);
    drag.delta = -0.1;
    let (_, selected) = drag.apply(&mut p).unwrap();
    assert_eq!(selected, Some(1));
    assert!((p.keyboard_clips()[1].end - clips[1].end + 0.1).abs() < 1e-8);
    assert_eq!(p.duration(), duration);
    assert_eq!(p.segments.len(), 1);
    assert_eq!(p.keyboard_clips()[0], clips[0]);
}
