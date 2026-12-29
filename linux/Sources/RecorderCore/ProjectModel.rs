//! Non-destructive timeline. All times are seconds. Zooms, cues and markers
//! use the output clock, segments use the source clock (RecorderCore/TimelineMap).
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, String>;
const EPS: f64 = 1e-6;

#[derive(Clone, Debug, Default)]
pub struct Source {
    pub keyboard: std::sync::Arc<[crate::keyboard::Event]>,
    /// Swift main-track inserts have their own media clock and decoration.
    /// Only recordings are persisted in additionalSources.
    pub inserted: Option<InsertedMedia>,
    /// Local crop of an additional recording. Legacy Linux projects may inherit
    /// the canvas crop until the user edits the primary recording's framing.
    pub crop: Option<[f64; 4]>,
    pub aligned: std::collections::HashMap<String, crate::media_timeline::Aligned>,
    pub pointer: std::sync::Arc<[crate::cursor::Sample]>,
    pub pointer_cache: crate::cursor::SpringCache,
    pub video: PathBuf,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
    pub encoding: crate::capture::CaptureEncoding,
    pub mic: Option<PathBuf>,
    pub system: Option<PathBuf>,
    pub camera: Option<PathBuf>,
    pub clicks: Vec<(f64, f64, f64)>,
    pub events: Option<PathBuf>,
    pub kind: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Segment {
    #[serde(default, skip_serializing_if = "crate::keyboard::Edits::is_empty")]
    pub keyboard: crate::keyboard::Edits,
    /// This occurrence overrides the shared source framing, even after a split.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<[f64; 4]>,
    #[serde(default)]
    pub audio: SegmentAudio,
    pub source: usize,
    pub start: f64,
    pub duration: f64,
    pub speed: f64,
}

impl Segment {
    pub fn length(&self) -> f64 {
        self.duration / self.speed
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Zoom {
    pub start: f64,
    pub end: f64,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub automatic: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Marker {
    /// Each visible occurrence of one source anchor shares this identity.
    #[serde(default = "Uuid::new_v4")]
    pub id: Uuid,
    #[serde(default = "recording_marker::first")]
    pub number: usize,
    /// Output seconds, independent of the speed of the source at the head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    pub time: f64,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Mask {
    pub start: f64,
    pub end: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub spotlight: bool,
}

/// Information needed to edit and reset an imported, declarative title.
/// Store only the source name and values, never executable HTML.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionTitle {
    pub name: String,
    pub original: crate::title::TitleCard,
    pub duration: f64,
    pub width: f64,
    #[serde(default)]
    pub style: Box<MotionTextStyle>,
}

/// Editable overrides for one declarative text element. The original title
/// remains untouched so reset, project reload and undo use the same defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MotionTextStyle {
    pub family: String,
    pub bold: Option<bool>,
    pub fill: Option<String>,
    pub scale: f64,
    pub hidden_opacity: Option<f64>,
}

impl Default for MotionTextStyle {
    fn default() -> Self {
        Self {
            family: String::new(),
            bold: None,
            fill: None,
            scale: 1.,
            hidden_opacity: None,
        }
    }
}

impl MotionTextStyle {
    pub fn validate(&self) -> Result<()> {
        if self.family.len() > 256
            || self.family.chars().any(char::is_control)
            || !(0.5..=2.5).contains(&self.scale)
            || self
                .hidden_opacity
                .is_some_and(|v| !(0.0..=1.).contains(&v))
            || self.fill.as_ref().is_some_and(|c| {
                c.len() != 7
                    || !c.starts_with('#')
                    || !c.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
            })
        {
            return Err("动效文字样式无效".into());
        }
        Ok(())
    }
}

impl Sticker {
    pub fn is_html_motion(&self) -> bool {
        self.html.is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sticker {
    pub html: Option<MotionTitle>,
    pub title: Option<crate::title::TitleCard>,
    pub motion: crate::title::StickerMotion,
    pub start: f64,
    pub end: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub opacity: f64,
    pub image: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SubtitleStyle {
    pub entrance: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font_family: String,
    pub font_scale: f64,
    pub bottom_margin: f64,
    #[serde(rename = "textColor")]
    pub color: String,
    pub background_opacity: f64,
    pub bold: bool,
    #[serde(rename = "showsSecondary")]
    pub show_secondary: bool,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            font_scale: 0.03,
            entrance: "none".into(),
            font_family: String::new(),
            bottom_margin: 0.05,
            color: "#FFFFFF".into(),
            background_opacity: 1.,
            bold: true,
            show_secondary: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioClip {
    pub path: PathBuf,
    pub start: f64,
    pub end: f64,
    pub source_start: f64,
    pub speed: f64,
    pub volume: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    pub kind: String,
}

#[derive(Clone, Debug)]
pub struct Project {
    pub show_keyboard: bool,
    pub keyboard_style: crate::keyboard::Style,
    pub export_settings: crate::export::VideoSettings,
    pub interaction: crate::interaction::Settings,
    pub cursor: crate::cursor::CursorStyle,
    pub motion: crate::cursor::MotionStyle,
    pub root: PathBuf,
    pub sources: Vec<Source>,
    pub segments: Vec<Segment>,
    pub zooms: Vec<Zoom>,
    pub cues: Vec<Cue>,
    pub masks: Vec<Mask>,
    pub stickers: Vec<Sticker>,
    pub subtitle: SubtitleStyle,
    pub audio_clips: Vec<AudioClip>,
    pub video_clips: Vec<crate::video::VideoClip>,
    pub screen_motions: Vec<crate::scene::ScreenMotion>,
    pub markers: Vec<Marker>,
    pub padding: u32,
    pub background: String,
    pub scene: crate::scene::Scene,
    pub system_volume: f64,
    pub mic_volume: f64,
    pub system_muted: bool,
    pub mic_muted: bool,
    pub show_camera: bool,
    pub title: String,
    pub imported: bool,
    pub created: String,
}

impl Project {
    pub fn new(root: PathBuf, source: Source) -> Self {
        let title = root
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let duration = source.duration;
        Self {
            show_keyboard: false,
            keyboard_style: Default::default(),
            export_settings: crate::export::VideoSettings::for_new_project(),
            root,
            cursor: Default::default(),
            motion: Default::default(),
            interaction: Default::default(),
            sources: vec![source],
            segments: vec![Segment {
                keyboard: Default::default(),
                crop: None,
                audio: Default::default(),
                source: 0,
                start: 0.,
                duration,
                speed: 1.,
            }],
            zooms: vec![],
            cues: vec![],
            masks: vec![],
            stickers: vec![],
            subtitle: SubtitleStyle::default(),
            audio_clips: vec![],
            video_clips: vec![],
            screen_motions: vec![],
            markers: vec![],
            padding: 0,
            background: "#2D3342".into(),
            scene: Default::default(),
            system_volume: 1.,
            mic_volume: 1.,
            system_muted: false,
            mic_muted: false,
            show_camera: true,
            title,
            imported: false,
            created: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        }
    }
    pub fn duration(&self) -> f64 {
        self.segments.iter().map(Segment::length).sum()
    }
}

#[path = "../DogSCApp/MediaEngine/MediaAnalysis.rs"]
mod analysis;
#[path = "../DogSCApp/Persistence/ProjectMediaExchange.rs"]
mod exchange;
#[path = "RecordingMarker.rs"]
mod recording_marker;
#[path = "../DogSCApp/Persistence/SubtitleExchange.rs"]
mod subtitles;
#[path = "ProjectTimelineEditingTransforms.rs"]
mod transforms;
#[path = "ProjectValidator.rs"]
mod validate;
pub use analysis::{probe, probe_audio};
#[path = "ProjectTimeline.rs"]
mod timeline;
pub use timeline::SegmentAudio;
#[path = "InsertedMedia.rs"]
mod inserted;
pub(crate) use inserted::SegmentSceneStyle;
pub use inserted::{InsertedMedia, ScreenCardAppearance};
