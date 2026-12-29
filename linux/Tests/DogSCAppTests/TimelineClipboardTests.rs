use super::*;

fn sample() -> Project {
    Project::new(
        PathBuf::new(),
        Source {
            duration: 8.,
            width: 1280,
            height: 720,
            ..Source::default()
        },
    )
}

#[test]
fn primary_paste_keeps_timing_content_other_tracks_and_unspecified_levels() {
    let mut p = sample();
    p.split(2.).unwrap();
    p.segments[1].audio.microphone_volume = Some(0.3);
    p.cues.push(Cue {
        start: 2.,
        end: 4.,
        text: "保留字幕".into(),
    });
    let mut expected = p.segments.clone();
    expected[1].audio.system_volume = Some(0.5);
    expected[1].audio.is_microphone_muted = Some(false);
    let mut source = sample();
    source.segments[0].audio.system_volume = Some(0.5);
    source.segments[0].audio.is_microphone_muted = Some(false);
    source.segments[0].speed = 2.;
    let copy = Selection::Clip(Box::new(source));
    copy.transfer(&mut p, Tab::Clip, 1).unwrap();
    assert_eq!(p.segments, expected);
    assert_eq!(p.cues[0].text, "保留字幕");
    assert!(copy.transfer(&mut p, Tab::Subtitle, 0).is_err());
    assert!(copy.transfer(&mut p, Tab::Clip, 9).is_err());
    assert_eq!(p.segments, expected);
    assert_eq!(p.cues[0].text, "保留字幕");
}

#[test]
fn overlay_attributes_preserve_target_media_position_and_clock() {
    let mut p = sample();
    let mut video = crate::video::VideoClip {
        start: 1.,
        end: 3.,
        source_start: 2.,
        source_file_end: 6.,
        path: "target.mov".into(),
        speed: 1.,
        opacity: 1.,
        x: 0.2,
        y: 0.3,
        width: 0.5,
        height: 0.4,
    };
    p.video_clips.push(video.clone());
    let copied = Selection::Video(crate::video::VideoClip {
        path: "other.mp4".into(),
        start: 0.,
        end: 1.,
        x: 0.,
        opacity: 0.6,
        ..video.clone()
    });
    copied.transfer(&mut p, Tab::Video, 0).unwrap();
    video.opacity = 0.6;
    assert_eq!(p.video_clips, [video]);
    let mut audio = AudioClip {
        path: "target.wav".into(),
        start: 2.,
        end: 3.,
        source_start: 1.,
        speed: 1.5,
        volume: 1.,
        fade_in: 0.,
        fade_out: 0.,
        kind: "effect".into(),
    };
    p.audio_clips.push(audio.clone());
    Selection::Audio(AudioClip {
        path: "new.wav".into(),
        start: 0.,
        end: 6.,
        volume: 0.4,
        fade_in: 3.,
        fade_out: 0.3,
        ..audio.clone()
    })
    .transfer(&mut p, Tab::Sound, 0)
    .unwrap();
    audio.volume = 0.4;
    audio.fade_in = 1.;
    audio.fade_out = 0.3;
    assert_eq!(p.audio_clips, [audio]);
    let motion = crate::scene::ScreenMotion {
        start: 2.,
        end: 3.,
        x: 0.2,
        y: 0.7,
        ..Default::default()
    };
    p.screen_motions.push(motion.clone());
    Selection::Motion(crate::scene::ScreenMotion {
        rotation_z: 10.,
        ..Default::default()
    })
    .transfer(&mut p, Tab::Motion, 0)
    .unwrap();
    assert_eq!(
        p.screen_motions,
        [crate::scene::ScreenMotion {
            rotation_z: 10.,
            ..motion
        }]
    );
}

#[test]
fn title_transfer_rebuilds_only_the_target_art_and_preserves_words_and_geometry() {
    use crate::title::{Face, TitleCard};
    let dir = tempfile::tempdir().unwrap();
    let mut p = sample();
    p.root = dir.path().into();
    p.add_title(
        TitleCard {
            text: "A".into(),
            face: Face::Bold,
            ink: "#FFFFFF".into(),
        },
        0.,
    )
    .unwrap();
    p.add_title(
        TitleCard {
            text: "保留当前标题".into(),
            face: Face::Serif,
            ink: "#ABCDEF".into(),
        },
        4.,
    )
    .unwrap();
    let old = p.stickers[1].clone();
    let copy = Selection::Sticker(p.stickers[0].clone());
    copy.transfer(&mut p, Tab::Sticker, 1).unwrap();
    let target = &p.stickers[1];
    assert_eq!(target.title.as_ref().unwrap().text, "保留当前标题");
    assert_eq!(target.title.as_ref().unwrap().face, Face::Bold);
    assert_eq!(
        (
            target.x,
            target.y,
            target.width,
            target.height,
            target.start,
            target.end
        ),
        (old.x, old.y, old.width, old.height, old.start, old.end)
    );
    assert_ne!(target.image, old.image);
    assert!(old.image.exists() && target.image.exists());
    p.stickers[1].title = None;
    let before = p.stickers.clone();
    assert!(copy.transfer(&mut p, Tab::Sticker, 1).is_err());
    assert_eq!(p.stickers, before);
}
