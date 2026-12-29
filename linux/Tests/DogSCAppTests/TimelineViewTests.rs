use super::*;
use crate::project::AudioClip;

fn project() -> Project {
    Project::new(
        PathBuf::new(),
        Source {
            width: 1920,
            height: 1080,
            duration: 10.,
            fps: 30.,
            ..Default::default()
        },
    )
}

fn drag(tab: Tab, action: Action, delta: f64) -> Drag {
    Drag {
        index: 0,
        tab,
        action,
        start: 1.,
        end: 5.,
        press_time: 2.,
        delta,
    }
}

#[test]
fn zoom_keeps_time_under_pointer_and_clamps_scroll() {
    let mut view = View::default();
    let x = LEFT + 650.;
    let focus = view.time(x, 1000., 20.);
    view.zoom(4., focus / 20.);
    assert!((view.time(x, 1000., 20.) - focus).abs() < 1e-9);
    assert_eq!(view.span, 1. / 16.);
    view.zoom(8., 1.);
    assert_eq!(view.start + view.span, 1.);
    view.zoom(0., 0.5);
    assert_eq!(view.start, 0.);
    assert_eq!(view.span, 1.);
}

#[test]
fn dragging_cues_preserves_duration_and_reorders_selection() {
    let mut p = project();
    p.cues = vec![
        Cue {
            start: 1.,
            end: 5.,
            text: "a".into(),
        },
        Cue {
            start: 5.,
            end: 6.,
            text: "b".into(),
        },
    ];
    let (time, selection) = drag(Tab::Subtitle, Action::Move, 12.)
        .apply(&mut p)
        .unwrap();
    assert_eq!(selection, Some(1));
    assert_eq!(time, 8.);
    assert_eq!(p.cues[1].text, "a");
    assert_eq!(at_time(&p, Tab::Subtitle, 7.), Some((1, 6., 10.)));
    assert_eq!(drag(Tab::Subtitle, Action::Out, 8.).range(10.), (1., 10.));
    p.validate().unwrap();
}

#[test]
fn audio_trim_offsets_source_by_playback_speed_and_limits_fades() {
    let mut p = project();
    p.audio_clips.push(AudioClip {
        path: "x.wav".into(),
        start: 1.,
        end: 5.,
        source_start: 0.5,
        speed: 1.5,
        volume: 1.,
        kind: "music".into(),
        fade_in: 2.,
        fade_out: 3.,
    });
    drag(Tab::Sound, Action::In, 3.).apply(&mut p).unwrap();
    let audio = &p.audio_clips[0];
    assert_eq!((audio.start, audio.end, audio.source_start), (4., 5., 5.));
    assert_eq!((audio.fade_in, audio.fade_out), (1., 1.));
    p.validate().unwrap();
}

#[test]
fn clip_trim_uses_source_seconds_and_reorder_keeps_media() {
    let mut p = project();
    p.speed(0, 2.).unwrap();
    let mut trim = drag(Tab::Clip, Action::In, 1.);
    trim.start = 0.;
    trim.apply(&mut p).unwrap();
    assert_eq!(p.segments[0].start, 2.);
    assert_eq!(p.duration(), 4.);
    p.split(1.).unwrap();
    let reorder = drag(Tab::Clip, Action::Reorder, 1.);
    reorder.apply(&mut p).unwrap();
    assert_eq!(p.segments[0].start, 4.);
    assert_eq!(p.segments[1].start, 2.);
    p.validate().unwrap();
}
