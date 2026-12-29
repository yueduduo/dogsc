use super::{
    multi_selection::{primary, sequence},
    reorder::Movement,
    *,
};

fn drag(tab: Track, index: usize, delta: f64) -> Drag {
    Drag {
        tab,
        index,
        start: 3.,
        end: 6.,
        press_time: 4.,
        delta,
        action: if tab == Track::Clip {
            Action::Reorder
        } else {
            Action::Move
        },
    }
}

#[test]
fn moving_block_waits_for_neighbour_midpoint_and_keeps_crops_and_attached_rows() {
    let (_, mut p) = sequence();
    p.segments[2].crop = Some([0.2, 0.3, 0.4, 0.5]);
    let mut group = MultiSelection::single((Track::Clip, 1));
    group.add((Track::Clip, 2));
    group.add((Track::Subtitle, 2));
    assert!(Movement::resolve(&p, &group, drag(Track::Clip, 1, 1.4)).is_none());
    let d = drag(Track::Clip, 1, 1.6);
    let projected = Movement::resolve(&p, &group, d)
        .unwrap()
        .project(&p, &group, d);
    let out = &projected.project;
    assert_eq!(out.segments[3], p.segments[2]);
    assert_eq!(out.segments[1], p.segments[3]);
    assert_eq!(primary(&projected.selected), [2, 3]);
    assert!(projected.selected.contains((Track::Subtitle, 3)));
    assert_eq!(out.cues[3].text, "7");
    assert_eq!(out.cues[3].start, 10.);
    assert_eq!(p.cues[2].start, 7.);
    out.validate().unwrap();
}

#[test]
fn disjoint_clips_form_one_block_without_mutating_the_original() {
    let (mut timeline, p) = sequence();
    let mut selected = MultiSelection::single((Track::Clip, 1));
    selected.add((Track::Clip, 3));
    let d = drag(Track::Clip, 1, -4.);
    let draft = Movement::resolve(&p, &selected, d)
        .unwrap()
        .project(&p, &selected, d);
    assert_eq!(primary(&draft.selected), [0, 1]);
    assert_eq!(draft.project.segments[0], p.segments[1]);
    assert_eq!(draft.project.segments[1], p.segments[3]);
    timeline.locks.push(Track::Subtitle);
    assert!(timeline.check_tracks(&p, &draft.project).is_err());
    assert_eq!(p.segments[0].start, 0.);
}

#[test]
fn timed_rows_share_the_most_restrictive_translation_and_keep_spacing() {
    let (_, mut p) = sequence();
    p.zooms = vec![
        crate::project::Zoom {
            start: 3.,
            end: 4.75,
            x: 0.5,
            y: 0.5,
            scale: 1.5,
            automatic: false,
        },
        crate::project::Zoom {
            start: 5.25,
            end: 7.,
            x: 0.5,
            y: 0.5,
            scale: 1.5,
            automatic: false,
        },
    ];
    let mut selected = MultiSelection::single((Track::Subtitle, 1));
    selected.add((Track::Subtitle, 2));
    selected.add((Track::Zoom, 0));
    let d = drag(Track::Subtitle, 1, 6.);
    let draft = Movement::resolve(&p, &selected, d)
        .unwrap()
        .project(&p, &selected, d);
    assert_eq!(draft.project.cues[1].start, 4.5);
    assert_eq!(draft.project.cues[2].start, 7.5);
    assert_eq!(draft.project.zooms[0].end, 5.25);
    assert_eq!(draft.project.segments, p.segments);
    assert_eq!(draft.project.cues[3], p.cues[3]);
    draft.project.validate().unwrap();
}
