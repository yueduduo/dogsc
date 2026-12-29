use super::*;
use serde_json::json;

#[test]
fn recording_page_retains_legacy_settings_and_camera_shapes() {
    let mut prefs: recorder::Settings =
        serde_json::from_value(json!({"mic":"legacy","delay":5,"fps":60,"cursor":false})).unwrap();
    assert!(prefs.show_pointer);
    assert!(prefs.camera_preview);
    assert_eq!(prefs.preview_shape, PreviewShape::Circle);
    assert_eq!(prefs.mic.as_deref(), Some("legacy"));
    assert_eq!(prefs.delay, 5);
    assert!(!prefs.cursor);
    for shape in [
        PreviewShape::Circle,
        PreviewShape::RoundedSquare,
        PreviewShape::SourceAspect,
    ] {
        prefs.preview_shape = shape;
        let decoded: recorder::Settings =
            serde_json::from_value(serde_json::to_value(&prefs).unwrap()).unwrap();
        assert_eq!(decoded.preview_shape, shape);
    }
}

#[test]
fn recording_page_does_not_switch_to_unselected_microphones() {
    let mut prefs = recorder::Settings::default();
    assert_eq!(State::default().preferred(&prefs), None);
    let state = State {
        microphones: vec!["demo".into(), "other".into()],
        default_mic: Some("other".into()),
        ..Default::default()
    };
    assert_eq!(state.preferred(&prefs).as_deref(), Some("other"));
    prefs.preferred_mic = Some("demo".into());
    assert_eq!(state.preferred(&prefs).as_deref(), Some("demo"));
    prefs.preferred_mic = Some("missing".into());
    assert!(state.preferred(&prefs).is_none());
    assert!(prefs.mic.is_none());
}
