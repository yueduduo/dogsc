use super::*;
use crate::project::{probe, Cue};
use std::cell::RefCell;

fn fixture(root: &Path) -> (Project, Vault) {
    let path = root.join("fixture.mp4");
    let result = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x96:r=12:d=12",
            "-f",
            "lavfi",
            "-i",
            "sine=f=333:d=12",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-c:a",
            "aac",
        ])
        .arg(&path)
        .status()
        .unwrap();
    assert!(result.success());
    let mut p = Project::new(root.to_owned(), probe(&path).unwrap());
    p.export_settings.frame_rate = 30;
    let vault = Vault {
        root: root.join("cache"),
        limit: 10_000_000,
        reserve: 0,
        session: None,
    };
    (p, vault)
}

fn run(p: &Project, vault: Option<&Vault>, task: Task, filename: &str) -> Vec<Span> {
    let spans = RefCell::new(vec![]);
    Pass {
        task,
        vault,
        covered: &|span| spans.borrow_mut().push(span),
    }
    .run(
        p,
        &p.export_settings.options(),
        Some(&p.root.join(filename)),
        &|_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    spans.into_inner()
}

fn decoded(path: &Path, audio: bool) -> Vec<u8> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-v", "error", "-i"]).arg(path);
    if audio {
        cmd.args(["-vn", "-f", "s16le", "-ac", "1", "-ar", "48000"]);
    } else {
        cmd.args([
            "-an", "-vsync", "0", "-f", "rawvideo", "-pix_fmt", "yuv420p",
        ]);
    }
    let output = cmd.arg("pipe:1").output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn equal(a: &[u8], b: &[u8]) {
    assert_eq!(a.len(), b.len());
    assert!(
        a == b,
        "media differed from byte {:?}",
        a.iter().zip(b).position(|(x, y)| x != y)
    );
}

#[test]
fn prepared_video_reopens_without_reencoding_and_reuses_audio_edits() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, vault) = fixture(dir.path());
    p.cues.push(Cue {
        start: 9.8,
        end: 10.2,
        text: "跨段".into(),
    });
    let cold = run(&p, Some(&vault), Task::Prepare, "unused");
    assert_eq!(cold.len(), 2);
    assert!(cold.iter().all(|v| !v.reused));
    assert_eq!(
        (cold[0].start, cold[0].end, cold[1].start, cold[1].end),
        (0., 10., 10., 12.)
    );
    assert!(!p.root.join("unused").exists());
    let reopened = vault.clone();
    assert!(run(&p, Some(&reopened), Task::Deliver, "cached.mp4")
        .iter()
        .all(|v| v.reused));
    assert!(run(&p, None, Task::Deliver, "uncached.mp4").is_empty());
    for audio in [false, true] {
        let expected = decoded(&p.root.join("uncached.mp4"), audio);
        if audio {
            assert!(expected.len() >= 48000 * 2 * 12)
        } else {
            assert_eq!(expected.len(), 160 * 96 * 3 / 2 * 360);
        }
        equal(&expected, &decoded(&p.root.join("cached.mp4"), audio));
    }
    p.system_volume = 0.25;
    let revision = run(&p, Some(&vault), Task::Deliver, "quiet.mp4");
    assert_eq!(revision.len(), 2);
    assert!(revision.iter().all(|v| v.reused));
    let loud = decoded(&p.root.join("cached.mp4"), true);
    let quiet = decoded(&p.root.join("quiet.mp4"), true);
    let peak = |pcm: &[u8]| {
        pcm.as_chunks::<2>()
            .0
            .iter()
            .map(|x| i16::from_le_bytes(*x).unsigned_abs())
            .max()
            .unwrap()
    };
    assert!(peak(&quiet) > 100 && peak(&quiet) < peak(&loud) / 2);
    equal(
        &decoded(&p.root.join("cached.mp4"), false),
        &decoded(&p.root.join("quiet.mp4"), false),
    );
}

