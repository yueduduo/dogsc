use super::*;
use crate::project::{Project, Source};
use serde_json::json;
use std::{fs, process::Command};

fn sample(events: &[(f64, Activity)]) -> Project {
    let keyboard = events
        .iter()
        .map(|&(time, activity)| Event { time, activity })
        .collect::<Vec<_>>();
    let mut p = Project::new(
        "test".into(),
        Source {
            duration: 6.,
            width: 160,
            height: 90,
            fps: 30.,
            keyboard: keyboard.into(),
            ..Default::default()
        },
    );
    p.show_keyboard = true;
    p
}
fn spans(p: &Project) -> Vec<(f64, f64)> {
    p.keyboard_clips()
        .into_iter()
        .map(|c| (c.start, c.end))
        .collect()
}
fn sounds(p: &Project) -> Vec<f64> {
    p.keyboard_sounds().into_iter().map(|e| e.time).collect()
}

#[test]
fn keyboard_hints_legacy_tracks_remain_identical_and_unknown_values_do_not_create_events() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pointer.jsonl");
    let legacy = concat!(
        "{\"time\":0.1,\"location\":{\"x\":0.4,\"y\":0.5},\"kind\":\"move\"}\n",
        "{\"time\":0.6,\"location\":{\"x\":0.5,\"y\":0.7},\"kind\":\"leftClick\"}\n"
    );
    fs::write(&path, legacy).unwrap();
    let original = crate::cursor::read(&path).unwrap();
    assert_eq!(original.len(), 2);
    assert!(crate::cursor::read_tracks(&path)
        .unwrap()
        .keyboard
        .is_empty());
    let mut rows = legacy.to_owned();
    for (code, name) in [
        "typing",
        "command",
        "copy",
        "cut",
        "paste",
        "undo",
        "redo",
        "selectAll",
        "find",
        "save",
        "unknown",
        "free text",
    ]
    .iter()
    .enumerate()
    {
        let mut row = json!({"time":code as f64*0.1,"keyboardActivity":name,
            "text":"ignored","keyCode":9123,"modifiers":["command"]});
        if code != 0 {
            row["location"] = json!({"x":0.1,"y":0.2});
            row["kind"] = json!("leftClick");
        }
        rows += &format!("{row}\n");
    }
    rows += "{\"time\":3.5,\"keyboardActivity\":{\"text\":\"ignored\"}}\n";
    fs::write(&path, rows).unwrap();
    let tracks = crate::cursor::read_tracks(&path).unwrap();
    assert_eq!(tracks.pointer, original);
    assert_eq!(tracks.keyboard.len(), 10);
    assert_eq!(tracks.keyboard[0].activity, Activity::Typing);
    assert_eq!(tracks.keyboard[6].activity.shortcut(), Some("⇧ ⌘ Z"));
    assert_eq!(tracks.keyboard[7].activity, Activity::SelectAll);
    let labels = serde_json::to_string(&*tracks.keyboard).unwrap();
    assert!(!labels.contains("ignored") && !labels.contains("9123") && !labels.contains("unknown"));
}

#[test]
fn keyboard_hints_hold_and_join_typing_through_continuous_speed_edits() {
    use Activity::*;
    let mut p = sample(&[
        (0.25, Typing),
        (1.5, Typing),
        (3., Command),
        (4., Copy),
        (5., Typing),
    ]);
    p.split(2.).unwrap();
    p.speed(1, 2.).unwrap();
    assert_eq!(spans(&p), [(0.25, 2.5), (2.5, 3.), (3., 3.5), (3.5, 4.)]);
    assert_eq!(sounds(&p), [0.25, 1.5, 2.5, 3., 3.5]);
    assert_eq!(p.keyboard_limits(1), Some((2.5, 3.)));
    assert_eq!(p.keyboard_hint(0.25).unwrap().visibility, 0.);
    assert_eq!(p.keyboard_hint(1.75).unwrap().typing_phase, 0.5);
    assert_eq!(p.keyboard_hint(2.5).unwrap().activity, Command);
    assert!(p.keyboard_hint(4.).is_none());
    p.keyboard_style = Style {
        scale: 3.,
        opacity: 0.25,
        background_opacity: -0.2,
    };
    let frame = p.keyboard_hint(1.25).unwrap();
    assert_eq!(
        frame.style,
        Style {
            scale: 1.6,
            opacity: 0.25,
            background_opacity: 0.
        }
    );
    assert_eq!(frame.visibility, 1.);
    p.keyboard_style.opacity = 0.;
    assert!(p.keyboard_hint(1.).is_none());
    assert_eq!(p.keyboard_sounds().len(), 5);
    p.edit_keyboard(0, false, true, false).unwrap();
    assert_eq!(sounds(&p), [2.5, 3., 3.5]);
    assert_eq!(p.keyboard_windows().len(), 4);
}

