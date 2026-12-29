use super::{card, edit_card, media_at};
use crate::project::{InsertedMedia, Project, ScreenCardAppearance, Source};
use serde_json::json;

fn project() -> Project {
    let source = Source {
        duration: 5.,
        width: 640,
        height: 360,
        fps: 30.,
        video: "original.mov".into(),
        ..Default::default()
    };
    let mut p = Project::new("/tmp".into(), source.clone());
    p.padding = 25;
    p.scene.crop = [0.2, 0., 0.8, 1.];
    p.scene.corner_radius = 44.;
    p.scene.border = 5.;
    p.scene.shadow = 0.8;
    p.sources.push(Source {
        inserted: Some(InsertedMedia {
            record: json!({
                "name": "外部片段",
                "usesFrameStyle": true,
                "screenAppearance": {"futureOption":"retain"}
            }),
            movie: "clip.mov".into(),
            image: None,
            origin: "clip-origin".into(),
            framed: true,
            appearance: Some(ScreenCardAppearance::default()),
            proxy: None,
            style: None,
        }),
        video: "clip.mov".into(),
        crop: Some([0., 0., 1., 1.]),
        ..source
    });
    p.segments[0].source = 1;
    p.split(2.).unwrap();
    p
}

#[test]
fn framed_factory_cards_follow_the_programme_until_edited_and_can_reset() {
    let mut p = project();
    let old = p.clone();
    let before = card(&p, media_at(&p, 0).unwrap());
    assert_eq!(
        (
            before.corner_radius,
            before.border_width,
            before.shadow_strength
        ),
        (44., 5., 0.8)
    );
    edit_card(&mut p, 1, |card| card.corner_radius = 32.).unwrap();
    edit_card(&mut p, 1, |card| card.border_width = 3.).unwrap();
    edit_card(&mut p, 1, |card| card.border_color = "ffaa00".into()).unwrap();
    edit_card(&mut p, 1, |card| card.shadow_strength = 0.3).unwrap();
    assert_eq!(p.sources.len(), 3);
    assert_eq!(p.scene, old.scene);
    assert_eq!(media_at(&p, 0).unwrap(), media_at(&old, 0).unwrap());
    assert_eq!(
        media_at(&p, 1).unwrap().origin(),
        media_at(&p, 0).unwrap().origin()
    );
    assert_eq!(
        media_at(&p, 1).unwrap().record["screenAppearance"]["futureOption"],
        "retain"
    );
    let styled = p.inserted_style(&p.segments[1]);
    assert_eq!(styled.scene.corner_radius, 32.);
    assert_eq!(styled.scene.border, 3.);
    assert_eq!(styled.scene.border_color, "#FFAA00");
    assert_eq!(styled.scene.shadow, 0.3);
    drop(styled);
    p.set_inserted_appearance(1, true, None).unwrap();
    assert_eq!(p.inserted_style(&p.segments[1]).scene, p.scene);
}

#[test]
fn insert_fills_canvas_only_without_frame_and_retains_occurrence_crop() {
    let mut p = project();
    let crop = [0.5, 0., 0.5, 1.];
    p.segments[0].crop = Some(crop);
    p.set_inserted_appearance(0, false, None).unwrap();
    let segment = &p.segments[0];
    let bare = p.inserted_style(segment);
    let view = bare.segment_scene(segment);
    assert_eq!(view.crop, crop);
    assert_eq!(
        (bare.padding, view.corner_radius, view.border, view.shadow),
        (0, 0., 0., 0.)
    );
    let (canvas, screen) =
        crate::scene::geometry_with_scene(&bare, &p.sources[segment.source], &view, 640., 360.);
    assert!((screen.2 - canvas.2).abs() < 1e-6);
    assert!(screen.3 > canvas.3);
    assert!((screen.1 + screen.3 * 0.5 - 180.).abs() < 1e-6);
    drop(bare);
    let originals = p.sources.len();
    assert!(edit_card(&mut p, 0, |card| card.border_width = -2.).is_err());
    assert!(edit_card(&mut p, 9, |card| card.border_width = 4.).is_err());
    assert_eq!(p.sources.len(), originals);
    assert!(!media_at(&p, 0).unwrap().uses_frame_style());
}
