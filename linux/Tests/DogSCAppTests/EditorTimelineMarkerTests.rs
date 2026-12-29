use super::*;
use marker_edit::{open_range, range_project, Press};

#[test]
fn accepting_generated_name_keeps_empty_note_and_empty_input_removes_existing_note() {
    let (_, p) = fixture();
    let mut m = p.new_marker(2., Some(1.), String::new());
    assert!(marker_edit::changed_name(&m, &m.label()).is_none());
    assert!(marker_edit::changed_name(&m, "  ").is_none());
    assert_eq!(
        marker_edit::changed_name(&m, "  镜头  1 🐕  ").as_deref(),
        Some("镜头  1 🐕")
    );
    m.name = "第一幕".into();
    assert!(marker_edit::changed_name(&m, "第一幕").is_none());
    assert_eq!(marker_edit::changed_name(&m, ""), Some(String::new()));
}

#[test]
fn inline_field_tracks_caption_on_zoom_and_stops_before_next_handle() {
    let (mut t, mut p) = fixture();
    let i = p.put_marker(p.new_marker(2., Some(5.), String::new()));
    p.put_marker(p.new_marker(4., None, "旁白".into()));
    for z in [0.7, 1., 1.5, 2.] {
        set_bounds(&mut t, z, 1170., 240.);
        for level in [0., 2.] {
            t.view.zoom(level, 3. / p.duration());
            let placed = t.marker_field_bounds(&p, i).unwrap();
            let (x, y) = t.local(placed.origin);
            // At 4× the marker's left grip is outside the viewport.
            let start = (2. - t.view.start * p.duration()).max(0.);
            let stop = 4. - t.view.start * p.duration();
            assert!((x - (t.view.left() + start * t.scale(&p) + 2.25)).abs() < 1e-4);
            assert!((y + markers::HEIGHT).abs() < 1e-4);
            assert!((f32::from(placed.bottom() - t.bounds.get().top())).abs() < 1e-4);
            let (right, _) = t.local(placed.top_right());
            assert!((right - (t.view.left() + stop * t.scale(&p) - 7.5)).abs() < 1e-4);
        }
    }
}

#[test]
fn compact_inline_backdrop_stays_inside_visible_strip_without_moving_marker() {
    let (t, mut p) = fixture();
    p.put_marker(p.new_marker(0., None, String::new()));
    p.put_marker(p.new_marker(6., Some(0.04), String::new()));
    p.put_marker(p.new_marker(p.duration(), None, String::new()));
    let original = p.markers.clone();
    for i in 0..3 {
        let field = t.marker_field_bounds(&p, i).unwrap();
        let (x, _) = t.local(field.origin);
        assert!(x >= t.view.left());
        assert!(x + 43.5 <= t.width() + t.view.left());
        assert_eq!(field.size.width, px(43.5));
    }
    assert_eq!(p.markers, original);
    assert!(t.marker_field_bounds(&p, 3).is_none());
}

#[test]
fn point_to_range_and_grips_cross_the_fixed_tip_in_either_direction() {
    assert_eq!(open_range(2., 12.), (2., 4.));
    assert_eq!(open_range(11., 12.), (9., 11.));
    assert_eq!(open_range(0.2, 1.), (0.2, 1.));
    assert_eq!(open_range(0.8, 1.), (0., 0.8));
    let point = Press::new(0, 4., 4., 4., 100., true);
    assert_eq!(point.edges(2., 12.), (2., 4.));
    assert_eq!(point.edges(13., 12.), (4., 12.));
    let right = Press::new(0, 4., 6., 6.02, 100., false);
    let left = Press::new(0, 4., 6., 4.03, 100., false);
    assert_eq!(right.edges(1., 12.), (1., 4.));
    assert_eq!(left.edges(9., 12.), (6., 9.));
    let body = Press::new(0, 4., 6., 5.2, 100., false);
    assert_eq!(body.edges(-1., 12.), (0., 2.));
    assert_eq!(body.edges(11., 12.), (10., 12.));
}

