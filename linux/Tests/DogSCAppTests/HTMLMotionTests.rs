use super::*;
use crate::project::Project;
use std::{env, os::unix::fs::symlink, process::Command, thread, time::Duration};

const SAMPLE: &str = r##"<!doctype html><html lang="zh-Hans"><head>
<meta charset="utf-8"><meta name="dogsc-duration" content="1.4" />
<script id="dogsc-params" type="application/json">
{"标题":"第一幕","主色":"#1560cf","face":"serif","animation":"slideUp","exitAnimation":"fade","animationCurve":"gentle","enterDuration":0.2,"exitDuration":0.1}
</script></head><body><h1 data-param="标题" style="color:var(--主色)">备用文字</h1></body></html>"##;

#[test]
fn dogsc_duration_parameters_and_plain_text() {
    let title = parse(SAMPLE).unwrap();
    assert_eq!(title.card.text, "第一幕");
    assert_eq!(title.card.ink, "#1560CF");
    assert_eq!(title.card.face, Face::Serif);
    assert_eq!(title.motion.animation, Preset::SlideUp);
    assert_eq!(title.motion.exit_animation, Some(Preset::Fade));
    assert_eq!(title.motion.animation_curve, Curve::Gentle);
    assert_eq!(title.duration, 1.4);
    assert_eq!(title.motion.enter_duration, 0.2);
    assert_eq!(
        parse("<p style='color:#bbdde0'>A &amp; B</p>")
            .unwrap()
            .card
            .text,
        "A & B"
    );
    assert_eq!(
        parse(&SAMPLE.replace("标题", "名称")).unwrap().card.text,
        "第一幕"
    );
}

#[test]
fn never_evaluate_script_load_assets_or_import_ambiguous_html() {
    for raw in [
        "<h1 onload='alert(1)'>Text</h1>",
        "<h1 style='color:#abcdef;background:url(file:///tmp/x)'>Text</h1>",
        "<script>window.dogsc={seek(){}}</script><h1>X</h1>",
        "<style>@import 'https://example.invalid'</style><p>Title</p>",
        "<h1><img src='file:///tmp/x'></h1>",
        "<script type='application/json' id='dogsc-params' src='script'>{}</script><h1>Text</h1>",
        "<html><h1>A</h1><span>B</span></html>",
        "<meta name='dogsc-duration' content='NaN'><h1>A</h1>",
        "<meta http-equiv='refresh' content='0'><h1>A</h1>",
        "<div data-param='a'>unbound</div>",
        "<span id='x' id='y'>A</span>",
        "<h1>ok</h1><svg></svg>",
        "<!--dogsc-motion-v1--><h1>A</h1>",
        "<body><h1>unclosed</h1>",
        "<iframe src='https://example.invalid'></iframe>",
        r#"<script type="application/json" id="dogsc-params">{"title":"\u003cimg\u003e"}</script>"#,
        r#"<script type="application/json" id="dogsc-params">{"title":"hello","command":"exec"}</script>"#,
    ] {
        assert!(parse(raw).is_err(), "accepted {raw}");
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sample.html");
    fs::write(&file, SAMPLE).unwrap();
    let link = dir.path().join("link.html");
    symlink(&file, &link).unwrap();
    assert!(read(&link).is_err());
    fs::write(&file, " ".repeat(LIMIT + 1)).unwrap();
    assert!(read(&file).is_err());
}

#[test]
fn native_title_dialog_revises_import_and_keeps_deterministic_motion() {
    let dir = tempfile::tempdir().unwrap();
    if env::var_os("DOGSC_HTML_XVFB").is_none() {
        assert!(Command::new("xvfb-run")
            .args(["-a", "timeout", "20s"])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
            .env("DOGSC_HTML_XVFB", "1")
            .env("GDK_BACKEND", "x11")
            .env("XDG_CONFIG_HOME", dir.path())
            .env("HOME", dir.path())
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("GSETTINGS_BACKEND", "memory")
            .env("GIO_USE_VFS", "local")
            .env("NO_AT_BRIDGE", "1")
            .status()
            .unwrap()
            .success());
        return;
    }
    gtk::init().unwrap();
    let root = crate::manifest::create_package(dir.path(), Some("NativeTitle")).unwrap();
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=s=160x90:r=15:d=3"
        ])
        .arg(root.join("media/screen-0001.mov"))
        .status()
        .unwrap()
        .success());
    let p = crate::manifest::finish(&root, "整块屏幕", &[]).unwrap();
    let (window, state) = super::super::build(p);
    window.show_all();
    let file = dir.path().join("title.dmhtml");
    fs::write(&file, SAMPLE).unwrap();
    let mut editor = state.borrow_mut();
    for response in [Response::Cancel, Response::Ok] {
        let proposed = read(&file).unwrap();
        glib::timeout_add_local_once(Duration::from_millis(90), move || {
            let dialog = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Dialog>().ok())
                .find(|d| d.is_visible())
                .unwrap();
            let entry = dialog
                .content_area()
                .children()
                .into_iter()
                .find_map(|w| w.downcast::<gtk::Entry>().ok())
                .unwrap();
            assert_eq!(entry.text(), "第一幕");
            entry.set_text("第二幕");
            dialog.response(response);
        });
        editor.import_title_dialog(
            "标题.html".into(),
            proposed.card,
            proposed.motion,
            proposed.duration,
        );
        if response == Response::Cancel {
            assert!(editor.project.stickers.is_empty());
        }
    }
    let sticker = editor.project.stickers[0].clone();
    assert_eq!(sticker.title.as_ref().unwrap().text, "第二幕");
    assert_eq!(sticker.end, 1.4);
    assert!(sticker.image.starts_with(root.join("assets")));
    assert_eq!(
        &fs::read(&sticker.image).unwrap()[..8],
        b"\x89PNG\r\n\x1a\n"
    );
    let pose = |t| crate::title::pose(&sticker, t);
    let first = pose(0.05);
    assert_ne!(first.y, pose(0.7).y);
    assert_eq!(first, pose(0.05));
    assert!(editor.save());
    assert_eq!(
        Project::load(&root).unwrap().stickers[0].title,
        sticker.title
    );
    editor.undo();
    assert!(editor.project.stickers.is_empty());
    editor.redo();
    drop(editor);
    window.close();
}
