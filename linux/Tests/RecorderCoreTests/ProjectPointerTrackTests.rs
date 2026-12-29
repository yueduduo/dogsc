use super::*;
use std::fs;

fn sample(time: f64, x: f64, shape: Shape) -> Sample {
    Sample {
        time,
        x,
        y: 0.5,
        shape,
        click: false,
    }
}

#[test]
fn ordering_clicks_and_capture_bounds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pointer.jsonl");
    fs::write(
        &path,
        r#"{"time":1,"kind":"leftClick","location":{"x":0.6,"y":0.5}}
{"time":0.8,"kind":"move","cursorAssetID":"system.pointing-hand","location":{"x":0.6,"y":0.5}}
{"time":1.2,"kind":"move","cursorAssetID":"system.hidden","location":{"x":0.6,"y":0.5}}
{"time":1.3,"kind":"rightClick","location":{"x":-0.1,"y":0.5}}"#,
    )
    .unwrap();
    let track = read(&path).unwrap();
    assert_eq!(track.len(), 3);
    assert_eq!(track[0].time, 0.8);
    assert!(track[1].click);
    assert_eq!(track[1].shape, Shape::Hand);
    let style = CursorStyle::default();
    assert!(pose(&track, 0.79, &style).is_none());
    assert!(pose(&track, 1.1, &style).is_some());
    assert!(pose(&track, 1.2, &style).is_none());
    fs::write(
        &path,
        r#"{"time":0.5,"kind":"leftClick","location":{"x":0.5,"y":0.1}}"#,
    )
    .unwrap();
    let source = Source {
        pointer: read(&path).unwrap(),
        ..Source::default()
    };
    assert!(!enabled(&source, &style));
    assert!(source.pointer[0].click);
}

#[test]
fn idle_shape_and_motion() {
    let style = CursorStyle {
        hide_when_idle: true,
        idle_delay: 0.4,
        ..Default::default()
    };
    let track = [
        sample(0., 0.2, Shape::Arrow),
        sample(0.04, 0.6, Shape::Arrow),
        sample(2., 0.9, Shape::Text),
    ];
    assert!((pose(&track, 0.02, &style).unwrap().x - 0.4).abs() < 1e-9);
    let moving = pose(&track, 0.06, &style).unwrap();
    assert_eq!(moving.x, 0.6);
    assert!(moving.tilt > 0.);
    assert_eq!(pose(&track, 0.25, &style).unwrap().tilt, 0.);
    assert!(pose(&track, 1., &style).is_none());
    assert_eq!(pose(&track, 2., &style).unwrap().shape, Shape::Text);
    assert!((press(0.08) - 0.82).abs() < 1e-9);
    assert_eq!(press(0.26), 1.);
    let json = serde_json::to_value(&style).unwrap();
    assert_eq!(json["assetID"], "system.automatic");
    assert_eq!(json["clickEffectStyle"], "ripple");
    assert_eq!(style, serde_json::from_value(json).unwrap());
    assert!(CursorStyle {
        size: f64::NAN,
        ..style
    }
    .validate()
    .is_err());
}

#[test]
fn effects_and_hidden_layer() {
    let source = Source {
        pointer: Arc::from([sample(0., 0.5, Shape::Arrow)]),
        clicks: vec![(0.1, 0.5, 0.5)],
        ..Default::default()
    };
    let render = |asset: &str, effect: &str| {
        let style = CursorStyle {
            asset_id: asset.into(),
            click_effect_style: effect.into(),
            size: 3.,
            ..Default::default()
        };
        let surface = ImageSurface::create(Format::ARgb32, 480, 270).unwrap();
        let cr = Context::new(&surface).unwrap();
        paint(&cr, &source, 0.18, &style, (0., 0., 480., 270.));
        let mut pixels = vec![];
        surface
            .with_data(|data| pixels.extend_from_slice(data))
            .unwrap();
        pixels
    };
    let hidden = render("system.hidden", "ripple");
    assert!(hidden.iter().all(|x| *x == 0));
    let plain = render("system.arrow", "none");
    assert!(plain.iter().any(|x| *x != 0));
    for effect in ["ripple", "glow", "pulse", "burst"] {
        assert!(render("system.arrow", effect) != plain);
    }
    for asset in [
        "system.pointing-hand",
        "system.crosshair",
        "system.ibeam",
        "system.not-allowed",
        "system.open-hand",
        "system.closed-hand",
        "system.touch-dot",
        "dogsc.rounded-arrow",
        "dogsc.rounded-arrow.white",
    ] {
        let pixels = render(asset, "none");
        assert!(pixels != plain && pixels != hidden, "{asset}");
    }
}