#[test]
fn prepared_video_resumes_after_cancel_and_invalidates_only_changed_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, vault) = fixture(dir.path());
    let stop = AtomicBool::new(false);
    let res = Pass {
        task: Task::Prepare,
        vault: Some(&vault),
        covered: &|_| stop.store(true, Ordering::Relaxed),
    }
    .run(&p, &p.export_settings.options(), None, &|_| {}, &stop);
    assert!(res.unwrap_err().contains("取消"));
    let pieces = run(&p, Some(&vault), Task::Inspect, "unused");
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].end, 10.);
    let resumed = run(&p, Some(&vault), Task::Deliver, "initial.mp4");
    assert_eq!(resumed.len(), 2);
    assert!(resumed[0].reused && !resumed[1].reused);
    p.cues.push(Cue {
        start: 10.5,
        end: 11.5,
        text: "仅末段".into(),
    });
    let after = run(&p, Some(&vault), Task::Deliver, "changed.mp4");
    assert_eq!(after.len(), 2);
    assert!(after[0].reused && !after[1].reused);
    let before = decoded(&p.root.join("initial.mp4"), false);
    let changed = decoded(&p.root.join("changed.mp4"), false);
    let seam = 160 * 96 * 3 / 2 * 300;
    equal(&before[..seam], &changed[..seam]);
    assert!(before[seam..] != changed[seam..]);
    p.export_settings.crf = 25;
    assert!(run(&p, Some(&vault), Task::Inspect, "unused").is_empty());
    p.export_settings.crf = 19;
    let source = &p.sources[0].video;
    let copy = dir.path().join("replacement.mp4");
    fs::copy(source, &copy).unwrap();
    fs::rename(copy, source).unwrap();
    assert!(run(&p, Some(&vault), Task::Inspect, "unused").is_empty());
    assert!(fs::read_dir(vault.root)
        .unwrap()
        .flatten()
        .all(|v| v.path().is_file()));
}

#[test]
fn prepared_video_handles_damage_quota_disabled_storage_and_atomic_output() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, mut vault) = fixture(dir.path());
    p.segments[0].duration = 10.25;
    let init = run(&p, Some(&vault), Task::Deliver, "good.mp4");
    assert_eq!(init.len(), 1);
    let movie = fs::read_dir(&vault.root)
        .unwrap()
        .flatten()
        .map(|v| v.path())
        .find(|v| v.extension().is_some_and(|ext| ext == "mov"))
        .unwrap();
    let mut data = fs::read(&movie).unwrap();
    data[40] ^= 0x80;
    fs::write(&movie, data).unwrap();
    assert!(run(&p, Some(&vault), Task::Inspect, "unused").is_empty());
    let fixed = run(&p, Some(&vault), Task::Deliver, "repaired.mp4");
    assert_eq!(fixed.len(), 1);
    assert!(!fixed[0].reused);
    equal(
        &decoded(&p.root.join("good.mp4"), false),
        &decoded(&p.root.join("repaired.mp4"), false),
    );
    p.export_settings.crf = 25;
    vault.reserve = u64::MAX;
    let pass = Pass {
        task: Task::Prepare,
        vault: Some(&vault),
        covered: &|_| panic!("unexpected cache"),
    };
    let stop = AtomicBool::new(false);
    assert!(pass
        .run(&p, &p.export_settings.options(), None, &|_| {}, &stop)
        .unwrap_err()
        .contains("磁盘空间"));
    assert!(run(&p, Some(&vault), Task::Deliver, "fallback.mp4").is_empty());
    let out = p.root.join("existing.mp4");
    fs::write(&out, b"unchanged").unwrap();
    let deliver = Pass {
        task: Task::Deliver,
        ..pass
    };
    assert!(deliver
        .run(&p, &p.export_settings.options(), Some(&out), &|_| {}, &stop)
        .is_err());
    assert_eq!(fs::read(out).unwrap(), b"unchanged");
}

#[test]
fn prepared_video_spans_follow_output_frames_speed_and_small_tails() {
    let mut p = Project::new(
        "unused".into(),
        Source {
            duration: 65.,
            ..Default::default()
        },
    );
    p.segments[0].speed = 2.;
    p.segments[0].start = 3.6;
    p.segments[0].duration = 61.4;
    let pieces = sections(&p, 30);
    assert_eq!(pieces.len(), 3);
    assert_eq!(pieces[2].start, 43.6);
    let groups = batches(&p, 30, Some(&pieces));
    assert_eq!(groups.len(), 3);
    assert_eq!(
        (groups[0].end, groups[1].end, groups[2].mux_duration),
        (10., 20., 10.7)
    );
    assert_eq!(p.segments.len(), 1);
}

#[test]
fn prepared_video_keeps_music_out_of_pictures_and_reads_when_disabled() {
    let temp = tempfile::tempdir().unwrap();
    let (mut p, vault) = fixture(temp.path());
    p.system_muted = true;
    let tone = p.root.join("bed.wav");
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=f=580:d=2"
        ])
        .arg(&tone)
        .status()
        .unwrap()
        .success());
    p.audio_clips.push(crate::project::AudioClip {
        path: tone,
        start: 9.,
        end: 11.,
        source_start: 0.,
        speed: 1.,
        volume: 0.7,
        fade_in: 0.1,
        fade_out: 0.1,
        kind: "music".into(),
    });
    let parts = run(&p, Some(&vault), Task::Deliver, "mixed.mp4");
    assert_eq!(parts.len(), 2);
    assert!(parts.iter().all(|s| !s.reused));
    for path in fs::read_dir(&vault.root)
        .unwrap()
        .flatten()
        .map(|v| v.path())
        .filter(|v| v.extension().is_some_and(|ext| ext == "mov"))
    {
        assert!(!probe(&path).unwrap().has_audio);
    }
    let sound = decoded(&p.root.join("mixed.mp4"), true);
    let seam = 48000 * 2 * 10;
    assert!(sound[seam - 12000..seam + 12000].iter().any(|&s| s != 0));
    p.audio_clips.clear();
    let hits = run(&p, Some(&vault), Task::ReuseOnly, "silent.mp4");
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|span| span.reused));
    assert!(!probe(&p.root.join("silent.mp4")).unwrap().has_audio);
    p.export_settings.crf = 25;
    assert!(run(&p, Some(&vault), Task::ReuseOnly, "other.mp4").is_empty());
    assert!(run(&p, Some(&vault), Task::Inspect, "unused").is_empty());
}

