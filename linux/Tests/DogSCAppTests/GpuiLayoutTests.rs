use super::*;
fn window(w: f32, h: f32) -> Size<Pixels> {
    size(px(w), px(h))
}
fn layout() -> Layout {
    Layout {
        prefs: Preferences::default(),
        zoom: 1.,
        drag: None,
    }
}
fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.01, "{a} vs {b}");
}
#[test]
fn standard_geometry_matches_the_reference_capture() {
    let l = layout();
    let s = l.sections(window(1170., 765.), false, true, true);
    assert_eq!(
        (s.left, s.right, s.monitor, s.timeline, s.preview),
        (222., 241., 662., 240., 402.)
    );
    assert_eq!(l.initial_size(window(1920., 1080.)), window(1170., 765.));
    assert_eq!(l.initial_size(window(1024., 600.)), window(988., 544.));
}
#[test]
fn physical_minimum_tracks_fractional_and_double_density() {
    let display = window(1440., 900.);
    assert_eq!(physical_minimum(display, 1.25), window(750., 488.));
    assert_eq!(physical_minimum(display, 1.5), window(900., 585.));
    assert_eq!(physical_minimum(display, 2.), window(1200., 780.));
    let small = window(512., 300.);
    assert_eq!(physical_minimum(small, 2.), window(1024., 600.));
    assert_eq!(layout().initial_size(small), small);
}
#[test]
fn assistant_and_library_have_independent_widths() {
    let mut l = layout();
    l.prefs.assistant = 368.;
    l.prefs.left = 315.;
    let win = window(1270., 765.);
    assert_eq!(l.sections(win, true, true, true).left, 368.);
    assert_eq!(l.sections(win, false, true, true).left, 315.);
    assert_eq!(
        l.sections(win, false, false, true).monitor,
        1270. - RAIL - RIGHT
    );
    assert_eq!(l.sections(win, true, false, false).monitor, 1270. - RAIL);
    assert_eq!(l.sections(win, true, true, true).left, 368.);
}
#[test]
fn shrinking_and_growing_preserves_preferred_sizes() {
    let mut l = layout();
    l.prefs.left = 388.;
    l.prefs.right = 470.;
    l.prefs.timeline = 510.;
    let wide = window(1920., 1200.);
    for (w, h) in [
        (512., 300.),
        (600., 390.),
        (850., 555.),
        (1024., 600.),
        (1366., 768.),
        (1920., 1080.),
        (3840., 2160.),
    ] {
        for scale in [0.7_f32, 1., 1.25, 1.5, 1.75, 2.] {
            let win = window(w, h);
            l.zoom = scale.min(max_zoom(win));
            let s = l.sections(win, false, true, true);
            assert!(
                s.left >= 199.99 && s.right >= 217.99 && s.monitor >= 354.99 && s.preview >= 201.99
            );
            close((RAIL + s.left + s.monitor + s.right) * l.zoom, w);
            close((BAR + s.preview + TRANSPORT + s.timeline) * l.zoom, h);
        }
    }
    l.zoom = 1.;
    let s = l.sections(wide, false, true, true);
    assert_eq!((s.left, s.right, s.timeline), (388., 470., 510.));
}
#[test]
fn dragged_edge_yields_before_its_neighbour() {
    let mut l = layout();
    let win = window(1170., 765.);
    l.prefs.right = 388.;
    let start = l.sections(win, false, true, true);
    l.resize(Resize::begin(Edge::Left, 0., start), 5000., win, false);
    let s = l.sections(win, false, true, true);
    close(s.right, 388.);
    close(s.monitor, MIN_CANVAS);
    l.prefs.left = 335.;
    let start = l.sections(win, false, true, true);
    l.resize(Resize::begin(Edge::Right, 0., start), -5000., win, false);
    l.resize(Resize::begin(Edge::Timeline, 0., start), 1000., win, false);
    let s = l.sections(win, false, true, true);
    close(s.left, 335.);
    close(s.monitor, MIN_CANVAS);
    close(s.timeline, 125.);
}
#[test]
fn starting_drag_after_automatic_fit_keeps_the_opposite_edge_fixed() {
    let mut l = layout();
    let win = window(900., 630.);
    l.prefs.assistant = 460.;
    l.prefs.right = 399.;
    let before = l.sections(win, true, true, true);
    let drag = Resize::begin(Edge::Left, 300., before);
    l.drag = Some(drag);
    let pressed = l.sections(win, true, true, true);
    close(pressed.left, before.left);
    close(pressed.right, before.right);
    l.resize(drag, 290., win, true);
    let after = l.sections(win, true, true, true);
    close(after.left, before.left - 10.);
    close(after.right, before.right);
    close(l.prefs.left, LEFT);
}
#[test]
fn scale_is_scoped_to_each_render() {
    assert_eq!(ui(12.), px(12.));
    {
        let _outer = ScaleGuard(RENDER_ZOOM.replace(1.5));
        assert_eq!(ui(12.), px(18.));
        {
            let _inner = ScaleGuard(RENDER_ZOOM.replace(2.));
            assert_eq!(ui(12.), px(24.));
        }
        assert_eq!(ui(12.), px(18.));
    }
    assert_eq!(ui(12.), px(12.));
    close(max_zoom(window(1700., 1110.)), 2.);
    close(max_zoom(window(850., 555.)), 1.);
    close(max_zoom(window(1280., 555.)), 1.);
}
#[test]
fn partial_preferences_keep_defaults() {
    let prefs: Preferences = serde_json::from_str(r#"{"requested":1.25,"left":364}"#).unwrap();
    assert_eq!(
        (
            prefs.requested,
            prefs.left,
            prefs.assistant,
            prefs.right,
            prefs.timeline
        ),
        (1.25, 364., AI, RIGHT, TIMELINE)
    );
}
#[test]
fn zoom_at_window_limit_keeps_preferred_scale() {
    let mut l = layout();
    for _ in 0..12 {
        l.step_zoom(1, 2.);
    }
    close(l.prefs.requested, 2.);
    let cap = max_zoom(window(600., 390.));
    l.zoom = cap;
    l.step_zoom(1, cap);
    close(l.prefs.requested, 2.);
    close(l.zoom, cap);
    l.step_zoom(0, cap);
    close(l.prefs.requested, 1.);
    close(l.zoom, cap);
}
