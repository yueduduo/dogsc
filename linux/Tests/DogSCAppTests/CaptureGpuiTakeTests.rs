use super::{elapsed_label, Duration, Instant, Path, Project, Take};
use std::{process::Command, thread};

fn sample(folder: &Path, color: &str) -> crate::project::Source {
    let file = folder.join(format!("{color}.mp4"));
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            &format!("color=c={color}:s=160x90:r=12:d=1"),
            "-an",
            "-threads",
            "1",
            "-c:v",
            "libx264"
        ])
        .arg(&file)
        .status()
        .unwrap()
        .success());
    crate::project::probe(&file).unwrap()
}
fn wait_for_frame(t: &mut Take, red: bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if t.poll().unwrap() {
            if let Some(frame) = t.frame() {
                let data = frame.as_bytes(0).unwrap();
                let c = &data[data.len() / 2 + 128..];
                if c[if red { 2 } else { 0 }] > 200
                    && c[if red { 0 } else { 2 }] < 40
                    && c[3] == 255
                {
                    return;
                }
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("No matching BGRA preview frame at {}", t.position);
}

#[test]
fn plays_across_pauses_and_seeks_original_sources() {
    gstreamer::init().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut p = Project::new(folder.path().into(), sample(folder.path(), "blue"));
    p.sources.push(sample(folder.path(), "red"));
    let mut second = p.segments[0].clone();
    second.source = 1;
    p.segments.push(second);
    let mut t = Take::new(p);
    wait_for_frame(&mut t, false);
    t.toggle();
    wait_for_frame(&mut t, true);
    assert!(t.position >= 1.);
    t.go(0.33, false);
    wait_for_frame(&mut t, false);
    assert!(!t.playing());
    assert_eq!(elapsed_label(3662.), "01:01:02");
}
