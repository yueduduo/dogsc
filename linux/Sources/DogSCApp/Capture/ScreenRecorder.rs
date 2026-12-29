//! Xorg desktop capture in physical pixels. System sound is recorded in the
//! main movie. Microphone and webcam stay independently editable.
#[path = "RecordingQualityWarningMonitor.rs"]
mod monitor;
#[path = "NativeScreenRecording.rs"]
mod native;
pub use native::{CaptureCodec, CaptureEncoding, CaptureResolution};
#[path = "RecordingCameraPreview.rs"]
mod camera_preview;
#[path = "CaptureSurfaceFilter.rs"]
mod surface;
#[path = "WindowCapture.rs"]
mod window;
pub(crate) use monitor::microphone_level;
pub use monitor::RecordingHealth;
use regex::Regex;
use std::{
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::{fs::FileTypeExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
pub use surface::CaptureSurfaceFilter;
use x11rb::{
    connection::Connection,
    protocol::xproto::{self, AtomEnum, ConnectionExt, MapState},
    rust_connection::RustConnection,
};

pub type Rect = (i32, i32, u32, u32);
type Click = (f64, f64, f64);
type Fallible<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Debug)]
pub struct Capture {
    pub rect: Option<Rect>,
    pub window: Option<u32>,
    pub surface_filter: CaptureSurfaceFilter,
    pub fps: u32,
    pub encoding: CaptureEncoding,
    pub cursor: bool,
    pub clicks: bool,
    pub mic: Option<String>,
    pub system: Option<String>,
    pub camera: Option<String>,
    pub camera_only: bool,
    pub camera_mirror: bool,
    pub beauty: crate::studio::Beauty,
}

impl Default for Capture {
    fn default() -> Self {
        Self {
            rect: None,
            window: None,
            surface_filter: Default::default(),
            fps: 30,
            encoding: Default::default(),
            cursor: true,
            clicks: true,
            mic: None,
            system: None,
            camera: None,
            camera_only: false,
            camera_mirror: false,
            beauty: Default::default(),
        }
    }
}

fn display() -> Fallible<(RustConnection, u32)> {
    if env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") {
        return Err("Wayland 下无法用 X11 录屏，请注销并选择 Ubuntu on Xorg。".into());
    }
    let (conn, screen) = x11rb::connect(None)
        .map_err(|e| format!("无法连接 X11 显示器，检查 DISPLAY 和 X 授权。{e}"))?;
    let root = conn.setup().roots[screen].root;
    Ok((conn, root))
}

pub fn desktop() -> Result<Rect, String> {
    let (conn, root) = display().map_err(|e| e.to_string())?;
    let geo = conn
        .get_geometry(root)
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?;
    Ok((0, 0, geo.width.into(), geo.height.into()))
}

fn query(program: &str, args: &[&str]) -> String {
    Command::new("timeout")
        .args(["3", program])
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default()
}

pub fn monitors() -> Result<Vec<(String, Rect)>, String> {
    // Use current framebuffer coordinates after rotation/scaling.
    let pattern =
        Regex::new(r"(?m)^\s*\d+: [*+]*(\S+)\s+(\d+)(?:/\d+)?x(\d+)(?:/\d+)?([+-]\d+)([+-]\d+)")
            .unwrap();
    let monitors: Vec<_> = pattern
        .captures_iter(&query("xrandr", &["--listmonitors"]))
        .filter_map(|c| {
            Some((
                c[1].to_owned(),
                (
                    c[4].parse().ok()?,
                    c[5].parse().ok()?,
                    c[2].parse().ok()?,
                    c[3].parse().ok()?,
                ),
            ))
        })
        .collect();
    if monitors.is_empty() {
        Ok(vec![("X11".to_owned(), desktop()?)])
    } else {
        Ok(monitors)
    }
}

pub fn window_id(label: &str) -> Option<u32> {
    let (_, id) = label.rsplit_once("  [0x")?;
    u32::from_str_radix(id.strip_suffix(']')?, 16).ok()
}

