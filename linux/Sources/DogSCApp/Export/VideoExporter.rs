//! Render DogSC output timelines with the FFmpeg shipped by Ubuntu 20.04.
#[path = "StickerAnimation.rs"]
mod animation;
#[path = "AudioMix.rs"]
mod audio;
#[path = "CameraOverlay.rs"]
mod camera;
#[path = "../MediaEngine/KeyboardHintRasterizer.rs"]
pub(crate) mod keyboard;
#[path = "../MediaEngine/AudioLoudnessAnalyzer.rs"]
pub(crate) mod loudness;
#[path = "PreparedVideoCache.rs"]
pub(crate) mod prepared;
#[path = "ExportSettings.rs"]
mod settings;
pub use settings::VideoSettings;
pub(crate) use settings::{dimensions, requested_dimensions, QUALITIES, RESOLUTIONS};
#[path = "ScreenOpticsRenderer.rs"]
pub(crate) mod optics;
#[path = "ScreenMotion.rs"]
pub(crate) mod screen_motion;
#[path = "SubtitleRenderer.rs"]
pub mod subtitle;
#[path = "VideoOverlay.rs"]
mod video_overlay;
use crate::project::{Project, Segment, Source, Zoom};
use crate::scene;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn even(value: f64) -> u32 {
    2 * (value * 0.5).round().clamp(1.0, f64::from(u32::MAX / 2)) as u32
}

/// FFmpeg 4.2 uses signed buffer lengths. Keep both the final image and any
/// enlarged working frame representable before allocating or spawning tools.
fn valid_image_size(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > i32::MAX as u64 / 4 {
        return Err(format!(
            "画面尺寸 {width}×{height} 超出视频缓冲区上限，请减小输出尺寸或缩放。"
        ));
    }
    Ok(())
}

use crate::motion::framing;

fn tracks<'a>(
    project: &Project,
    segment: &Segment,
    source: &'a Source,
    calibration: loudness::Calibration,
) -> impl Iterator<Item = (&'a Path, f64)> {
    let [embedded, system_volume, mic_volume] = calibration.gains(segment.audio.levels(project));
    [
        (source.has_audio.then_some(source.video.as_path()), embedded),
        (source.system.as_deref(), system_volume),
        (source.mic.as_deref(), mic_volume),
    ]
    .into_iter()
    .filter_map(|(path, volume)| path.map(|path| (path, volume)))
    .filter(|(_, volume)| *volume > 0.0)
}

#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub codec: String,
    pub height: u32,
    pub fps: u32,
    pub crf: u32,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            codec: "h264".into(),
            height: 0,
            fps: 0,
            crf: 19,
        }
    }
}

struct Graph<'a> {
    calibrate: bool,
    canvas_size: (f64, f64),
    project: &'a Project,
    fps: u32,
    width: u32,
    height: u32,
    work: &'a Path,
    layers: &'a Path,
    cancel: &'a AtomicBool,
    optical_progress: Option<&'a dyn Fn(f64)>,
    decorations: HashMap<(usize, i32, i32, u32, u32), usize>,
    cameras: HashMap<PathBuf, (u32, u32)>,
    camera_layers: HashMap<String, usize>,
    ffmpeg: Command,
    entries: Vec<String>,
    streams: HashMap<PathBuf, (usize, f64)>,
    input_count: usize,
    zooms: Vec<Zoom>,
}

// FFmpeg keeps all decoders in a filter graph open until that graph finishes.
// Split a long timeline into bounded groups, retaining a single global clock.
// Each group starts and ends on the same *cumulative* output frame boundary
// used by the filters. Its mux duration must never be inferred from audio.
struct Batch<'a> {
    segments: &'a [Segment],
    start: f64,
    end: f64,
    mux_duration: f64,
}

fn batches<'a>(project: &'a Project, rate: u32, sections: Option<&'a [Segment]>) -> Vec<Batch<'a>> {
    let segments = sections.unwrap_or(&project.segments);
    let mut next_section = rate as f64 * 10.;
    let units = |time: f64| (time * rate as f64).round();
    let total = units(project.duration());
    let mut result = Vec::new();
    let (mut first, mut start, mut end, mut pixels) = (0, 0.0, 0.0, 0u64);
    for (i, s) in segments.iter().enumerate() {
        end += s.length();
        let source = &project.sources[s.source];
        pixels += u64::from(source.width) * u64::from(source.height);
        let boundary =
            sections.is_some() && units(end) >= next_section && total - next_section >= rate as f64;
        if boundary {
            next_section += rate as f64 * 10.;
        }
        if i + 1 == segments.len()
            || ((boundary || i + 1 - first >= 12 || pixels >= 12_000_000)
                && units(end) > units(start)
                && units(end) < total)
        {
            result.push(Batch {
                segments: &segments[first..=i],
                start,
                end,
                mux_duration: (units(end) - units(start)) / rate as f64,
            });
            first = i + 1;
            start = end;
            pixels = 0;
        }
    }
    result
}

fn ffmpeg(background: bool) -> Command {
    let mut cmd = if background {
        // nice execs FFmpeg in place, so cancellation still kills and waits
        // for the encoder directly. Do not trade UI latency for idle work.
        let mut low = Command::new("nice");
        low.args(["-n", "10", "ffmpeg"]);
        low
    } else {
        Command::new("ffmpeg")
    };
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-v",
        "error",
        "-nostats",
        "-xerror",
        "-progress",
        "progress",
        "-filter_complex_threads",
        "4",
    ]);
    cmd
}

impl<'a> Graph<'a> {
    fn new(
        project: &'a Project,
        (width, height): (u32, u32),
        canvas_size: (f64, f64),
        fps: u32,
        work: &'a Path,
        layers: &'a Path,
        cancel: &'a AtomicBool,
    ) -> Self {
        let mut zooms = project.zooms.clone();
        zooms.sort_by(|a, b| a.start.total_cmp(&b.start));
        Self {
            project,
            calibrate: false,
            canvas_size,
            fps,
            width,
            height,
            work,
            layers,
            cancel,
            optical_progress: None,
            decorations: HashMap::new(),
            cameras: HashMap::new(),
            camera_layers: HashMap::new(),
            ffmpeg: ffmpeg(false),
            entries: vec![],
            streams: HashMap::new(),
            input_count: 0,
            zooms,
        }
    }

    // Seek independently per edit, sharing the demuxer for embedded audio.
    // Include the frame containing the cut even in the final fraction of a
    // frame. A later seek can deliver an empty input to FFmpeg 4.2 tpad.
    fn input(&mut self, segment: &Segment, path: &Path) -> Result<(usize, f64), String> {
        if let Some(&stream) = self.streams.get(path) {
            return Ok(stream);
        }
        let source = &self.project.sources[segment.source];
        let start = if path == source.video {
            ((segment.start * source.fps).floor() / source.fps - 0.000001).max(0.0)
        } else {
            segment.start
        };
        let lead = segment.start - start;
        let absolute = path
            .canonicalize()
            .map_err(|e| format!("{} · {e}", path.display()))?;
        self.ffmpeg
            .args([
                "-ss",
                &format!("{start:.8}"),
                "-t",
                &format!("{:.8}", segment.duration + lead),
                "-threads",
                "2",
                "-protocol_whitelist",
                "file",
                "-i",
            ])
            .arg(absolute);
        let stream = (self.input_count, lead);
        self.input_count += 1;
        self.streams.insert(path.to_owned(), stream);
        Ok(stream)
    }

    fn still(&mut self, path: &Path) -> usize {
        self.ffmpeg
            .args([
                "-threads",
                "1",
                "-protocol_whitelist",
                "file",
                "-f",
                "image2",
                "-pattern_type",
                "none",
                "-i",
            ])
            .arg(path);
        let input = self.input_count;
        self.input_count += 1;
        input
    }

