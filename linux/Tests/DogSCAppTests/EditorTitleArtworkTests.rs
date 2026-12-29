use super::*;
use crate::project::Source;
use serde_json::json;
use std::process::Command;

fn card(text: &str, face: Face) -> TitleCard {
    TitleCard {
        text: text.into(),
        face,
        ink: "#ee4020".into(),
    }
}

fn demo(root: &Path) -> Project {
    Project::new(
        root.into(),
        Source {
            width: 320,
            height: 180,
            duration: 4.,
            fps: 30.,
            kind: "整块屏幕".into(),
            ..Source::default()
        },
    )
}

#[test]
fn four_faces_fit_bounds_with_transparent_padding() {
    for face in [Face::Bold, Face::Spaced, Face::Chapter, Face::Serif] {
        let title = card(" 片名 · A\r\n第二章 ", face).normalized().unwrap();
        assert_eq!(title.text, "片名 · A 第二章");
        assert_eq!(title.ink, "#EE4020");
        let mut surface = title.surface().unwrap();
        let (w, h) = (surface.width() as usize, surface.height() as usize);
        assert!(w <= 2880 && h <= 1024);
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap();
        let pixel = |x: usize, y: usize| {
            let i = y * stride + x * 4;
            u32::from_ne_bytes(data[i..i + 4].try_into().unwrap())
        };
        assert!((0..w).all(|x| pixel(x, 0) == 0 && pixel(x, h - 1) == 0));
        assert!((0..h).all(|y| pixel(0, y) == 0 && pixel(w - 1, y) == 0));
        assert!((0..h).any(|y| (0..w).any(|x| pixel(x, y) == 0xffee4020)));
    }
    assert!(card(" ", Face::Bold).surface().is_err());
    assert!(card(&"字".repeat(97), Face::Spaced).surface().is_err());
    assert!(
        card(&"字".repeat(96), Face::Spaced)
            .surface()
            .unwrap()
            .width()
            <= 2880
    );
    assert!(decode(&json!({"titleCard":{"text":"Test","ink":"bad","face":"spaced"}})).is_err());
    assert!(decode(&json!({"animation":"script"})).is_err());
    assert!(decode(&json!({"enterDuration":-1.})).is_err());
}

#[test]
fn editable_titles_roundtrip_with_immutable_artwork() {
    let tmp = tempfile::tempdir().unwrap();
    let root = crate::manifest::create_package(tmp.path(), Some("Title")).unwrap();
    let movie = root.join("media/screen-0001.mov");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=black:s=320x180:r=30:d=4",
            "-threads",
            "2",
            "-c:v",
            "libx264",
        ])
        .arg(&movie)
        .status()
        .unwrap();
    assert!(status.success());
    let mut p = crate::manifest::finish(&root, "整块屏幕", &[]).unwrap();
    let chapter = card("01  /  开场", Face::Chapter);
    let i = p.add_title(chapter.clone(), 0.).unwrap();
    let j = p.add_title(chapter, 4.).unwrap();
    let first = p.stickers[i].clone();
    assert_eq!(first.image, p.stickers[j].image);
    assert_eq!(first.width, 0.34);
    assert_eq!(first.end, 3.);
    assert_eq!(p.stickers[j].end, 4.);
    assert_eq!(p.stickers[j].start, 3.75);
    assert_eq!(p.stickers[j].motion.enter_duration, 0.0625);
    let old = fs::read(&first.image).unwrap();
    p.edit_title(j, card("02  /  尾声", Face::Serif)).unwrap();
    assert_ne!(first.image, p.stickers[j].image);
    assert_eq!(first, p.stickers[i]);
    assert_eq!(old, fs::read(&first.image).unwrap());
    p.stickers[j].motion.animation = Preset::SlideTopLeft;
    p.stickers[j].motion.exit_animation = Some(Preset::Pop);
    p.stickers[j].motion.animation_curve = Curve::Gentle;
    p.save().unwrap();
    let reopened = Project::load(&root).unwrap();
    assert_eq!(reopened.stickers.len(), 2);
    let saved = &reopened.stickers[j];
    assert_eq!(saved.motion, p.stickers[j].motion);
    assert_eq!(saved.title, p.stickers[j].title);
    assert_eq!(saved.image, p.stickers[j].image);
    assert!((saved.x - p.stickers[j].x).abs() < 1e-9);
    let encoded: Value =
        serde_json::from_slice(&fs::read(root.join("project.json")).unwrap()).unwrap();
    let row = &encoded["timeline"]["stickerClips"][j];
    assert_eq!(row["titleCard"]["face"], "serif");
    assert_eq!(row["animation"], "slideTopLeft");
    assert_eq!(row["exitAnimation"], "pop");
}

#[test]
fn motion_curves_match_swift_timing_and_opposite_exit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut p = demo(tmp.path());
    p.add_title(card("Studio", Face::Bold), 0.5).unwrap();
    let s = &mut p.stickers[0];
    s.opacity = 0.8;
    s.motion.enter_duration = 1.;
    s.motion.exit_duration = 1.;
    for (curve, half) in [
        (Curve::Smooth, 0.5),
        (Curve::Gentle, 0.875),
        (Curve::Swift, 0.9375),
    ] {
        s.motion.animation_curve = curve;
        assert!((pose(s, 1.).opacity - 0.8 * half).abs() < 1e-10);
        assert!((pose(s, 3.).opacity - 0.8 * half).abs() < 1e-10);
    }
    s.motion.animation = Preset::SlideTopLeft;
    s.motion.animation_curve = Curve::Smooth;
    let a = pose(s, 0.5);
    let b = pose(s, 3.49);
    assert!(a.x + a.width < 0. && a.y + a.height < 0.);
    assert!(b.x > 1. && b.y > 1.);
    assert_eq!(&pose(s, 2.), s);
    assert_eq!(pose(s, 3.5).opacity, 0.);
    s.motion.animation = Preset::Pop;
    let middle = pose(s, 1.);
    assert!((middle.width / s.width - 0.86).abs() < 1e-10);
    assert!((middle.x + middle.width / 2. - 0.5).abs() < 1e-10);
    s.end = 1.;
    assert_eq!(pose(s, 0.75).opacity, 0.8);
    s.motion.exit_animation = Some(Preset::None);
    assert_eq!(pose(s, 0.99).opacity, 0.8);
    s.motion.animation = Preset::None;
    assert!(!animated(s));
}

#[test]
fn artwork_cannot_write_through_external_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let mut p = demo(dir.path());
    std::os::unix::fs::symlink(other.path(), dir.path().join("assets")).unwrap();
    assert!(p.add_title(card("blocked", Face::Bold), 0.).is_err());
    assert!(p.stickers.is_empty());
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
}
