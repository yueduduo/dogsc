use super::*;
use std::process::Command;

#[test]
fn silent_video_layer_seeks_while_paused_and_releases_decoder() {
    gst::init().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let root = crate::manifest::create_package(tmp.path(), Some("PIP")).unwrap();
    let source = tmp.path().join("local.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=white:s=160x90:r=20:d=1,drawbox=color=blue:t=fill:enable='gte(t,0.5)'",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=220:duration=1",
            "-threads",
            "2",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
        ])
        .arg(&source)
        .status()
        .unwrap();
    assert!(status.success());
    let mut p = Project::new(
        root,
        Source {
            duration: 2.,
            width: 160,
            height: 90,
            fps: 20.,
            ..Source::default()
        },
    );
    p.add_video_clip(&source, 0.1).unwrap();
    let clip = &mut p.video_clips[0];
    clip.x = 0.25;
    clip.y = 0.25;
    clip.width = 0.5;
    clip.height = 0.5;
    clip.opacity = 0.5;
    let mut layers = Layers::default();
    for (time, white) in [(0.2, true), (0.8, false), (0.3, true)] {
        let start = Instant::now();
        loop {
            layers.sync(&p, time, false, 1.).unwrap();
            let decoder = layers.0[&0].1.as_ref().unwrap();
            if decoder.frame().is_some() {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "paused seek to {time}s timed out"
            );
            thread::sleep(Duration::from_millis(10));
        }
        let mut image = ImageSurface::create(Format::Rgb24, 160, 90).unwrap();
        layers.paint(
            &Context::new(&image).unwrap(),
            &p,
            time,
            (0., 0., 160., 90.),
        );
        let pixels = image.data().unwrap();
        let rgb = |x: usize, y: usize| {
            let at = (y * 160 + x) * 4;
            u32::from_ne_bytes(pixels[at..at + 4].try_into().unwrap()) & 0xFFFFFF
        };
        assert_eq!(rgb(4, 45), 0);
        let center = rgb(80, 45);
        assert!((110..=135).contains(&(center & 255)), "{center:#08x}");
        assert_eq!(
            center >> 16 > 100,
            white,
            "at {time} seconds: {center:#08x}"
        );
    }
    layers.sync(&p, 1.9, false, 1.).unwrap();
    assert!(layers.0.is_empty());
}