#[test]
fn prepared_video_active_cancellation_reaps_the_encoder_and_unpublished_work() {
    let temp = tempfile::tempdir().unwrap();
    let (mut p, vault) = fixture(temp.path());
    p.export_settings.resolution = 1080;
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let task = scope.spawn(|| {
            Pass {
                task: Task::Prepare,
                vault: Some(&vault),
                covered: &|_| panic!("cancelled section was published"),
            }
            .run(&p, &p.export_settings.options(), None, &|_| {}, &cancel)
        });
        let start = std::time::Instant::now();
        let encoder = loop {
            let child = fs::read_dir("/proc/self/task")
                .unwrap()
                .flatten()
                .filter_map(|t| fs::read_to_string(t.path().join("children")).ok())
                .find_map(|children| {
                    children.split_whitespace().find_map(|pid| {
                        let child = PathBuf::from("/proc").join(pid);
                        let cwd = fs::read_link(child.join("cwd")).ok()?;
                        let command = fs::read_to_string(child.join("comm")).ok()?;
                        (cwd.parent() == Some(vault.root.as_path()) && command.trim() == "ffmpeg")
                            .then_some(child)
                    })
                });
            if let Some(child) = child {
                break child;
            }
            if task.is_finished() || start.elapsed() > Duration::from_secs(10) {
                cancel.store(true, Ordering::Relaxed);
                panic!("did not observe the isolated FFmpeg encoder");
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        cancel.store(true, Ordering::Relaxed);
        assert!(task.join().unwrap().unwrap_err().contains("取消"));
        assert!(!encoder.exists());
    });
    assert_eq!(fs::read_dir(&vault.root).unwrap().count(), 0);
}

#[test]
fn prepared_video_vault_is_private_bounded_and_rejects_symbolic_links() {
    use std::os::unix::fs::{symlink, MetadataExt};
    let temp = tempfile::tempdir().unwrap();
    let vault = Vault {
        root: temp.path().join("cache"),
        limit: 9,
        reserve: 0,
        session: None,
    };
    vault.open().unwrap();
    assert_eq!(vault.root.metadata().unwrap().mode() & 0o077, 0);
    let input = temp.path().join("segment");
    fs::write(&input, b"picture").unwrap();
    let keep = vault.root.join("unrelated.mov");
    fs::write(&keep, b"not a cache file").unwrap();
    let flag = AtomicBool::new(false);
    let one = "a".repeat(64);
    let two = "b".repeat(64);
    vault.write(&one, &input, &flag).unwrap();
    vault.write(&two, &input, &flag).unwrap();
    assert!(!vault.read(&one, None, &flag));
    assert!(vault.read(&two, None, &flag));
    let cached = vault.root.join(format!("{two}.mov"));
    fs::remove_file(&cached).unwrap();
    symlink(&input, &cached).unwrap();
    assert!(!vault.read(&two, None, &flag));
    assert_eq!(fs::read(&keep).unwrap(), b"not a cache file");
    let root = temp.path().join("link");
    symlink(&vault.root, &root).unwrap();
    let alias = Vault { root, ..vault };
    assert!(alias.open().is_err());
}

#[test]
fn prepared_video_local_zoom_and_crop_keys_leave_the_other_section_reusable() {
    let temp = tempfile::tempdir().unwrap();
    let (mut p, vault) = fixture(temp.path());
    assert_eq!(run(&p, Some(&vault), Task::Prepare, "unused").len(), 2);
    p.zooms.push(Zoom {
        start: 10.25,
        end: 11.75,
        x: 0.2,
        y: 0.7,
        scale: 1.8,
        automatic: false,
    });
    let hit = run(&p, Some(&vault), Task::Inspect, "unused");
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0].start, 0.);
    p.zooms.clear();
    p.split(10.).unwrap();
    p.segments[0].crop = Some([0., 0., 0.5, 1.]);
    let hit = run(&p, Some(&vault), Task::Inspect, "unused");
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0].start, 10.);
}
