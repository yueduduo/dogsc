use super::*;
use crate::{
    export::{export, ExportOptions},
    project::{probe, probe_audio, Segment, Source, Zoom},
};
use std::{fs, process::Command, sync::atomic::AtomicBool};

#[test]
fn legacy_and_current_sound_preferences() {
    let parse = |v| serde_json::from_value::<Settings>(v).unwrap();
    assert_eq!(parse(serde_json::json!({})), Settings::default());
    let prefs =
        parse(serde_json::json!({"motionSounds":true,"clickSounds":true,"interactionVolume":0.7}));
    assert_eq!(prefs.sound_mix.motion, "original");
    assert_eq!(prefs.sound_mix.click_volume, 0.7);
    let prefs = parse(serde_json::json!({"clickSounds":true,"soundMix":null}));
    assert_eq!(prefs.sound_mix.click_volume, 0.32);
    let prefs = parse(
        serde_json::json!({"clickSounds":true,"soundMix":{"click":"trackpad","clickVolume":0.87,"motion":"missing"}}),
    );
    assert_eq!(prefs.sound_mix.motion, "bass");
    assert_eq!(prefs.sound_mix.click, "trackpad");
    assert_eq!(prefs.sound_mix.click_volume, 0.87);
    assert_eq!(prefs, parse(serde_json::to_value(&prefs).unwrap()));
}

#[test]
fn edit_clock_repeat_suppression_and_movement() {
    let source = Source {
        duration: 5.,
        clicks: vec![
            (0.2, 0., 0.),
            (1., 0., 0.),
            (1.01, 0., 0.),
            (1.3, 0., 0.),
            (3., 0., 0.),
        ],
        ..Default::default()
    };
    let mut p = Project::new(Default::default(), source);
    p.segments = vec![Segment {
        crop: None,
        audio: Default::default(),
        source: 0,
        start: 0.5,
        duration: 2.5,
        speed: 2.,
    }];
    assert!(layer(&p).unwrap().is_none());
    p.interaction.click_sounds = true;
    let cues = plan(&p);
    assert_eq!(cues.len(), 2);
    assert_eq!(cues[0].start + cues[0].take.lead as i64, 6000);
    assert!(cues[1].gain < cues[0].gain);
    p.interaction.sound_mix.click_volume = 0.;
    assert!(layer(&p).unwrap().is_none());
    p.interaction.motion_sounds = true;
    p.zooms.push(Zoom {
        start: 0.,
        end: 1.2,
        x: 0.5,
        y: 0.5,
        scale: 2.,
        automatic: false,
    });
    let cues = plan(&p);
    assert_eq!(cues.len(), 2);
    assert!(cues[0].start < 0);
    assert_eq!(cues[0].take.lead, PUSH.lead);
    assert_eq!(cues[1].take.lead, RETURN.lead);
    let file = layer(&p).unwrap().unwrap();
    assert!((probe_audio(file.path()).unwrap() - p.duration()).abs() < 0.001);
    p.zooms.clear();
    assert!(layer(&p).unwrap().is_none());
    assert!(p.audio_clips.is_empty());
}

#[test]
fn click_banks_and_volume() {
    let sample = |name: &str, gain: f64| {
        let file = audition(Some(name), gain).unwrap();
        fs::read(file.path()).unwrap()[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| i16::from_le_bytes(*p))
            .collect::<Vec<_>>()
    };
    let quiet = sample("quiet", 0.7);
    let crisp = sample("crisp", 0.7);
    let pad = sample("trackpad", 0.7);
    assert!(quiet != crisp && quiet != pad && crisp != pad);
    let muted = sample("quiet", 0.);
    assert!(muted.iter().all(|v| *v == 0));
    let half = sample("quiet", 0.35);
    assert!(half
        .iter()
        .zip(quiet)
        .all(|(l, r)| (i32::from(*l) * 2 - i32::from(r)).abs() <= 1));
}

#[test]
fn exported_clicks_follow_edits_on_a_silent_source() {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("blank.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=white:s=160x90:r=25:d=3",
            "-an"
        ])
        .arg(&video)
        .status()
        .unwrap()
        .success());
    let mut p = Project::new(dir.path().to_owned(), probe(&video).unwrap());
    p.sources[0].clicks.push((1.5, 0.5, 0.5));
    p.interaction.click_sounds = true;
    p.interaction.sound_mix.click = "crisp".into();
    p.segments[0].speed = 2.;
    let output = dir.path().join("effects.m4a");
    export(
        &p,
        &output,
        &ExportOptions {
            codec: "aac".into(),
            ..Default::default()
        },
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&output)
        .args(["-f", "s16le", "-ar", "24000", "-ac", "1", "-"])
        .output()
        .unwrap();
    assert!(decoded.status.success());
    let pcm = decoded.stdout.as_chunks::<2>().0;
    let peak = |from: usize, to: usize| {
        pcm[from..to]
            .iter()
            .map(|p| i16::from_le_bytes(*p).unsigned_abs())
            .max()
            .unwrap()
    };
    assert!(peak(0, 12000) < 5);
    assert!(peak(17200, 18800) > 100);
    assert!(peak(24000, 32000) < 5);
}
