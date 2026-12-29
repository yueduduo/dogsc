use super::*;

pub(super) fn sequence() -> (TimelineState, Project) {
    let (t, mut p) = fixture();
    for time in [3., 6., 9.] {
        p.split(time).unwrap();
    }
    p.cues = [1., 4., 7., 10.]
        .map(|start| Cue {
            start,
            end: start + 1.,
            text: start.to_string(),
        })
        .into();
    (t, p)
}

pub(super) fn primary(group: &MultiSelection) -> Vec<usize> {
    group.on(Track::Clip).iter().copied().collect()
}

#[test]
fn additive_and_contiguous_picks_keep_anchor_and_allow_deselecting_the_last_clip() {
    let (_, p) = sequence();
    let mut group = MultiSelection::single((Track::Clip, 3));
    group.pick(&p, (Track::Clip, 0), false, true);
    assert_eq!(primary(&group), [0, 3]);
    group.pick(&p, (Track::Clip, 1), true, true);
    assert_eq!(primary(&group), [0, 1, 3]);
    group.pick(&p, (Track::Clip, 2), true, false);
    assert_eq!(primary(&group), [0, 1, 2]);
    group.pick(&p, (Track::Clip, 0), true, false);
    assert_eq!(primary(&group), [0]);
    group.pick(&p, (Track::Clip, 0), false, true);
    assert_eq!(group.len(), 0);
    assert!(group.focus.is_none());
    assert!(!group.can_delete(&p, &[]));
}

#[test]
fn shift_orders_clips_by_time_and_never_extends_into_other_rows() {
    let (_, mut p) = sequence();
    p.cues.swap(1, 3);
    let mut group = MultiSelection::single((Track::Clip, 1));
    group.pick(&p, (Track::Subtitle, 2), false, true);
    group.pick(&p, (Track::Subtitle, 0), true, false);
    assert_eq!(group.len(), 3);
    assert!(primary(&group).is_empty());
    for i in [0, 3, 2] {
        assert!(group.contains((Track::Subtitle, i)));
    }
    assert!(!group.contains((Track::Subtitle, 1)));
}

#[test]
fn reverse_marquee_intersects_rows_and_respects_hidden_and_locked_tracks() {
    let (mut t, p) = sequence();
    t.view.set_height(Track::Clip, Some(148.));
    let rows = t.rows(&p, Tab::Clip);
    let clip = rows.iter().find(|r| r.tab == Track::Clip).unwrap();
    let top = RULER_HEIGHT + 5.;
    let bottom = clip.top + 130.;
    let mut m = Marquee::new(&p, &rows, &[], MultiSelection::default());
    m.update((8.3, bottom), (3.2, top));
    assert_eq!(primary(&m.selection), [1, 2]);
    assert_eq!(m.selection.len(), 4);
    let frozen = m.selection.clone();
    m.update((8.3, bottom), (3.3, top));
    assert!(Arc::ptr_eq(&frozen, &m.selection));
    let base = MultiSelection::single((Track::Clip, 0));
    let mut m = Marquee::new(&p, &rows, &[Track::Subtitle], base);
    m.update((8.3, bottom), (5.1, top));
    assert_eq!(primary(&m.selection), [0, 1, 2]);
    assert_eq!(m.selection.len(), 3);
    t.toggle_track(Track::Subtitle);
    let all = MultiSelection::all(&p, &t.rows(&p, Tab::Clip), &[]);
    assert_eq!(primary(&all), [0, 1, 2, 3]);
    assert_eq!(all.len(), 4);
}

#[test]
fn compound_delete_removes_overlays_before_ripple_and_preserves_original_undo_snapshot() {
    let (_, p) = sequence();
    let mut group = MultiSelection::single((Track::Clip, 0));
    group.pick(&p, (Track::Clip, 2), false, true);
    group.pick(&p, (Track::Subtitle, 1), false, true);
    let mut draft = p.clone();
    assert_eq!(group.remove(&mut draft, &[]).unwrap(), Some(0.));
    assert_eq!(draft.duration(), 6.);
    assert_eq!(draft.segments[0].start, 3.);
    assert_eq!(draft.segments[1].start, 9.);
    assert_eq!(draft.cues.len(), 1);
    assert_eq!(draft.cues[0].text, "10");
    assert_eq!((draft.cues[0].start, draft.cues[0].end), (4., 5.));
    assert_eq!(p.segments.len(), 4);
    assert_eq!(p.cues.len(), 4);
    assert_eq!(p.duration(), 12.);
}

#[test]
fn all_selected_keeps_last_primary_and_lock_rejects_both_direct_and_ripple_edits() {
    let (mut t, p) = sequence();
    let all = MultiSelection::all(&p, &t.rows(&p, Tab::Clip), &[]);
    let mut draft = p.clone();
    assert!(all.remove(&mut draft, &[Track::Subtitle]).is_err());
    assert_eq!(draft.cues, p.cues);
    assert_eq!(draft.segments, p.segments);
    all.remove(&mut draft, &[]).unwrap();
    assert!(draft.cues.is_empty());
    assert_eq!(draft.segments.len(), 1);
    assert_eq!(draft.segments[0].start, 9.);
    assert!(MultiSelection::single((Track::Clip, 0))
        .remove(&mut draft, &[])
        .is_err());
    let mut draft = p.clone();
    let mut group = MultiSelection::single((Track::Clip, 0));
    group.pick(&p, (Track::Clip, 2), false, true);
    t.locks.push(Track::Subtitle);
    group.remove(&mut draft, &t.locks).unwrap();
    assert!(t.check_tracks(&p, &draft).is_err());
    t.multiple = Some(Arc::new(group));
    t.clear_selection();
    assert!(t.visible_selection().is_none());
}

#[test]
fn invalid_index_rejects_the_whole_draft() {
    let (_, p) = sequence();
    let mut group = MultiSelection::single((Track::Subtitle, 2));
    group.pick(&p, (Track::Clip, 9), false, true);
    let mut draft = p.clone();
    assert!(group.remove(&mut draft, &[]).is_err());
    assert_eq!(draft.cues, p.cues);
    assert_eq!(draft.segments, p.segments);
}
