use super::*;
#[test]
fn camera_drag_clamps_to_canvas_and_handles_degenerate_axes() {
    let mut drag = CameraDrag {
        rect: (22., 30., 80., 100.),
        canvas: (10., 30., 200., 100.),
        offset: (12., 15.),
    };
    drag.update(1000., -10.);
    assert_eq!(drag.rect, (130., 30., 80., 100.));
    let scene = Scene::default();
    assert_eq!(drag.normalized(&scene), (1., scene.camera_y));
    drag.update(-100., 60.);
    assert_eq!(drag.normalized(&scene), (0., scene.camera_y));
}

#[test]
fn saved_scene_embeds_assets_and_does_not_replace_target_timeline() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let original = root.join("first");
    let target = root.join("second");
    fs::create_dir(&original).unwrap();
    fs::create_dir(&target).unwrap();
    let source = Source {
        fps: 30.,
        width: 640,
        height: 360,
        duration: 4.,
        ..Default::default()
    };
    let mut p = Project::new(original.clone(), source.clone());
    let image = original.join("wall.png");
    Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, true, 8, 30, 30)
        .unwrap()
        .savev(&image, "png", &[])
        .unwrap();
    p.set_background_image(&image).unwrap();
    p.scene.pattern = "mesh".into();
    p.scene.camera_x = 0.4;
    p.scene.aspect = "4:3".into();
    p.padding = 12;
    p.mic_volume = 0.4;
    let preset = Preset::save(&root.join("config"), "Scene 1".into(), &p).unwrap();
    fs::remove_dir_all(&original).unwrap();
    let mut q = Project::new(target.clone(), source);
    q.split(2.).unwrap();
    let before = q.segments.clone();
    Preset::read(&preset)
        .unwrap()
        .apply(&preset, &mut q)
        .unwrap();
    fs::remove_dir_all(&preset).unwrap();
    q.validate().unwrap();
    assert_eq!(q.segments, before);
    assert_eq!(q.scene.aspect, "4:3");
    assert_eq!(q.scene.pattern, "mesh");
    assert_eq!(q.scene.camera_x, 0.4);
    assert_eq!(q.mic_volume, 0.4);
    assert_eq!(q.padding, 12);
    let file = q.scene.background_image.unwrap();
    assert!(!file.is_absolute() && target.join(file).is_file());
}