pub fn windows() -> Result<Vec<(String, Rect)>, String> {
    fn enumerate() -> Fallible<Vec<(String, Rect)>> {
        let (conn, root) = display()?;
        let bounds = conn.get_geometry(root)?.reply()?;
        let atom =
            |name: &[u8]| -> Fallible<u32> { Ok(conn.intern_atom(false, name)?.reply()?.atom) };
        let title = atom(b"_NET_WM_NAME")?;
        let kind = atom(b"_NET_WM_WINDOW_TYPE")?;
        let skip = [
            atom(b"_NET_WM_WINDOW_TYPE_DESKTOP")?,
            atom(b"_NET_WM_WINDOW_TYPE_DOCK")?,
        ];
        let list = conn
            .get_property(
                false,
                root,
                atom(b"_NET_CLIENT_LIST_STACKING")?,
                AtomEnum::WINDOW,
                0,
                65535,
            )?
            .reply()?;
        let clients = match list.value32() {
            Some(ids) => ids.collect(),
            None => conn.query_tree(root)?.reply()?.children,
        };
        let describe = |id: u32| -> Fallible<Option<(String, Rect)>> {
            if conn.get_window_attributes(id)?.reply()?.map_state != MapState::VIEWABLE {
                return Ok(None);
            }
            let tags = conn
                .get_property(false, id, kind, AtomEnum::ATOM, 0, 16)?
                .reply()?;
            if tags
                .value32()
                .is_some_and(|mut iter| iter.any(|tag| skip.contains(&tag)))
            {
                return Ok(None);
            }
            let mut name = conn
                .get_property(false, id, title, AtomEnum::ANY, 0, 256)?
                .reply()?
                .value;
            if name.is_empty() {
                name = conn
                    .get_property(false, id, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 256)?
                    .reply()?
                    .value;
            }
            let label: String = String::from_utf8_lossy(&name)
                .chars()
                .filter(|c| !c.is_control())
                .take(90)
                .collect();
            let size = conn.get_geometry(id)?.reply()?;
            let pos = conn.translate_coordinates(id, root, 0, 0)?.reply()?;
            let (x, y) = (i32::from(pos.dst_x), i32::from(pos.dst_y));
            let w = (x + i32::from(size.width)).min(bounds.width.into()) - x.max(0);
            let h = (y + i32::from(size.height)).min(bounds.height.into()) - y.max(0);
            if label.is_empty() || w < 2 || h < 2 {
                return Ok(None);
            }
            Ok(Some((
                format!("{label}  [0x{id:x}]"),
                (x.max(0), y.max(0), w as u32, h as u32),
            )))
        };
        // Skip windows closed between enumeration and inspection.
        Ok(clients
            .into_iter()
            .rev()
            .filter_map(|id| describe(id).ok().flatten())
            .collect())
    }
    enumerate().map_err(|e| e.to_string())
}

pub(crate) fn default_microphone() -> Option<String> {
    query("pactl", &["info"]).lines().find_map(|line| {
        line.strip_prefix("Default Source: ")
            .map(|name| name.trim().to_owned())
    })
}

pub fn audio_sources() -> (Vec<String>, Vec<String>) {
    query("pactl", &["list", "short", "sources"])
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1).map(str::to_owned))
        .partition(|name| !name.ends_with(".monitor"))
}

fn resolve_audio(config: &mut Capture) -> Result<(), String> {
    if config.mic.is_none() && config.system.is_none() {
        return Ok(());
    }
    let (mics, monitors) = audio_sources();
    let info = query("pactl", &["info"]);
    let get = |key: &str| {
        info.lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap_or_default()
            .trim()
    };
    let default_mic = get("Default Source: ").to_owned();
    let monitor = format!("{}.monitor", get("Default Sink: "));
    for (field, default, choices, label) in [
        (&mut config.mic, default_mic, mics, "麦克风"),
        (&mut config.system, monitor, monitors, "系统声音"),
    ] {
        if let Some(name) = field {
            if name == "default" {
                *name = default;
            }
            if !choices.contains(name) {
                return Err(format!(
                    "未找到{label}输入 {name}，请检查 PulseAudio 或重新选择设备。"
                ));
            }
        }
    }
    Ok(())
}

