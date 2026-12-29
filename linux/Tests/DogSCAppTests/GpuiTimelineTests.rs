use super::*;
use crate::project::Source;

#[test]
fn skimming_controls_video_hover_but_keeps_the_reference_line_and_clears_snap() {
    let (mut t, p) = fixture();
    t.set_hover_time(Some(1.5), false);
    assert_eq!(t.hover_time, Some(1.5));
    assert_eq!(t.skim, None);
    t.set_hover_time(Some(1.5), true);
    assert_eq!(t.skim, Some(1.5));
    t.set_hover_time(None, true);
    assert!(t.hover_time.is_none() && t.skim.is_none());
    t.set_snap(true);
    assert_eq!(t.magnetic(&p, 1.49, &[0.], None, Some(1.5)), 1.5);
    t.set_snap(false);
    assert_eq!(t.magnet.target(), None);
    assert_eq!(t.magnetic(&p, 1.49, &[0.], None, Some(1.5)), 1.49);
}

fn fixture() -> (TimelineState, Project) {
    let t = TimelineState::default();
    t.bounds.set(Bounds::new(
        point(px(42.), px(9.)),
        size(px(1170.), px(204.)),
    ));
    let p = Project::new(
        PathBuf::new(),
        Source {
            width: 1280,
            height: 720,
            duration: 12.,
            fps: 30.,
            ..Default::default()
        },
    );
    (t, p)
}

#[test]
fn gpui_and_cairo_use_the_same_origin_scale_anchor_and_source_snap() {
    let (mut t, mut p) = fixture();
    p.split(6.).unwrap();
    p.speed(1, 2.).unwrap();
    let x = t.view.left() + t.width() * 0.8;
    let (local, y) = t.local(point(px(x as f32 + 42.), px(43.)));
    assert!((local - x).abs() < 0.0001);
    assert_eq!(y, 34.);
    let at = t.time(&p, x);
    t.zoom(3., at / p.duration());
    assert!((t.time(&p, x) - at).abs() < 1e-7);
    t.snap = true;
    // On the 2x clip each source frame is 1/60 output seconds.
    assert!((t.time(&p, x + t.scale(&p) * 0.014) - at - 1. / 60.).abs() < 1e-7);
    assert_eq!(t.height(), 182.);
}

#[test]
fn hiding_a_lane_preserves_its_ripple_lock_and_media() {
    let (mut t, mut p) = fixture();
    p.cues.push(Cue {
        start: 7.,
        end: 9.,
        text: "字幕".into(),
    });
    toggle(&mut t.locks, Track::Subtitle);
    t.toggle_track(Track::Subtitle);
    assert!(!t
        .rows(&p, Tab::Clip)
        .iter()
        .any(|r| r.tab == Track::Subtitle));
    assert!(t.locked(Tab::Subtitle));
    let mut changed = p.clone();
    changed.trim(0, 2., 12.).unwrap();
    assert!(t.check_tracks(&p, &changed).is_err());
    t.toggle_track(Track::Clip);
    assert!(t.waves_only);
    assert!(t.rows(&p, Tab::Clip).iter().any(|r| r.tab == Track::Clip));
    t.reset_tracks();
    assert!(!t.waves_only);
    assert!(t.locked(Tab::Subtitle));
    toggle(&mut t.locks, Track::Subtitle);
    assert!(t.check_tracks(&p, &changed).is_ok());
}

#[test]
fn linked_clipboard_paste_reuses_source_and_restores_relative_cue_times() {
    let (_, mut p) = fixture();
    p.split(4.).unwrap();
    p.cues.push(Cue {
        start: 1.,
        end: 2.,
        text: "字幕".into(),
    });
    let Selection::Clip(first) = Selection::capture(&p, Track::Clip, None, 0) else {
        panic!()
    };
    clipboard::insert_clip(&mut p, *first, 0).unwrap();
    assert_eq!(p.sources.len(), 1);
    assert_eq!(p.duration(), 16.);
    assert_eq!(p.cues.len(), 2);
    assert_eq!((p.cues[1].start, p.cues[1].end), (5., 6.));
}

