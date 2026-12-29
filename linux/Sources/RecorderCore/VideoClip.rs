//! Silent video layers in final-canvas coordinates. A layer owns a copy of its
//! source and runs on a clock independent of cuts to the screen recording.
use crate::project::{probe, Project, Result, Source};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Clone, PartialEq)]
pub struct VideoClip {
    pub path: PathBuf,
    pub start: f64,
    pub end: f64,
    pub source_start: f64,
    pub source_file_end: f64,
    pub speed: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub opacity: f64,
}

// Exclude demuxers which follow playlists or concatenate external files.
// An extension check alone would accept a renamed HLS or ffconcat manifest.
pub(crate) const CONTAINERS: &str =
    "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mpeg,mpegts,flv,ogg,asf,ivf,mxf";

pub(crate) fn media(path: &Path) -> Result<Source> {
    let absolute = path.canonicalize().map_err(|e| e.to_string())?;
    if !absolute.is_file() {
        return Err("请选择本地视频文件".into());
    }
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            CONTAINERS,
            "-show_entries",
            "format=format_name",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(&absolute)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err("画中画需要独立的本地视频文件，不支持播放列表和外部引用".into());
    }
    probe(&absolute)
}

impl VideoClip {
    pub fn source_time(&self, time: f64) -> f64 {
        self.source_start + (time - self.start) * self.speed
    }

    pub fn validate(&self, root: &Path, duration: f64) -> Result<()> {
        let path = self
            .path
            .canonicalize()
            .map_err(|e| format!("画中画 · {e}"))?;
        if !path.starts_with(root.canonicalize().map_err(|e| e.to_string())?) || !path.is_file() {
            return Err("画中画视频必须保存在工程内".into());
        }
        if !(self.start >= 0.
            && self.start < self.end
            && self.end <= duration + 1e-6
            && self.source_start >= 0.
            && self.source_file_end.is_finite()
            && self.source_start < self.source_file_end
            && (0.25..=100.).contains(&self.speed)
            && self.source_time(self.end) <= self.source_file_end + 1. / 120000.)
        {
            return Err("请检查画中画的片段时长、素材起点和倍速".into());
        }
        if !(self.x >= -1e-9
            && self.y >= -1e-9
            && self.width >= 0.02
            && self.height > 0.
            && self.x + self.width <= 1. + 1e-6
            && self.y + self.height <= 1. + 1e-6
            && (0.0..=1.).contains(&self.opacity))
        {
            return Err("请检查画中画的位置、大小和不透明度".into());
        }
        Ok(())
    }

    pub fn encode(&self, project: &Project, index: usize) -> Result<Value> {
        self.validate(&project.root, project.duration())?;
        let path = self.path.canonicalize().map_err(|e| e.to_string())?;
        let root = project.root.canonicalize().map_err(|e| e.to_string())?;
        let relative = path
            .strip_prefix(&root)
            .map_err(|_| "画中画素材超出工程目录")?;
        let (cw, ch) = crate::scene::canvas_size(project);
        Ok(json!({
            "id":uuid::Uuid::new_v4().to_string().to_uppercase(),
            "timing":{"startTime":self.start,"duration":self.end-self.start},
            "sourcePath":relative.to_str().ok_or("无法识别视频文件名")?,
            "sourceStart":self.source_start,"sourceFileEnd":self.source_file_end,
            "position":{"x":self.x+self.width/2.,"y":self.y+self.height/2.},
            "width":self.width,"aspect":self.height/self.width*ch/cw,"linuxHeight":self.height,
            "opacity":self.opacity,"volume":0.,"layerIndex":index,
            "playbackRate":self.speed,"cameraMode":"videoInFront","maskShape":"矩形"
        }))
    }

    pub fn decode(project: &Project, clip: &Value) -> Result<Self> {
        let num = |object: &Value, key: &str| {
            object[key]
                .as_f64()
                .ok_or_else(|| format!("画中画字段无效 · {key}"))
        };
        let optional = |key: &str, default: f64| {
            if clip[key].is_null() {
                Ok(default)
            } else {
                num(clip, key)
            }
        };
        if num(clip, "volume")? != 0.
            || !clip["videoAudio"].is_null()
            || !clip["mainTrackStyle"].is_null()
            || clip["isFreezeFrame"] == true
            || !matches!(
                clip["cameraMode"].as_str(),
                None | Some("original" | "videoInFront")
            )
            || !matches!(clip["maskShape"].as_str(), None | Some("矩形"))
            || optional("contentScale", 1.)? != 1.
            || (!clip["contentPosition"].is_null()
                && (num(&clip["contentPosition"], "x")? != 0.5
                    || num(&clip["contentPosition"], "y")? != 0.5))
        {
            return Err("仅支持静音、矩形且未重新取景的视频叠加".into());
        }
        let path = crate::manifest::inside(
            &project.root,
            clip["sourcePath"].as_str().ok_or("画中画缺少素材路径")?,
        )?;
        let source = media(&path)?;
        let t = &clip["timing"];
        let start = num(t, "startTime")?;
        let (cw, ch) = crate::scene::canvas_size(project);
        let width = num(clip, "width")?;
        let height = optional("linuxHeight", width * num(clip, "aspect")? * cw / ch)?;
        let video = Self {
            path,
            start,
            end: start + num(t, "duration")?,
            source_start: optional("sourceStart", 0.)?,
            source_file_end: optional("sourceFileEnd", source.duration)?.min(source.duration),
            speed: optional("playbackRate", 1.)?,
            x: num(&clip["position"], "x")? - width / 2.,
            y: num(&clip["position"], "y")? - height / 2.,
            width,
            height,
            opacity: num(clip, "opacity")?,
        };
        video.validate(&project.root, project.duration())?;
        Ok(video)
    }
}

impl Project {
    pub fn add_video_clip(&mut self, path: &Path, at: f64) -> Result<usize> {
        if !at.is_finite() || at < 0. || at >= self.duration() {
            return Err("请把播放头移到需要添加画中画的位置".into());
        }
        let src = media(path)?;
        let (cw, ch) = crate::scene::canvas_size(self);
        let aspect = f64::from(src.height) / f64::from(src.width) * cw / ch;
        let width = 0.36f64.min(0.8 / aspect).max(0.02);
        let height = (width * aspect).min(0.8);
        let clip = VideoClip {
            path: Self::copy_media(&self.root, &src.video)?,
            start: at,
            end: (at + src.duration).min(self.duration()),
            source_start: 0.,
            source_file_end: src.duration,
            speed: 1.,
            x: 0.96 - width,
            y: 0.04,
            width,
            height,
            opacity: 1.,
        };
        clip.validate(&self.root, self.duration())?;
        let index = self.video_clips.len();
        self.video_clips.push(clip);
        Ok(index)
    }
}