#[test]
fn half_frame_toggle_overlap_hit_testing_and_loop_use_output_seconds() {
    let (mut t, mut p) = fixture();
    p.split(4.).unwrap();
    p.speed(1, 2.).unwrap();
    assert_eq!(p.duration(), 8.);
    p.put_marker(p.new_marker(3., Some(7.), String::new()));
    p.put_marker(p.new_marker(6., None, "内层".into()));
    assert_eq!(p.markers[0].label(), "标记 1");
    assert_eq!(markers::current(&p, 3.015), Some(0));
    assert_eq!(markers::current(&p, 3.018), None);
    assert_eq!(markers::current(&p, 6.008), Some(1));
    assert_eq!(markers::current(&p, 6.010), None);
    assert_eq!(markers::hit(&p, 6.04, 100.), Some(1));
    assert_eq!(markers::hit(&p, 6.10, 100.), Some(0));
    assert_eq!(markers::hit(&p, 2.91, 100.), None);
    t.markers.selected = Some(1);
    assert_eq!(t.marker_loop(&p), None);
    t.markers.selected = Some(0);
    assert_eq!(t.marker_loop(&p), Some((3., 8.)));
    t.clear_selection();
    assert_eq!(t.marker_loop(&p), None);
}

#[test]
fn preview_extracts_trimmed_frames_and_attached_cues_across_a_speed_cut() {
    let (_, mut p) = fixture();
    p.split(4.).unwrap();
    p.speed(1, 2.).unwrap();
    p.segments[1].crop = Some([0.1, 0.25, 0.5, 0.3]);
    p.cues.push(Cue {
        start: 2.,
        end: 5.,
        text: "起点".into(),
    });
    let draft = range_project(&p, 3., 6.).unwrap();
    assert_eq!(draft.duration(), 3.);
    assert_eq!(draft.segments.len(), 2);
    assert_eq!(draft.segments[0].start, 3.);
    assert_eq!(draft.segments[0].duration, 1.);
    assert_eq!(draft.segments[1].start, 4.);
    assert_eq!(draft.segments[1].duration, 4.);
    assert_eq!(draft.segments[1].speed, 2.);
    assert_eq!(draft.segments[1].crop, p.segments[1].crop);
    assert_eq!((draft.cues[0].start, draft.cues[0].end), (0., 2.));
    assert_eq!(draft.locate(2.), (1, 6.));
    assert_eq!(p.duration(), 8.);
    assert!(range_project(&p, 2., 2.).is_none());
    draft.validate().unwrap();
}

#[test]
fn short_panel_keeps_marker_and_entire_selected_lane_reachable_at_any_zoom() {
    let (mut t, mut p) = fixture();
    let i = p.put_marker(p.new_marker(2., Some(2.), "开场".into()));
    for scale in [0.7, 1., 1.5, 2.] {
        set_bounds(&mut t, scale, 850., 125. - markers::HEIGHT as f32);
        t.reveal_selected(&p, Tab::Clip);
        let rows = t.rows(&p, Tab::Clip);
        let main = rows.iter().find(|r| r.tab == Track::Clip).unwrap();
        let top = main.top - t.scroll.get();
        assert!(top >= RULER_HEIGHT - 1e-4);
        assert!(top + main.height <= t.height() + 1e-4);
        let x = t.view.left() + t.scale(&p) * 3.;
        assert_eq!(t.marker_hit(&p, x, -5.), Some(i));
        assert_eq!(t.marker_hit(&p, x, 0.), None);
        assert_eq!(t.marker_hit(&p, x, -markers::HEIGHT - 1.), None);
    }
}

#[test]
fn editing_duplicate_updates_all_heads_while_looping_only_selection() {
    let (mut t, mut p) = fixture();
    p.split(4.).unwrap();
    p.put_marker(p.new_marker(2., Some(1.), "入场".into()));
    let Selection::Clip(first) = Selection::capture(&p, Track::Clip, None, 0) else {
        panic!()
    };
    clipboard::insert_clip(&mut p, *first, 0).unwrap();
    assert_eq!(p.markers.len(), 2);
    assert_eq!(p.markers[0].id, p.markers[1].id);
    let mut moved = p.markers[1].clone();
    moved.time = 7.;
    moved.duration = Some(1.5);
    let index = p.put_marker(moved);
    assert_eq!(p.markers[0].time, 3.);
    t.markers.selected = Some(index);
    assert_eq!(t.marker_loop(&p), Some((7., 8.5)));
    p.rename_marker(index, "第二节".into());
    assert!(p.markers.iter().all(|m| m.label() == "第二节"));
    p.remove_marker(index);
    assert!(p.markers.is_empty());
    assert_eq!(t.marker_loop(&p), None);
}
