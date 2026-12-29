//! Native equivalent of RecorderCore/MediaTimeline.swift. The same clock
//! feeds preview, editing and export, even for sources with different rates.
use crate::project::{probe, probe_audio, Result, Source};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Anchor {
    source_time: f64,
    offset: f64,
}
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Clock {
    start_offset: f64,
    source_start_time: f64,
    source_end_time: Option<f64>,
    source_time_scale: Option<f64>,
    sync_anchors: Vec<Anchor>,
}

impl Clock {
    fn active(&self) -> bool {
        self.start_offset != 0.
            || self.source_start_time != 0.
            || self.source_end_time.is_some()
            || self.source_time_scale.unwrap_or(1.) != 1.
            || !self.sync_anchors.is_empty()
    }
    fn validate(&mut self) -> Result<()> {
        if self.start_offset < 0.
            || self.source_start_time < 0.
            || self
                .source_end_time
                .is_some_and(|end| end <= self.source_start_time)
            || !(0.01..=100.).contains(&self.source_time_scale.unwrap_or(1.))
            || self
                .sync_anchors
                .iter()
                .any(|a| a.source_time < 0. || a.offset.abs() > 10.)
        {
            return Err("媒体时钟参数无效".into());
        }
        self.sync_anchors
            .sort_by(|a, b| a.source_time.total_cmp(&b.source_time));
        Ok(())
    }
    fn correction(&self, t: f64) -> f64 {
        let i = self.sync_anchors.partition_point(|a| a.source_time <= t);
        let (left, offset) = if i == 0 {
            (0., 0.)
        } else {
            let a = &self.sync_anchors[i - 1];
            (a.source_time, a.offset)
        };
        if let Some(next) = self.sync_anchors.get(i) {
            offset + (next.offset - offset) * (t - left) / (next.source_time - left)
        } else {
            offset
        }
    }
    fn raw_time(&self, t: f64) -> f64 {
        self.source_start_time
            + (t - self.start_offset) * self.source_time_scale.unwrap_or(1.)
            + self.correction(t)
    }
    fn slices(&self, available: f64, duration: f64) -> Result<Vec<(f64, f64, f64)>> {
        let limit = self.source_end_time.unwrap_or(available).min(available);
        let end = (self.start_offset
            + (limit - self.source_start_time) / self.source_time_scale.unwrap_or(1.))
        .min(duration);
        let mut times = vec![self.start_offset];
        times.extend(
            self.sync_anchors
                .iter()
                .map(|a| a.source_time)
                .filter(|&t| t > self.start_offset && t < end),
        );
        times.push(end);
        times.dedup();
        let mut slices = vec![];
        for pair in times.windows(2) {
            let a = self.raw_time(pair[0]).clamp(0., limit);
            let b = self.raw_time(pair[1]).clamp(0., limit);
            if b <= a || pair[1] <= pair[0] {
                return Err("媒体时钟校正后片段为空或倒放".into());
            }
            slices.push((a, b, pair[1] - pair[0]));
        }
        if slices.is_empty() {
            return Err("音视频轨道不在主录制时间范围内".into());
        }
        Ok(slices)
    }
}

/// The project always saves the original reference. The aligned copy is
/// private to this session and removed when the last undo snapshot closes.
#[derive(Debug, Clone)]
pub struct Aligned {
    pub original: PathBuf,
    pub reference: serde_json::Value,
    _folder: Arc<tempfile::TempDir>,
}