fn validate(config: &Capture) -> Result<Option<Rect>, String> {
    config.beauty.validate()?;
    if config.camera_only && config.window.is_some() {
        return Err("单独录制摄像头时不能指定窗口。".into());
    }
    if !(1..=120).contains(&config.fps) {
        return Err("帧率须为 1 至 120 之间的整数。".to_owned());
    }
    if config.camera_only && config.camera.is_none() {
        return Err("请先选择摄像头。".to_owned());
    }
    if let Some(name) = &config.camera {
        if !Regex::new(r"^/dev/video[0-9]+$").unwrap().is_match(name)
            || !fs::metadata(name).is_ok_and(|m| m.file_type().is_char_device())
        {
            return Err(format!("未找到摄像头 {name}。"));
        }
    }
    if config.camera_only || config.window.is_some() {
        return Ok(None);
    }
    let bounds = desktop()?;
    let (x, y, w, h) = config.rect.unwrap_or(bounds);
    if x < 0
        || y < 0
        || w < 2
        || h < 2
        || (x as u32).saturating_add(w) > bounds.2
        || (y as u32).saturating_add(h) > bounds.3
    {
        return Err("录制区域超出桌面或太小，请重新选择。".to_owned());
    }
    Ok(Some((x, y, w, h)))
}

#[path = "PointerRecorder.rs"]
mod pointer;
use pointer::Pointer;

type Outputs = Vec<(PathBuf, usize)>;
fn command(
    config: &Capture,
    media: &Path,
    rect: Option<Rect>,
    epoch: f64,
) -> Result<(Command, Outputs), String> {
    // A separate process group keeps Ctrl+C under CLI control. setpriv also
    // stops an orphaned recorder if its launching thread dies unexpectedly.
    let mut cmd = Command::new("setpriv");
    cmd.process_group(0).args([
        "--pdeathsig",
        "TERM",
        "ffmpeg",
        "-hide_banner",
        "-loglevel",
        if config.mic.is_some() {
            "level+info"
        } else {
            "error"
        },
        "-nostats",
        "-progress",
        "pipe:2",
        "-n",
        "-copyts",
        "-xerror",
    ]);
    // FFmpeg normally zeroes each input separately. Use a shared wall clock
    // and pad late devices to preserve sync between video, clicks and audio.
    let offset = format!("{:.6}", -epoch);
    let fps = config.fps.to_string();
    let mut index = 0;
    let mut input = |fmt: &str, source: &str, options: &[&str]| {
        let queue = if fmt == "pulse" { "64" } else { "4" };
        cmd.args([
            "-thread_queue_size",
            queue,
            "-probesize",
            "32",
            "-analyzeduration",
            "1",
            "-itsoffset",
            &offset,
            "-f",
            fmt,
        ])
        .args(options)
        .args(["-i", source]);
        let id = index.to_string();
        index += 1;
        id
    };
    let screen = rect.map(|(x, y, w, h)| {
        if config.window.is_some() || config.surface_filter.enabled() {
            return input(
                "rawvideo",
                "pipe:1",
                &[
                    "-pixel_format",
                    "bgr0",
                    "-video_size",
                    &format!("{w}x{h}"),
                    "-framerate",
                    &fps,
                    "-use_wallclock_as_timestamps",
                    "1",
                ],
            );
        }
        let display = env::var("DISPLAY").unwrap_or_default();
        input(
            "x11grab",
            &format!("{display}+{x},{y}"),
            &[
                "-video_size",
                &format!("{w}x{h}"),
                "-framerate",
                &fps,
                "-draw_mouse",
                "0",
            ],
        )
    });
    let camera = config
        .camera
        .as_deref()
        .map(|name| input("v4l2", name, &["-use_wallclock_as_timestamps", "1"]));
    let mut pulse = |name: &str| input("pulse", name, &["-fragment_size", "3840"]);
    let mic = config.mic.as_deref().map(&mut pulse);
    let system = config.system.as_deref().map(&mut pulse);
    let mut outputs = Vec::new();
    let mut output = |name: &str, video: Option<&str>, audio: Option<&str>| -> Result<(), String> {
        let path = media.join(name);
        if let Some(id) = video {
            // Pad odd dimensions by one pixel, never read outside the selection.
            let mirror = if config.camera_mirror && camera.as_deref() == Some(id) {
                "hflip,"
            } else {
                ""
            };
            let mut beauty = if camera.as_deref() == Some(id) {
                config.beauty.filter()
            } else {
                String::new()
            };
            if !beauty.is_empty() {
                beauty.push(',');
            }
            let master = screen.as_deref() == Some(id) || config.camera_only;
            let encoding = if master {
                config.encoding.for_target(config.window.is_some())
            } else {
                CaptureEncoding::default()
            };
            let scale = if master {
                encoding.scale(rect)
            } else {
                String::new()
            };
            let filter = format!(
                "{mirror}{beauty}pad=ceil(iw/2)*2:ceil(ih/2)*2,{scale}fps={fps}:start_time=0"
            );
            cmd.args(["-map", id, "-filter:v:0", &filter]);
            encoding.configure(&mut cmd, config.fps)?;
        }
        if let Some(id) = audio {
            let filter =
                if mic.as_deref() == Some(id) {
                    concat!("aresample=48000:async=1:first_pts=0,",
                    "astats=metadata=1:reset=1:measure_perchannel=none:measure_overall=RMS_level,",
                    "ametadata=print:key=lavfi.astats.Overall.RMS_level")
                } else {
                    "aresample=48000:async=1:first_pts=0"
                };
            cmd.args([
                "-map",
                id,
                "-filter:a:0",
                filter,
                "-c:a",
                "aac",
                "-b:a",
                "160k",
            ]);
        }
        // Completed fragments remain readable on an unexpected interruption.
        cmd.args(native::MOV).arg(&path);
        outputs.push((
            path,
            usize::from(video.is_some()) + usize::from(audio.is_some()),
        ));
        Ok(())
    };
    output(
        "screen-0001.mov",
        screen.as_deref().or(camera.as_deref()),
        system.as_deref(),
    )?;
    if mic.is_some() {
        output("microphone.m4a", None, mic.as_deref())?;
    }
    if camera.is_some() && !config.camera_only {
        output("camera-0001.mov", camera.as_deref(), None)?;
    }
    Ok((cmd, outputs))
}