#[test]
fn keyboard_hints_multiple_occurrences_keep_their_own_hidden_muted_and_removed_edits() {
    let mut p = sample(&[(1., Activity::Copy), (2., Activity::Save)]);
    p.segments.push(p.segments[0].clone());
    p.speed(1, 2.).unwrap();
    assert_eq!(sounds(&p), [1., 2., 6.5, 7.]);
    p.edit_keyboard(2, true, false, false).unwrap();
    p.edit_keyboard(3, false, true, false).unwrap();
    assert!(p.keyboard_hint(6.8).is_none());
    assert!(p.keyboard_hint(7.2).is_some());
    assert_eq!(sounds(&p), [1., 2., 6.5]);
    p.move_segment(1, 0).unwrap();
    assert_eq!(sounds(&p), [0.5, 4., 5.]);
    assert!(p.keyboard_clips()[0].hidden);
    p.edit_keyboard(1, false, false, true).unwrap();
    assert_eq!(p.keyboard_clips().len(), 3);
    assert_eq!(sounds(&p), [0.5, 4., 5.]);
    p.delete(1).unwrap();
    p.edit_keyboard(0, false, false, true).unwrap();
    assert!(p.keyboard_clips().is_empty());
    assert!(p.keyboard_sounds().is_empty());
    assert!(p.has_keyboard_activity());
}

#[test]
fn keyboard_hints_timed_split_suppresses_only_original_strokes_across_primary_cuts() {
    let mut p = sample(&[
        (0.5, Activity::Typing),
        (1.5, Activity::Typing),
        (2.5, Activity::Typing),
    ]);
    let original = p.keyboard_clips()[0];
    assert!(p.adjust_keyboard(0, 0.5, 3.75, Some(0.51)).is_err());
    assert_eq!(p.adjust_keyboard(0, 0.5, 3.75, Some(1.5)).unwrap(), 1);
    assert_eq!(spans(&p), [(0.5, 1.5), (1.5, 3.75)]);
    p.edit_keyboard(1, false, true, false).unwrap();
    assert_eq!(sounds(&p), [0.5]);
    assert_eq!(p.keyboard_windows(), [original]);
    assert_eq!(p.keyboard_hint(1.5).unwrap().visibility, 1.);
    p.split(1.5).unwrap();
    p.split(2.).unwrap();
    assert_eq!(p.keyboard_windows(), [original]);
    assert_eq!(sounds(&p), [0.5]);
    p.speed(2, 2.).unwrap();
    assert_eq!(spans(&p), [(0.5, 1.5), (1.5, 2.875)]);
    p.speed(2, 1.).unwrap();
    p.merge(1).unwrap();
    p.merge(0).unwrap();
    p.edit_keyboard(1, false, false, false).unwrap();
    assert_eq!(sounds(&p), [0.5, 1.5, 2.5]);
    p.adjust_keyboard(1, 1.75, 2.25, None).unwrap();
    assert_eq!(sounds(&p), [0.5]);
    assert!(p.adjust_keyboard(1, 1.45, 1.7, None).is_err());
    p.adjust_keyboard(1, 1.5, 3.5, None).unwrap();
    assert_eq!(sounds(&p), [0.5, 1.5, 2.5]);
}

