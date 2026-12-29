//! Linux master recording policy. Probe the encoder with a single synthetic
//! frame in the same fragmented MOV container used for crash recovery.
//! The project and editor export codec remain independent.
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    process::{Command, Stdio},
    sync::OnceLock,
};

#[derive(Default, Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, ValueEnum)]
pub enum CaptureCodec {
    #[serde(rename = "HEVC")]
    #[value(name = "hevc", alias = "h265")]
    Hevc,
    #[default]
    #[serde(rename = "H.264")]
    #[value(name = "h264")]
    H264,
    #[serde(rename = "ProRes 422")]
    #[value(name = "prores", alias = "prores422")]
    ProRes422,
}

#[derive(Default, Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, ValueEnum)]
pub enum CaptureResolution {
    #[default]
    #[serde(rename = "原始分辨率")]
    #[value(name = "native")]
    Native,
    #[serde(rename = "最高 4K")]
    #[value(name = "4k")]
    Uhd,
    #[serde(rename = "最高 1080p")]
    #[value(name = "1080p")]
    FullHd,
}

#[derive(Default, Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureEncoding {
    #[serde(rename = "captureCodec")]
    pub codec: CaptureCodec,
    #[serde(rename = "captureResolutionLimit")]
    pub resolution: CaptureResolution,
    #[serde(rename = "compactHEVCWindow")]
    pub compact_window: bool,
}

pub(super) const MOV: [&str; 4] = [
    "-movflags",
    "+frag_keyframe+empty_moov+default_base_moof",
    "-frag_duration",
    "2000000",
];
const PREFIX: &str = "DogSC Capture ";

impl CaptureCodec {
    pub const ALL: [Self; 3] = [Self::Hevc, Self::H264, Self::ProRes422];
    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
            Self::ProRes422 => "ProRes 422",
        }
    }
    fn candidates(self) -> &'static [&'static str] {
        match self {
            Self::H264 => &["libx264"],
            Self::Hevc => &["libx265"],
            Self::ProRes422 => &["prores_ks", "prores_aw", "prores"],
        }
    }
    pub fn encoder(self) -> Result<&'static str, String> {
        static H264: OnceLock<Option<&str>> = OnceLock::new();
        static HEVC: OnceLock<Option<&str>> = OnceLock::new();
        static PRORES: OnceLock<Option<&str>> = OnceLock::new();
        let cell = match self {
            Self::H264 => &H264,
            Self::Hevc => &HEVC,
            Self::ProRes422 => &PRORES,
        };
        cell.get_or_init(|| {
            self.candidates().iter().copied().find(|name| {
                let mut cmd = Command::new("timeout");
                cmd.args([
                    "5",
                    "ffmpeg",
                    "-v",
                    "error",
                    "-xerror",
                    "-nostdin",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=size=96x64:rate=1",
                    "-frames:v",
                    "1",
                ]);
                self.settings(&mut cmd, name, 30, false);
                cmd.args(MOV)
                    .args(["-f", "mov", "pipe:1"])
                    .stderr(Stdio::null())
                    .output()
                    .is_ok_and(|out| {
                        out.status.success() && out.stdout.windows(4).any(|b| b == b"mdat")
                    })
            })
        })
        .ok_or_else(|| {
            format!(
                "当前 FFmpeg 无法录制 {}，请在「文件与画质」中更换编码。",
                self.label()
            )
        })
    }
    fn settings(self, cmd: &mut Command, encoder: &str, fps: u32, compact: bool) {
        cmd.args(["-c:v", encoder]);
        match self {
            Self::H264 => {
                cmd.args([
                    "-preset",
                    "veryfast",
                    "-tune",
                    "zerolatency",
                    "-crf",
                    "20",
                    "-pix_fmt",
                    "yuv420p",
                    "-g",
                    &(fps * 2).to_string(),
                ]);
            }
            Self::Hevc => {
                // hvc1 makes the master readable by QuickTime. Keep the
                // software encoder bounded on high-core-count Linux hosts.
                cmd.args([
                    "-preset",
                    "ultrafast",
                    "-tune",
                    "zerolatency",
                    "-crf",
                    if compact { "25" } else { "18" },
                    "-x265-params",
                    "pools=none:frame-threads=2:log-level=error",
                    "-pix_fmt",
                    "yuv420p",
                    "-tag:v",
                    "hvc1",
                    "-g",
                    &(fps * 2).to_string(),
                ]);
            }
            Self::ProRes422 => {
                cmd.args([
                    "-profile:v",
                    "2",
                    "-pix_fmt",
                    "yuv422p10le",
                    "-tag:v",
                    "apcn",
                ]);
            }
        }
        cmd.args(["-threads", "4"]);
    }
}

