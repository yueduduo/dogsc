use super::*;
use std::fs;

fn sample(time: f64, x: f64, shape: Shape) -> Sample {
    Sample {
        time,
        x,
        y: 0.5,
        shape,
        click: false,
        dragging: false,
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
    let motion = MotionStyle::default();
    assert!(evaluate_track(&track, 0.79, &motion, &style, None).is_none());
    assert!(evaluate_track(&track, 1.1, &motion, &style, None).is_some());
    assert!(evaluate_track(&track, 1.2, &motion, &style, None).is_none());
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
fn idle_shape_motion_and_mac_schema() {
    let style = CursorStyle {
        hide_when_idle: true,
        idle_delay: 0.4,
        ..Default::default()
    };
    let linear = MotionStyle {
        cursor: CursorMotionStyle::None,
        ..Default::default()
    };
    let rapid = MotionStyle {
        cursor: CursorMotionStyle::Rapid,
        ..Default::default()
    };
    let track = [
        sample(0., 0.2, Shape::Arrow),
        sample(0.04, 0.4, Shape::Arrow),
        sample(0.08, 0.6, Shape::Arrow),
        sample(0.12, 0.8, Shape::Arrow),
        sample(2., 0.9, Shape::Text),
    ];
    let mid = evaluate_track(&track, 0.02, &linear, &style, None).unwrap();
    assert!((mid.x - 0.3).abs() < 1e-9);
    // Moving right yields negative rotation_radians in CoreImage Y-up space
    // (which Cairo applies as -rotation_radians, tilting the arrow clockwise).
    let moving = evaluate_track(&track, 0.14, &rapid, &style, None).unwrap();
    assert!(moving.rotation_radians < 0.0);
    assert_eq!(
        evaluate_track(&track, 0.35, &rapid, &style, None)
            .unwrap()
            .rotation_radians,
        0.0
    );
    assert!(evaluate_track(&track, 1., &rapid, &style, None).is_none());
    assert_eq!(
        evaluate_track(&track, 2., &rapid, &style, None)
            .unwrap()
            .asset_id,
        "system.ibeam"
    );
    assert!((press_scale(0.08) - 0.82).abs() < 1e-9);
    assert_eq!(press_scale(0.26), 1.);

    let json = serde_json::to_value(&style).unwrap();
    assert_eq!(json["assetID"], "system.automatic");
    assert_eq!(json["clickEffectStyle"], "ripple");
    assert!(json.get("clickColor").is_none());
    assert_eq!(style, serde_json::from_value(json).unwrap());
    assert_eq!(style.effective_click_color(), DEFAULT_CLICK_COLOR);

    let motion = MotionStyle::default();
    let mjson = serde_json::to_value(&motion).unwrap();
    assert_eq!(mjson["cursor"], "平滑");
    assert_eq!(mjson["cursorSpringMass"], 2.8);
    assert_eq!(mjson["cursorSpringStiffness"], 450.0);
    assert_eq!(mjson["cursorSpringDamping"], 66.0);
    assert_eq!(motion, serde_json::from_value(mjson).unwrap());
    assert!(CursorStyle {
        size: f64::NAN,
        ..style
    }
    .validate()
    .is_err());
    assert!(MotionStyle {
        cursor_spring_mass: 0.1,
        ..motion
    }
    .validate()
    .is_err());
}

#[test]
fn zero_phase_spring_anchors_click_coordinates_and_ignores_non_arrow_tilt() {
    let mut track = Vec::new();
    for i in 0..=30 {
        let t = i as f64 * 0.02;
        let x = 0.1 + 0.7 * (i as f64 / 30.0);
        track.push(Sample {
            time: t,
            x,
            y: 0.2 + 0.5 * (i as f64 / 30.0),
            click: i == 15,
            dragging: false,
            shape: Shape::Arrow,
        });
    }
    let click = track[15];
    let motion = MotionStyle::default();
    let style = CursorStyle::default();
    let cache = SpringCache::default();
    let at_click = evaluate_track(&track, click.time, &motion, &style, Some(&cache)).unwrap();
    assert!((at_click.x - click.x).abs() < 1e-9);
    assert!((at_click.y - click.y).abs() < 1e-9);
    assert!(at_click.click_progress.is_some());

    let hand_track: Vec<Sample> = track
        .iter()
        .map(|s| Sample {
            shape: Shape::Hand,
            ..*s
        })
        .collect();
    let hand_pose = evaluate_track(&hand_track, click.time, &motion, &style, None).unwrap();
    assert_eq!(hand_pose.rotation_radians, 0.0);
    let themed = CursorStyle {
        asset_id: "dogsc.ink.puppy".into(),
        ..Default::default()
    };
    let themed_pose = evaluate_track(&hand_track, click.time, &motion, &themed, None).unwrap();
    assert_eq!(
        themed_pose.asset_id,
        "dogsc.role.dogsc.ink.puppy.system.pointing-hand"
    );
    assert_eq!(themed.effective_click_color(), 0x28_7D_F4);

    let drag_track: Vec<Sample> = track
        .iter()
        .map(|s| Sample {
            dragging: true,
            ..*s
        })
        .collect();
    let drag_pose = evaluate_track(&drag_track, click.time, &motion, &style, None).unwrap();
    assert_eq!(drag_pose.rotation_radians, 0.0);
}

#[test]
fn glide_curves_and_click_geometry_match_mac() {
    let mut track = Vec::new();
    for i in 0..=20 {
        let t = i as f64 * 0.025;
        let p = i as f64 / 20.0;
        track.push(Sample {
            time: t,
            x: 0.1 + 0.6 * p,
            y: 0.2 + 0.3 * p,
            click: i == 20,
            dragging: false,
            shape: Shape::Arrow,
        });
    }
    let glide = MotionStyle {
        cursor: CursorMotionStyle::Glide,
        ..Default::default()
    };
    let style = CursorStyle::default();
    let start = evaluate_track(&track, 0.0, &glide, &style, None).unwrap();
    let end = evaluate_track(&track, 0.5, &glide, &style, None).unwrap();
    assert!((start.x - 0.1).abs() < 1e-6);
    assert!((end.x - 0.7).abs() < 1e-6);
    let mid = evaluate_track(&track, 0.25, &glide, &style, None).unwrap();
    assert!(mid.x > 0.1 && mid.x < 0.7);

    assert!(click_geometry("none", 0.25, 44.0, 0.8, 1.0).is_none());
    let ripple = click_geometry("ripple", 0.2, 44.0, 0.8, 1.0).unwrap();
    assert!(!ripple.primary_is_filled && ripple.secondary_is_filled);
    let glow = click_geometry("glow", 0.1, 44.0, 0.8, 1.0).unwrap();
    assert!(glow.primary_is_filled);
    let pulse = click_geometry("pulse", 0.3, 44.0, 0.8, 1.0).unwrap();
    assert!(!pulse.primary_is_filled && pulse.secondary_is_filled);
    let burst = click_geometry("burst", 0.25, 44.0, 0.8, 1.0).unwrap();
    assert!(burst.primary_is_filled && burst.accent_size > 0.0 && burst.accent_offset > 0.0);
}

#[test]
fn illustrated_themes_and_all_60_contextual_roles_render_cleanly() {
    let themes: Vec<&str> = ["dogsc.rounded-arrow", "dogsc.rounded-arrow.white"]
        .into_iter()
        .chain(illustrations::Theme::ALL.into_iter().map(|t| t.id()))
        .collect();
    assert_eq!(themes.len(), 10);
    for id in &themes {
        let art = preview_art(id, 96).unwrap();
        assert_eq!(art.bytes.len(), 96 * 96 * 4);
        assert!(
            art.bytes.as_chunks::<4>().0.iter().any(|px| px[3] > 200),
            "{id}"
        );
        assert!(
            art.metrics.visible_bounds[2] > art.metrics.visible_bounds[0],
            "{id}"
        );
        assert!(
            art.metrics.visible_bounds[3] > art.metrics.visible_bounds[1],
            "{id}"
        );
        for role in illustrations::Role::ALL {
            let role_id = resolve_asset_id(id, Some(role.id()));
            assert!(role_id.starts_with("dogsc.role."));
            let rart = preview_art(&role_id, 64).unwrap();
            assert!(
                rart.bytes.as_chunks::<4>().0.iter().any(|px| px[3] > 200),
                "{role_id}"
            );
        }
    }
    let dot = preview_art("system.touch-dot", 48).unwrap();
    assert!(dot.bytes.as_chunks::<4>().0.iter().any(|px| px[3] > 180));
    assert_eq!(asset_metrics("dogsc.ink.orbit").click_color, 0x32_73_FF);
    assert_eq!(asset_metrics("dogsc.ink.glove").click_color, 0x43_68_EB);
    assert_eq!(asset_metrics("dogsc.ink.puppy").click_color, 0x28_7D_F4);
    assert_eq!(asset_metrics("dogsc.ink.rabbit").click_color, 0xF0_64_8D);
    assert_eq!(asset_metrics("dogsc.ink.lantern").click_color, 0xF0_3D_36);
    assert_eq!(asset_metrics("dogsc.ink.fir").click_color, 0x18_A6_7A);
    assert_eq!(asset_metrics("dogsc.ink.pencil").click_color, 0xF1_95_20);
    assert_eq!(asset_metrics("dogsc.ink.arcade").click_color, 0x85_54_F7);
    assert_eq!(asset_metrics("dogsc.rounded-arrow").click_color, 0x15_60_CF);
}

#[test]
fn effects_and_hidden_layer() {
    let source = Source {
        pointer: Arc::from([sample(0., 0.5, Shape::Arrow)]),
        clicks: vec![(0.1, 0.5, 0.5)],
        ..Default::default()
    };
    let mut track = vec![sample(0., 0.5, Shape::Arrow)];
    track.push(Sample {
        time: 0.1,
        x: 0.5,
        y: 0.5,
        click: true,
        dragging: false,
        shape: Shape::Arrow,
    });
    let source = Source {
        pointer: track.into(),
        ..source
    };
    let motion = MotionStyle::default();
    let render = |asset: &str, effect: &str| {
        let style = CursorStyle {
            asset_id: asset.into(),
            click_effect_style: effect.into(),
            size: 3.,
            ..Default::default()
        };
        let surface = ImageSurface::create(Format::ARgb32, 480, 270).unwrap();
        let cr = Context::new(&surface).unwrap();
        paint(&cr, &source, 0.18, &style, &motion, (0., 0., 480., 270.));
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
        assert!(render("system.arrow", effect) != plain, "{effect}");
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
        "dogsc.ink.orbit",
        "dogsc.ink.puppy",
        "dogsc.ink.arcade",
    ] {
        let pixels = render(asset, "none");
        assert!(pixels != plain && pixels != hidden, "{asset}");
    }
}
