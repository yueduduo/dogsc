use super::*;

fn styles(root: &Path) -> Value {
    let mut data = swift_insert_fixture(root);
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=lime:s=160x96:d=1",
            "-frames:v",
            "1",
            "-threads",
            "1"
        ])
        .arg(root.join("media/card.png"))
        .status()
        .unwrap()
        .success());
    let segments = &mut data["timeline"]["sourceSequence"]["segments"];
    let insert = &mut segments[1];
    insert["media"]["usesFrameStyle"] = json!(true);
    insert["crop"] = json!({"x":0.5,"y":0.,"width":0.5,"height":1.});
    insert["sceneStyle"] = json!({
        "presetName":"窗边",
        "camera":{"isHidden":true},
        "cursor":{"size":1.8},
        "canvas":{
            "aspectRatio":"9:16","padding":12.,
            "crop":{"x":0.,"y":0.,"width":0.5,"height":1.},
            "backgroundSource":{"kind":"projectImage","relativePath":"media/card.png"},
            "borderHex":"#00FFFF","borderWidth":2.,"cornerRadius":7.,"shadowStrength":0.2,
            "contentScale":1.,"contentPosition":{"x":0.5,"y":0.5}
        }
    });
    let mut second = insert.clone();
    second["id"] = json!("60000000-0000-4000-8000-000000000888");
    second["media"]["markerOriginID"] = json!(INSERT_ID);
    second["sourceStart"] = json!(1.25);
    second["sourceDuration"] = json!(0.5);
    second["playbackRate"] = json!(1.);
    second["crop"] = Value::Null;
    second["sceneStyle"]["canvas"]["backgroundSource"] =
        json!({"kind":"pattern","patternPreset":"工程白网格"});
    second["sceneStyle"]["canvas"]["patternOpacity"] = json!(0.);
    second["sceneStyle"]["canvas"]["borderWidth"] = json!(0.);
    second["sceneStyle"]["canvas"]["shadowStrength"] = json!(0.);
    second["sceneStyle"]["canvas"]["cornerRadius"] = json!(0.);
    segments.as_array_mut().unwrap().push(second);
    data
}

#[test]
fn swift_insert_scene_styles_keep_own_pixels_and_share_the_output_ratio() {
    let temp = tempdir().unwrap();
    let src = create_package(temp.path(), Some("input")).unwrap();
    let dst = create_package(temp.path(), Some("destination")).unwrap();
    let original = styles(&src);
    fs::write(src.join("project.json"), original.to_string()).unwrap();
    let mut p = Project::load(&src).unwrap();
    assert_eq!(p.segments[1].crop, Some([0.5, 0., 0.5, 1.]));
    assert_eq!(p.segments[2].crop, Some([0., 0., 0.5, 1.]));
    assert_ne!(p.segments[1].source, p.segments[2].source);
    let mut card = p.sources[p.segments[1].source]
        .inserted
        .as_ref()
        .unwrap()
        .screen_appearance()
        .unwrap()
        .clone();
    assert_eq!(card.border_width, 2.);
    assert_eq!(card.border_color, "#00FFFF");
    assert_eq!(card.corner_radius, 7.);
    card.corner_radius = 11.;
    card.border_color = "#112233".into();
    p.set_inserted_appearance(1, true, Some(card)).unwrap();
    p.save().unwrap();
    assert_eq!(
        fs::read_to_string(src.join("project.json")).unwrap(),
        original.to_string()
    );
    let saved: Value = serde_json::from_slice(&fs::read(src.join("linux.json")).unwrap()).unwrap();
    let clip = &saved["timeline"]["sourceSequence"]["segments"][1];
    assert_eq!(clip["sceneStyle"]["canvas"]["borderHex"], "#112233");
    assert_eq!(clip["sceneStyle"]["canvas"]["cornerRadius"], 11.);
    assert_eq!(clip["sceneStyle"]["presetName"], "窗边");
    assert_eq!(clip["sceneStyle"]["cursor"]["size"], 1.8);
    assert_eq!(clip["media"]["screenAppearance"]["borderWidth"], 4.);
    drop(p);
    clip_fixture_and_append(&src, &dst);
    fs::remove_dir_all(&src).unwrap();
    let mut loaded = Project::load(&dst).unwrap();
    let output = temp.path().join("styles.mp4");
    let center = exported_frame_colors(&loaded, &output);
    let video = probe(&output).unwrap();
    assert_eq!((video.width, video.height), (160, 96));
    assert_eq!(center.len(), 105);
    assert!(
        center[82][2] > 220 && center[82][0] < 30,
        "{:?}",
        center[82]
    );
    assert!(
        center[97][0] > 220 && center[97][2] < 30,
        "{:?}",
        center[97]
    );
    let corners = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-threads", "1", "-i"])
        .arg(output)
        .args([
            "-vf",
            "crop=2:2:4:4",
            "-pix_fmt",
            "rgb24",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .unwrap();
    assert!(corners.status.success());
    let pixels = corners.stdout.as_chunks::<12>().0;
    assert!(
        pixels[82][1] > 220 && pixels[82][0] < 30 && pixels[82][2] < 30,
        "{:?}",
        pixels[82]
    );
    assert!(pixels[97][..3].iter().all(|&c| c > 215), "{:?}", pixels[97]);
    loaded.set_inserted_appearance(3, true, None).unwrap();
    loaded.save().unwrap();
    let cleared = Project::load(&dst).unwrap();
    assert_eq!(cleared.segments[3].crop, Some([0., 0., 0.5, 1.]));
    assert!(cleared.sources[cleared.segments[3].source]
        .inserted
        .as_ref()
        .unwrap()
        .screen_appearance()
        .is_none());
}

fn clip_fixture_and_append(src: &Path, dst: &Path) {
    clip(dst);
    let mut target = finish(dst, "屏幕", &[]).unwrap();
    target.append(src).unwrap();
    target.save().unwrap();
}

#[test]
fn swift_insert_scene_rejects_unsafe_or_unmapped_backgrounds() {
    let temp = tempdir().unwrap();
    let root = create_package(temp.path(), None).unwrap();
    let original = styles(&root);
    for background in [
        json!({"kind":"projectImage","relativePath":"../absent.png"}),
        json!({"kind":"systemImage","absolutePath":"/tmp/nonproject.png"}),
        json!({"kind":"dynamicFlow","dynamicPreset":"未实现"}),
        json!({"kind":"projectVideo","relativePath":"media/插入.mp4"}),
        json!({"kind":"pattern","patternPreset":"未识别的样式"}),
    ] {
        let mut data = original.clone();
        data["timeline"]["sourceSequence"]["segments"][1]["sceneStyle"]["canvas"]
            ["backgroundSource"] = background;
        fs::write(root.join("project.json"), data.to_string()).unwrap();
        assert!(Project::load(&root).is_err());
        assert!(!root.join("linux.json").exists());
    }
}
