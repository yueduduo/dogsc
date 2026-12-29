use super::*;
use crate::project::Source;

fn project() -> Project {
    Project::new(
        PathBuf::from("/tmp/crop.dogscproject"),
        Source {
            width: 1920,
            height: 1080,
            fps: 30.,
            duration: 10.,
            ..Default::default()
        },
    )
}
fn crop(p: &Project) -> Crop {
    Crop::begin(p, 0, true, String::new())
}

#[test]
fn every_handle_respects_aspect_anchor_minimum_and_bounds() {
    let p = project();
    for i in 1..ASPECTS.len() {
        for handle in HANDLES {
            let mut d = crop(&p);
            d.choose(i);
            let r = d.ratio(i).unwrap();
            let initial = d.rect;
            for delta in [[-2., -2.], [-0.06, 0.05], [2., 2.], [0., -0.1], [0.1, 0.]] {
                d.resize(initial, handle, delta);
                assert!(crate::scene::valid_crop(d.rect));
                assert!((d.rect[2] / d.rect[3] - r).abs() < 1e-9);
                for a in 0..2 {
                    assert!(d.rect[a + 2] * d.pixels[a] >= 24. - 1e-6);
                    let fixed = |b: [f64; 4]| if handle[a] > 0 { b[a] } else { b[a] + b[a + 2] };
                    if handle[a] != 0 {
                        assert!((fixed(initial) - fixed(d.rect)).abs() < 1e-8);
                    }
                }
            }
        }
    }
}

#[test]
fn draw_threshold_drag_and_margin_values_use_source_pixels() {
    let mut d = crop(&project());
    d.start([0.25, 0.25], [600., 400.], true);
    d.drag([0.251, 0.251]);
    assert_eq!(d.rect, FULL);
    d.drag([0.75, 0.75]);
    assert_eq!(d.size_text(), "960 × 540");
    d.start([0.5, 0.5], [600., 400.], false);
    d.drag([1.3, 0.]);
    assert_eq!(d.rect, [0.5, 0., 0.5, 0.5]);
    d.set_margin(0, 121);
    d.set_margin(1, 222);
    d.set_margin(2, 30);
    d.set_margin(3, 31);
    assert_eq!(d.margins(), [121, 222, 30, 31]);
    assert_eq!(d.size_text(), "1577 × 1019");
    d.reset();
    assert_eq!(d.rect, FULL);
}

#[test]
fn clip_crop_survives_split_and_does_not_merge_across_framing() {
    let mut p = project();
    p.split(5.).unwrap();
    let mut d = crop(&p);
    assert!(d.choice);
    assert!(!d.apply(&mut p));
    d.choose(4);
    d.segment_only = true;
    assert!(d.apply(&mut p));
    assert_eq!(p.scene.crop, FULL);
    assert_eq!(p.segments[1].crop, None);
    assert!(p.merge(0).is_err());
    p.split(3.).unwrap();
    assert_eq!(p.segments[1].crop, Some(d.rect));
    p.merge(0).unwrap();
    let mut d = crop(&p);
    assert_eq!(d.aspect, 4);
    d.segment_only = false;
    assert!(d.apply(&mut p));
    assert_eq!(p.scene.crop, d.rect);
    assert_eq!(p.segments[0].crop, None);
    assert_eq!(p.segment_scene(&p.segments[1]).crop, d.rect);
}

#[test]
fn canvas_can_keep_its_ratio_without_recropping_additional_recordings() {
    let mut p = project();
    p.sources.push(p.sources[0].clone());
    let (w, h) = crate::scene::canvas_size(&p);
    let mut d = crop(&p);
    assert!(d.follows);
    d.follows = false;
    d.choose(3);
    assert!(d.apply(&mut p));
    assert_eq!(p.sources[1].crop, Some(FULL));
    let (x, y) = crate::scene::canvas_size(&p);
    assert!((w / h - x / y).abs() < 1e-9);
    assert_eq!(crop(&p).aspect, 3);
}