    /// A reusable transparent cutout keeps the movie as the main overlay
    /// input, so a still can neither extend nor truncate the timeline.
    fn decoration(
        &mut self,
        project: &Project,
        source: usize,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
    ) -> Result<Option<usize>, String> {
        let scene = &project.scene;
        if !scene.decorated() {
            return Ok(None);
        }
        if let Some(&input) = self.decorations.get(&(source, x, y, w, h)) {
            return Ok(Some(input));
        }
        let name = format!("scene-{source}-{x}-{y}-{w}-{h}.png");
        let path = self.work.join(&name);
        if !path.exists() {
            let (cw, ch) = (self.width as i32, self.height as i32);
            let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, cw, ch)
                .map_err(|e| e.to_string())?;
            let cr = cairo::Context::new(&surface).map_err(|e| e.to_string())?;
            let image = scene
                .background_image
                .as_ref()
                .map(|file| {
                    gdk_pixbuf::Pixbuf::from_file_at_scale(
                        project.root.join(file),
                        cw.max(ch),
                        cw.max(ch),
                        true,
                    )
                    .map_err(|e| format!("读取背景图 · {e}"))
                })
                .transpose()?;
            let canvas = (0., 0., f64::from(cw), f64::from(ch));
            let screen = (f64::from(x), f64::from(y), f64::from(w), f64::from(h));
            scene::paint_background(&cr, project, canvas, screen, image.as_ref());
            scene::clip_screen(&cr, project, canvas, screen);
            cr.set_operator(cairo::Operator::Clear);
            cr.paint().map_err(|e| e.to_string())?;
            let mut file = File::create(path).map_err(|e| e.to_string())?;
            surface
                .write_to_png(&mut file)
                .map_err(|e| format!("写入画布 · {e}"))?;
        }
        let input = self.still(Path::new(&name));
        self.decorations.insert((source, x, y, w, h), input);
        Ok(Some(input))
    }

    /// Apply on the source plane so a zoom or layout change never reveals
    /// the crop beneath a mask. Round outwards in both time and space.
    fn masks(
        &mut self,
        source: &Source,
        first: u64,
        frames: u64,
        chain: &mut String,
    ) -> Result<(), String> {
        let (sw, sh) = (
            source.width.next_multiple_of(2),
            source.height.next_multiple_of(2),
        );
        let mut prepared = false;
        // Match the editor. A later spotlight cannot reveal a masked area.
        let masks = &self.project.masks;
        for m in masks
            .iter()
            .filter(|m| m.spotlight)
            .chain(masks.iter().filter(|m| !m.spotlight))
        {
            let start = (m.start * self.fps as f64).floor() as u64;
            let end = (m.end * self.fps as f64).ceil() as u64;
            if end <= first || start >= first + frames {
                continue;
            }
            let from = start.saturating_sub(first) as f64 - 0.5;
            let to = (end - first) as f64 - 0.5;
            let enable = format!("enable='between(t*{},{from},{to})'", self.fps);
            if !prepared {
                *chain += &format!(
                    ",settb=1/{},setpts=N,pad={sw}:{sh}:0:0,format=yuv420p",
                    self.fps
                );
                prepared = true;
            }
            let bounds = |pos: f64, extent: f64, size: u32| {
                let half = size as f64 * 0.5;
                let a = (pos * half).floor() as u32 * 2;
                let b = ((pos + extent).min(1.0) * half).ceil() as u32 * 2;
                (a, b)
            };
            let (x, right) = bounds(m.x, m.width, source.width);
            let (y, bottom) = bounds(m.y, m.height, source.height);
            if x >= right || y >= bottom {
                return Err("遮挡区域无效，请检查选区".into());
            }
            let (w, h) = (right - x, bottom - y);
            if m.spotlight {
                for (left, top, width, height) in [
                    (0, 0, sw, y),
                    (0, bottom, sw, sh - bottom),
                    (0, y, x, h),
                    (right, y, sw - right, h),
                ] {
                    if width > 0 && height > 0 {
                        *chain += &format!(
                            ",drawbox={left}:{top}:{width}:{height}:black@0.62:t=fill:{enable}"
                        );
                    }
                }
            } else {
                let n = self.entries.len();
                self.entries
                    .push(format!("{chain},split[base{n}][region{n}]"));
                self.entries.push(format!(
                    "[region{n}]crop={w}:{h}:{x}:{y},gblur=sigma=12:steps=2:{enable},\
                     scale={}:{}:flags=area,scale={w}:{h}:flags=bilinear,setsar=1[blur{n}]",
                    (w / 24).clamp(1, 8),
                    (h / 24).clamp(1, 8)
                ));
                *chain = format!("[base{n}][blur{n}]overlay=x={x}:y={y}:{enable}");
            }
        }
        Ok(())
    }

    fn screen_chain(
        &mut self,
        i: usize,
        segment: &Segment,
        first_frame: u64,
        frames: u64,
        (w, h): (u32, u32),
    ) -> Result<String, String> {
        let source = &self.project.sources[segment.source];
        let (input, _) = self.input(segment, &source.video)?;
        let speed = segment.speed;
        let mut chain = format!(
            "[{input}:v:0]setpts=(PTS-STARTPTS)/{speed:.8},fps={}:eof_action=pass,\
             tpad=stop_mode=clone:stop={frames},trim=end_frame={frames}",
            self.fps
        );
        self.masks(source, first_frame, frames, &mut chain)?;
        if crate::cursor::enabled(source, &self.project.cursor) {
            let path = self.layers.join(format!("cursor-{i}.mov"));
            crate::cursor::render(
                source,
                &self.project.cursor,
                &self.project.motion,
                segment,
                self.fps,
                frames,
                &path,
                self.cancel,
            )?;
            let input = self.input_count;
            self.input_count += 1;
            self.ffmpeg
                .args(["-threads", "1", "-protocol_whitelist", "file", "-i"])
                .arg(path.strip_prefix(self.work).map_err(|e| e.to_string())?);
            // Cairo supplies premultiplied RGB. Overlay before transforming
            // the source plane so the pointer follows crop, cuts and zoom.
            self.entries.push(format!(
                "{chain},settb=1/{},setpts=N[basecursor{i}]",
                self.fps
            ));
            chain=format!("[basecursor{i}][{input}:v:0]overlay=x=0:y=0:format=rgb:alpha=premultiplied:repeatlast=1");
        }
        let scene = self.project.segment_scene(segment);
        let zooms = if scene.crop == [0., 0., 1., 1.] {
            std::borrow::Cow::Borrowed(self.zooms.as_slice())
        } else {
            let (sx, sy, sw, sh) = scene.crop_pixels(source);
            chain += &format!(",crop=w={sw}:h={sh}:x={sx}:y={sy}:exact=1");
            let mut shots = self.zooms.clone();
            scene.crop_zooms(source, &mut shots);
            std::borrow::Cow::Owned(shots)
        };
        let zoom = framing(&zooms, first_frame, frames, self.fps, w, h);
        chain += &format!(",{zoom},setsar=1,format=yuv420p");
        Ok(chain)
    }

    fn video(
        &mut self,
        i: usize,
        segment: &Segment,
        first_frame: u64,
        frames: u64,
    ) -> Result<(), String> {
        let styled = self.project.inserted_style(segment);
        let project = styled.as_ref();
        let source = &self.project.sources[segment.source];
        valid_image_size(self.width, self.height)?;
        valid_image_size(source.width, source.height)?;
        let scene = project.segment_scene(segment);
        let (_, screen) = scene::geometry_in_canvas(
            project,
            source,
            &scene,
            self.width as f64,
            self.height as f64,
            self.canvas_size,
        );
        let (w, h) = (even(screen.2), even(screen.3));
        valid_image_size(w, h)?;
        // A translated or scaled screen may extend outside the viewport.
        // Keep the visible part aligned to the 4:2:0 chroma grid. The original
        // full rectangle drives the border and rounded-corner cutout.
        let axis = |origin: f64, length: u32, limit: u32| {
            let pos =
                ((origin * 0.5).round() as i32 * 2).clamp(2 - length as i32, limit as i32 - 2);
            let start = (-pos).max(0) as u32;
            let pad = pos.max(0) as u32;
            (pos, start, pad, (length - start).min(limit - pad))
        };
        let (x, left, px, visible_w) = axis(screen.0, w, self.width);
        let (y, top, py, visible_h) = axis(screen.1, h, self.height);
        let fps = f64::from(self.fps);
        let moving = screen_motion::intersects(
            project,
            first_frame as f64 / fps,
            (first_frame + frames) as f64 / fps,
        );
        let mut chain = if project.scene.has_optics() || moving {
            let plane = moving.then_some((f64::from(x), f64::from(y), f64::from(w), f64::from(h)));
            self.optical_screen(i, segment, first_frame, frames, (w, h), plane)?
        } else {
            self.screen_chain(i, segment, first_frame, frames, (w, h))?
        };
        if !moving {
            if (w, h) != (visible_w, visible_h) {
                chain += &format!(",crop={visible_w}:{visible_h}:{left}:{top}");
            }
            chain += &format!(
                ",pad={}:{}:{px}:{py}:0x{}",
                self.width,
                self.height,
                project.background.trim_start_matches('#')
            );
            if let Some(layer) = self.decoration(project, segment.source, x, y, w, h)? {
                self.entries.push(format!("{chain}[screen{i}]"));
                chain = format!("[screen{i}][{layer}:v:0]overlay=x=0:y=0:repeatlast=1");
            }
        }
        if let Some(path) = source.camera.as_ref().filter(|_| self.project.show_camera) {
            chain = self.camera(i, segment, path, frames, chain)?;
        }
        self.entries.push(format!("{chain}[v{i}]"));
        Ok(())
    }

    fn audio(&mut self, i: usize, segment: &Segment, samples: u64) -> Result<(), String> {
        let source = &self.project.sources[segment.source];
        let mut labels = Vec::new();
        let calibration = if self.calibrate {
            loudness::Calibration::analyze(source, self.cancel)
        } else {
            Default::default()
        };
        for (j, (path, volume)) in tracks(self.project, segment, source, calibration).enumerate() {
            let (input, lead) = self.input(segment, path)?;
            let chain = audio::prepare(input, lead, volume, segment.speed);
            let label = format!("[track{i}_{j}]");
            self.entries.push(format!(
                "{chain}apad=whole_len={samples},atrim=end_sample={samples},asetpts=N/SR/TB{label}"
            ));
            labels.push(label);
        }
        // All tracks now have equal lengths. Undo FFmpeg 4.2 amix's automatic
        // normalization so a quiet microphone doesn't attenuate system audio.
        let mixed = match labels.len() {
            0 => format!(
                "anullsrc=r=48000:cl=stereo,aformat=sample_fmts=fltp,atrim=end_sample={samples}"
            ),
            1 => format!("{}anull", labels[0]),
            n => format!(
                "{}amix=inputs={n}:dropout_transition=0,volume={n}",
                labels.concat()
            ),
        };
        self.entries.push(format!("{mixed}[a{i}]"));
        Ok(())
    }

    // Stickers use final-canvas coordinates. One still image input per asset
    // in this batch, and one overlay per placement, in the authored order.
    fn stickers(&mut self, batch: &Batch<'_>, chain: &mut String) -> Result<(), String> {
        let first = (batch.start * self.fps as f64).round() as u64;
        let last = (batch.end * self.fps as f64).round() as u64;
        let mut inputs = HashMap::new();
        for (i, s) in self.project.stickers.iter().enumerate() {
            // Ignore floating-point residue when a cut lands on a frame.
            let frame = |seconds: f64| (seconds * self.fps as f64 - 1e-8).ceil() as u64;
            let from = frame(s.start);
            let to = frame(s.end);
            if s.opacity == 0.0 || from >= last || to <= first || to <= from {
                continue;
            }
            let path = s.image.canonicalize().map_err(|e| format!("贴图 · {e}"))?;
            if !path.starts_with(&self.project.root) || !path.is_file() {
                return Err("贴图必须是工程内的图片".into());
            }
            let (x, y) = if crate::title::animated(s) {
                let Some(origin) =
                    animation::rasterize(self, i, s, &path, first, from.max(first)..to.min(last))?
                else {
                    continue;
                };
                origin
            } else {
                let input = inputs
                    .entry(path.clone())
                    .or_insert_with(|| self.still(&path));
                let w = even(s.width * self.width as f64);
                let h = even(s.height * self.height as f64);
                self.entries.push(format!(
                    "[{input}:v:0]scale={w}:{h}:flags=lanczos,setsar=1,format=rgba,\
                     colorchannelmixer=aa={:.8}[sticker{i}]",
                    s.opacity
                ));
                (
                    (s.x * self.width as f64).round() as i64,
                    (s.y * self.height as f64).round() as i64,
                )
            };
            let start = from.saturating_sub(first) as f64 - 0.5;
            let end = (to - first) as f64 - 0.5;
            self.entries.push(format!("{chain}[canvas{i}]"));
            *chain = format!(
                "[canvas{i}][sticker{i}]overlay=x={x}:y={y}:enable='between(t*{},{start},{end})'",
                self.fps
            );
        }
        Ok(())
    }

    fn build(&mut self, batch: &Batch<'_>, video: bool, audio: bool) -> Result<String, String> {
        let mut time = batch.start;
        let mut videos = Vec::new();
        let mut audios = Vec::new();
        for (i, segment) in batch.segments.iter().enumerate() {
            self.streams.clear();
            let end = time + segment.length();
            // Round cumulative boundaries, not individual lengths, to avoid drift.
            let first = (time * self.fps as f64).round() as u64;
            let frames = (end * self.fps as f64).round() as u64 - first;
            if video && frames > 0 {
                self.video(i, segment, first, frames)?;
                videos.push(format!("[v{i}]"));
            }
            let samples = (end * 48000.0).round() as u64 - (time * 48000.0).round() as u64;
            if audio && samples > 0 {
                self.audio(i, segment, samples)?;
                audios.push(format!("[a{i}]"));
            }
            time = end;
        }
        if video {
            if videos.is_empty() {
                return Err("时间线不足一帧，请增加片段长度或提高帧率。".into());
            }
            let mut chain = format!(
                "{}concat=n={}:v=1:a=0,settb=1/{},setpts=N",
                videos.concat(),
                videos.len(),
                self.fps
            );
            self.video_overlays(batch, &mut chain)?;
            self.stickers(batch, &mut chain)?;
            keyboard::render(self, batch, &mut chain)?;
            if !self.project.cues.is_empty() {
                subtitle::render(self, batch, &mut chain)?;
            }
            self.entries.push(format!("{chain}[video]"));
        }
        if audio {
            if audios.is_empty() {
                return Err("音频片段过短。".into());
            }
            self.entries.push(format!(
                "{}concat=n={}:v=0:a=1,asetpts=N/SR/TB[audio]",
                audios.concat(),
                audios.len()
            ));
        }
        Ok(self.entries.join(";\n"))
    }
}

