use super::*;
use crate::project::{Cue, Source, Zoom};

fn project() -> Project {
    let mut p = Project::new(
        "/demo.dogscproject".into(),
        Source {
            video: "/screen.mov".into(),
            width: 1280,
            height: 720,
            fps: 30.,
            duration: 12.,
            clicks: vec![(2.5, 0.15, 0.18), (5.5, 0.45, 0.3), (10., 0.6, 0.7)],
            ..Default::default()
        },
    );
    p.cues = [
        (1., 1.5, "嗯。"),
        (2., 3., "开始演示！\nFirst take"),
        (3.25, 4., "开始演示\nKeep this one"),
        (8., 8.5, "嗯，接下来…"),
    ]
    .into_iter()
    .map(|(start, end, text)| Cue {
        start,
        end,
        text: text.into(),
    })
    .collect();
    p
}

fn suggest(p: &Project, text: &str) -> Preview {
    let plan = local_plan(p, 7., text).unwrap();
    preview(p, 7., &plan).unwrap()
}

#[test]
fn smart_edit_replans_surviving_clicks_and_logs_both_clocks() {
    let p = project();
    let result = suggest(&p, "帮我智能剪辑这个项目。");
    assert_eq!(p.duration(), 12.);
    assert_eq!(p.cues.len(), 4);
    assert!(p.zooms.is_empty());
    let q = result.project;
    q.validate().unwrap();
    assert_eq!(q.duration(), 10.5);
    assert_eq!(q.cues.len(), 2);
    assert_eq!(q.cues[0].text, "开始演示\nKeep this one");
    assert_eq!(q.cues[1].text, "嗯，接下来…");
    assert_eq!(q.zooms.len(), 2);
    assert!(q.zooms.iter().all(|z| z.automatic));
    assert_eq!(q.zooms[0].x, 0.45);
    assert_eq!(q.zooms[1].x, 0.6);
    let log = result.log;
    assert_eq!((log.origin, result.position), (7., 5.5));
    assert_eq!(log.first_output(), Some(1.));
    assert_eq!(log.steps.len(), 4);
    assert_eq!(
        log.rows,
        vec![
            ("口播", "语气词 1 处 · 重录 1 处".into()),
            ("主轨道", "删除 2 段，缩短 1.50 秒".into()),
            ("新增运镜", "2 段".into()),
            ("字幕", "4 → 2 条".into())
        ]
    );
    assert_eq!((log.steps[1].before, log.steps[1].after), (2., 1.5));
    assert!(log.steps[1].detail.contains("开始演示"));
    for (step, zoom) in log.steps[2..].iter().zip(&q.zooms) {
        assert!((step.before - step.after - 1.5).abs() < 1e-6);
        assert_eq!(step.after, zoom.start);
    }
}

#[test]
fn speech_motion_and_review_only_requests_are_independent() {
    let p = project();
    for text in [
        "口误",
        "剪掉之前的口误",
        "智能剪辑，不要自动生成运镜",
        "移除口误，别做缩放",
    ] {
        let q = suggest(&p, text).project;
        assert_eq!(q.duration(), 10.5, "{text}");
        assert!(q.zooms.is_empty(), "{text}");
    }
    for text in [
        "运镜",
        "帮我智能剪辑，只做运镜",
        "不要移除口误，自动运镜",
        "保留重录和语气词，自动缩放",
    ] {
        let q = suggest(&p, text).project;
        assert_eq!(q.cues, p.cues, "{text}");
        assert_eq!(q.zooms.len(), 3, "{text}");
        assert!(!wants_speech(text));
    }
    for text in [
        "把口误处标在时间线上，先别剪",
        "只标记口误",
        "标出重复和口误",
        "标记口误",
    ] {
        let q = suggest(&p, text).project;
        assert_eq!(q.cues, p.cues, "{text}");
        assert!(q.zooms.is_empty());
        assert_eq!(q.markers.len(), 2);
        assert_eq!(q.markers[0].name, "独立语气词");
        assert_eq!(q.markers[1].name, "重复录制");
        assert_eq!(q.markers[1].time, 2.);
    }
    for text in [
        "不要剪口误",
        "先别动运镜",
        "不要加标记",
        "暂时不需要缩放",
        "帮我打开终端",
    ] {
        assert!(local_plan(&p, 0., text).is_err(), "{text}");
    }
}

#[test]
fn merged_trim_and_marker_use_output_seconds_after_speed_change() {
    let mut p = project();
    p.split(4.).unwrap();
    p.speed(1, 2.).unwrap();
    let raw = local_plan(
        &p,
        2.5,
        "剪掉播放头之前，移除口误，自动运镜，添加标记“开场”",
    )
    .unwrap();
    let result = preview(&p, 2.5, &raw).unwrap();
    let q = result.project;
    q.validate().unwrap();
    assert_eq!(q.duration(), 5.);
    assert_eq!(q.segments[0].start, 3.);
    assert_eq!(q.segments[1].speed, 2.);
    assert_eq!(q.markers[0].name, "开场");
    assert_eq!(q.markers[0].time, 0.);
    assert_eq!(result.position, 0.);
    assert_eq!(result.log.steps.len(), 4);
    assert_eq!(result.log.steps.last().unwrap().before, 3.);
    assert_eq!(result.log.steps.last().unwrap().after, 0.);
    assert!(result.log.rows.contains(&("新增标记", "1 处".into())));
}

