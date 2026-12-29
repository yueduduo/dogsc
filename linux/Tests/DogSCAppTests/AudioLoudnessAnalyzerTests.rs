use super::*;
use crate::export::{export_editor, ExportOptions};
use crate::project::Project;

#[test]
fn gating_and_shared_headroom_respect_quiet_passages_peaks_and_mutes() {
    let quiet = Profile {
        audible: 10,
        integrated: -36.,
        peak: 0.12,
    };
    let short = Profile {
        audible: 7,
        ..quiet
    };
    let below = Profile {
        integrated: -43.,
        ..quiet
    };
    let loud = Profile {
        integrated: -12.,
        ..quiet
    };
    assert_eq!(short.factor(), 1.);
    assert_eq!(below.factor(), 1.);
    assert_eq!(loud.factor(), 1.);
    assert!((20. * quiet.factor().log10() - 14.).abs() < 1e-9);
    let mix = Calibration([quiet; 3]);
    let [a, b, c] = mix.gains((1., 0.5));
    assert_eq!(a, b);
    assert_eq!(a, 2. * c);
    assert!(((a + b + c) * quiet.peak - 0.95).abs() < 1e-8);
    assert_eq!(mix.gains((0., 0.)), [0.; 3]);
    assert_eq!(Calibration::default().gains((0.35, 0.)), [0.35, 0.35, 0.]);
}

#[test]
fn source_meter_and_export_use_the_same_gain_across_a_cut() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("source.mov");
    assert!(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=s=80x48:r=24:d=2",
            "-f",
            "lavfi",
            "-i",
            "sine=f=830:d=2",
            "-c:v",
            "libx264",
            "-threads",
            "1",
            "-c:a",
            "pcm_s16le"
        ])
        .arg(&input)
        .status()
        .unwrap()
        .success());
    let mut p = Project::new(
        temp.path().to_path_buf(),
        crate::project::probe(&input).unwrap(),
    );
    p.split(0.6).unwrap();
    let cancel = AtomicBool::new(false);
    let profile = measure(&input, &cancel).unwrap();
    assert!(profile.audible >= 8 && profile.integrated < -18.);
    assert!(profile.factor() > 1. && profile.factor() < 2.5);
    let mut monitor = Monitor::default();
    monitor.update(&p.sources[0]);
    let start = std::time::Instant::now();
    while monitor.worker.is_some() {
        assert!(start.elapsed().as_secs() < 5);
        std::thread::sleep(std::time::Duration::from_millis(5));
        monitor.update(&p.sources[0]);
    }
    let [main, _, _] = monitor.current.gains(p.segments[0].audio.levels(&p));
    assert_eq!(main, if enabled() { profile.factor() } else { 1. });
    let output = temp.path().join("adjusted.m4a");
    let options = ExportOptions {
        codec: "aac".into(),
        ..Default::default()
    };
    export_editor(&p, &output, &options, |_| {}, &cancel).unwrap();
    let actual = measure(&output, &cancel).unwrap().integrated;
    let expected = profile.integrated + 20. * main.log10();
    assert!(
        (actual - expected).abs() < 0.55,
        "expected {expected}, got {actual}"
    );
    cancel.store(true, Ordering::Relaxed);
    assert!(measure(&output, &cancel).is_none());
}