pub struct Recorder {
    pub clicks: Vec<Click>,
    preview: Option<camera_preview::Frames>,
    child: Child,
    monitor: monitor::Monitor,
    pointer: Option<Pointer>,
    video_worker: Option<window::Worker>,
    started: Instant,
    ended: Option<Duration>,
    outputs: Vec<(PathBuf, usize)>,
    log: PathBuf,
}

impl Recorder {
    /// Call on a long-lived thread (normally the UI or CLI main thread).
    pub fn start(config: Capture, root: &Path) -> Result<Self, String> {
        Self::start_with_preview(config, root, false)
    }
    pub(crate) fn camera_frame(&self) -> Option<Vec<u8>> {
        self.preview.as_ref()?.take()
    }
    pub(crate) fn start_with_preview(
        mut config: Capture,
        root: &Path,
        camera_preview: bool,
    ) -> Result<Self, String> {
        let rect = validate(&config)?;
        resolve_audio(&mut config)?;
        // validate only returns a desktop rectangle for full-screen or area
        // capture. An isolated window and a camera keep their own paths.
        let surface = rect
            .filter(|_| config.surface_filter.enabled())
            .map(|bounds| surface::Desktop::open(bounds, config.surface_filter))
            .transpose()
            .map_err(|e| format!("无法启用 X11 录制画面过滤。{e}"))?;
        let window = config
            .window
            .map(window::Window::open)
            .transpose()
            .map_err(|e| format!("无法隔离录制窗口，请检查 XComposite 和目标窗口。{e}"))?;
        let rect = window.as_ref().map(window::Window::rect).or(rect);
        config.encoding.codec.encoder()?;
        if config.camera.is_some() && !config.camera_only {
            CaptureCodec::H264.encoder()?;
        }
        if let Some((_, _, w, h)) = rect {
            let (width, height) = config.encoding.dimensions(w, h);
            if config.encoding.codec == CaptureCodec::Hevc && width.min(height) < 16 {
                return Err("HEVC 录制宽高至少需要 16 像素，请扩大选区或改用 H.264。".into());
            }
        }
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let log = root.join("recovery/ffmpeg.log");
        let stderr = File::create_new(&log).map_err(|e| e.to_string())?;
        let started = Instant::now();
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs_f64();
        let pointer = if let Some(rect) = rect.filter(|_| config.clicks || config.cursor) {
            let path = root.join("events/pointer.jsonl");
            Some(Pointer::start(rect, &config, &path, started).map_err(|e| {
                format!("无法记录鼠标，请检查 X11 RECORD 或关闭指针及点击运镜。{e}")
            })?)
        } else {
            None
        };
        let (mut cmd, outputs) = command(&config, &root.join("media"), rect, epoch)?;
        // Only isolated captures exclude the floating preview from the master.
        let preview =
            (camera_preview && config.camera.is_some() && (config.camera_only || window.is_some()))
                .then(camera_preview::Frames::default);
        let (reader, writer): (Stdio, Option<Box<dyn Write + Send>>) =
            if let Some(frames) = &preview {
                let (fd, writer) = frames
                    .connect(&config, &mut cmd)
                    .map_err(|e| e.to_string())?;
                (fd, writer.map(|out| Box::new(out) as Box<dyn Write + Send>))
            } else if window.is_some() || surface.is_some() {
                let (reader, writer) = std::io::pipe().map_err(|e| e.to_string())?;
                (Stdio::from(reader), Some(Box::new(writer)))
            } else {
                (Stdio::null(), None)
            };
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(reader)
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("无法启动录制，请检查 FFmpeg 和 util-linux。{e}"))?;
        let monitor =
            monitor::Monitor::new(child.stderr.take().unwrap(), stderr, config.mic.is_some())
                .map_err(|e| {
                    let _ = child.kill();
                    let _ = child.wait();
                    format!("无法读取录制状态 · {e}")
                })?;
        Ok(Self {
            clicks: vec![],
            preview,
            child,
            monitor,
            pointer,
            video_worker: match (window, surface, writer) {
                (Some(w), _, Some(out)) => Some(w.stream(out, config.fps)),
                (_, Some(s), Some(out)) => Some(s.stream(out, config.fps)),
                _ => None,
            },
            started,
            ended: None,
            outputs,
            log,
        })
    }

    pub fn running(&mut self) -> bool {
        self.ended.is_none()
            && matches!(self.child.try_wait(), Ok(None))
            && self
                .video_worker
                .as_ref()
                .is_none_or(window::Worker::running)
    }

    pub(crate) fn pointer_journal(&self) -> Option<std::sync::Arc<std::sync::Mutex<File>>> {
        self.pointer.as_ref().map(|p| p.file.clone())
    }
    pub fn elapsed(&self) -> f64 {
        self.ended
            .unwrap_or_else(|| self.started.elapsed())
            .as_secs_f64()
    }
    pub fn health(&self) -> RecordingHealth {
        self.monitor.snapshot(self.started)
    }

    fn log_tail(&self) -> String {
        let mut data = Vec::new();
        if let Ok(mut f) = File::open(&self.log) {
            let len = f.metadata().map(|m| m.len()).unwrap_or_default();
            let _ = f.seek(SeekFrom::Start(len.saturating_sub(1200)));
            let _ = f.read_to_end(&mut data);
        }
        String::from_utf8_lossy(&data).trim().to_owned()
    }

    pub fn stop(&mut self) -> Result<(), String> {
        if self.ended.is_some() {
            return Ok(());
        }
        let early = self.video_worker.is_none() && !self.running();
        self.ended = Some(self.started.elapsed());
        if let Some(worker) = &self.video_worker {
            worker.shutdown();
        }
        if let Some(mut stdin) = self.child.stdin.take() {
            let _ = stdin.write_all(b"q");
        }
        let clicks = self.pointer.take().map(Pointer::stop).transpose();
        let deadline = Instant::now() + Duration::from_secs(12);
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    return Err("编码器停止超时，已保留录制片段。".to_owned());
                }
            }
        };
        self.monitor.finish();
        if let Some(worker) = self.video_worker.take() {
            worker.join().map_err(|e| format!("画面录制中断。{e}"))?;
        }
        if early || !status.success() {
            return Err(format!("录制中断 (FFmpeg {status}) {}", self.log_tail()));
        }
        self.clicks = clicks
            .map_err(|e| format!("鼠标记录不完整。{e}"))?
            .unwrap_or_default();
        for (path, expected) in &self.outputs {
            let streams = Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-show_entries",
                    "stream=duration",
                    "-of",
                    "csv=p=0",
                ])
                .arg(path)
                .output()
                .map_err(|e| e.to_string())?;
            let durations = String::from_utf8_lossy(&streams.stdout);
            if !streams.status.success()
                || durations.lines().count() != *expected
                || !durations
                    .lines()
                    .all(|s| s.parse::<f64>().is_ok_and(|t| t > 0.0 && t.is_finite()))
            {
                return Err(format!(
                    "未写入有效音视频，请检查设备或延长录制时间。{} {}",
                    path.display(),
                    self.log_tail()
                ));
            }
        }
        Ok(())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/CaptureTests.rs"]
mod tests;
