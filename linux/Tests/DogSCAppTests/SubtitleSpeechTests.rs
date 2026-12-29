use super::*;
use crate::project::{AudioClip, Source};
use std::fs;

fn cue(start: f64, end: f64, text: &str) -> Cue {
    Cue {
        start,
        end,
        text: text.into(),
    }
}

fn source(duration: f64) -> Project {
    let mut p = Project::new(
        "/demo/speech.dogscproject".into(),
        Source {
            video: "screen.mov".into(),
            duration,
            width: 320,
            height: 180,
            fps: 30.,
            ..Default::default()
        },
    );
    p.cues.push(cue(0., duration, "已有文字\nSubtitle"));
    p
}

#[test]
fn measured_edges_preserve_words_internal_pauses_and_tail() {
    let mut levels = vec![-82.; 300];
    levels[30..100].fill(-22.);
    levels[160..250].fill(-14.);
    levels[15] = -11.; // An isolated click must not advance the onset.
    let signal = Evidence::analyze(&levels, &AtomicBool::new(false)).unwrap();
    let c = cue(0., 3., "测试\nTest");
    let q = signal.settled(&c);
    assert!((q.start - 0.30).abs() < 1e-6);
    assert!((q.end - 2.52).abs() < 1e-6);
    assert_eq!(q.text, c.text);
    for c in [
        cue(0.6, 1.8, "中间停顿"),
        cue(1., 1.5, "全段静音"),
        cue(0.281, 0.56, "短暂静音"),
    ] {
        assert_eq!(signal.settled(&c), c);
    }
}

#[test]
fn pause_detector_respects_recording_floor_and_fails_for_silence_or_clicks() {
    let cancel = AtomicBool::new(false);
    let mut levels = vec![-120.; 200];
    assert!(Evidence::analyze(&levels, &cancel).is_err());
    levels[90] = -8.;
    assert!(Evidence::analyze(&levels, &cancel).is_err());
    levels.fill(-45.);
    let flat = Evidence::analyze(&levels, &cancel).unwrap();
    let c = cue(0., 2., "保留");
    assert_eq!(flat.settled(&c), c);
    levels[30..160].fill(-21.);
    let s = Evidence::analyze(&levels, &cancel).unwrap().settled(&c);
    assert!((s.start - 0.3).abs() < 1e-6);
    assert!((s.end - 1.62).abs() < 1e-6);
    cancel.store(true, Ordering::Relaxed);
    assert!(Evidence::analyze(&levels, &cancel).is_err());
}

#[test]
fn imported_bilingual_captions_split_at_words_and_keep_original_endpoints() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("双语.srt");
    let chinese = "这是一段用于校对的字幕，保留原始时间并按语句分行。";
    let english = "Check the subtitles and keep the original timing.";
    fs::write(
        &path,
        format!("1\r\n00:00:01,000 --> 00:00:06,000\r\n{chinese}\r\n{english}\r\n"),
    )
    .unwrap();
    let p = source(8.);
    let q = prepare(p.clone(), Action::Import(path), &AtomicBool::new(false)).unwrap();
    assert!(q.replace && q.splits > 0);
    assert_eq!(q.raw[0].text, format!("{chinese}\n{english}"));
    assert_eq!(q.cues[0].start, 1.);
    assert_eq!(q.cues.last().unwrap().end, 6.);
    assert!(q.cues.windows(2).all(|c| c[0].end == c[1].start));
    let (main, secondary): (Vec<_>, Vec<_>) = q
        .cues
        .iter()
        .map(|c| c.text.split_once('\n').unwrap())
        .unzip();
    assert_eq!(main.concat(), chinese);
    assert_eq!(secondary.join(" "), english);
    assert!(main.iter().all(|s| s.chars().count() <= 16));
    assert_eq!(p.cues[0].text, "已有文字\nSubtitle");
}

#[test]
fn within_cue_segmentation_does_not_bisect_version_numbers_or_short_cues() {
    let english = "First install the application version 12.30.5 and open the editor";
    let q = subtitle_text::lines(&[cue(0., 6., english)]);
    assert!(q.len() > 1);
    assert_eq!(
        q.iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join(" "),
        english
    );
    assert!(q.iter().any(|c| c.text.contains("12.30.5")));
    for text in [
        english,
        "https://example.org/very-long-identifier-1234567890",
    ] {
        let start = if text == english { 5.9 } else { 0. };
        let c = cue(start, 6., text);
        assert_eq!(subtitle_text::lines(std::slice::from_ref(&c)), vec![c]);
    }
}

#[test]
fn tidy_is_explicit_drops_only_empty_lines_and_never_retimes() {
    let mut p = source(6.);
    p.cues = vec![
        cue(0., 1., "呃。"),
        cue(1.2, 4., "嗯，用户 1,234 个，版本 3.14。\nUsers,   1,234!"),
        cue(5., 6., "额度和呐喊"),
    ];
    let q = prepare(p, Action::Tidy, &AtomicBool::new(false)).unwrap();
    assert_eq!(
        q.cues,
        vec![
            cue(1.2, 4., "用户 1,234 个 版本 3.14\nUsers 1,234"),
            cue(5., 6., "额度和呐喊")
        ]
    );
    assert_eq!(q.raw.len(), 3);
    assert!(!q.replace);
}

