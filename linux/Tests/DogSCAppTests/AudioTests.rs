use super::*;
use std::{
    env,
    process::{Child, Command},
};

fn sound(dir: &Path, name: &str, signal: &str) -> PathBuf {
    let path = dir.join(name);
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin", "-v", "error", "-f", "lavfi", "-i", signal, "-ar", "48000", "-ac", "1",
            "-t", "2"
        ])
        .arg(&path)
        .status()
        .unwrap()
        .success());
    path
}

#[test]
fn trimmed_voice_must_contain_signal() {
    let dir = tempfile::tempdir().unwrap();
    let silent = sound(dir.path(), "silent.wav", "anullsrc");
    assert_eq!(verify_take(&silent, 0., 0.08).unwrap_err(), SHORT);
    assert_eq!(verify_take(&silent, 0., 0.35).unwrap_err(), SILENT);
    let brief = sound(
        dir.path(),
        "brief.wav",
        "sine=frequency=415:duration=0.5,apad",
    );
    verify_take(&brief, 0., 0.4).unwrap();
    assert_eq!(verify_take(&brief, 1., 0.5).unwrap_err(), SILENT);
}

#[test]
fn fades_overlap_speed_and_transport() {
    gst::init().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = sound(dir.path(), "tone.wav", "sine=frequency=930");
    let mut p = Project::new(
        dir.path().to_owned(),
        Source {
            duration: 4.,
            ..Default::default()
        },
    );
    p.add_audio(&path, 0.5, "music").unwrap();
    p.add_audio(&path, 0.75, "effect").unwrap();
    p.add_audio(&path, 0.7, "voiceover").unwrap();
    let clip = &mut p.audio_clips[1];
    clip.source_start = 0.5;
    clip.speed = 2.;
    clip.fade_out = 1.;
    fit_clip(clip, 4.).unwrap();
    assert_eq!((clip.end, clip.fade_out), (1.5, 0.75));
    let p = Rc::new(p);
    let mut mixer = Mixer::default();
    mixer.sync(&p, 0.1, true, 1., 0.8).unwrap();
    assert!(mixer.players.is_empty());
    mixer.sync(&p, 0.4, true, 1., 0.8).unwrap();
    assert_eq!(mixer.players.len(), 1);
    assert!(mixer.players[&0].last_seek.is_none());
    let timer = Instant::now();
    loop {
        mixer.sync(&p, 0.875, true, 1., 0.8).unwrap();
        if mixer.players.len() == 3
            && mixer
                .players
                .values()
                .all(|player| player.last_seek.is_some())
        {
            break;
        }
        assert!(timer.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(10));
    }
    let volume = |i: usize| mixer.players[&i].player.property::<f64>("volume");
    assert!((volume(0) - 0.8 * 0.6 * 0.75).abs() < 1e-5);
    assert!((volume(1) - 0.8 * 0.625 / 0.75).abs() < 1e-5);
    assert!((volume(2) - 0.8).abs() < 1e-5);
    mixer.sync(&p, 0.9, true, 1.5, 1.).unwrap();
    assert_eq!(mixer.players[&1].rate, 3.);
    mixer.sync(&p, 1.6, true, 1., 1.).unwrap();
    assert_eq!(mixer.players.len(), 2);
    mixer.sync(&p, 1.6, false, 1., 1.).unwrap();
    assert!(mixer.players.is_empty());
    mixer.sync(&p, 1.6, true, 1., 0.).unwrap();
    assert!(mixer.players.is_empty());
}