#[test]
fn keyboard_hints_retain_manual_tail_after_deleting_the_original_event() {
    let mut p = sample(&[(0.5, Activity::Copy)]);
    p.adjust_keyboard(0, 0.5, 3., None).unwrap();
    p.split(2.).unwrap();
    p.delete(0).unwrap();
    assert_eq!(spans(&p), [(0., 1.)]);
    assert!(p.has_keyboard_activity());
    assert!(p.keyboard_sounds().is_empty());
    assert_eq!(p.keyboard_hint(0.5).unwrap().activity, Activity::Copy);
}

fn package(folder: &std::path::Path) -> std::path::PathBuf {
    let root = crate::manifest::create_package(folder, Some("匿名提示")).unwrap();
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=160x96:r=12:d=4",
            "-threads",
            "1",
            "-c:v",
            "libx264"
        ])
        .arg(root.join("media/sample.mov"))
        .status()
        .unwrap()
        .success());
    root
}

#[test]
fn keyboard_hints_aligned_clock_sanitizes_tags_and_maps_each_mac_occurrence() {
    let temp = tempfile::tempdir().unwrap();
    let root = package(temp.path());
    let path = root.join("events/pointer.jsonl");
    let content = [
        json!({"time":0.3,"keyboardActivity":"save"}),
        json!({"time":1.25,"keyboardActivity":"copy","text":"ignored","keyCode":9123,
            "location":{"x":0.4,"y":0.2},"kind":"leftClick"}),
        json!({"time":1.6,"keyboardActivity":"unknown"}),
    ]
    .map(|v| v.to_string())
    .join("\n");
    fs::write(&path, &content).unwrap();
    let first = "B49A4660-6700-44C7-B7DE-CAF000000001";
    let next = "B49A4660-6700-44C7-B7DE-CAF000000002";
    let data = json!({"version":28,"media":{"screen":{"relativePath":"media/sample.mov"},
        "pointerEvents":{"relativePath":"events/pointer.jsonl","sourceStartTime":0.5,"startOffset":0.25}},
        "timeline":{"sourceSequence":{"kind":"edited","segments":[
            {"id":first,"sourceStart":0.5,"sourceDuration":2.0,"playbackRate":1.0},
            {"id":next,"sourceStart":0.5,"sourceDuration":2.0,"playbackRate":2.0}
        ]},"showsKeyboardHints":true,
        "keyboardEdits":{"segments":{(next.to_lowercase()):{"1000000":{"hidden":true,"muted":true,"removed":false}}}}}});
    fs::write(root.join("project.json"), data.to_string()).unwrap();
    let p = Project::load(&root).unwrap();
    let src = &p.sources[0];
    assert!(src.pointer.is_empty());
    assert!(!crate::cursor::enabled(src, &p.cursor));
    assert_eq!(src.keyboard.len(), 1);
    assert!((src.keyboard[0].time - 1.).abs() < 1e-8);
    let aligned: Value =
        serde_json::from_slice(&fs::read(src.events.as_ref().unwrap()).unwrap()).unwrap();
    assert_eq!(
        aligned,
        json!({"time":src.keyboard[0].time,"keyboardActivity":"copy"})
    );
    let clips = p.keyboard_clips();
    assert_eq!(clips.len(), 2);
    assert!((clips[0].start - 0.5).abs() < 1e-8);
    assert!((clips[1].start - 2.25).abs() < 1e-8);
    assert!(clips[1].hidden && clips[1].muted);
    assert_eq!(sounds(&p), [clips[0].start]);
    assert!(p.keyboard_hint(2.5).is_none());
    p.save().unwrap();
    let restored = Project::load(&root).unwrap();
    assert_eq!(restored.keyboard_clips(), clips);
    assert_eq!(fs::read_to_string(path).unwrap(), content);
}

