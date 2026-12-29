use super::*;
use cairo::{Format, ImageSurface};

#[test]
fn ruler_clips_disjoint_selection_to_the_viewport_and_keeps_subpixel_cuts_visible() {
    use ruler_selection::band;
    assert_eq!(band((0., 1.), 10., 15., 60.), None);
    assert_eq!(band((1., 3.), 10., 15., 60.), Some((0., 15.)));
    assert_eq!(band((3., 3.001), 10., 15., 60.), Some((15., 2.)));
    assert_eq!(band((6., 9.), 10., 15., 60.), Some((45., 15.)));
    assert_eq!(band((7.5, 10.), 10., 15., 60.), None);
}

#[test]
fn painted_ruler_has_a_gap_and_tracks_the_live_trim() {
    let mut p = project();
    p.split(2.).unwrap();
    p.split(7.).unwrap();
    let mut selected = selection::MultiSelection::single((Tab::Clip, 0));
    selected.pick(&p, (Tab::Clip, 2), false, true);
    let mut paint = TimelinePaint {
        project: &p,
        multiple: Some(&selected),
        active: Tab::Clip,
        selected: None,
        position: 3.,
        skim_time: None,
        view: View::default(),
        timeline_drag: None,
        hidden_tracks: vec![],
        locked_tracks: vec![],
        show_thumbnails: true,
        width: 100.,
        height: 180.,
        scroll_y: 0.,
        background: 0xfcfcfc,
        dark: false,
    };
    let pixels = |paint: &TimelinePaint| {
        let canvas = ImageSurface::create(Format::ARgb32, 100, 30).unwrap();
        let cr = Context::new(&canvas).unwrap();
        paint.ruler_selection(&cr, 10., 0.);
        let mut opaque = [false; 4];
        canvas
            .with_data(|d| {
                opaque = [5, 15, 45, 90].map(|x| d[4 * (24 * 100 + x) + 3] > 180);
            })
            .unwrap();
        opaque
    };
    assert_eq!(pixels(&paint), [true, true, false, true]);
    paint.timeline_drag = Some(Drag {
        start: 0.,
        end: 2.,
        press_time: 2.,
        ..drag(Tab::Clip, Action::Out, -1.)
    });
    assert_eq!(pixels(&paint), [true, false, false, true]);
}