impl CaptureResolution {
    pub const ALL: [Self; 3] = [Self::Native, Self::Uhd, Self::FullHd];
    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "原始分辨率",
            Self::Uhd => "最高 4K",
            Self::FullHd => "最高 1080p",
        }
    }
}

impl CaptureEncoding {
    pub fn for_target(mut self, window: bool) -> Self {
        self.compact_window &= window && self.codec == CaptureCodec::Hevc;
        self
    }
    pub(crate) fn from_probe(video: &Value, format: &Value) -> Self {
        let mut settings: Self = format["tags"]["comment"]
            .as_str()
            .and_then(|s| s.strip_prefix(PREFIX))
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        settings.codec = match video["codec_name"].as_str() {
            Some("hevc") => CaptureCodec::Hevc,
            Some("prores") => CaptureCodec::ProRes422,
            _ => CaptureCodec::H264,
        };
        settings.compact_window &= settings.codec == CaptureCodec::Hevc;
        settings
    }
    pub(crate) fn with_manifest(mut self, capture: &Value) -> Self {
        if let Ok(codec) = serde_json::from_value(capture["captureCodec"].clone()) {
            self.codec = codec;
        }
        if let Ok(resolution) = serde_json::from_value(capture["captureResolutionLimit"].clone()) {
            self.resolution = resolution;
        }
        self.compact_window = self.codec == CaptureCodec::Hevc
            && capture["compactHEVCWindow"]
                .as_bool()
                .unwrap_or(self.compact_window);
        self
    }
    fn envelope(self, landscape: bool) -> Option<(u32, u32)> {
        let (long, short) = match self.resolution {
            CaptureResolution::Native => {
                return (self.codec == CaptureCodec::H264).then_some((4096, 2304))
            }
            CaptureResolution::Uhd => (3840, 2160),
            CaptureResolution::FullHd => (1920, 1080),
        };
        // The H.264 compatibility limit is a fixed width × height. The
        // user-selected 4K and 1080p limits follow the source orientation.
        let (w, h) = if landscape {
            (long, short)
        } else {
            (short, long)
        };
        if self.codec == CaptureCodec::H264 {
            Some((w.min(4096), h.min(2304)))
        } else {
            Some((w, h))
        }
    }
    pub fn dimensions(self, width: u32, height: u32) -> (u32, u32) {
        // Preserve the last physical row/column of odd X11 selections.
        let padded = |n: u32| n.clamp(2, u32::MAX - 1).next_multiple_of(2);
        let (w, h) = (padded(width), padded(height));
        let Some((max_w, max_h)) = self.envelope(w >= h) else {
            return (w, h);
        };
        let factor = (max_w as f64 / w as f64)
            .min(max_h as f64 / h as f64)
            .min(1.);
        let even = |n: u32| ((n as f64 * factor) as u32 / 2 * 2).max(2);
        (even(w), even(h))
    }
    pub(super) fn scale(self, rect: Option<super::Rect>) -> String {
        if let Some((_, _, w, h)) = rect {
            let (x, y) = self.dimensions(w, h);
            if x < w || y < h {
                return format!("scale={x}:{y}:flags=lanczos,setsar=1,");
            }
        } else if let (Some((w, h)), Some((pw, ph))) = (self.envelope(true), self.envelope(false)) {
            // V4L2 negotiates its frame dimensions only when capture begins.
            let factor =
                format!("min(1,min(if(gte(iw,ih),{w},{pw})/iw,if(gte(iw,ih),{h},{ph})/ih))");
            return format!("scale=w='max(2,trunc(iw*{factor}/2)*2)':h='max(2,trunc(ih*{factor}/2)*2)':flags=lanczos,setsar=1,");
        }
        String::new()
    }
    pub(super) fn configure(self, cmd: &mut Command, fps: u32) -> Result<(), String> {
        self.codec
            .settings(cmd, self.codec.encoder()?, fps, self.compact_window);
        // Write only encoding choices into the first MOV header. Even if a
        // process dies before project.json exists, recovery can restore them.
        let metadata = serde_json::to_string(&self).map_err(|e| e.to_string())?;
        cmd.args(["-metadata", &format!("comment={PREFIX}{metadata}")]);
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/CaptureEncodingTests.rs"]
mod tests;