#[test]
fn invalid_srt_cancellation_and_missing_audio_never_return_a_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.srt");
    fs::write(&path, "1\n00:00:03,000 --> 00:00:02,000\ninvalid").unwrap();
    let p = source(4.);
    let cancel = AtomicBool::new(false);
    assert!(prepare(p.clone(), Action::Import(path), &cancel).is_err());
    assert!(prepare(
        p.clone(),
        Action::Recognize(dir.path().join("missing.bin")),
        &cancel
    )
    .is_err());
    assert!(prepare(p.clone(), Action::Align, &cancel).is_err());
    cancel.store(true, Ordering::Relaxed);
    assert!(prepare(p.clone(), Action::Tidy, &cancel).is_err());
    assert_eq!(p.cues[0].text, "已有文字\nSubtitle");
}

#[test]
fn narration_routes_each_segment_without_touching_the_playback_mix() {
    let mut p = source(4.);
    p.sources[0].mic = Some("mic.wav".into());
    p.sources[0].system = Some("system.wav".into());
    p.interaction.motion_sounds = true;
    p.interaction.click_sounds = true;
    p.split(2.).unwrap();
    p.segments[1].audio.is_microphone_muted = Some(true);
    for kind in ["voiceover", "music"] {
        p.audio_clips.push(AudioClip {
            kind: kind.into(),
            path: "sound.wav".into(),
            start: 0.,
            end: 1.,
            speed: 1.,
            volume: 1.,
            source_start: 0.,
            fade_in: 0.,
            fade_out: 0.,
        });
    }
    let q = narration(&p);
    assert!(!q.interaction.motion_sounds && !q.interaction.click_sounds);
    assert_eq!(q.audio_clips.len(), 1);
    assert_eq!(q.audio_clips[0].kind, "voiceover");
    assert_eq!(q.segments[0].audio.levels(&q), (0., 1.));
    assert_eq!(q.segments[1].audio.levels(&q), (1., 0.));
    assert_eq!(p.segments[0].audio.levels(&p), (1., 1.));
    assert_eq!(p.audio_clips.len(), 2);
}

#[test]
fn edited_audio_aligns_in_output_seconds_after_trim_and_rate_change() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("speech.wav");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=510:duration=1",
            "-af",
            "adelay=1000,apad,atrim=0:3"
        ])
        .arg(&wav)
        .status()
        .unwrap()
        .success());
    let mut p = source(3.);
    p.sources[0].mic = Some(wav);
    p.trim(0, 0.25, 2.75).unwrap();
    p.speed(0, 1.25).unwrap();
    assert_eq!(p.duration(), 2.);
    let result = prepare(p.clone(), Action::Align, &AtomicBool::new(false)).unwrap();
    let adjusted = &result.cues[0];
    assert_eq!(adjusted.text, p.cues[0].text);
    assert!((adjusted.start - 0.60).abs() < 0.06, "{adjusted:?}");
    assert!((adjusted.end - 1.42).abs() < 0.06, "{adjusted:?}");
    assert_eq!(p.cues[0].start, 0.);
    assert_eq!(p.cues[0].end, 2.);
}

#[test]
fn align_real_alsa_spoken_prompt_when_available() {
    let fixture = Path::new("/usr/share/sounds/alsa/Front_Center.wav");
    if !fixture.is_file() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("voice.wav");
    assert!(Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(fixture)
        .args(["-af", "adelay=500,apad,atrim=0:3"])
        .arg(&wav)
        .status()
        .unwrap()
        .success());
    let mut p = source(3.);
    p.sources[0].mic = Some(wav);
    let proposal = prepare(p, Action::Align, &AtomicBool::new(false)).unwrap();
    let adjusted = &proposal.cues[0];
    eprintln!("ALSA spoken prompt: {adjusted:?}");
    assert!((0.40..1.1).contains(&adjusted.start));
    assert!(adjusted.end > adjusted.start + 0.25 && adjusted.end < 2.9);
}

#[test]
fn recognizer_noise_labels_and_pure_silence_are_not_transcripts() {
    let mut levels = vec![-100.; 300];
    levels[100..200].fill(-15.);
    let evidence = Evidence::analyze(&levels, &AtomicBool::new(false)).unwrap();
    for text in ["[BLANK_AUDIO]", "♪", "(music)", "[Silence]", "[NO_SPEECH]"] {
        assert!(!spoken(&cue(1., 2., text), &evidence));
    }
    assert!(!spoken(&cue(0., 0.8, "没有声音的时段"), &evidence));
    assert!(spoken(&cue(1., 2., "原声"), &evidence));
    assert!(spoken(&cue(1.4, 2.7, "music is a word"), &evidence));
}