#[test]
fn scroll_reveals_bottom_lane_and_follow_respects_pan() {
    let (mut t, p) = fixture();
    t.zoom(3., 0.);
    t.reveal_selected(&p, Tab::Sound);
    t.follow(&p, 8., true);
    assert!(t.scroll.get() > 0.);
    assert!(t.view.start <= 8. / 12. && t.view.start + t.view.span >= 8. / 12.);
    t.gesture = Some(Gesture::Pan(100., t.view.start));
    let previous = t.view.start;
    t.reveal_selected(&p, Tab::Clip);
    t.follow(&p, 0., true);
    assert_eq!(t.view.start, previous);
    assert_eq!(t.scroll.get(), 0.);
}

fn set_bounds(t: &mut TimelineState, scale: f32, width: f32, height: f32) {
    t.ui_scale = Some(scale);
    t.bounds.set(Bounds::new(
        point(px(31.), px(47.)),
        size(px(width * scale), px((height - TOOLBAR) * scale)),
    ));
}

#[test]
fn window_zoom_and_panel_height_preserve_scrub_time_and_reveal_full_selected_lane() {
    let (mut t, p) = fixture();
    for scale in [0.7, 1., 1.25, 1.5, 2.] {
        for (width, height) in [(850., 125.), (1170., 240.), (1920., 650.), (3840., 960.)] {
            set_bounds(&mut t, scale, width, height);
            t.reveal_selected(&p, Tab::Clip);
            let rows = t.rows(&p, Tab::Clip);
            let main = rows.iter().find(|r| r.tab == Track::Clip).unwrap();
            let top = main.top - t.scroll.get();
            assert!(top >= RULER_HEIGHT - 1e-4);
            assert!(top + main.height <= t.height() + 1e-4);
            assert_eq!(t.scrollbar(&rows).is_some(), height < 200.);
            let logical_x = t.view.left() + t.width() * 0.42;
            let logical_y = top + main.height / 2.;
            let screen = point(
                px(31. + logical_x as f32 * scale),
                px(47. + logical_y as f32 * scale),
            );
            let (x, y) = t.local(screen);
            assert!(main.contains(y + t.scroll.get()));
            assert!((t.time(&p, x) - 0.42 * p.duration()).abs() < 1e-4);
            let overview = point(screen.x, t.bounds.get().bottom() - px(scale * 10.));
            assert!(t.local(overview).1 >= t.height());
        }
    }
}

#[test]
fn resized_tracks_preserve_preferred_height_after_compaction_and_keep_grips_on_the_correct_lane() {
    let (mut t, p) = fixture();
    set_bounds(&mut t, 1.5, 1280., 640.);
    t.view.set_height(Track::Clip, Some(205.));
    t.view.set_height(Track::Zoom, Some(100.));
    let rows = t.rows(&p, Tab::Clip);
    let zoom = rows.iter().find(|r| r.tab == Track::Zoom).unwrap();
    assert!(t.resize_edge(&rows, 15., zoom.top - 0.2) == Some(Track::Clip));
    assert!(t.resize_edge(&rows, 15., zoom.top + zoom.height + 0.2) == Some(Track::Zoom));
    assert!(t.resize_edge(&rows, 150., zoom.top).is_none());
    set_bounds(&mut t, 1.5, 1280., 125.);
    t.reveal_selected(&p, Tab::Zoom);
    let rows = t.rows(&p, Tab::Zoom);
    let bar = t.scrollbar(&rows).unwrap();
    assert!((bar.top + bar.height - t.height()).abs() < 1e-6);
    assert!((t.scroll.get() - bar.limit).abs() < 1e-6);
    set_bounds(&mut t, 1.5, 1280., 640.);
    t.reveal_selected(&p, Tab::Zoom);
    assert_eq!(t.scroll.get(), 0.);
    assert_eq!(t.fitted_view().height(Track::Clip), 205.);
    assert_eq!(t.fitted_view().height(Track::Zoom), 100.);
    t.view.set_height(Track::Clip, None);
    assert_eq!(t.view.height(Track::Clip), 73.);
}

#[path = "EditorTimelineMultiSelectionTests.rs"]
mod multi_selection;

#[path = "EditorEffectTransferTests.rs"]
mod group_clipboard;
#[path = "TimelineReorderProjectionTests.rs"]
mod group_drag;
#[path = "EditorTimelineMagneticSnapTests.rs"]
mod magnetic_snap;
#[path = "EditorTimelineOverviewTests.rs"]
mod overview_controls;
#[path = "EditorTimelineMarkerTests.rs"]
mod recording_markers;
