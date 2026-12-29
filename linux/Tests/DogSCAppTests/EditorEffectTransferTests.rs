use super::{
    multi_selection::{primary, sequence},
    transfer::CopiedGroup,
    *,
};

fn disjoint() -> MultiSelection {
    let mut group = MultiSelection::single((Track::Clip, 0));
    group.add((Track::Clip, 2));
    group
}

#[test]
fn primary_only_packs_in_source_order_and_preserves_both_sides_of_a_cropped_destination() {
    let (_, mut p) = sequence();
    p.segments[0].crop = Some([0.05, 0.1, 0.45, 0.4]);
    p.segments[1].crop = Some([0.2, 0., 0.7, 0.8]);
    p.segments[2].crop = Some([0.2, 0.1, 0.3, 0.4]);
    p.segments[2].audio.system_volume = Some(0.35);
    p.markers.push(Marker {
        time: 12.,
        name: "end".into(),
    });
    let original = p.segments.clone();
    let snapshot = CopiedGroup::capture(&p, &disjoint()).unwrap();
    assert_eq!(snapshot.end, 9.);
    let (selection, at) = snapshot.place(&mut p, 4.5).unwrap();
    assert_eq!(at, 4.5);
    assert_eq!(primary(&selection), [2, 3]);
    assert_eq!(p.duration(), 18.);
    assert_eq!(p.segments[2], original[0]);
    assert_eq!(p.segments[3], original[2]);
    assert_eq!(p.segments[1].crop, original[1].crop);
    assert_eq!(p.segments[4].crop, original[1].crop);
    assert_eq!(p.markers[0].time, 18.);
    assert_eq!(
        p.cues.iter().map(|c| (c.start, c.end)).collect::<Vec<_>>(),
        [(1., 2.), (4., 4.5), (10.5, 11.), (13., 14.), (16., 17.)]
    );
    p.validate().unwrap();
}

#[test]
fn mixed_group_keeps_relative_gaps_without_copying_unselected_overlays() {
    let (_, mut p) = sequence();
    let mut group = disjoint();
    group.add((Track::Subtitle, 2));
    let snapshot = CopiedGroup::capture(&p, &group).unwrap();
    let (selection, at) = snapshot.place(&mut p, 3.001).unwrap();
    assert_eq!(at, 3.);
    assert_eq!(primary(&selection), [1, 3]);
    assert_eq!(p.cues.len(), 5);
    let i = *selection.on(Track::Subtitle).first().unwrap();
    assert_eq!(p.cues[i].text, "7");
    assert_eq!(p.cues[i].start, 10.);
    assert_eq!(p.segments[3].start, 6.);
    p.validate().unwrap();
}

#[test]
fn copying_multisource_segments_survives_undo_of_the_source_import() {
    let (_, mut p) = sequence();
    let mut extra = p.sources[0].clone();
    extra.video = "secondary.mov".into();
    extra.crop = Some([0.2, 0.1, 0.5, 0.6]);
    p.sources.push(extra);
    p.segments[2].source = 1;
    p.segments[2].speed = 2.;
    p.segments[2].crop = Some([0.03, 0.13, 0.4, 0.6]);
    let expected = p.segments[2].clone();
    let copied = CopiedGroup::capture(&p, &disjoint()).unwrap();
    p.sources.pop();
    p.segments[2] = p.segments[1].clone();
    let (group, _) = copied.place(&mut p, 12.).unwrap();
    assert_eq!(primary(&group), [4, 5]);
    assert_eq!(p.duration(), 16.5);
    assert_eq!(p.segments[5], expected);
    assert_eq!(p.sources[1].crop, Some([0.2, 0.1, 0.5, 0.6]));
    assert_eq!(p.sources.len(), 2);
    p.validate().unwrap();
}

#[test]
fn timed_group_paste_rejects_collision_and_truncation_and_returns_new_indices() {
    let (_, p) = sequence();
    let mut cues = MultiSelection::single((Track::Subtitle, 0));
    cues.add((Track::Subtitle, 2));
    let copied = CopiedGroup::capture(&p, &cues).unwrap();
    assert!(copied.place(&mut p.clone(), 1.5).is_err());
    assert!(copied.place(&mut p.clone(), 6.).is_err());
    let mut draft = p.clone();
    let (pasted, _) = copied.place(&mut draft, 2.).unwrap();
    assert_eq!(
        pasted
            .on(Track::Subtitle)
            .iter()
            .map(|&i| draft.cues[i].start)
            .collect::<Vec<_>>(),
        [2., 8.]
    );
    assert_eq!(draft.duration(), 12.);
    draft.validate().unwrap();
}

#[test]
fn stale_selection_never_produces_a_partial_copy() {
    let (_, p) = sequence();
    let mut missing = disjoint();
    missing.add((Track::Clip, 7));
    assert!(CopiedGroup::capture(&p, &missing).is_err());
    missing.add((Track::Subtitle, 9));
    assert!(CopiedGroup::capture(&p, &missing).is_err());
}

#[test]
fn one_source_applies_attributes_to_compatible_targets_without_replacing_media_or_crop() {
    let (_, mut p) = sequence();
    p.segments[1].audio.system_volume = Some(0.22);
    p.segments[0].crop = Some([0.12, 0.25, 0.5, 0.5]);
    p.segments[2].crop = Some([0.3, 0.3, 0.35, 0.3]);
    let copy = Selection::capture(&p, Track::Clip, None, 1);
    let mut selection = disjoint();
    selection.add((Track::Subtitle, 1));
    let before = p.clone();
    assert!(transfer::attributes(&mut p, &copy, &selection, &[Track::Clip]).is_err());
    assert_eq!(p.segments, before.segments);
    transfer::attributes(&mut p, &copy, &selection, &[]).unwrap();
    assert_eq!(p.cues, before.cues);
    for i in [0, 2] {
        assert_eq!(p.segments[i].start, before.segments[i].start);
        assert_eq!(p.segments[i].crop, before.segments[i].crop);
        assert_eq!(p.segments[i].audio.system_volume, Some(0.22));
    }
    assert_eq!(p.segments[3].audio.system_volume, None);
    p.validate().unwrap();
}
