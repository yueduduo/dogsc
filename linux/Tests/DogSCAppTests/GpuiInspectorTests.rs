use super::library::{import_title, local_asset, project_assets, thumbnail, Kind};
use super::subtitles::{new_cue, split_words};
use super::titles::{hide_sticker, sticker_size, title_card};
use super::*;
use crate::project::Source;

fn project(root: &Path) -> Project {
    Project::new(
        root.into(),
        Source {
            video: root.join("screen.mov"),
            width: 640,
            height: 360,
            fps: 30.,
            duration: 6.,
            kind: "整块屏幕".into(),
            ..Default::default()
        },
    )
}

#[test]
fn caption_insert_respects_gaps_and_preserves_bilingual_text() {
    let mut p = project(Path::new(""));
    p.cues.push(Cue {
        start: 2.5,
        end: 5.95,
        text: "结束".into(),
    });
    let i = new_cue(&mut p, 0., "主字幕\nEnglish".into()).unwrap();
    assert_eq!(i, 0);
    assert_eq!(split_words(&p.cues[i]), ("主字幕", "English"));
    assert_eq!(new_cue(&mut p, 0.5, "下一个".into()).unwrap(), 1);
    assert_eq!((p.cues[1].start, p.cues[1].end), (2., 2.5));
    assert!(new_cue(&mut p, 5., "   ".into()).is_err());
    assert!(new_cue(&mut p, 6., "a".into()).is_err());
    assert!(p.srt_with_secondary(false).contains("主字幕"));
    assert!(!p.srt_with_secondary(false).contains("English"));
    p.validate().unwrap();
}

#[test]
fn title_import_uses_safe_parser_and_immutable_artwork() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = project(dir.path());
    let file = dir.path().join("片名.dmhtml");
    fs::write(&file, "<script>throw 1</script><p>标题</p>").unwrap();
    assert!(import_title(&mut p, &file, 1.).is_err());
    assert!(p.stickers.is_empty());
    fs::write(
        &file,
        "<meta name='dogsc-duration' content='3'><p style='color:#443342'>导出标题</p>",
    )
    .unwrap();
    let i = import_title(&mut p, &file, 4.).unwrap();
    let first = p.stickers[i].clone();
    assert_eq!(first.end, 6.);
    assert_eq!(first.title.as_ref().unwrap().text, "导出标题");
    let s = &mut p.stickers[i];
    s.opacity = 0.33;
    hide_sticker(s);
    assert_eq!(s.opacity, 0.);
    hide_sticker(s);
    assert_eq!(s.opacity, 0.33);
    sticker_size(s, 2.);
    assert!(s.x >= 0. && s.x + s.width <= 1.);
    assert!(s.y >= 0. && s.y + s.height <= 1.);
    let style = &mut s.html.as_mut().unwrap().style;
    style.family = "Monospace".into();
    style.fill = Some(color_code("aef637").unwrap());
    style.bold = Some(false);
    title_card(&mut p, i, |c| c.text = "文字已更新".into()).unwrap();
    assert_ne!(first.image, p.stickers[i].image);
    assert!(first.image.is_file());
    assert!(p.stickers[i].image.is_file());
    assert_eq!(
        p.stickers[i].html.as_ref().unwrap().original.text,
        "导出标题"
    );
    p.validate().unwrap();
    assert!(color_code("#12GG33").is_err());
    assert!(color_code("#12345678").is_err());
}

#[test]
fn project_media_deduplicates_source_and_decodes_a_local_movie() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = project(dir.path());
    let video = p.sources[0].video.clone();
    assert!(std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=160x90:r=10:d=1",
            "-threads",
            "1",
            "-c:v",
            "libx264"
        ])
        .arg(&video)
        .status()
        .unwrap()
        .success());
    p.split(2.).unwrap();
    let list = project_assets(&p);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].selection, Some((Tab::Clip, 0, 0.)));
    let thumb = thumbnail(&video).unwrap();
    let bytes = thumb.as_bytes(0).unwrap();
    assert_eq!(bytes.len(), 320 * 200 * 4);
    assert!(bytes[0] < 10 && bytes[1] < 10 && bytes[2] > 240 && bytes[3] == 255);
    assert!(local_asset("Movie.MOV".into()).is_some_and(|v| v.kind == Kind::Video));
    assert!(local_asset("bad.js".into()).is_none());
}
