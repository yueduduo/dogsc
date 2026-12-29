//! Monitor the same FFmpeg inputs that write the recording. No second device
//! open, no raw audio in the UI, and no per-frame log written to disk.
use std::{
    fs::File,
    io::{BufRead, BufReader, Write},
    process::ChildStderr,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::Instant,
};

#[derive(Debug, Default, Clone)]
pub struct RecordingHealth {
    pub microphone_level: f64,
    pub microphone_interrupted: bool,
    pub written_frames: u64,
    pub warning: Option<String>,
}

/// Shared with the live setup meter. The Mac microphone recorder uses a
/// -52 dBFS noise floor and a 0.62 exponent for quiet speech.
pub(crate) fn microphone_level(db: f64) -> f64 {
    if db.is_finite() {
        ((db + 52.) / 52.).clamp(0., 1.).powf(0.62)
    } else {
        0.
    }
}

#[derive(Default)]
struct Quality {
    previous: Option<(Instant, u64, u64)>,
    consecutive: usize,
    healthy: usize,
    warning: Option<String>,
}

impl Quality {
    // Same burst and recovery policy as RecordingQualityWarningMonitor in
    // RecorderViews.swift. Only explicit encoder drop counts qualify.
    fn observe(&mut self, now: Instant, frames: u64, drops: u64) {
        let Some((start, old_frames, old_drops)) = self.previous.replace((now, frames, drops))
        else {
            return;
        };
        if frames < old_frames || drops < old_drops {
            self.consecutive = 0;
            return;
        }
        let missed = drops - old_drops;
        if missed == 0 {
            self.consecutive = 0;
            if self.warning.is_some() {
                self.healthy += 1;
                if self.healthy >= 5 {
                    self.warning = None;
                    self.healthy = 0;
                }
            }
            return;
        }
        let written = frames - old_frames;
        let ratio = missed as f64 / (written as f64 + missed as f64);
        self.consecutive += 1;
        self.healthy = 0;
        if self.warning.is_some()
            || self.consecutive >= 2
            || missed >= 3
            || (missed >= 2 && ratio >= 0.05)
        {
            self.warning=Some(format!("画面写入出现丢帧\n最近 {:.1} 秒丢弃 {missed} 帧\n同期写入 {written} 帧，丢弃比例 {:.1}%\n此片段累计丢弃 {drops} 帧",now.duration_since(start).as_secs_f64(),ratio*100.));
        }
    }
}

#[derive(Default)]
struct Measurements {
    quality: Quality,
    frames: u64,
    drops: u64,
    frame_at: Option<Instant>,
    audio_at: Option<Instant>,
    level: f64,
}

impl Measurements {
    fn line(&mut self, line: &str, now: Instant) -> bool {
        // FFmpeg 4.2 buffers ametadata file= output until close. The standard
        // log callback delivers one measurement per frame without that delay.
        if let Some((_, raw)) = line.split_once("lavfi.astats.Overall.RMS_level=") {
            if let Ok(db) = raw.trim().parse::<f64>() {
                self.audio_at = Some(now);
                self.level = microphone_level(db);
            }
            return true;
        }
        if let Some((key, val)) = line.split_once('=') {
            match key {
                "frame" => {
                    if let Ok(frames) = val.trim().parse() {
                        if self.frames != frames {
                            self.frame_at = Some(now);
                            self.frames = frames;
                        }
                    }
                }
                "drop_frames" => {
                    if let Ok(drops) = val.trim().parse() {
                        self.drops = drops
                    }
                }
                "progress" => self.quality.observe(now, self.frames, self.drops),
                "fps" | "bitrate" | "total_size" | "out_time_ms" | "out_time_us" | "out_time"
                | "dup_frames" | "speed" => (),
                _ if key.starts_with("stream_") => (),
                _ => return false,
            }
            return true;
        }
        false
    }
    fn snapshot(&self, start: Instant, now: Instant, mic: bool) -> RecordingHealth {
        let age = |stamp: Option<Instant>| now.duration_since(stamp.unwrap_or(start)).as_secs_f64();
        let stalled = |stamp: Option<Instant>| age(stamp) > if stamp.is_none() { 6.0 } else { 2.5 };
        RecordingHealth {
            microphone_level: if age(self.audio_at) > 0.3 {
                0.
            } else {
                self.level
            },
            microphone_interrupted: mic && stalled(self.audio_at),
            written_frames: self.frames,
            warning: if stalled(self.frame_at) {
                Some("画面写入已停滞\n请检查画面来源、设备连接及磁盘可用空间。".into())
            } else {
                self.quality.warning.clone()
            },
        }
    }
}

pub(super) struct Monitor {
    values: Arc<Mutex<Measurements>>,
    reader: Option<JoinHandle<()>>,
    microphone: bool,
}

impl Monitor {
    pub fn new(pipe: ChildStderr, mut log: File, microphone: bool) -> std::io::Result<Self> {
        let values = Arc::new(Mutex::new(Measurements::default()));
        let output = values.clone();
        let reader = thread::Builder::new()
            .name("recording-health".into())
            .spawn(move || {
                let mut pipe = BufReader::new(pipe);
                let mut bytes = Vec::new();
                loop {
                    bytes.clear();
                    if !matches!(pipe.read_until(b'\n',&mut bytes),Ok(n) if n>0) {
                        break;
                    }
                    let text = String::from_utf8_lossy(&bytes);
                    if output.lock().unwrap().line(text.trim(), Instant::now())
                        || text.contains("[info]")
                        || text.contains("[warning]")
                    {
                        continue;
                    }
                    let _ = log.write_all(&bytes);
                }
            })?;
        Ok(Self {
            values,
            reader: Some(reader),
            microphone,
        })
    }
    pub fn snapshot(&self, start: Instant) -> RecordingHealth {
        self.values
            .lock()
            .unwrap()
            .snapshot(start, Instant::now(), self.microphone)
    }
    pub fn finish(&mut self) {
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/CaptureMonitorTests.rs"]
mod tests;
