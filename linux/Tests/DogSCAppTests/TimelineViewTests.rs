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

#[test]
fn ruler_scales_label_fractions_and_film_lengths() {
    let levels = ruler_levels((1170. - LEFT - INSET) / 9.);
    assert_eq!((levels[0].0, levels[1].0), (1., 0.5));
    assert!(levels[0].1 > levels[1].1);
    assert!((levels[0].1 + levels[1].1 - 1.).abs() < 1e-9);
    assert_eq!(ruler_stamp(0.), "00:00");
    assert_eq!(ruler_stamp(60.5), "01:00.50");
    assert_eq!(ruler_stamp(9.), "00:09");
    assert_eq!(duration_badge(1.82), "1.8s");
    assert_eq!(duration_badge(19.5), "20s");
    assert_eq!(duration_badge(119.9), "2:00");
}

#[test]
fn icon_only_headers_keep_time_mapping_and_rows_use_their_actual_bounds() {
    let mut view = View::default();
    for collapsed in [false, true] {
        view.collapsed = collapsed;
        let width = 1170. - view.left() - INSET;
        assert_eq!(view.time(view.left(), width, 9.), 0.);
        assert_eq!(view.time(view.left() + width * 0.5, width, 9.), 4.5);
        assert_eq!(view.time(1170. - INSET, width, 9.), 9.);
    }
    let rows = lanes(&project(), Tab::Subtitle, &[]);
    assert_eq!(
        rows.iter().map(|row| row.icon).collect::<Vec<_>>(),
        [
            "timeline-caption",
            "timeline-picture-track",
            "timeline-zoom"
        ]
    );
    assert_eq!((LOCK, EYE), (53.25, 68.25));
    for row in &rows {
        assert!(row.contains(row.top));
        assert!(!row.contains(row.top + row.height));
        assert_eq!(rows.iter().filter(|r| r.contains(row.middle())).count(), 1);
    }
    let filtered = lanes(&project(), Tab::Motion, &[Tab::Subtitle]);
    assert_eq!(filtered[0].top, RULER_HEIGHT);
    assert_eq!(filtered[2].icon, "timeline-cube");
}

#[test]
fn motion_title_above_screen_uses_file_name_and_spark_only_for_html() {
    let mut p = project();
    let card = crate::title::TitleCard {
        face: Default::default(),
        ink: "#10203C".into(),
        text: "收藏到相册".into(),
    };
    p.stickers.push(Sticker {
        html: Some(crate::project::MotionTitle {
            style: Default::default(),
            name: "相册步骤.html".into(),
            original: card.clone(),
            duration: 3.,
            width: 0.5,
        }),
        title: Some(card),
        motion: Default::default(),
        start: 0.18,
        end: 3.18,
        x: 0.,
        y: 0.,
        width: 0.5,
        height: 0.3,
        opacity: 1.,
        image: "badge.png".into(),
    });
    let rows = lanes(&p, Tab::Sticker, &[]);
    assert_eq!((rows[0].name, rows[0].icon), ("动效", "timeline-spark"));
    assert!(rows[1].tab == Tab::Clip);
    assert_eq!(sticker_label(&p.stickers[0], 0), "相册步骤");
    let mut other = p.stickers[0].clone();
    other.html = None;
    assert_eq!(sticker_label(&other, 0), "收藏到相册");
    assert_eq!(
        sticker_kind(std::slice::from_ref(&other)),
        ("标题", "timeline-title")
    );
    other.title = None;
    p.stickers.push(other);
    assert_eq!(sticker_kind(&p.stickers), ("贴图", "timeline-picture"));
}

#[test]
fn film_tiles_crop_to_fill_with_no_seams_at_fractional_edges() {
    let tile = ImageSurface::create(Format::Rgb24, 64, 64).unwrap();
    let cr = Context::new(&tile).unwrap();
    fill(&cr, (0., 0., 64., 64.), 0xff0000, 0.);
    fill(&cr, (0., 12., 64., 40.), 0x00ff00, 0.);
    for scale in [1, 2] {
        let frame = ImageSurface::create(Format::Rgb24, 352 * scale, 66 * scale).unwrap();
        frame.set_device_scale(scale as f64, scale as f64);
        let cr = Context::new(&frame).unwrap();
        let cell = 66. * 16. / 9.;
        for j in 0..3 {
            thumbnails::paint_tile(&cr, &tile, (j as f64 * cell, 0., cell, 66.), 1.);
        }
        frame
            .with_data(|bytes| {
                for pixel in bytes.as_chunks::<4>().0 {
                    let rgb = u32::from_ne_bytes(*pixel) & 0xffffff;
                    assert_eq!(rgb, 0x00ff00);
                }
            })
            .unwrap();
    }
}

#[test]
fn zoom_diagram_uses_compact_labels_and_skips_exit_between_touching_shots() {
    let zoom = Zoom {
        start: 0.,
        end: 4.,
        scale: 1.45,
        x: 0.5,
        y: 0.5,
        automatic: false,
    };
    let next = Zoom {
        start: 4.,
        end: 8.,
        ..zoom.clone()
    };
    let path_y = |shots: &[Zoom]| {
        let surface = ImageSurface::create(Format::ARgb32, 300, 32).unwrap();
        let cr = Context::new(&surface).unwrap();
        zoom_diagram(&cr, shots, 0, (0., 0., 270., 30.), false, 0xffffff);
        let mut at = 0usize;
        surface
            .with_data(|buf| {
                let x = 258usize * 4;
                at = buf
                    .chunks(300 * 4)
                    .enumerate()
                    .max_by_key(|(_, row)| row[x + 3])
                    .unwrap()
                    .0;
            })
            .unwrap();
        at
    };
    assert!(path_y(std::slice::from_ref(&zoom)) > 14);
    assert!(path_y(&[zoom, next]) < 13);
}

#[path = "EditorTimelineRulerSelectionTests.rs"]
mod ruler_bands;
