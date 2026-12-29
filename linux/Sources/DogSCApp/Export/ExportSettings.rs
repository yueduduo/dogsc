//! Project-facing video settings. Capture frequency and command-line --height
//! are separate from the editor's delivery presets.
use super::{even, ExportOptions, Project};
use serde_json::{json, Value};
use std::{fs, path::PathBuf};

pub(crate) const RESOLUTIONS: [(u32, &str); 4] =
    [(0, "原始"), (1080, "1080p"), (1440, "1440p"), (2160, "4K")];
pub(crate) const QUALITIES: [(u32, &str, &str); 3] = [
    (25, "体积优先", "文件更小，适合快速分享"),
    (19, "高质量", "兼顾画质和文件大小"),
    (14, "极致", "保留更多细节，文件更大"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoSettings {
    pub(crate) frame_rate: u32,
    pub(crate) resolution: u32,
    pub(crate) hevc: bool,
    pub(crate) crf: u32,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            frame_rate: 60,
            resolution: 0,
            hevc: false,
            crf: 19,
        }
    }
}

impl VideoSettings {
    pub(crate) fn decode(value: &Value) -> Self {
        Self {
            frame_rate: match value["frameRate"].as_u64() {
                Some(v @ (30 | 60 | 90 | 120)) => v as u32,
                _ => 60,
            },
            resolution: RESOLUTIONS
                .iter()
                .find(|(_, label)| value["resolution"] == *label)
                .map_or(0, |(value, _)| *value),
            hevc: value["videoCodec"] == "hevc",
            crf: match value["quality"].as_str() {
                Some("compact") => 25,
                Some("maximum") => 14,
                _ => 19,
            },
        }
    }

    pub(crate) fn encode(self) -> Value {
        let label = RESOLUTIONS
            .iter()
            .find(|(short, _)| *short == self.resolution)
            .filter(|(size, _)| *size != 0)
            .map_or("原始素材", |(_, name)| *name);
        json!({
            "frameRate": self.frame_rate,
            "resolution": label,
            "videoCodec": if self.hevc { "hevc" } else { "h264" },
            "quality": match self.crf { 25 => "compact", 14 => "maximum", _ => "high" }
        })
    }

    fn path() -> PathBuf {
        glib::user_config_dir().join("dogsc/export-defaults.json")
    }

    pub(crate) fn for_new_project() -> Self {
        fs::read(Self::path())
            .ok()
            .and_then(|s| serde_json::from_slice::<Value>(&s).ok())
            .map(|v| Self::decode(&v))
            .filter(|s| s.can_remember())
            .unwrap_or_default()
    }

    pub(crate) fn can_remember(self) -> bool {
        matches!(self.frame_rate, 30 | 60)
    }

    pub(crate) fn remember(self) -> Result<(), String> {
        if !self.can_remember() {
            return Err("旧版帧率仅用于本项目".into());
        }
        let file = Self::path();
        let dir = file.parent().ok_or("找不到配置目录")?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&mut tmp, &self.encode()).map_err(|e| e.to_string())?;
        tmp.as_file().sync_all().map_err(|e| e.to_string())?;
        tmp.persist(file).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(crate) fn options(self) -> ExportOptions {
        ExportOptions {
            fps: self.frame_rate,
            height: self.resolution,
            codec: if self.hevc { "hevc" } else { "h264" }.into(),
            crf: self.crf,
        }
    }
}

/// Match RecorderCore CanvasStyle.pixelDimensions. A fixed ratio fits inside
/// the native crop. Adaptive and custom presets fix the long edge, whereas
/// 4:3, 3:4, 16:9, 9:16 and square presets use the named short edge.
pub(crate) fn requested_dimensions(p: &Project, options: &ExportOptions) -> (u32, u32) {
    let source = &p.sources[0];
    let crop = p.scene.crop;
    let w = (f64::from(source.width) * crop[2]).max(2.);
    let h = (f64::from(source.height) * crop[3]).max(2.);
    let aspect = p.scene.ratio();
    if options.height == 0 {
        let ratio = aspect.unwrap_or(w / h);
        return (even(w.min(h * ratio)), even(h.min(w / ratio)));
    }
    let short = f64::from(options.height);
    let long = short * 16. / 9.;
    let ratio = aspect.unwrap_or_else(|| (w / h).clamp(0.2, 5.));
    match p.scene.aspect.as_str() {
        "16:9" => (even(long), even(short)),
        "9:16" => (even(short), even(long)),
        "4:3" => (even(short * 4. / 3.), even(short)),
        "3:4" => (even(short), even(short * 4. / 3.)),
        "1:1" => (even(short), even(short)),
        _ if ratio >= 1. => (even(long), even(long / ratio)),
        _ => (even(long * ratio), even(long)),
    }
}

pub(crate) fn dimensions(p: &Project, options: &ExportOptions) -> (u32, u32) {
    let (width, height) = requested_dimensions(p, options);
    let edge = width.max(height);
    if options.codec == "h264" && edge > 4096 {
        let scale = 4096. / f64::from(edge);
        (
            even(f64::from(width) * scale),
            even(f64::from(height) * scale),
        )
    } else {
        (width, height)
    }
}