#[test]
fn typing_audition_and_mix_follow_monitor_and_project_edits() {
    use crate::keyboard::{Activity, Event};
    gst::init().unwrap();
    let mut p = Rc::new(Project::new(
        Default::default(),
        Source {
            duration: 3.,
            keyboard: vec![Event {
                time: 1.,
                activity: Activity::Typing,
            }]
            .into(),
            ..Default::default()
        },
    ));
    let mut mixer = Mixer::default();
    // Tests use AudioPlayer's GStreamer fakesink. No audio device is opened.
    mixer.listen_typing("walnut", 0.).unwrap();
    assert!(mixer.audition.is_none());
    mixer.listen_typing("felt", 0.45).unwrap();
    let path = mixer.audition.as_ref().unwrap()._file.path().to_path_buf();
    mixer.sync(&p, 0., false, 1., 0.5).unwrap();
    let sample = mixer.audition.as_ref().unwrap();
    assert!((sample.player.player.property::<f64>("volume") - 0.225).abs() < 1e-5);
    assert!(!p.interaction.typing_sounds);
    assert!(p.audio_clips.is_empty());
    mixer.sync(&p, 0., false, 1., 0.).unwrap();
    assert!(mixer.audition.is_none() && !path.exists());

    let project = Rc::make_mut(&mut p);
    project.interaction.typing_sounds = true;
    project.segments[0].speed = 2.;
    mixer.listen_typing("typewriter", 0.45).unwrap();
    mixer.sync(&p, 0., true, 1., 1.).unwrap();
    assert!(mixer.audition.is_none());
    let file = &mixer.effects.as_ref().unwrap().0;
    let at = file.path().to_path_buf();
    let expected = crate::interaction::layer(&p).unwrap().unwrap();
    assert_eq!(
        std::fs::read(&at).unwrap(),
        std::fs::read(expected.path()).unwrap()
    );
    assert_eq!(mixer.players.len(), 1);
    Rc::make_mut(&mut p)
        .edit_keyboard(0, false, true, false)
        .unwrap();
    mixer.sync(&p, 0.1, true, 1., 1.).unwrap();
    assert!(mixer.players.is_empty() && mixer.effects.is_none());
    assert!(!at.exists());
}

#[test]
fn typing_preview_fade_is_bounded_and_never_stops_its_successor() {
    gst::init().unwrap();
    let mut mixer = Mixer::default();
    mixer.listen_typing("felt", 0.6).unwrap();
    let sample = mixer.audition.as_ref().unwrap();
    let outgoing = sample.player.player.clone();
    let path = sample._file.path().to_path_buf();
    assert!(mixer.audition_progress().is_some());
    mixer.fade_audition();
    assert!(mixer.audition_progress().is_none());
    mixer.listen_typing("walnut", 0.35).unwrap();
    let start = Instant::now();
    while path.exists() && start.elapsed() < Duration::from_secs(2) {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!path.exists());
    assert_eq!(outgoing.property::<f64>("volume"), 0.);
    assert!(mixer.audition_progress().is_some());
    mixer.stop_audition();
    assert!(mixer.audition_progress().is_none());
}