fn encode(
    command: &mut Command,
    work: &Path,
    duration: f64,
    progress: &impl Fn(f64),
    cancel: &AtomicBool,
    cache: Option<&prepared::Vault>,
) -> Result<(), String> {
    let errors = work.join("errors");
    let status = File::options()
        .create(true)
        .truncate(true)
        .write(true)
        .read(true)
        .open(work.join("progress"))
        .map_err(|e| e.to_string())?;
    let mut status = BufReader::new(status);
    let mut child = command
        .current_dir(work)
        .stdin(Stdio::null())
        .stderr(File::create(&errors).map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| format!("无法启动 FFmpeg · {e}"))?;
    let mut line = String::new();
    let mut checked = std::time::Instant::now();
    loop {
        if let Some(cache) = cache.filter(|_| checked.elapsed() >= Duration::from_secs(1)) {
            checked = std::time::Instant::now();
            if !cache.available(0) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("磁盘空间不足，后台预渲染已暂停".into());
            }
        }
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("已取消导出。".into());
        }
        match child.try_wait() {
            Ok(Some(exit)) if exit.success() => return Ok(()),
            Ok(Some(exit)) => {
                let log = fs::read(errors).unwrap_or_default();
                let detail = String::from_utf8_lossy(&log[log.len().saturating_sub(1600)..]);
                return Err(format!("FFmpeg 导出失败（{exit}）\n{}", detail.trim()));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
            Ok(None) => {}
        }
        while status.read_line(&mut line).unwrap_or(0) > 0 {
            if let Some(us) = line
                .strip_prefix("out_time_us=")
                .and_then(|s| s.trim().parse::<u64>().ok())
            {
                progress((us as f64 / 1e6 / duration).min(0.999));
            }
            line.clear();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Render MP4 or audio-only M4A. No partially encoded file is published.
pub fn export(
    project: &Project,
    output: &Path,
    options: &ExportOptions,
    progress: impl Fn(f64),
    cancel: &AtomicBool,
) -> Result<(), String> {
    render(project, output, options, &progress, cancel, Mode::Command)
}

/// Editor presets use the project's canvas ratio. Preserve the CLI's
/// independent, explicit --height contract, including arbitrary heights.
pub(crate) fn export_editor(
    project: &Project,
    output: &Path,
    options: &ExportOptions,
    progress: impl Fn(f64),
    cancel: &AtomicBool,
) -> Result<(), String> {
    render(project, output, options, &progress, cancel, Mode::Editor)
}

enum Mode<'a> {
    Command,
    Editor,
    Prepared(&'a prepared::Pass<'a>),
    Soundtrack,
}

fn render(
    project: &Project,
    output: &Path,
    options: &ExportOptions,
    progress: &dyn Fn(f64),
    cancel: &AtomicBool,
    mode: Mode<'_>,
) -> Result<(), String> {
    let editor_preset = !matches!(mode, Mode::Command);
    let pass = if let Mode::Prepared(pass) = mode {
        Some(pass)
    } else {
        None
    };
    let background = pass.is_some_and(prepared::Pass::background);
    project.validate()?;
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消导出。".into());
    }
    if !background && output.symlink_metadata().is_ok() {
        return Err(format!("文件已存在，无法覆盖 {}", output.display()));
    }
    if options.fps > 120
        || options.crf > 51
        || (options.height != 0 && !(16..=8192).contains(&options.height))
    {
        return Err("请检查分辨率、帧率和质量设置。".into());
    }
    let encoder = match options.codec.as_str() {
        "h264" => Some("libx264"),
        "hevc" => Some("libx265"),
        "aac" => None,
        _ => return Err("不支持的编码格式。".into()),
    };
    let canvas_size = if editor_preset {
        scene::canvas_size(project)
    } else {
        scene::cli_canvas_size(project)
    };
    let output_size = if editor_preset {
        dimensions(project, options)
    } else {
        let (width, height) = canvas_size;
        let ratio = if options.height == 0 {
            1.
        } else {
            options.height as f64 / height
        };
        (even(width * ratio), even(height * ratio))
    };
    let effects = if pass.is_none() {
        crate::interaction::layer(project)?
    } else {
        None
    };
    let effects_path = effects.as_ref().map(|layer| layer.path());
    let mix_clips = pass.is_none()
        && (effects.is_some() || project.audio_clips.iter().any(|clip| clip.volume > 0.0));
    let audio = mix_clips
        || pass.is_none()
            && project.segments.iter().any(|s| {
                tracks(project, s, &project.sources[s.source], Default::default())
                    .next()
                    .is_some()
            });
    let calibrate = editor_preset && audio && loudness::enabled();
    if encoder.is_none() && !audio {
        if matches!(mode, Mode::Soundtrack) {
            return Ok(());
        }
        return Err("当前时间线没有可导出的声音。".into());
    }
    let fps = if options.fps == 0 {
        project.sources[0].fps.round().clamp(1.0, 120.0) as u32
    } else {
        options.fps
    };
    let slices = pass.map(|_| prepared::sections(project, fps));
    let groups = batches(
        project,
        if encoder.is_some() { fps } else { 48000 },
        slices.as_deref(),
    );
    let mut fingerprint = pass
        .and_then(|v| v.vault)
        .and_then(|_| prepared::Fingerprint::new(project, options, fps));
    let joining = pass.is_some() || groups.len() > 1;
    let duration = project.duration();

    // Keep file paths and captions out of the filter language. A script also
    // avoids exceeding the argument length limit on long zoom sequences.
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let workspace = tempfile::Builder::new()
        .prefix(".dogsc-")
        .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .tempdir_in(parent)
        .map_err(|e| format!("无法写入 {} · {e}", parent.display()))?;
    let work = workspace.path();
    let target = if encoder.is_some() {
        "output.mp4"
    } else {
        "output.m4a"
    };
    let mut list = String::from("ffconcat version 1.0\n");
    let render_share = if background {
        1.
    } else if pass.is_some() {
        0.9
    } else if joining {
        0.96
    } else {
        1.
    };
    let aac = ["-c:a", "aac", "-b:a", "192k"];
    for (i, batch) in groups.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消导出。".into());
        }
        let part = format!("part{i}.mov");
        if joining {
            list += &format!("file {part}\nduration {:.9}\n", batch.mux_duration);
        }
        let path = work.join(&part);
        let key = fingerprint.as_mut().and_then(|v| v.key(project, batch));
        if let Some(pass) = pass {
            if pass.reuse(key.as_deref(), batch, &path, cancel)? {
                progress(render_share * batch.end / duration);
                continue;
            }
        }
        let layers = tempfile::Builder::new()
            .prefix("layers-")
            .tempdir_in(work)
            .map_err(|e| e.to_string())?;
        let mut graph = Graph::new(
            project,
            output_size,
            canvas_size,
            fps,
            work,
            layers.path(),
            cancel,
        );
        if background {
            graph.ffmpeg = ffmpeg(true);
        }
        graph.calibrate = calibrate;
        let length = batch.end - batch.start;
        let lens_share = if encoder.is_some()
            && (project.scene.has_optics()
                || screen_motion::intersects(project, batch.start, batch.end))
        {
            0.75
        } else {
            0.
        };
        let report =
            |fraction: f64| progress(render_share * (batch.start + fraction * length) / duration);
        let lens_report =
            |at: f64| report(lens_share * ((at - batch.start) / length).clamp(0., 1.));
        if lens_share > 0. {
            graph.optical_progress = Some(&lens_report);
        }
        let mut filters = graph.build(batch, encoder.is_some(), audio)?;
        if !joining && mix_clips {
            audio::mix(
                project,
                effects_path,
                &mut graph.ffmpeg,
                graph.input_count,
                &mut filters,
            )?;
        }
        fs::write(work.join("filters"), filters).map_err(|e| e.to_string())?;
        let command = &mut graph.ffmpeg;
        command.args(["-filter_complex_script", "filters"]);
        if let Some(codec) = encoder {
            command.args([
                "-map",
                "[video]",
                "-r",
                &fps.to_string(),
                "-c:v",
                codec,
                "-pix_fmt",
                "yuv420p",
                "-preset",
                "veryfast",
                "-crf",
                &options.crf.to_string(),
            ]);
            if joining {
                // No reordered DTS across independently encoded GOP boundaries.
                command.args(["-bf", "0"]);
            }
            if codec == "libx265" {
                command.args(["-tag:v", "hvc1", "-x265-params", "log-level=error"]);
            }
        }
        if audio {
            command.args([
                "-map",
                if !joining && mix_clips {
                    "[mixed]"
                } else {
                    "[audio]"
                },
            ]);
            // Keep audio lossless until the final mux. Encoding AAC per group
            // would introduce priming samples and audible gaps at every join.
            command.args(if joining {
                ["-c:a", "alac", "-sample_fmt", "s16p"]
            } else {
                aac
            });
        }
        command.args(["-map_metadata", "-1", "-map_chapters", "-1"]);
        if joining {
            command.arg(part);
        } else {
            command.args(["-movflags", "+faststart", target]);
        }
        encode(
            command,
            work,
            length,
            &|f| report(lens_share + f * (1. - lens_share)),
            cancel,
            pass.filter(|job| job.background())
                .and_then(|job| job.vault),
        )?;
        if let Some(pass) = pass {
            // Do not publish a part if its source was replaced during encoding.
            let current = fingerprint.as_mut().and_then(|v| v.key(project, batch));
            pass.save(
                key.as_deref().filter(|_| key == current),
                batch,
                &path,
                cancel,
            )?;
        }
        if joining {
            report(1.0);
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消导出。".into());
    }
    if background {
        return Ok(());
    }
    if joining {
        // The video cache is independent of mic levels, music and effects.
        // Generate one current AAC stream on the original, unsplit timeline.
        let soundtrack = work.join("soundtrack.m4a");
        let mut final_share = render_share;
        if pass.is_some() {
            final_share = 0.97;
            render(
                project,
                &soundtrack,
                &ExportOptions {
                    codec: "aac".into(),
                    ..options.clone()
                },
                &|p| progress(render_share + (final_share - render_share) * p),
                cancel,
                Mode::Soundtrack,
            )?;
        }
        fs::write(work.join("parts.ffconcat"), list).map_err(|e| e.to_string())?;
        let mut mux = ffmpeg(false);
        mux.args(["-f", "concat", "-safe", "1", "-i", "parts.ffconcat"]);
        if soundtrack.is_file() {
            mux.args(["-i", "soundtrack.m4a"]);
        }
        if mix_clips {
            let mut filters = String::from("[0:a:0]asetpts=N/SR/TB[audio]");
            audio::mix(project, effects_path, &mut mux, 1, &mut filters)?;
            fs::write(work.join("mix"), filters).map_err(|e| e.to_string())?;
            mux.args(["-filter_complex_script", "mix"]);
        }
        if encoder.is_some() {
            mux.args(["-map", "0:v:0", "-c:v", "copy"]);
            if options.codec == "hevc" {
                mux.args(["-tag:v", "hvc1"]);
            }
        }
        if soundtrack.is_file() {
            mux.args(["-map", "1:a:0", "-c:a", "copy"]);
        } else if mix_clips {
            mux.args(["-map", "[mixed]"]).args(aac);
        } else if audio {
            mux.args(["-map", "0:a:0", "-af", "asetpts=N/SR/TB"])
                .args(aac);
        }
        mux.args(["-movflags", "+faststart", target]);
        encode(
            &mut mux,
            work,
            duration,
            &|p| progress(final_share + (1.0 - final_share) * p),
            cancel,
            None,
        )?;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("已取消导出。".into());
    }
    // Atomic publication on the destination filesystem, even if another
    // job created the same filename while we were encoding.
    tempfile::TempPath::try_from_path(work.join(target))
        .map_err(|e| e.to_string())?
        .persist_noclobber(output)
        .map_err(|e| format!("无法保存 {} · {e}", output.display()))?;
    progress(1.0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{probe, Cue};
    use std::cell::Cell;

    // All fixtures are generated by FFmpeg, without a display or real devices.
    fn media(root: &Path, name: &str, inputs: &[&str]) -> PathBuf {
        let path = root.join(name);
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-nostdin", "-v", "error"]);
        for input in inputs {
            cmd.args(["-f", "lavfi", "-i", input]);
        }
        assert!(cmd.arg(&path).status().unwrap().success());
        path
    }

    fn decode(path: &Path, args: &[&str]) -> Vec<u8> {
        let output = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(args)
            .arg("-")
            .output()
            .unwrap();
        assert!(output.status.success());
        output.stdout
    }

    #[test]
    fn render_edits_with_zoom_captions_pip_and_silence() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(
            root,
            "src 空格 ',[x]:.mov",
            &[
                "color=c=blue:s=320x180:r=20:d=2,drawbox=20:60:40:60:red:t=fill",
                "sine=frequency=440:duration=2",
            ],
        );
        let camera = media(root, "camera.mov", &["color=c=lime:s=144x112:r=25:d=2"]);
        let mut project = Project::new(root.to_owned(), probe(&input).unwrap());
        project.sources.push(probe(&camera).unwrap());
        project.sources[0].camera = Some(camera);
        project.segments = vec![
            Segment {
                keyboard: Default::default(),
                crop: None,
                audio: Default::default(),
                source: 0,
                start: 0.2,
                duration: 1.0,
                speed: 1.0,
            },
            Segment {
                keyboard: Default::default(),
                crop: None,
                audio: Default::default(),
                source: 1,
                start: 0.2,
                duration: 0.4,
                speed: 1.0,
            },
            Segment {
                keyboard: Default::default(),
                crop: None,
                audio: Default::default(),
                source: 0,
                start: 1.2,
                duration: 0.8,
                speed: 2.0,
            },
        ];
        project.padding = 10;
        project.background = "#ffffff".into();
        project.zooms.push(Zoom {
            start: 0.1,
            end: 1.0,
            x: 0.1,
            y: 0.5,
            scale: 2.0,
            automatic: true,
        });
        project.cues.push(Cue {
            start: 0.15,
            end: 0.9,
            text: "DogSC 中文".into(),
        });
        let output = root.join("final.mp4");
        let progress = Cell::new(0.0);
        export(
            &project,
            &output,
            &ExportOptions::default(),
            |p| progress.set(p),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(progress.get(), 1.0);
        let info = probe(&output).unwrap();
        assert!(info.has_audio);
        assert_eq!((info.width, info.height), (340, 200));
        assert!((info.duration - project.duration()).abs() < 0.001);
        let video = decode(&output, &["-pix_fmt", "rgb24", "-f", "rawvideo"]);
        let pixel = |frame: usize, x: usize, y: usize| {
            let at: usize = ((frame * 200 + y) * 340 + x) * 3;
            &video[at..at + 3]
        };
        // A 40 px red strip off-centre expands to 80 px during the zoom.
        let reds = |frame| {
            (0..340)
                .filter(|&x| pixel(frame, x, 100)[0] > 180 && pixel(frame, x, 100)[1] < 100)
                .count()
        };
        assert!((38..=42).contains(&reds(0)));
        assert!((78..=82).contains(&reds(11)));
        assert!(pixel(11, 2, 2).iter().all(|v| *v > 210)); // border
        assert!(pixel(11, 290, 40)[1] > 200); // upper-right camera
        assert!(pixel(23, 170, 100)[1] > 200); // second main source
        assert!(pixel(33, 170, 100)[2] > 200);
        assert!((155..190).any(|y| (90..250).any(|x| pixel(11, x, y).iter().all(|v| *v > 180)))); // burned-in SRT
        let audio = decode(&output, &["-ac", "1", "-ar", "8000", "-f", "s16le"]);
        let loud = |ms: usize| {
            audio[ms * 16..(ms + 100) * 16]
                .as_chunks::<2>()
                .0
                .iter()
                .any(|v| i16::from_le_bytes(*v).unsigned_abs() > 300)
        };
        assert!(loud(200) && !loud(1150) && loud(1500));
    }

    #[test]
    fn oversized_canvas_and_mid_lens_cancellation_never_publish_or_leak_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(root, "source.mov", &["color=c=blue:s=240x160:r=20:d=1"]);
        let mut project = Project::new(root.into(), probe(&input).unwrap());
        project.scene.aspect = "10:1".into();
        let cancel = AtomicBool::new(false);
        let output = root.join("never.mp4");
        let options = ExportOptions {
            height: 8192,
            ..Default::default()
        };
        let err = export(&project, &output, &options, |_| {}, &cancel).unwrap_err();
        assert!(err.contains("缓冲区"));
        assert!(!output.exists());
        project.scene.aspect = "original".into();
        project.scene.texture = "prism".into();
        let err = export(
            &project,
            &output,
            &ExportOptions::default(),
            |progress| {
                if progress > 0. {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
            &cancel,
        )
        .unwrap_err();
        assert!(err.contains("取消"));
        assert!(!output.exists());
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    }

    #[test]
    fn timed_perspective_composites_over_wallpaper_and_returns_to_rest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(root, "green.mov", &["color=c=lime:s=240x160:r=20:d=2"]);
        let mut p = Project::new(root.into(), probe(&input).unwrap());
        p.padding = 20;
        p.background = "#000000".into();
        p.split(0.3).unwrap();
        p.screen_motions.push(scene::ScreenMotion {
            start: 0.45,
            end: 1.2,
            lead_in: 0.3,
            return_duration: 0.4,
            rotation_x: 18.,
            rotation_y: 49.,
            rotation_z: 6.,
            scale: 0.6,
            x: 0.65,
            ..Default::default()
        });
        let output = root.join("tilt.mp4");
        export(
            &p,
            &output,
            &ExportOptions::default(),
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let frames = decode(&output, &["-pix_fmt", "rgb24", "-f", "rawvideo"]);
        assert_eq!(frames.len(), 280 * 200 * 40 * 3);
        let green = |f: usize, x: usize, y: usize| frames[((f * 200 + y) * 280 + x) * 3 + 1];
        for f in [0, 7, 35, 39] {
            assert!(green(f, 36, 70) > 190 && green(f, 8, 8) < 40);
        }
        for f in [16, 23] {
            assert!(green(f, 36, 70) < 40 && green(f, 182, 100) > 190);
            let canvas = (0., 0., 280., 200.);
            let rect = (20., 20., 240., 160.);
            for (x, y) in [(50., 50.), (232., 154.)] {
                let (u, v) = scene::project(&p, f as f64 / 20., canvas, rect, x, y);
                assert!(green(f, u as usize, v as usize) > 190);
            }
        }
    }

    #[test]
    fn optical_screen_preserves_canvas_audio_and_frame_clock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(
            root,
            "lens.mov",
            &["color=c=white:s=240x160:r=20:d=1", "sine=f=440:d=1"],
        );
        let mut p = Project::new(root.into(), probe(&input).unwrap());
        p.padding = 20;
        p.background = "#FFFFFF".into();
        p.split(0.5).unwrap();
        p.scene.vignette_enabled = true;
        p.scene.vignette_strength = 1.;
        p.scene.diagonal_focus = true;
        p.scene.texture = "film".into();
        let output = root.join("lens.mp4");
        export(
            &p,
            &output,
            &ExportOptions::default(),
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let info = probe(&output).unwrap();
        assert!(info.has_audio);
        assert!((info.duration - 1.).abs() < 0.01);
        let frames = decode(&output, &["-pix_fmt", "gray", "-f", "rawvideo"]);
        assert_eq!(frames.len(), 280 * 200 * 20);
        for f in [0, 9, 10, 19] {
            let at = |x: usize, y: usize| frames[(f * 200 + y) * 280 + x];
            assert!(at(4, 4) > 225);
            assert!(at(23, 23) < 60);
            assert!(at(140, 100) > 200);
        }
    }

    #[test]
    fn camera_aperture_mirroring_and_content_zoom_match_across_cuts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(root, "red.mov", &["color=c=red:s=640x360:r=20:d=1"]);
        let camera = media(
            root,
            "split.mov",
            &["color=c=lime:s=240x120:r=25:d=1,drawbox=120:0:120:120:blue:t=fill"],
        );
        let mut p = Project::new(root.into(), probe(&input).unwrap());
        p.sources[0].camera = Some(camera);
        p.split(0.5).unwrap();
        p.scene = scene::Scene {
            camera_shape: "circle".into(),
            camera_border: 18.,
            camera_shadow: 0.5,
            camera_mirrored: true,
            camera_width: 0.375,
            camera_x: 0.5,
            camera_y: 0.5,
            ..Default::default()
        };
        for fullscreen in [false, true] {
            if fullscreen {
                p.scene.camera_fullscreen = true;
                p.scene.camera_content_x = 0.;
                p.scene.camera_content_scale = 2.;
            }
            let output = root.join(format!("camera-{fullscreen}.mp4"));
            export(
                &p,
                &output,
                &ExportOptions::default(),
                |_| {},
                &AtomicBool::new(false),
            )
            .unwrap();
            let rgb = decode(&output, &["-pix_fmt", "rgb24", "-f", "rawvideo"]);
            assert_eq!(rgb.len(), 640 * 360 * 20 * 3);
            for frame in [0, 9, 10, 19] {
                let pixel = |x: usize, y: usize| {
                    let k = ((frame * 360 + y) * 640 + x) * 3;
                    &rgb[k..k + 3]
                };
                if fullscreen {
                    assert!(pixel(20, 20)[2] > 205 && pixel(615, 300)[2] > 205);
                } else {
                    assert!(pixel(208, 68)[0] > 200);
                    assert!(pixel(196, 180).iter().all(|v| *v > 190));
                    assert!(pixel(264, 180)[2] > 205);
                    assert!(pixel(376, 180)[1] > 205);
                }
            }
        }
    }

    #[test]
    fn square_wallpaper_rounded_border_shadow_and_movable_camera_survive_cuts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let source = media(root, "screen.mov", &["color=c=blue:s=320x180:r=20:d=1"]);
        let camera = media(root, "cam.mov", &["color=c=lime:s=120x60:r=20:d=1"]);
        let wallpaper =
            gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 320, 180).unwrap();
        wallpaper.fill(0xffffffff);
        wallpaper
            .savev(root.join("画布 [1] %.png"), "png", &[])
            .unwrap();
        let mut project = Project::new(root.into(), probe(&source).unwrap());
        project.sources[0].camera = Some(camera);
        project.segments[0].duration = 0.5;
        project.segments.push(project.segments[0].clone());
        project.padding = 30;
        project.scene = scene::Scene {
            aspect: "1:1".into(),
            corner_radius: 30.,
            border: 6.,
            border_color: "#ff0000".into(),
            shadow: 1.,
            background_image: Some("画布 [1] %.png".into()),
            camera_x: 0.,
            camera_y: 1.,
            camera_width: 0.25,
            ..Default::default()
        };
        let output = root.join("square.mp4");
        export(
            &project,
            &output,
            &ExportOptions::default(),
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let info = probe(&output).unwrap();
        assert_eq!((info.width, info.height), (240, 240));
        let rgb = decode(&output, &["-pix_fmt", "rgb24", "-f", "rawvideo"]);
        assert_eq!(rgb.len(), 240 * 240 * 3 * 20);
        for frame in [0, 9, 10, 19] {
            let pixel = |x: usize, y: usize| {
                let at = ((frame * 240 + y) * 240 + x) * 3;
                &rgb[at..at + 3]
            };
            assert!(pixel(120, 120)[2] > 220); // source
            assert!(pixel(226, 226).iter().all(|v| *v > 230)); // wallpaper
            assert!(pixel(26, 120)[0] > 220 && pixel(26, 120)[1] < 60); // red outline
            assert!(pixel(31, 69)[0] > 80 && pixel(31, 69)[1] > 80); // rounded cutout
            assert!(pixel(120, 180)[0] < 180); // shadow below the border
            assert!(pixel(50, 220)[1] > 220 && pixel(50, 220)[0] < 60); // lower left PiP
            assert!(pixel(66, 220)[0] > 230); // 25% wide
        }
    }

    #[test]
    fn imported_audio_mixes_on_a_silent_timeline_with_fades_across_batches() {
        use crate::project::AudioClip;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let video = media(root, "silent.mov", &["color=s=160x96:r=20:d=3"]);
        let a = media(root, "tone.wav", &["sine=f=440:r=48000:d=4,adelay=300"]);
        let b = media(root, "tone2.m4a", &["sine=f=660:d=2"]);
        let mut p = Project::new(root.into(), probe(&video).unwrap());
        let voice = AudioClip {
            path: b,
            start: 1.5,
            end: 2.25,
            source_start: 0.2,
            speed: 0.5,
            volume: 0.5,
            fade_in: 0.,
            fade_out: 0.,
            kind: "voiceover".into(),
        };
        p.audio_clips = vec![
            voice.clone(),
            AudioClip {
                path: a,
                start: 0.25,
                end: 2.65,
                source_start: 0.30,
                speed: 1.25,
                volume: 1.,
                fade_in: 0.4,
                fade_out: 0.4,
                kind: "music".into(),
            },
            AudioClip {
                start: 2.4,
                end: 2.6,
                speed: 1.,
                kind: "effect".into(),
                ..voice
            },
        ];
        for (codec, file) in [("h264", "video.mp4"), ("aac", "audio.m4a")] {
            if codec == "aac" {
                p.segments = vec![
                    Segment {
                        keyboard: Default::default(),
                        crop: None,
                        audio: Default::default(),
                        source: 0,
                        start: 0.,
                        duration: 0.2,
                        speed: 1.
                    };
                    15
                ];
            }
            let out = root.join(file);
            let opts = ExportOptions {
                codec: codec.into(),
                ..Default::default()
            };
            export(&p, &out, &opts, |_| {}, &AtomicBool::new(false)).unwrap();
            let pcm = decode(&out, &["-ac", "1", "-ar", "8000", "-f", "s16le"]);
            let level = |ms: usize, hz: f64| {
                let (mut x, mut y) = (0.0, 0.0);
                for (i, sample) in pcm[ms * 16..(ms + 100) * 16]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .enumerate()
                {
                    let value = i16::from_le_bytes(*sample) as f64;
                    let phase = std::f64::consts::TAU * hz * i as f64 / 8000.0;
                    x += phase.cos() * value;
                    y += phase.sin() * value;
                }
                x.hypot(y) / 400.0
            };
            let base = level(800, 440.0);
            assert!(base > 1000.);
            assert!(level(0, 440.) < 100. && level(2800, 440.) < 100.);
            assert!((0.08..0.4).contains(&(level(275, 440.) / base)));
            assert!((0.12..0.55).contains(&(level(2475, 440.) / base)));
            assert!(level(1400, 660.) < 100.);
            assert!((0.35..0.67).contains(&(level(1600, 660.) / base)));
            assert!(level(2450, 660.) > 500.);
        }
    }

    #[test]
    fn animated_subtitle_paints_typed_unicode_and_fades_out_without_touching_srt() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(root, "black.mov", &["color=c=black:s=480x270:r=20:d=2"]);
        let mut p = Project::new(root.into(), probe(&input).unwrap());
        p.cues.push(Cue {
            start: 0.2,
            end: 1.8,
            text: "一二三四五六七八九十\nSecondary".into(),
        });
        p.subtitle.font_family = "Noto Sans CJK SC".into();
        p.subtitle.entrance = "typewriter".into();
        p.subtitle.show_secondary = false;
        p.subtitle.font_scale = 0.10;
        p.subtitle.background_opacity = 0.;
        let out = root.join("typing.mp4");
        export(
            &p,
            &out,
            &ExportOptions::default(),
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let frames = decode(&out, &["-pix_fmt", "gray", "-f", "rawvideo"]);
        let ink = |frame: usize| {
            frames[frame * 480 * 270..(frame + 1) * 480 * 270]
                .iter()
                .filter(|v| **v > 90)
                .count()
        };
        assert_eq!(ink(4), 0);
        assert!(ink(8) > 40 && ink(8) < ink(16));
        assert!(ink(16) > 350 && ink(35) < ink(16) / 4);
        assert_eq!(ink(36), 0);
        assert!(p.srt().contains("一二三四五六七八九十\nSecondary"));
    }

    #[test]
    fn burn_in_uses_the_chosen_color_margin_and_secondary_visibility() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let video = media(root, "white.mp4", &["color=c=white:s=480x270:r=10:d=1"]);
        let mut p = Project::new(root.into(), probe(&video).unwrap());
        p.cues.push(Cue {
            start: 0.,
            end: 1.,
            text: "DogSC\nSubtitle".into(),
        });
        p.subtitle.font_scale = 0.08;
        p.subtitle.color = "#ff0000".into();
        p.subtitle.bottom_margin = 0.2;
        let render = |p: &Project, name: &str| {
            let out = root.join(name);
            export(
                p,
                &out,
                &ExportOptions::default(),
                |_| {},
                &AtomicBool::new(false),
            )
            .unwrap();
            let frame = decode(
                &out,
                &["-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo"],
            );
            let mut rows = vec![];
            let mut dark = 0;
            for (y, row) in frame.chunks(480 * 3).enumerate() {
                let mut red = 0;
                for &[r, g, b] in row.as_chunks::<3>().0 {
                    if r > 160 && g < 80 && b < 80 {
                        red += 1;
                    }
                    if r < 40 && g < 40 && b < 40 {
                        dark += 1;
                    }
                }
                if red > 1 {
                    rows.push(y);
                }
            }
            (rows, dark)
        };
        let (full, dark) = render(&p, "full.mp4");
        assert!(dark > 300 && full.len() > 14);
        assert!(full.last().is_some_and(|y| *y <= 218));
        p.subtitle.show_secondary = false;
        p.subtitle.background_opacity = 0.0;
        p.subtitle.bold = false;
        p.subtitle.bottom_margin = 0.05;
        let (single, dark) = render(&p, "single.mp4");
        assert!(dark < 100 && single.len() < full.len());
        assert!(single.first().is_some_and(|y| *y > 218));
        assert!(p.srt().contains("Subtitle"));
    }

    #[test]
    fn animated_sticker_matches_editor_pose_across_batches_and_holds() {
        use crate::project::Sticker;
        use crate::title::{Curve, Preset, StickerMotion};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(root, "black.mov", &["color=s=160x100:r=20:d=2"]);
        let image = media(
            root,
            "alpha.png",
            &["color=c=red@0.5:s=32x16:r=1:d=1,format=rgba"],
        );
        let mut p = Project::new(root.into(), probe(&input).unwrap());
        p.segments = vec![
            Segment {
                keyboard: Default::default(),
                crop: None,
                audio: Default::default(),
                source: 0,
                start: 0.,
                duration: 0.1,
                speed: 1.
            };
            24
        ];
        let sticker = Sticker {
            html: None,
            title: None,
            start: 0.2,
            end: 2.2,
            x: 0.25,
            y: 0.25,
            width: 0.5,
            height: 0.5,
            opacity: 0.8,
            image,
            motion: StickerMotion {
                animation: Preset::Pop,
                exit_animation: Some(Preset::SlideRight),
                animation_curve: Curve::Smooth,
                enter_duration: 0.5,
                exit_duration: 0.5,
            },
        };
        p.stickers.push(sticker.clone());
        let output = root.join("animated.mp4");
        export(
            &p,
            &output,
            &ExportOptions::default(),
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let rgb = decode(&output, &["-pix_fmt", "rgb24", "-f", "rawvideo"]);
        assert_eq!(rgb.len(), 48 * 160 * 100 * 3);
        for n in 0..48 {
            let pose = crate::title::pose(&sticker, n as f64 / 20.);
            for x in [20, 44, 80, 114, 140] {
                let left = pose.x * 160.;
                let right = left + pose.width * 160.;
                if (x as f64 - left).abs() < 3. || (x as f64 - right).abs() < 3. {
                    continue;
                }
                let expected = if (left..right).contains(&(x as f64)) {
                    (pose.opacity * 127.).round() as u8
                } else {
                    0
                };
                let red = rgb[((n * 100 + 50) * 160 + x) * 3];
                assert!(
                    red.abs_diff(expected) < 18,
                    "frame {n}, x={x}: expected {expected}, got {red}"
                );
            }
        }
    }

    #[test]
    fn timed_stickers_stack_with_png_alpha_across_batches() {
        use crate::project::Sticker;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(root, "black.mov", &["color=s=160x100:r=20:d=2"]);
        let red = media(root, "red.jpg", &["color=c=red:s=32x16:r=1:d=1"]);
        let png = media(
            root,
            "blue.png",
            &["color=c=blue@0.5:s=16x32:r=1:d=1,format=rgba"],
        );
        let blue = root.join("蓝%色.png");
        fs::rename(png, &blue).unwrap();
        let mut p = Project::new(root.into(), probe(&input).unwrap());
        p.segments = vec![
            Segment {
                keyboard: Default::default(),
                crop: None,
                audio: Default::default(),
                source: 0,
                start: 0.,
                duration: 0.1,
                speed: 1.0
            };
            15
        ];
        let base = Sticker {
            html: None,
            title: None,
            motion: Default::default(),
            start: 0.2,
            end: 1.4,
            x: 0.25,
            y: 0.25,
            width: 0.5,
            height: 0.5,
            opacity: 1.0,
            image: red,
        };
        p.stickers = vec![
            base.clone(),
            Sticker {
                start: 0.5,
                end: 1.3,
                image: blue,
                opacity: 0.5,
                ..base.clone()
            },
            Sticker {
                start: 0.9,
                end: 1.3,
                x: 0.5,
                y: 0.4,
                width: 0.1,
                height: 0.2,
                ..base
            },
        ];
        let out = root.join("layers.mp4");
        export(
            &p,
            &out,
            &ExportOptions::default(),
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let rgb = decode(&out, &["-pix_fmt", "rgb24", "-f", "rawvideo"]);
        let pixel = |frame: usize, x: usize| {
            let start = ((frame * 100 + 50) * 160 + x) * 3;
            &rgb[start..start + 3]
        };
        for frame in 0..30 {
            assert!(pixel(frame, 10).iter().all(|v| *v < 25));
            match frame {
                10..26 => {
                    // The second sticker is 50% blue at 50% opacity on red.
                    let rgb = pixel(frame, 60);
                    assert!(
                        (160..220).contains(&rgb[0]) && (35..95).contains(&rgb[2]),
                        "unexpected blend at {frame} · {rgb:?}"
                    );
                }
                4..10 | 26..28 => assert!(pixel(frame, 60)[0] > 220),
                _ => assert!(pixel(frame, 60).iter().all(|v| *v < 25)),
            }
        }
        assert!(pixel(25, 88)[0] > 220); // third sticker, reusing the first source
    }

    #[test]
    fn hundred_cuts_keep_the_output_clock_across_batch_boundaries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(
            root,
            "source.mov",
            &["color=s=160x96:r=30:d=1", "sine=frequency=440:duration=1"],
        );
        let mut p = Project::new(root.to_owned(), probe(&input).unwrap());
        p.segments.clear();
        let mut time = 0.0;
        for i in 0..100 {
            let s = Segment {
                keyboard: Default::default(),
                crop: None,
                audio: Default::default(),
                source: 0,
                start: (i % 5) as f64 * 0.05,
                duration: 0.109 + (i % 4) as f64 * 0.0172,
                speed: [1.0, 1.25, 2.0][i % 3],
            };
            let end = time + s.length();
            p.zooms.push(Zoom {
                start: time,
                end,
                x: 0.6,
                y: 0.5,
                scale: 1.5,
                automatic: true,
            });
            p.segments.push(s);
            time = end;
        }
        p.cues.push(Cue {
            start: time - 0.8,
            end: time,
            text: "End".into(),
        });
        let out = root.join("long.mp4");
        let progress = Cell::new(0.0);
        export(
            &p,
            &out,
            &ExportOptions::default(),
            |v| {
                assert!(v >= progress.get() && v <= 1.0);
                progress.set(v);
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        let frame = 160 * 96;
        let video = decode(&out, &["-pix_fmt", "gray", "-f", "rawvideo"]);
        assert_eq!(video.len(), frame * (time * 30.0).round() as usize);
        assert!(video[..frame].iter().all(|&v| v < 30));
        assert!(video[video.len() - frame..].iter().any(|&v| v > 100));
        let audio = decode(&out, &["-ac", "1", "-ar", "48000", "-f", "s16le"]);
        // Native AAC pads the final packet. No extra packet at internal joins.
        assert!((audio.len() as f64 / 2.0 - time * 48000.0).abs() < 1025.);
    }

    #[test]
    fn editable_cursor_is_timed_before_source_crop_and_zoom() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(root, "black.mov", &["color=s=320x180:r=20:d=2"]);
        let events = root.join("events.jsonl");
        fs::write(
            &events,
            r#"{"time":0.0,"kind":"move","location":{"x":0.1,"y":0.5}}
{"time":0.8,"kind":"move","location":{"x":0.625,"y":0.5}}
"#,
        )
        .unwrap();
        let mut p = Project::new(root.into(), probe(&input).unwrap());
        p.sources[0].pointer = crate::cursor::read(&events).unwrap();
        p.cursor.asset_id = "system.touch-dot".into();
        p.cursor.size = 3.;
        // Step-timing check uses linear cursor mode (no zero-phase spring lookahead).
        p.motion.cursor = crate::cursor::CursorMotionStyle::None;
        p.scene.crop = [0.5, 0., 0.5, 1.];
        p.segments[0].duration = 1.6;
        p.segments[0].speed = 2.;
        p.zooms.push(Zoom {
            start: 0.,
            end: 0.8,
            x: 0.625,
            y: 0.5,
            scale: 2.,
            automatic: false,
        });
        let output = root.join("cursor.mp4");
        export(
            &p,
            &output,
            &ExportOptions::default(),
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let frames = decode(&output, &["-pix_fmt", "gray", "-f", "rawvideo"]);
        assert_eq!(frames.len(), 16 * 160 * 180);
        let pixel = |f: usize, x: usize| frames[(f * 180 + 90) * 160 + x];
        assert!(pixel(7, 80) < 20);
        // Mac touchDot uses calibratedWhite 0.72 at alpha 0.88 over black (~155–170 luma).
        assert!(pixel(8, 80) > 140, "center={}", pixel(8, 80));
        assert!(pixel(8, 40) < 20);
        assert!(pixel(15, 40) > 140, "zoomed={}", pixel(15, 40));
        assert!(pixel(15, 80) < 20);
    }

    #[test]
    fn crop_preserves_source_mask_and_focus_when_the_screen_overflows() {
        use crate::project::Mask;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input=media(root,"private.mov",&[
            "color=c=white:s=320x180:r=20:d=2,drawbox=0:0:160:180:red:t=fill,drawbox=196:0:8:180:black:t=fill"
        ]);
        let mut p = Project::new(root.into(), probe(&input).unwrap());
        p.scene.crop = [0.5, 0., 0.5, 1.];
        p.scene.content_scale = 1.5;
        p.scene.content_x = 0.4;
        p.scene.corner_radius = 12.;
        p.zooms.push(Zoom {
            start: 0.1,
            end: 1.9,
            x: 0.625,
            y: 0.5,
            scale: 2.,
            automatic: false,
        });
        p.masks.push(Mask {
            start: 0.75,
            end: 1.25,
            x: 0.5,
            y: 0.25,
            width: 0.25,
            height: 0.5,
            spotlight: false,
        });
        let view = scene::source_view(&p, &p.sources[0], 0.5);
        assert_eq!(view, (0.5, 0.25, 0.25, 0.5));
        let output = root.join("cropped.mp4");
        export(
            &p,
            &output,
            &ExportOptions::default(),
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let info = probe(&output).unwrap();
        assert_eq!((info.width, info.height), (160, 180));
        let rgb = decode(&output, &["-pix_fmt", "rgb24", "-f", "rawvideo"]);
        let pixel = |f: usize, x: usize| {
            let offset = ((f * 180 + 90) * 160 + x) * 3;
            &rgb[offset..offset + 3]
        };
        for f in 0..40 {
            // The discarded half is red and must never become visible.
            assert!((0..160).all(|x| pixel(f, x)[0].abs_diff(pixel(f, x)[1]) < 50));
        }
        // The click at original x=200/320 centres on the translated screen
        // (0.4*160=64), including during a timed source-space mosaic.
        assert!(pixel(10, 64)[0] < 40);
        assert!(pixel(20, 64)[0] > 140);
        assert!(pixel(30, 64)[0] < 40);
    }

    #[test]
    fn source_masks_follow_zoom_across_a_cut_and_cover_partial_frames() {
        use crate::project::Mask;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(
            root,
            "mask.mov",
            &["color=c=white:s=320x180:r=20:d=2,drawbox=156:0:8:180:black:t=fill"],
        );
        let mut p = Project::new(root.to_owned(), probe(&input).unwrap());
        p.split(0.7).unwrap();
        p.zooms.push(Zoom {
            start: 0.2,
            end: 1.35,
            x: 0.5,
            y: 0.5,
            scale: 2.0,
            automatic: false,
        });
        p.masks.push(Mask {
            start: 0.41,
            end: 0.99,
            x: 0.375,
            y: 0.25,
            width: 0.25,
            height: 0.5,
            spotlight: false,
        });
        p.masks.push(Mask {
            start: 0.55,
            end: 1.55,
            x: 0.33,
            y: 0.25,
            width: 0.34,
            height: 0.5,
            spotlight: true,
        });
        let output = root.join("masked.mp4");
        export(
            &p,
            &output,
            &ExportOptions::default(),
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let frames = decode(&output, &["-pix_fmt", "gray", "-f", "rawvideo"]);
        let pixel = |f: usize, x: usize, y: usize| frames[(f * 180 + y) * 320 + x];
        for f in 0..40 {
            if (8..20).contains(&f) {
                assert!(pixel(f, 160, 90) > 150, "mask missing on frame {f}");
            } else {
                assert!(pixel(f, 160, 90) < 30, "unexpected mask on frame {f}");
            }
            assert_eq!(
                pixel(f, 5, 90) < 130,
                (11..31).contains(&f),
                "spotlight on frame {f}"
            );
            assert!(pixel(f, 185, 90) > 160);
        }
        // With a 2x zoom, the normally unmasked top quarter is out of view.
        assert!(pixel(16, 160, 12) > 150);
    }

    #[test]
    fn mix_embedded_audio_mic_and_system_with_independent_levels() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(root, "main.mov", &["color=s=160x90:d=1", "sine=f=440:d=1"]);
        let mut project = Project::new(root.into(), probe(&input).unwrap());
        project.sources[0].mic = Some(media(root, "mic.m4a", &["sine=f=660:d=1"]));
        project.sources[0].system = Some(media(root, "system.m4a", &["sine=f=880:d=1"]));
        project.mic_volume = 0.2;
        let output = root.join("mix.m4a");
        let options = ExportOptions {
            codec: "aac".into(),
            ..Default::default()
        };
        export(&project, &output, &options, |_| {}, &AtomicBool::new(false)).unwrap();
        let pcm = decode(&output, &["-ac", "1", "-ar", "8000", "-f", "s16le"]);
        let level = |hz: f64| {
            let mut x = 0.0;
            let mut y = 0.0;
            for (i, sample) in pcm[4000..12000].as_chunks::<2>().0.iter().enumerate() {
                let value = i16::from_le_bytes(*sample) as f64;
                let phase = std::f64::consts::TAU * hz * i as f64 / 8000.0;
                x += phase.cos() * value;
                y += phase.sin() * value;
            }
            x.hypot(y) / 2000.0
        };
        assert!(level(440.0) > 1000.0);
        assert!((0.13..0.3).contains(&(level(660.0) / level(440.0))));
        assert!((0.7..1.3).contains(&(level(880.0) / level(440.0))));
    }

    #[test]
    fn hevc_scaled_silent_export_never_overwrites_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let input = media(root, "in.mov", &["testsrc2=s=160x90:r=20:d=1"]);
        let mut project = Project::new(root.into(), probe(&input).unwrap());
        project.segments[0].start = 0.97;
        project.segments[0].duration = 0.03;
        let output = root.join("out.mp4");
        let options = ExportOptions {
            codec: "hevc".into(),
            height: 180,
            fps: 60,
            crf: 21,
        };
        let render = |cancel| {
            export(
                &project,
                &output,
                &options,
                |_| {},
                &AtomicBool::new(cancel),
            )
        };
        assert!(render(true).is_err());
        assert!(!output.exists());
        render(false).unwrap();
        let info = probe(&output).unwrap();
        assert!(!info.has_audio);
        assert_eq!((info.width, info.height), (320, 180));
        assert_eq!(info.fps, 60.0);
        let original = fs::read(&output).unwrap();
        assert!(render(false).is_err());
        assert_eq!(fs::read(&output).unwrap(), original);
        let options = ExportOptions {
            codec: "aac".into(),
            ..Default::default()
        };
        assert!(export(
            &project,
            &root.join("none.m4a"),
            &options,
            |_| {},
            &AtomicBool::new(false)
        )
        .is_err());
    }
}