#[test]
fn keyboard_hints_treat_a_different_take_as_a_hard_cut() {
    let mut p = sample(&[(1.85, Activity::Typing), (2.25, Activity::Typing)]);
    p.split(2.).unwrap();
    assert_eq!(spans(&p), [(1.85, 3.5)]);
    p.sources.push(p.sources[0].clone());
    p.segments[1].source = 1;
    assert_eq!(spans(&p), [(1.85, 2.), (2.25, 3.5)]);
    assert!(p.keyboard_hint(2.1).is_none());
    p.sources[1].keyboard = vec![Event {
        time: 2.5,
        activity: Activity::Undo,
    }]
    .into();
    assert_eq!(sounds(&p), [1.85, 2.5]);
    assert_eq!(p.keyboard_hint(2.7).unwrap().activity, Activity::Undo);
}

#[test]
fn keyboard_hints_mac_full_recording_and_linux_sidecar_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let root = package(temp.path());
    let event_path = root.join("events/pointer.jsonl");
    let content=[
        json!({"time":0.25,"kind":"move","keyboardActivity":"copy","location":{"x":0.5,"y":0.5},"modifiers":[]}),
        json!({"time":1.0,"keyboardActivity":"typing"}),
        json!({"time":1.75,"keyboardActivity":"typing"}),
        json!({"time":2.75,"keyboardActivity":"save"}),
    ].map(|v|v.to_string()).join("\n");
    fs::write(&event_path, &content).unwrap();
    let data = json!({"version":28,"title":"Mac","media":{"screen":{"relativePath":"media/sample.mov"},
        "pointerEvents":{"relativePath":"events/pointer.jsonl"}},"audio":{"typingSounds":true},
        "timeline":{"sourceSequence":{"kind":"fullRecording"},"showsKeyboardHints":true,
          "keyboardHintStyle":{"opacity":0.7,"backgroundOpacity":2.,"scale":0.05},
          "keyboardEdits":{"segments":{(FULL):{"250000":{"hidden":true,"muted":false,"removed":false},
           "2750000":{"hidden":false,"muted":true,"removed":false}}}}}});
    let manifest = root.join("project.json");
    fs::write(&manifest, data.to_string()).unwrap();
    let mut p = Project::load(&root).unwrap();
    assert!(p.sources[0].pointer.is_empty());
    assert!(!crate::cursor::enabled(&p.sources[0], &p.cursor));
    assert_eq!(
        p.keyboard_style,
        Style {
            scale: 0.5,
            opacity: 0.7,
            background_opacity: 1.
        }
    );
    assert!(p.keyboard_clips()[0].hidden && p.keyboard_clips()[2].muted);
    assert_eq!(sounds(&p), [0.25, 1., 1.75]);
    assert!(p.interaction.typing_sounds);
    p.adjust_keyboard(1, 1., 2.75, Some(1.75)).unwrap();
    p.edit_keyboard(2, false, false, true).unwrap();
    p.split(1.25).unwrap();
    p.speed(1, 2.).unwrap();
    p.save().unwrap();
    let file: Value = serde_json::from_slice(&fs::read(root.join("linux.json")).unwrap()).unwrap();
    assert_eq!(file["audio"]["typingSounds"], true);
    let first = file["timeline"]["sourceSequence"]["segments"][0]["id"]
        .as_str()
        .unwrap();
    assert_eq!(
        file["timeline"]["keyboardEdits"]["segments"][first]["250000"]["hidden"],
        true
    );
    assert!(file["timeline"]["keyboardEdits"]["parts"][first].is_array());
    assert_eq!(fs::read_to_string(event_path).unwrap(), content);
    assert_eq!(fs::read_to_string(manifest).unwrap(), data.to_string());
    let restored = Project::load(&root).unwrap();
    assert_eq!(restored.segments, p.segments);
    assert_eq!(restored.keyboard_clips(), p.keyboard_clips());
    assert_eq!(restored.keyboard_windows(), p.keyboard_windows());
    assert_eq!(sounds(&restored), [0.25, 1.]);
    assert_eq!(restored.keyboard_style, p.keyboard_style);
    assert!(restored.show_keyboard && restored.interaction.typing_sounds);
}