struct Pulse(Child);
impl Drop for Pulse {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait(editor: &Rc<RefCell<Editor>>, condition: impl Fn(&Editor) -> bool) {
    let timer = Instant::now();
    loop {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        let e = editor.borrow();
        if condition(&e) {
            return;
        }
        assert!(
            timer.elapsed() < Duration::from_secs(10),
            "{} @ {}",
            e.status.text(),
            e.position
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn begin(editor: &Rc<RefCell<Editor>>) -> gtk::Dialog {
    voiceover(&mut editor.borrow_mut());
    let dialog = gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Dialog>().ok())
        .find(|w| w.is_visible() && w.title().as_deref() == Some("录制旁白"))
        .unwrap();
    dialog.response(Response::Accept);
    dialog
}

#[test]
fn isolated_voiceover_stop_cancel_and_eos() {
    if env::var_os("DOGSC_TEST_VOICEOVER").is_none() {
        let dir = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let mut run = Command::new("xvfb-run");
        run.args(["-a", "-s", "-screen 0 1366x768x24 -nolisten tcp"]);
        if Path::new("/usr/bin/dbus-run-session").is_file() {
            run.args(["/usr/bin/dbus-run-session", "--"]);
        }
        assert!(run
            .arg(format!("/proc/{}/exe", std::process::id()))
            .arg("--exact")
            .arg(thread::current().name().unwrap())
            .arg("--nocapture")
            .env("DOGSC_TEST_VOICEOVER", "1")
            .env("GDK_BACKEND", "x11")
            .env("NO_AT_BRIDGE", "1")
            .env("GIO_USE_VFS", "local")
            .env("GSETTINGS_BACKEND", "memory")
            .env("XDG_CONFIG_HOME", dir.path())
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("PULSE_RUNTIME_PATH", dir.path().join("pulse"))
            .env("PULSE_STATE_PATH", dir.path().join("state"))
            .env(
                "PULSE_SERVER",
                format!("unix:{}/socket", dir.path().display())
            )
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .status()
            .unwrap()
            .success());
        return;
    }
    // A fresh daemon has only a generated test signal. No desktop daemon,
    // physical source, display or recording preferences are used.
    let socket = env::var("PULSE_SERVER").unwrap();
    let _pulse = Pulse(
        Command::new("pulseaudio")
            .args([
                "--daemonize=no",
                "--log-level=error",
                "--use-pid-file=no",
                "--exit-idle-time=-1",
                "-n",
                "-L",
                &format!(
                    "module-native-protocol-unix socket={} auth-anonymous=1",
                    &socket[5..]
                ),
                "-L",
                "module-null-sink sink_name=test rate=48000",
                "-L",
                "module-sine sink=test frequency=664",
                "-L",
                "module-remap-source source_name=demo master=test.monitor",
            ])
            .spawn()
            .unwrap(),
    );
    for _ in 0..50 {
        if crate::capture::audio_sources().0 == ["demo"] {
            break;
        }
        thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(crate::capture::audio_sources().0, ["demo"]);
    gtk::init().unwrap();
    gst::init().unwrap();
    assert!(Recording::new("test.monitor").is_err());
    let mut recording = Recording::new("demo").unwrap();
    let tmp = recording.path.clone();
    while recording.elapsed < 0.35 {
        recording.poll().unwrap();
        thread::sleep(Duration::from_millis(30));
    }
    assert!(recording.peak > 0.1, "expected non-silent level");
    drop(recording);
    assert!(!tmp.exists());

    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("screen.mp4");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=25:d=3",
            "-an",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-threads",
            "2"
        ])
        .arg(&video)
        .status()
        .unwrap()
        .success());
    let project = Project::new(
        dir.path().to_owned(),
        crate::project::probe(&video).unwrap(),
    );
    let (window, editor) = build(project);
    window.show_all();
    wait(&editor, |e| e.preview.frame(Role::Main).is_some());
    {
        let mut e = editor.borrow_mut();
        e.monitor = 0.7;
        e.playback_rate = 1.5;
        e.looping = true;
        e.seek(0.5, false);
    }
    let cancel = begin(&editor);
    wait(&editor, |e| e.preview.playing && e.position > 0.65);
    {
        let e = editor.borrow();
        assert_eq!((e.monitor, e.playback_rate, e.looping), (0., 1., false));
    }
    cancel.response(Response::Cancel);
    {
        let e = editor.borrow();
        assert!(e.project.audio_clips.is_empty());
        assert_eq!(
            (e.monitor, e.playback_rate, e.looping, e.position),
            (0.7, 1.5, true, 0.5)
        );
    }

    let stop = begin(&editor);
    wait(&editor, |e| e.preview.playing && e.position > 1.1);
    stop.response(Response::Accept);
    {
        let mut e = editor.borrow_mut();
        assert_eq!(e.project.audio_clips.len(), 1, "{}", e.status.text());
        let clip = &e.project.audio_clips[0];
        assert_eq!(clip.kind, "voiceover");
        assert_eq!(clip.start, 0.5);
        assert!(clip.end > 0.85 && clip.end < 1.7);
        verify_take(&clip.path, clip.source_start, clip.end - clip.start).unwrap();
        assert_eq!(e.selected, Some(0));
        e.undo();
        assert!(e.project.audio_clips.is_empty());
        e.redo();
        e.seek(2.3, false);
    }
    let eos = begin(&editor);
    wait(&editor, |_| !eos.is_visible());
    {
        let mut e = editor.borrow_mut();
        assert_eq!(e.project.audio_clips.len(), 2, "{}", e.status.text());
        let clip = &e.project.audio_clips[1];
        assert!((clip.end - 3.).abs() < 0.15);
        assert_eq!(
            (e.monitor, e.playback_rate, e.looping, e.position),
            (0.7, 1.5, true, 2.3)
        );
        e.seek(2.89, false);
        voiceover(&mut e);
        assert!(e.status.text().contains("0.25"));
    }
    window.hide();
}
