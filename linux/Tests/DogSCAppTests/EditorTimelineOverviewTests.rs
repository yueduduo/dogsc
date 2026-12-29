use super::*;
use overview::Part;

#[test]
fn opposite_edge_is_fixed_and_both_grips_survive_at_4096x() {
    let mut v = View::default();
    let left = v.left();
    let map = v.overview(1000.);
    assert_eq!(map.part(left + 4.), Part::Leading);
    let drag = map.press(left + 4., left, false);
    assert_eq!(drag.update(&mut v, left + 504.), None);
    assert_eq!((v.start, v.span), (0.5, 0.5));
    drag.update(&mut v, left + 1024.);
    assert_eq!(v.span, View::MIN_SPAN);
    assert_eq!(v.start + v.span, 1.);
    let map = v.overview(1000.);
    assert_eq!(map.part(left + 981.), Part::Leading);
    assert_eq!(map.part(left + 990.), Part::Body);
    assert_eq!(map.part(left + 997.), Part::Trailing);
    map.press(left + 990., left, false).update(&mut v, left);
    assert_eq!(v.start, 0.);
    let map = v.overview(1000.);
    let tail = map.press(left + 17., left, false);
    tail.update(&mut v, left + 267.);
    assert_eq!((v.start, v.span), (0., 0.25 + View::MIN_SPAN));
}

#[test]
fn overview_pan_has_no_press_jump_and_scrubbing_recenters() {
    let mut v = View::default();
    let left = v.left();
    v.zoom(2., 0.5);
    let map = v.overview(1000.);
    let pan = map.press(left + 400., left, false);
    assert_eq!(pan.update(&mut v, left + 400.), None);
    assert_eq!(v.start, 0.375);
    pan.update(&mut v, left + 525.);
    assert_eq!(v.start, 0.5);
    let click = map.press(left + 200., left, false);
    assert_eq!(click.update(&mut v, left + 200.), None);
    assert!((v.start - 0.075).abs() < 1e-9);
    let seek = map.press(left + 400., left, true);
    assert_eq!(seek.update(&mut v, left + 600.), Some(0.6));
    assert_eq!(v.start, 0.475);
}

#[test]
fn panel_and_screen_scale_preserve_visible_time_span_after_overview_edit() {
    let (mut t, p) = fixture();
    let x = t.view.left();
    let width = t.width();
    let grip = t.view.overview(width).press(x + 2., x, false);
    grip.update(&mut t.view, x + 2. + width * 0.625);
    for (zoom, w, h) in [(0.7, 850., 125.), (1., 1170., 764.), (2., 1900., 660.)] {
        set_bounds(&mut t, zoom, w, h);
        t.reveal_selected(&p, Tab::Clip);
        assert_eq!(t.time(&p, x), 7.5);
        assert_eq!(t.time(&p, x + t.width()), 12.);
    }
}
