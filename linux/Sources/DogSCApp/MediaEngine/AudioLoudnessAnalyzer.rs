//! Source-level loudness for the editor. The same fixed gains feed GStreamer
//! and FFmpeg. Segment cuts and rate changes never remeasure a short fragment.
use crate::project::Source;
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, LazyLock, Mutex,
    },
};

fn path() -> PathBuf {
    glib::user_config_dir().join("dogsc/normalize-recording-audio")
}
static ENABLED: LazyLock<AtomicBool> =
    LazyLock::new(|| AtomicBool::new(fs::read(path()).as_deref().ok() != Some(b"0")));
pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}
pub(crate) fn set_enabled(value: bool) -> Result<(), String> {
    let file = path();
    let parent = file.parent().ok_or("缺少偏好设置目录")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    fs::write(tmp.path(), if value { b"1" } else { b"0" }).map_err(|e| e.to_string())?;
    tmp.persist(file).map_err(|e| e.to_string())?;
    ENABLED.store(value, Ordering::Relaxed);
    Ok(())
}

#[derive(Default, Clone, Copy)]
struct Profile {
    audible: usize,
    integrated: f64,
    peak: f64,
}

impl Profile {
    fn observe(&mut self, line: &str) {
        let Some((key, value)) = line.split_once('=') else {
            return;
        };
        let Some(v) = value.parse::<f64>().ok().filter(|v| v.is_finite()) else {
            return;
        };
        match key {
            "lavfi.r128.M" if v > -42. => self.audible += 1,
            "lavfi.r128.I" => self.integrated = v,
            "lavfi.r128.sample_peaks_ch0" | "lavfi.r128.sample_peaks_ch1" => {
                self.peak = self.peak.max(v)
            }
            _ => {}
        }
    }
    fn factor(self) -> f64 {
        if self.audible < 8 || self.integrated < -42. {
            return 1.;
        }
        10_f64.powf((-16. - self.integrated).clamp(0., 14.) / 20.)
    }
}

// File identity includes the content revision. Never persist source paths
// or sample data in preferences, and invalidate replaced files automatically.
type Stamp = (u64, u64, u64, i64, i64, i64, i64);
static PROFILES: LazyLock<Mutex<HashMap<Stamp, Profile>>> = LazyLock::new(Default::default);
fn measure(path: &Path, cancel: &AtomicBool) -> Option<Profile> {
    let meta = path.metadata().ok()?;
    if !meta.is_file() || cancel.load(Ordering::Relaxed) {
        return None;
    }
    let key = (
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
    );
    if let Some(hit) = PROFILES.lock().ok()?.get(&key).copied() {
        return Some(hit);
    }
    // FFmpeg 4.2's EBU R128 meter supplies 400 ms K-weighted windows at
    // 100 ms hops and the integrated, gated loudness. Read one hop at a time.
    let meter = concat!(
        "aresample=48000,aformat=channel_layouts=stereo,",
        "ebur128=metadata=1:peak=sample,ametadata=print:file=-"
    );
    let mut ff = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-threads", "1"])
        .args(["-protocol_whitelist", "file", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-af", meter, "-f", "null", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut profile = Profile::default();
    let mut line = String::new();
    let mut input = BufReader::new(ff.stdout.take()?);
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = ff.kill();
            let _ = ff.wait();
            return None;
        }
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => profile.observe(line.trim_end()),
            Err(_) => {
                let _ = ff.kill();
                let _ = ff.wait();
                return None;
            }
        }
    }
    if !ff.wait().ok()?.success() {
        return None;
    }
    let mut cache = PROFILES.lock().ok()?;
    if cache.len() >= 1024 {
        cache.clear();
    }
    cache.insert(key, profile);
    Some(profile)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Calibration([Profile; 3]);
impl Calibration {
    pub(crate) fn analyze(source: &Source, cancel: &AtomicBool) -> Self {
        let paths = [
            source.has_audio.then_some(source.video.as_path()),
            source.system.as_deref(),
            source.mic.as_deref(),
        ];
        Self(paths.map(|v| v.and_then(|p| measure(p, cancel)).unwrap_or_default()))
    }
    pub(crate) fn gains(self, (system, mic): (f64, f64)) -> [f64; 3] {
        let mut levels = [system, system, mic];
        let mut peak = 0.;
        for (level, profile) in levels.iter_mut().zip(self.0) {
            *level *= profile.factor();
            peak += *level * profile.peak;
        }
        // Account for coincident peaks across embedded audio, loopback and
        // microphone. The same headroom is reserved on the preview streams.
        if peak > 0.95 {
            for level in &mut levels {
                *level *= 0.95 / peak;
            }
        }
        levels
    }
}

struct Job {
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Calibration>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(crate) struct Monitor {
    active: bool,
    worker: Option<Job>,
    pub(crate) current: Calibration,
}
impl Monitor {
    /// Called by the playback poll, never wait for a scan on the UI thread.
    pub(crate) fn update(&mut self, source: &Source) -> bool {
        let active = enabled();
        if self.active != active {
            self.active = active;
            self.worker = None;
            self.current = Calibration::default();
            if active && (source.has_audio || source.system.is_some() || source.mic.is_some()) {
                let source = source.clone();
                let cancel = Arc::new(AtomicBool::new(false));
                let token = cancel.clone();
                let (tx, result) = mpsc::channel();
                if std::thread::Builder::new()
                    .name("dogsc-audio-meter".into())
                    .spawn(move || {
                        let _ = tx.send(Calibration::analyze(&source, &token));
                    })
                    .is_ok()
                {
                    self.worker = Some(Job { cancel, result });
                }
            }
            return true;
        }
        let Some(job) = &self.worker else {
            return false;
        };
        match job.result.try_recv() {
            Ok(profile) => self.current = profile,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
        self.worker = None;
        true
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/AudioLoudnessAnalyzerTests.rs"]
mod tests;
