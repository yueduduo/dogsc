use super::*;
use std::time::Duration;

#[test]
fn drop_thresholds_and_recovery() {
    let mut q = Quality::default();
    let start = Instant::now();
    let t = |seconds: u64| start + Duration::from_secs(seconds);
    q.observe(start, 0, 0);
    q.observe(t(1), 29, 1);
    assert!(q.warning.is_none());
    q.observe(t(2), 58, 2);
    assert!(q.warning.as_ref().unwrap().contains("累计丢弃 2"));
    for i in 3..7 {
        q.observe(t(i), i * 30 - 2, 2);
    }
    assert!(q.warning.is_some());
    q.observe(t(7), 208, 2);
    assert!(q.warning.is_none());
    q.observe(t(8), 236, 4);
    assert!(q.warning.as_ref().unwrap().contains("6.7%"));
    let mut q = Quality::default();
    q.observe(start, 0, 0);
    q.observe(t(1), 58, 2);
    assert!(q.warning.is_none());
    q.observe(t(2), 118, 2);
    q.observe(t(3), 215, 5);
    assert!(q.warning.is_some());
}

#[test]
fn silence_is_distinct_from_an_interrupted_microphone() {
    let mut values = Measurements::default();
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    values.line(
        "[Parsed_ametadata_2] [info] lavfi.astats.Overall.RMS_level=-26.0",
        start,
    );
    assert!(
        (values.snapshot(start, start, true).microphone_level - 0.5f64.powf(0.62)).abs() < 0.001
    );
    values.line(
        "[Parsed_ametadata_2] [info] lavfi.astats.Overall.RMS_level=-inf",
        at(1),
    );
    let silent = values.snapshot(start, at(1), true);
    assert_eq!(silent.microphone_level, 0.);
    assert!(!silent.microphone_interrupted);
    assert!(values.snapshot(start, at(4), true).microphone_interrupted);
    assert!(!values.snapshot(start, at(4), false).microphone_interrupted);
    assert!(values.snapshot(start, at(8), true).warning.is_some());
    values.line("frame=321", at(8));
    values.line("progress=continue", at(8));
    assert!(values.snapshot(start, at(8), true).warning.is_none());
}
