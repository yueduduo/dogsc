use super::*;
use std::prelude::v1::test;

fn pending(revision: &str) -> Pending {
    let p = Project::new(
        PathBuf::new(),
        crate::project::Source {
            video: "screen.mov".into(),
            width: 1280,
            height: 720,
            fps: 30.,
            duration: 6.,
            ..Default::default()
        },
    );
    let request = local_plan(&p, 2., "添加标记").unwrap();
    Pending {
        revision: revision.into(),
        plan: plan::preview(&p, 2., &request).unwrap(),
    }
}

fn exchange(a: &mut AssistantState, text: &str) {
    a.add(true, text.into());
    a.add(false, format!("答复 · {text}"));
}

#[test]
fn opening_a_thread_restores_only_text_and_draft() {
    let mut a = AssistantState::default();
    let mut field = input::Field::default();
    assert!(!a.switch(None, &mut field));
    let first = a.current.id;
    exchange(&mut a, "上次请求\n补充");
    a.current.log = "变更记录".into();
    a.pending = Some(pending("v1"));
    a.mode = Mode::Claude;
    a.captions = true;
    a.clicks = true;
    field.insert(None, "尚未提交");
    field.marked = Some(0..3);
    assert!(a.switch(None, &mut field));
    assert!(field.text.is_empty() && a.pending.is_none());
    assert!(a.mode == Mode::Local && !a.captions && !a.clicks);
    assert_eq!(a.threads[0].title(), "上次请求");
    let second = a.current.id;
    exchange(&mut a, "另一段");
    a.applied = Some("v1".into());
    let token = a.generation;
    assert!(a.may_undo("v1", token));
    assert!(a.switch(Some(first), &mut field));
    assert_eq!(a.current.messages.len(), 2);
    assert_eq!(a.current.log, "变更记录");
    assert_eq!(field.text, "尚未提交");
    assert!(field.marked.is_none());
    assert!(a.pending.is_none() && !a.may_undo("v1", token));
    assert_eq!(a.threads.len(), 1);
    assert_eq!(a.threads[0].id, second);
    assert!(a.switch(Some(second), &mut field));
    assert!(a.applied.is_none() && a.pending.is_none());
    assert!(a.retry_request(1, token).is_none());
    a.delete(first);
    assert!(!a.switch(Some(first), &mut field));
    assert_eq!(a.current.id, second);
}

#[test]
fn equal_titles_are_distinct_and_recent_threads_appear_first() {
    let mut a = AssistantState::default();
    let mut field = input::Field::default();
    let first = a.current.id;
    exchange(&mut a, "同名请求");
    assert!(a.switch(None, &mut field));
    let second = a.current.id;
    exchange(&mut a, "同名请求");
    assert!(a.switch(None, &mut field));
    assert_eq!(
        a.threads.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![second, first]
    );
    assert!(a.switch(Some(second), &mut field));
    assert_eq!(a.current.id, second);
    assert_eq!(a.threads.len(), 1);
}

#[test]
fn running_job_prevents_switch_delete_and_retry() {
    let mut a = AssistantState::default();
    let mut field = input::Field::default();
    let first = a.current.id;
    exchange(&mut a, "第一轮");
    assert!(a.switch(None, &mut field));
    exchange(&mut a, "下一轮");
    let cancel = Arc::new(AtomicBool::new(false));
    let (_tx, rx) = mpsc::channel();
    a.job = Some(Job {
        speech: false,
        started: Instant::now(),
        rx,
        revision: "v1".into(),
        cancel: cancel.clone(),
        at: 0.,
    });
    assert!(!a.switch(Some(first), &mut field));
    assert!(!a.switch(None, &mut field));
    a.delete(first);
    assert_eq!(a.threads.len(), 1);
    assert!(a.retry_request(1, a.generation).is_none());
    a.job = None;
    assert!(cancel.load(Ordering::SeqCst));
    assert!(a.switch(Some(first), &mut field));
}

#[test]
fn stale_plan_and_undo_expire_even_before_a_button_click() {
    let mut a = AssistantState::default();
    exchange(&mut a, "添加标记");
    a.pending = Some(pending("v1"));
    let token = a.generation;
    a.expire("v1");
    assert!(a.pending.is_some());
    a.expire("v2");
    assert!(a.pending.is_none());
    assert_ne!(a.generation, token);
    let count = a.current.messages.len();
    a.expire("v2");
    assert_eq!(a.current.messages.len(), count);
    a.applied = Some("v3".into());
    assert!(!a.may_undo("v3", token));
    assert!(a.may_undo("v3", a.generation));
    assert!(!a.may_undo("v4", a.generation));
    a.expire("v4");
    assert!(a.applied.is_none());
}

#[test]
fn retry_replaces_the_last_reply_but_preserves_following_rounds() {
    let mut a = AssistantState::default();
    exchange(&mut a, "原始请求");
    exchange(&mut a, "第二轮");
    assert!(a.retry_request(0, a.generation).is_none());
    assert_eq!(
        a.retry_request(1, a.generation).as_deref(),
        Some("原始请求")
    );
    assert_eq!(a.current.messages.len(), 4);
    assert_eq!(a.retry_request(3, a.generation).as_deref(), Some("第二轮"));
    assert_eq!(a.current.messages.len(), 2);
}

#[test]
fn replies_keep_the_original_provider_when_the_picker_changes() {
    let mut thread = Conversation::default();
    thread.add(true, "添加标记".into(), Mode::Codex);
    thread.add(false, "计划".into(), Mode::Claude);
    assert!(thread.messages[1].mode == Mode::Codex);
    thread.add(true, "{\"edits\":[]}".into(), Mode::Claude);
    thread.add(false, "空计划".into(), Mode::Claude);
    assert!(thread.messages[3].mode == Mode::Local);
}

#[test]
fn external_provider_requires_a_click_and_confirmed_retry() {
    for mode in [Mode::Claude, Mode::Codex] {
        assert!(!mode.may_submit("剪辑", false));
        assert!(mode.may_submit("剪辑", true));
        assert!(mode.may_submit("{\"edits\":[]}", false));
        let mut a = AssistantState {
            mode,
            ..Default::default()
        };
        exchange(&mut a, "生成");
        assert!(a.retry_request(1, a.generation).is_none());
        assert_eq!(a.confirm_retry, Some(1));
        assert_eq!(a.current.messages.len(), 2);
        assert_eq!(a.retry_request(1, a.generation).as_deref(), Some("生成"));
        assert!(a.confirm_retry.is_none() && a.job.is_none());
    }
}

#[test]
fn assistant_home_counts_unique_project_assets_and_omits_empty_tracks() {
    let mut p = pending("v1").plan.project;
    p.split(3.).unwrap();
    let labels = speech_review::context_labels(&p);
    assert!(labels.contains("时长"));
    assert!(labels.contains("1 个素材"));
    assert!(labels.contains("1 处标记"));
    assert!(!labels.contains("运镜"));
    assert!(!labels.contains("字幕"));
}
