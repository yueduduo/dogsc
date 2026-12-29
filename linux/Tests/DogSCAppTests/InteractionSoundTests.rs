use super::*;
use crate::{
    export::{export, ExportOptions},
    keyboard::{Activity, Event},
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
    let old = parse(serde_json::json!({"typingSounds":true}));
    assert!(old.typing_sounds);
    assert_eq!(old.sound_mix.typing, "felt");
    assert!((old.sound_mix.typing_volume * 0.69 - 0.32 * 0.28).abs() < 1e-9);
    let mut saved = parse(
        serde_json::json!({"typingSounds":true,"soundMix":{"typing":"laptop","typingVolume":0.37}}),
    );
    assert_eq!(saved.sound_mix.typing, "laptop");
    assert_eq!(saved.sound_mix.typing_volume, 0.37);
    assert_eq!(saved, parse(serde_json::to_value(&saved).unwrap()));
    saved.sound_mix.typing_volume = f64::NAN;
    assert!(saved.validate().is_err());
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
        keyboard: Default::default(),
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

fn blank_project(root: &std::path::Path) -> Project {
    let video = root.join("blank.mp4");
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
    Project::new(root.to_owned(), probe(&video).unwrap())
}

fn exported_audio(p: &Project, codec: &str) -> Vec<u8> {
    let output = p.root.join(if codec == "aac" {
        "effects.m4a"
    } else {
        "effects.mp4"
    });
    export(
        p,
        &output,
        &ExportOptions {
            codec: codec.into(),
            ..Default::default()
        },
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&output)
        .args([
            "-map", "0:a:0", "-f", "s16le", "-ar", "24000", "-ac", "1", "-",
        ])
        .output()
        .unwrap();
    assert!(decoded.status.success());
    decoded.stdout
}

#[test]
fn exported_clicks_follow_edits_on_a_silent_source() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = blank_project(dir.path());
    p.sources[0].clicks.push((1.5, 0.5, 0.5));
    p.interaction.click_sounds = true;
    p.interaction.sound_mix.click = "crisp".into();
    p.segments[0].speed = 2.;
    let decoded = exported_audio(&p, "aac");
    let pcm = decoded.as_chunks::<2>().0;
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

#[test]
fn typing_takes_match_mac_frames_accents_and_rhythm() {
    let mut examples = vec![];
    for (name, bank, frames) in [
        ("walnut", WALNUT.as_slice(), 4800),
        ("felt", FELT.as_slice(), 4392),
        ("laptop", LAPTOP.as_slice(), 3816),
        ("typewriter", TYPEWRITER.as_slice(), 4728),
    ] {
        for take in bank {
            assert_eq!(take.pcm.len(), frames * FRAME_BYTES);
            let magnitude = |pair: &[u8; 2]| i16::from_le_bytes(*pair).unsigned_abs();
            let peak = take
                .pcm
                .as_chunks::<2>()
                .0
                .iter()
                .map(magnitude)
                .max()
                .unwrap();
            assert!(peak > 100);
            assert_eq!(
                take.pcm[take.lead * 4..take.lead * 4 + 4]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(magnitude)
                    .max(),
                Some(peak)
            );
        }
        let file = audition_typing(name).unwrap();
        let peaks = typing_peaks(name).unwrap();
        assert!(peaks.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(peaks.iter().any(|v| *v > 0.5));
        assert!(peaks[90..100].contains(&0.));
        let data = fs::read(file.path()).unwrap();
        assert_eq!(
            data.len() - 44,
            u32::from_le_bytes(data[40..44].try_into().unwrap()) as usize
        );
        let duration = (data.len() - 44) as f64 / (FRAME_BYTES * RATE) as f64;
        assert!((1.32..1.55).contains(&duration));
        assert!(!examples.contains(&data));
        examples.push(data);
    }
    let cue = Cue::stroke("walnut", 0.75, 0.6);
    assert_eq!(cue.take.pcm, WALNUT[2].pcm);
    assert!((cue.gain - 0.625f32).abs() < 0.002);
    let felt = Cue::stroke("felt", 0.2, 1.);
    assert_eq!(felt.gain, 0.69);
    assert!(felt
        .take
        .pcm
        .as_chunks::<4>()
        .0
        .iter()
        .all(|v| v[..2] == v[2..]));
}

fn event(time: f64, activity: Activity) -> Event {
    Event { time, activity }
}

#[test]
fn typing_hide_mute_remove_and_trim_keep_individual_strokes() {
    let source = Source {
        duration: 5.,
        keyboard: vec![
            event(0.05, Activity::Typing),
            event(1., Activity::Typing),
            event(1.02, Activity::Typing),
            event(2., Activity::Copy),
            event(2.4, Activity::Save),
            event(3., Activity::Typing),
        ]
        .into(),
        ..Default::default()
    };
    let mut p = Project::new(Default::default(), source);
    p.segments[0].start = 0.5;
    p.segments[0].duration = 2.5;
    p.segments[0].speed = 2.;
    assert!(layer(&p).unwrap().is_none());
    p.interaction.typing_sounds = true;
    p.show_keyboard = false;
    let mut times = plan(&p)
        .iter()
        .map(|cue| cue.start + cue.take.lead as i64)
        .collect::<Vec<_>>();
    times.sort_unstable();
    assert_eq!(times, vec![6000, 6240]);
    let pcm = |p: &Project| fs::read(layer(p).unwrap().unwrap().path()).unwrap()[44..].to_vec();
    p.interaction.sound_mix.typing_volume = 0.45;
    let full = pcm(&p);
    p.show_keyboard = true;
    p.edit_keyboard(0, true, false, false).unwrap();
    assert_eq!(pcm(&p), full);
    p.interaction.sound_mix.typing_volume = 0.225;
    let half = pcm(&p);
    assert!(full
        .as_chunks::<2>()
        .0
        .iter()
        .zip(half.as_chunks::<2>().0)
        .all(|(r, l)| {
            (i32::from(i16::from_le_bytes(*l)) * 2 - i32::from(i16::from_le_bytes(*r))).abs() <= 1
        }));
    p.interaction.sound_mix.typing_volume = 0.;
    assert!(layer(&p).unwrap().is_none());
    p.interaction.sound_mix.typing_volume = 1.;
    p.edit_keyboard(0, false, true, false).unwrap();
    assert!(layer(&p).unwrap().is_none());
    p.edit_keyboard(0, false, false, false).unwrap();
    assert_eq!(plan(&p).len(), 2);
    p.edit_keyboard(0, false, false, true).unwrap();
    assert!(layer(&p).unwrap().is_none());
    assert!(p.audio_clips.is_empty());
}

#[test]
fn exported_typing_matches_preview_after_speed_hide_mute_and_remove() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = blank_project(dir.path());
    p.sources[0].keyboard = vec![
        event(0.2, Activity::Typing),
        event(0.8, Activity::Paste),
        event(1.5, Activity::Typing),
        event(1.9, Activity::Undo),
        event(2.5, Activity::Typing),
    ]
    .into();
    p.segments[0].speed = 2.;
    p.interaction.typing_sounds = true;
    p.interaction.sound_mix.typing = "laptop".into();
    p.edit_keyboard(4, false, false, true).unwrap();
    p.edit_keyboard(2, true, false, false).unwrap();
    p.edit_keyboard(0, false, true, false).unwrap();
    let preview = fs::read(layer(&p).unwrap().unwrap().path()).unwrap();
    let track = dir.path().join("pointer.jsonl");
    let mut file = fs::File::create(&track).unwrap();
    for e in &p.sources[0].keyboard[..] {
        let record = serde_json::json!({"time":e.time, "keyboardActivity":e.activity});
        writeln!(file, "{record}").unwrap();
    }
    p.sources[0].events = Some(track);
    p.save().unwrap();
    let restored = Project::load(dir.path()).unwrap();
    assert_eq!(restored.interaction, p.interaction);
    assert_eq!(restored.keyboard_sounds(), p.keyboard_sounds());
    let audio = exported_audio(&restored, "aac");
    let movie = exported_audio(&restored, "h264");
    for (bytes, channels) in [(&preview[44..], 2), (&audio[..], 1), (&movie[..], 1)] {
        let pcm = bytes.as_chunks::<2>().0;
        let peak = |start: usize, end: usize| {
            pcm[start * channels..end * channels]
                .iter()
                .enumerate()
                .map(|(i, p)| (i16::from_le_bytes(*p).unsigned_abs(), start + i / channels))
                .max()
                .unwrap()
        };
        assert!(peak(0, 12000).0 < 5);
        let (volume, at) = peak(12000, 23000);
        assert!(volume > 100);
        assert!(at.abs_diff(18000) < 240, "{at}");
        assert!(peak(24000, 32000).0 < 5);
    }
}