#[test]
fn manual_camera_work_survives_and_same_count_changes_are_reported() {
    let mut p = project();
    let manual = Zoom {
        start: 5.,
        end: 6.,
        scale: 2.5,
        x: 0.3,
        y: 0.6,
        automatic: false,
    };
    p.zooms.push(manual.clone());
    p.auto_zoom();
    assert_eq!(p.zooms.len(), 3);
    assert!(preview(&p, 0., AUTO).is_err());
    p.sources[0].clicks[0].1 = 0.26;
    let result = suggest(&p, "运镜");
    assert_eq!(result.project.zooms.len(), 3);
    assert!(result.project.zooms.contains(&manual));
    assert_eq!(result.log.steps.len(), 1);
    assert_eq!(result.log.rows, vec![("调整运镜", "1 段".into())]);
    let result = suggest(&p, "去掉口误，自动运镜");
    let manual = result.project.zooms.iter().find(|z| !z.automatic).unwrap();
    assert_eq!((manual.start, manual.end, manual.scale), (3.5, 4.5, 2.5));
}

#[test]
fn missing_or_removed_evidence_does_not_fabricate_camera_work() {
    let mut p = project();
    p.sources[0].clicks.truncate(1);
    let q = suggest(&p, "智能剪辑").project;
    assert!(q.zooms.is_empty());
    p.sources[0].clicks.clear();
    assert!(local_plan(&p, 0., "运镜").is_err());
    p.cues.clear();
    let error = local_plan(&p, 0., "智能剪辑").unwrap_err();
    assert!(error.contains("whisper.cpp"));
    assert!(!wants_speech(
        r#"{"edits":[{"name":"marker_add","arguments":{"name":"口误","start":1}}]}"#
    ));
}

#[test]
fn do_not_confuse_repeated_words_across_recordings_or_source_jumps() {
    let mut p = project();
    p.cues.remove(0);
    p.split(3.).unwrap();
    assert!(local_plan(&p, 0., "口误").is_ok());
    p.sources.push(p.sources[0].clone());
    p.segments[1].source = 1;
    assert!(local_plan(&p, 0., "口误").is_err());
    p.segments[1].source = 0;
    p.segments[1].start = 1.;
    assert!(local_plan(&p, 0., "口误").is_err());
}

#[test]
fn private_recognition_imports_only_the_reviewed_cut_ranges() {
    let recognized = project();
    let mut original = recognized.clone();
    original.cues.clear();
    let raw = local_plan(&recognized, 7., "帮我移除口误并添加运镜").unwrap();
    assert!(!raw.contains("开始演示"));
    let result = preview(&original, 7., &raw).unwrap();
    assert!(result.project.cues.is_empty());
    assert_eq!(result.project.duration(), 10.5);
    assert_eq!(result.project.zooms.len(), 2);
    assert!(!result.changes.contains("开始演示"));
    assert!(result.log.rows.iter().all(|(label, _)| *label != "字幕"));
}

#[test]
fn limits_fail_before_a_partial_plan_can_be_applied() {
    let mut p = project();
    p.cues = (0..257)
        .map(|i| Cue {
            start: i as f64 * 0.04,
            end: i as f64 * 0.04 + 0.025,
            text: "uh".into(),
        })
        .collect();
    assert!(local_plan(&p, 0., "口误").unwrap_err().contains("256"));
    assert!(local_plan(&p, 0., "标记口误").unwrap_err().contains("64"));
    assert_eq!(p.duration(), 12.);
    assert!(p.markers.is_empty());
}

#[test]
fn summary_tracks_real_side_effects_and_same_count_caption_edits() {
    let mut p = project();
    p.auto_zoom();
    let result = suggest(&p, "剪掉播放头之前");
    // A short tail from the second click survives the plain trim.
    assert_eq!(result.project.zooms.len(), 2);
    assert!(result.log.rows.contains(&("缩放", "3 → 2 段".into())));
    assert!(result.log.rows.contains(&("字幕", "4 → 1 条".into())));
    let mut changed = p.cues.clone();
    changed[1].text = "修改第二条".into();
    let raw = json!({"edits":[{"name":"subtitles_set","arguments":{"cues":changed}}]}).to_string();
    let result = preview(&p, 0., &raw).unwrap();
    assert_eq!(result.log.rows, vec![("字幕", "调整 1 条".into())]);
    assert_eq!(result.log.first_output(), Some(2.));
    let raw = json!({"edits":[
        {"name":"subtitles_set","arguments":{"cues":changed}},
        {"name":"subtitles_set","arguments":{"cues":p.cues}}
    ]})
    .to_string();
    assert!(preview(&p, 0., &raw).is_err());
}

#[test]
fn operation_log_does_not_claim_a_marker_removed_by_a_later_cut() {
    let p = project();
    let raw = json!({"edits":[
        {"name":"marker_add","arguments":{"start":1.5,"name":"复核"}},
        {"name":"timeline_cut","arguments":{"ranges":[{"start":1.,"end":2.}]}}
    ]})
    .to_string();
    let result = preview(&p, 2., &raw).unwrap();
    assert!(result.project.markers.is_empty());
    assert!(result
        .log
        .rows
        .iter()
        .all(|(label, _)| !label.contains("标记")));
    assert_eq!(result.log.steps[0].after, 1.);
}

#[test]
fn smart_cut_discards_lingering_auto_zoom_tails_without_a_surviving_click() {
    let mut p = project();
    p.sources[0].clicks.truncate(1);
    p.auto_zoom();
    assert_eq!(p.zooms.len(), 1);
    let plain = suggest(&p, "移除口误").project;
    assert!(!plain.zooms.is_empty());
    let smart = suggest(&p, "智能剪辑").project;
    assert!(smart.zooms.is_empty());
}
