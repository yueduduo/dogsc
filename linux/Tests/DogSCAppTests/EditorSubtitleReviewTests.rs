use super::*;
use std::prelude::v1::test;

fn proposal() -> Proposal {
    let original = Cue {
        start: 0.,
        end: 3.,
        text: "原始字幕".into(),
    };
    let corrected = Cue {
        start: 0.55,
        end: 2.7,
        ..original.clone()
    };
    Proposal {
        title: "对齐语音",
        raw: vec![original],
        cues: vec![corrected],
        replace: false,
        splits: 0,
    }
}

fn running(cancel: &Arc<AtomicBool>) -> SubtitleReview {
    SubtitleReview {
        task: Some(Task {
            title: "本地语音转写",
            cancel: cancel.clone(),
            started: Instant::now(),
        }),
        ..Default::default()
    }
}

#[test]
fn stale_or_cancelled_work_never_replaces_the_current_preview() {
    let stopped = Arc::new(AtomicBool::new(false));
    let mut state = running(&stopped);
    state.notice("已取消".into());
    assert!(stopped.load(Ordering::Relaxed));
    let new = Arc::new(AtomicBool::new(false));
    state = running(&new);
    state.finish(&stopped, "a", "a", Ok(proposal()));
    assert!(state.pending.is_none() && state.task.is_some());
    state.finish(&new, "a", "b", Ok(proposal()));
    assert!(state.pending.is_none() && state.task.is_none());
    assert_eq!(state.message.as_deref(), Some(STALE));
}

#[test]
fn reviewed_corrections_remain_navigable_but_cannot_be_applied_twice() {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut state = running(&cancel);
    state.finish(&cancel, "v1", "v1", Ok(proposal()));
    let review = state.pending.as_mut().unwrap();
    assert!(review.current("v1").is_ok());
    assert!(review.current("v2").is_err());
    assert_eq!(review.changes, vec![(Some(0), Some(0))]);
    assert_eq!(review.cues()[0].start, 0.55);
    review.applied = true;
    assert!(review.current("v1").is_err());
    assert_eq!(review.cues()[0].start, 0.55);
}

#[test]
fn toggling_automatic_lines_rebuilds_the_visible_list() {
    let mut p = proposal();
    p.replace = true;
    p.splits = 1;
    p.cues = vec![
        Cue {
            start: 0.,
            end: 1.,
            text: "原始".into(),
        },
        Cue {
            start: 1.,
            end: 3.,
            text: "字幕".into(),
        },
    ];
    let mut preview = Review::new(p, "v1".into());
    assert_eq!(preview.cues().len(), 2);
    assert_eq!(preview.changes.len(), 2);
    preview.original_lines = true;
    preview.update();
    assert_eq!(preview.cues()[0].text, "原始字幕");
    assert_eq!(preview.changes.len(), 1);
}

#[test]
fn removing_a_filler_does_not_relabel_unchanged_cues() {
    let mut p = proposal();
    p.raw[0].text = "嗯".into();
    p.cues[0].start = 3.;
    p.cues[0].end = 4.;
    p.raw.push(p.cues[0].clone());
    let review = Review::new(p, "v1".into());
    assert_eq!(review.changes, vec![(Some(0), None)]);
}

#[test]
fn unsuccessful_recognition_is_an_error_not_a_caption_preview() {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut state = running(&cancel);
    state.finish(&cancel, "v1", "v1", Err("无法识别".into()));
    assert!(state.pending.is_none());
    assert_eq!(state.message.as_deref(), Some("无法识别"));
}
