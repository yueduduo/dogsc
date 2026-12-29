use super::*;
use snapping::Magnet;

#[test]
fn capture_release_and_modifier_bypass_use_logical_pixels_and_one_target_cache() {
    let mut m = Magnet::default();
    let unused = || panic!("a gesture reuses its committed target list");
    assert_eq!(
        m.resolve(1.92, &[0.], None, 100., false, || vec![2., f64::NAN, 2.]),
        1.92
    );
    assert_eq!(m.resolve(1.94, &[0.], None, 100., false, unused), 2.);
    assert_eq!(m.resolve(2.13, &[0.], None, 100., false, unused), 2.);
    assert_eq!(m.resolve(2.15, &[0.], None, 100., false, unused), 2.15);
    assert_eq!(m.target(), None);
    assert_eq!(m.resolve(2.06, &[0.], None, 100., false, unused), 2.);
    assert_eq!(m.resolve(2.01, &[0.], None, 100., true, unused), 2.01);
    assert_eq!(m.target(), None);
}

#[test]
fn dense_tips_damp_jitter_and_the_initial_alignment_must_first_escape() {
    let mut m = Magnet::default();
    let snap =
        |m: &mut Magnet, x| m.resolve(x, &[0.], Some(2.), 100., false, || vec![2., 2.06, 2.12]);
    assert_eq!(snap(&mut m, 1.995), 1.995);
    assert_eq!(snap(&mut m, 2.01), 2.06);
    assert_eq!(snap(&mut m, 2.092), 2.06);
    assert_eq!(snap(&mut m, 2.111), 2.12);
    assert_eq!(snap(&mut m, 2.4), 2.4);
    assert_eq!(snap(&mut m, 2.01), 2.);
}

#[test]
fn trailing_edge_alignment_never_reports_an_unreachable_constraint() {
    let mut m = Magnet::default();
    let result = m.resolve(3.04, &[0., 2.], Some(1.), 100., false, || vec![5.]);
    assert_eq!(result, 3.);
    assert_eq!(m.target(), Some(5.));
    m.validate(&[3., 5.]);
    assert_eq!(m.target(), Some(5.));
    m.validate(&[2.8, 4.8]);
    assert_eq!(m.target(), None);
}

#[test]
fn clip_excludes_itself_and_aligns_to_either_marker_endpoint_or_playhead() {
    let (mut t, mut p) = fixture();
    t.snap = true;
    p.cues.push(Cue {
        start: 1.,
        end: 2.,
        text: "内容".into(),
    });
    p.put_marker(p.new_marker(4., Some(1.5), String::new()));
    let drag = Drag {
        tab: Track::Subtitle,
        index: 0,
        action: Action::Move,
        start: 1.,
        end: 2.,
        press_time: 1.5,
        delta: 0.,
    };
    t.gesture = Some(Gesture::Edit(drag));
    let delta =
        |t: &mut TimelineState, at| t.drag_delta(&p, drag, t.view.left() + t.scale(&p) * at, 8.);
    assert!((delta(&mut t, 2.53) - 1.03).abs() < 1e-6);
    assert_eq!(t.magnet.target(), None);
    assert_eq!(delta(&mut t, 3.54), 2.);
    assert_eq!(t.magnet.target(), Some(4.));
    assert_eq!(delta(&mut t, 5.98), 4.5);
    assert_eq!(t.magnet.target(), Some(5.5));
    assert_eq!(delta(&mut t, 8.49), 7.);
    assert_eq!(t.magnet.target(), Some(8.));
}

#[test]
fn scrub_uses_raw_distance_before_frame_rounding_and_shift_disables_both() {
    let (mut t, mut p) = fixture();
    t.snap = true;
    p.put_marker(p.new_marker(4.013, None, String::new()));
    t.zoom(6., 4. / p.duration());
    let x = t.view.left() + (4.013 - t.view.start * p.duration()) * t.scale(&p);
    assert_eq!(t.scrub_time(&p, x + 6.), 4.013);
    t.bypass = true;
    assert!((t.scrub_time(&p, x + 6.) - 4.013 - 6. / t.scale(&p)).abs() < 1e-6);
    assert_eq!(t.magnet.target(), None);
    t.bypass = false;
    assert_eq!(t.scrub_time(&p, x + 8.), 4.);
}