pub fn prepare(source: &mut Source, media: &serde_json::Value) -> Result<()> {
    let timeline = source.duration;
    for name in ["screen", "camera", "microphone", "system", "pointerEvents"] {
        let record = &media[name];
        if record.is_null() {
            continue;
        }
        let mut clock: Clock =
            serde_json::from_value(record.clone()).map_err(|e| format!("{name} · {e}"))?;
        if !clock.active() {
            continue;
        }
        clock.validate()?;
        if name == "screen" {
            return Err("主画面使用独立时钟，无法对齐".into());
        }
        let Some(file) = (match name {
            "microphone" => source.mic.as_mut(),
            "system" => source.system.as_mut(),
            "pointerEvents" => source.events.as_mut(),
            _ => source.camera.as_mut(),
        }) else {
            continue;
        };
        let folder = Arc::new(
            tempfile::Builder::new()
                .prefix("dogsc-clock-")
                .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
                .tempdir()
                .map_err(|e| e.to_string())?,
        );
        let output = match name {
            "pointerEvents" => {
                let dest = folder.path().join("pointer.jsonl");
                clock.events(file, &dest, timeline)?;
                dest
            }
            "camera" => {
                let dest = folder.path().join("camera.mov");
                let info = probe(file)?;
                clock.align(file, &dest, timeline, info.duration, true)?;
                probe(&dest)?;
                dest
            }
            _ => {
                let dest = folder.path().join("audio.flac");
                clock.align(file, &dest, timeline, probe_audio(file)?, false)?;
                probe_audio(&dest)?;
                dest
            }
        };
        source.aligned.insert(
            name.into(),
            Aligned {
                original: std::mem::replace(file, output),
                reference: record.clone(),
                _folder: folder,
            },
        );
    }
    Ok(())
}
impl Clock {
    fn events(&self, input: &Path, output: &Path, timeline: f64) -> Result<()> {
        let mut file = File::create_new(output).map_err(|e| e.to_string())?;
        for line in BufReader::new(File::open(input).map_err(|e| e.to_string())?).lines() {
            let line = line.map_err(|e| e.to_string())?;
            if line.trim().is_empty() {
                continue;
            }
            let mut item: serde_json::Value =
                serde_json::from_str(&line).map_err(|e| e.to_string())?;
            let t = item["time"].as_f64().ok_or("鼠标事件缺少时间")?;
            if t < self.raw_time(self.start_offset)
                || t > self.raw_time(timeline)
                || self.source_end_time.is_some_and(|end| t >= end)
            {
                continue;
            }
            let (mut a, mut b) = (self.start_offset, timeline);
            for _ in 0..52 {
                let mid = (a + b) / 2.;
                if self.raw_time(mid) < t {
                    a = mid;
                } else {
                    b = mid;
                }
            }
            if !item["keyboardActivity"].is_null() {
                // Only the closed set of anonymous activity tags belongs on this
                // track. Do not mirror extraneous data into the aligned file.
                let Ok(activity) = serde_json::from_value::<crate::keyboard::Activity>(
                    item["keyboardActivity"].take(),
                ) else {
                    continue;
                };
                item = serde_json::json!({"time":b,"keyboardActivity":activity});
            } else {
                item["time"] = serde_json::json!(b);
            }
            writeln!(file, "{item}").map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn align(
        &self,
        input: &Path,
        output: &Path,
        timeline: f64,
        available: f64,
        video: bool,
    ) -> Result<()> {
        let slices = self.slices(available, timeline)?;
        let count = slices.len();
        let mut graph = String::new();
        for (i, (a, b, seconds)) in slices.iter().copied().enumerate() {
            let speed = (b - a) / seconds;
            if video {
                graph += &format!(
                    "[0:v:0]trim=start={a:.9}:end={b:.9},setpts=(PTS-STARTPTS)/{speed:.12}[s{i}];"
                );
            } else {
                graph+=&format!("[0:a:0]atrim=start={a:.9}:end={b:.9},asetpts=PTS-STARTPTS,aresample=48000,asetrate={},aresample=48000,apad,atrim=duration={seconds:.9}[s{i}];",(48000.*speed).round().max(1.));
            }
        }
        for i in 0..count {
            graph += &format!("[s{i}]");
        }
        let args = if video {
            graph+=&format!("concat=n={count}:v=1:a=0,pad=ceil(iw/2)*2:ceil(ih/2)*2,tpad=start_duration={:.9}:color=black[out]",self.start_offset);
            vec![
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "14", "-preset", "veryfast",
                "-threads", "3",
            ]
        } else {
            graph+=&format!("concat=n={count}:v=0:a=1,adelay={0:.0}S|{0:.0}S|{0:.0}S|{0:.0}S|{0:.0}S|{0:.0}S|{0:.0}S|{0:.0}S[out]",self.start_offset*48000.);
            vec!["-c:a", "flac"]
        };
        let path = output.with_extension("ffgraph");
        std::fs::write(&path, graph).map_err(|e| e.to_string())?;
        let result = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-n",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(input)
            .arg("-filter_complex_script")
            .arg(path)
            .args(["-map", "[out]"])
            .args(args)
            .arg(output)
            .output()
            .map_err(|e| e.to_string())?;
        if !result.status.success() {
            return Err(format!(
                "媒体时钟对齐失败 · {}",
                String::from_utf8_lossy(&result.stderr)
            ));
        }
        Ok(())
    }
}

pub fn pointer_timing_advance(source: &Source) -> f64 {
    let Some(aligned) = source.aligned.get("pointerEvents") else {
        return 0.0;
    };
    let start = aligned.reference["sourceStartTime"].as_f64().unwrap_or(0.0);
    let offset = aligned.reference["startOffset"].as_f64().unwrap_or(0.0);
    start - offset
}

pub fn set_pointer_timing_advance(source: &mut Source, advance: f64) -> Result<()> {
    if !advance.is_finite() {
        return Err("光标时间偏移无效".into());
    }
    let advance = advance.clamp(-1.0, 1.0);
    let original = source
        .aligned
        .get("pointerEvents")
        .map(|a| a.original.clone())
        .or_else(|| source.events.clone())
        .ok_or("当前片段没有独立的鼠标事件轨道")?;
    let mut reference = source
        .aligned
        .get("pointerEvents")
        .map(|a| a.reference.clone())
        .unwrap_or_else(|| serde_json::json!({}));
    if !reference.is_object() {
        reference = serde_json::json!({});
    }
    reference["sourceStartTime"] = serde_json::json!(advance.max(0.0));
    reference["startOffset"] = serde_json::json!((-advance).max(0.0));
    let mut clock: Clock = serde_json::from_value(reference.clone()).map_err(|e| e.to_string())?;
    if !clock.active() {
        source.aligned.remove("pointerEvents");
        source.events = Some(original);
    } else {
        clock.validate()?;
        let folder = Arc::new(
            tempfile::Builder::new()
                .prefix("dogsc-clock-")
                .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
                .tempdir()
                .map_err(|e| e.to_string())?,
        );
        let dest = folder.path().join("pointer.jsonl");
        clock.events(&original, &dest, source.duration)?;
        source.events = Some(dest);
        source.aligned.insert(
            "pointerEvents".into(),
            Aligned {
                original,
                reference,
                _folder: folder,
            },
        );
    }
    if let Some(path) = &source.events {
        let tracks = crate::cursor::read_tracks(path)?;
        source.pointer = tracks.pointer;
        source.pointer_cache = Default::default();
        source.keyboard = tracks.keyboard;
        source.clicks = source
            .pointer
            .iter()
            .filter(|s| s.click)
            .map(|s| (s.time, s.x, s.y))
            .collect();
    }
    Ok(())
}
