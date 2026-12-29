//! Voice-over takes and independently timed audio layers in the sound inspector.
use super::*;
use crate::project::{probe_audio, AudioClip};
use std::os::unix::fs::PermissionsExt;
use std::time::Instant;

struct AudioPlayer {
    player: gst::Element,
    bus: gst::Bus,
    ready: bool,
    done: bool,
    last_seek: Option<Instant>,
    rate: f64,
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        let _ = self.player.set_state(gst::State::Null);
    }
}

impl AudioPlayer {
    fn new(path: &Path) -> Result<Self> {
        // Files with video streams are valid audio assets. Never present a
        // secondary video window or start decoding their picture.
        let player = gst::ElementFactory::make("playbin")
            .property("uri", gio::File::for_path(path).uri().as_str())
            .property_from_str("flags", "audio+soft-volume")
            .build()
            .map_err(|e| e.to_string())?;
        #[cfg(test)]
        player.set_property(
            "audio-sink",
            gst::ElementFactory::make("fakesink")
                .property("sync", true)
                .build()
                .unwrap(),
        );
        if let Ok(tempo) = gst::ElementFactory::make("scaletempo").build() {
            player.set_property("audio-filter", &tempo);
        }
        let bus = player.bus().ok_or("无法创建音频预览")?;
        let item = Self {
            player,
            bus,
            ready: false,
            done: false,
            last_seek: None,
            rate: 1.,
        };
        item.player
            .set_state(gst::State::Paused)
            .map_err(|e| e.to_string())?;
        Ok(item)
    }

    fn poll(&mut self) -> Result<()> {
        while let Some(message) = self.bus.pop() {
            match message.view() {
                gst::MessageView::AsyncDone(_) => self.ready = true,
                gst::MessageView::Eos(_) => self.done = true,
                gst::MessageView::Error(e) => return Err(format!("音频预览失败 · {}", e.error())),
                _ => {}
            }
        }
        Ok(())
    }

    fn sync(&mut self, clip: &AudioClip, at: f64, rate: f64, volume: f64) -> Result<()> {
        self.poll()?;
        if self.done || !self.ready || at < clip.start {
            return Ok(());
        }
        let ramp = |distance: f64, fade: f64| {
            if fade <= 0. {
                1.
            } else {
                (distance / fade).clamp(0., 1.)
            }
        };
        let gain = volume
            * clip.volume
            * ramp(at - clip.start, clip.fade_in)
            * ramp(clip.end - at, clip.fade_out);
        self.player.set_property("volume", gain);
        let speed = rate * clip.speed;
        let start = clip.source_start + (at - clip.start) * clip.speed;
        let end = clip.source_start + (clip.end - clip.start) * clip.speed;
        let drift = self
            .last_seek
            .is_some_and(|last| last.elapsed() > Duration::from_millis(300))
            && self
                .player
                .query_position::<gst::ClockTime>()
                .is_some_and(|t| (t.nseconds() as f64 / 1e9 - start).abs() > 0.14 * speed);
        if self.last_seek.is_none() || self.rate != speed || drift {
            let timestamp =
                |seconds: f64| gst::ClockTime::from_nseconds((seconds * 1e9).round() as u64);
            self.player
                .seek(
                    speed,
                    gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                    gst::SeekType::Set,
                    timestamp(start),
                    gst::SeekType::Set,
                    timestamp(end),
                )
                .map_err(|e| e.to_string())?;
            self.player
                .set_state(gst::State::Playing)
                .map_err(|e| e.to_string())?;
            self.rate = speed;
            self.last_seek = Some(Instant::now());
        }
        Ok(())
    }
}

struct Audition {
    player: AudioPlayer,
    _file: tempfile::NamedTempFile,
    typing: bool,
}

#[derive(Default)]
pub(crate) struct Mixer {
    players: HashMap<usize, AudioPlayer>,
    // Projects are immutable snapshots. Reuse one rendered effects track
    // across seeks, and rebuild on edits, undo or redo.
    snapshot: Weak<Project>,
    effects: Option<(tempfile::NamedTempFile, AudioClip)>,
    audition: Option<Audition>,
}

impl Mixer {
    pub(super) fn clear(&mut self) {
        self.players.clear();
        self.stop_audition();
    }

    pub(crate) fn stop_audition(&mut self) {
        self.audition = None;
    }

    pub(crate) fn fade_audition(&mut self) {
        let Some(sample) = self.audition.take() else {
            return;
        };
        let level = sample.player.player.property::<f64>("volume");
        // One short release per dismissal. Keep the WAV and pipeline alive
        // only for the 22 ms ramp and the 4 ms output tail.
        std::thread::spawn(move || {
            let started = Instant::now();
            for step in 1..=11 {
                std::thread::sleep(
                    Duration::from_millis(step * 2).saturating_sub(started.elapsed()),
                );
                sample
                    .player
                    .player
                    .set_property("volume", level * (11 - step) as f64 / 11.);
            }
            std::thread::sleep(Duration::from_millis(4));
            drop(sample);
        });
    }

    pub(crate) fn audition_progress(&self) -> Option<f32> {
        let player = &self.audition.as_ref()?.player.player;
        let position = player
            .query_position::<gst::ClockTime>()
            .unwrap_or_default();
        let duration = player
            .query_duration::<gst::ClockTime>()
            .unwrap_or_default();
        Some((position.nseconds() as f32 / duration.nseconds().max(1) as f32).min(1.))
    }

    fn listen(&mut self, click: Option<&str>, volume: f64) -> Result<()> {
        let file = crate::interaction::audition(click, volume)?;
        self.preview(file, 1., false)
    }

    pub(crate) fn listen_typing(&mut self, name: &str, volume: f64) -> Result<()> {
        self.clear();
        if volume <= 0. {
            return Ok(());
        }
        self.preview(crate::interaction::audition_typing(name)?, volume, true)
    }

    fn preview(&mut self, file: tempfile::NamedTempFile, volume: f64, typing: bool) -> Result<()> {
        let player = AudioPlayer::new(file.path())?;
        player.player.set_property("volume", volume);
        player
            .player
            .set_state(gst::State::Playing)
            .map_err(|e| e.to_string())?;
        self.audition = Some(Audition {
            player,
            _file: file,
            typing,
        });
        Ok(())
    }

    pub(crate) fn sync(
        &mut self,
        project: &Rc<Project>,
        position: f64,
        playing: bool,
        rate: f64,
        volume: f64,
    ) -> Result<()> {
        if let Some(sample) = &mut self.audition {
            sample.player.poll()?;
            let level = if sample.typing {
                volume * project.interaction.sound_mix.typing_volume
            } else {
                volume
            };
            if playing || sample.player.done || level == 0. {
                self.audition = None;
            } else {
                sample.player.player.set_property("volume", level);
            }
        }
        if !playing || volume == 0. {
            self.players.clear();
            return Ok(());
        }
        if !self.snapshot.ptr_eq(&Rc::downgrade(project)) {
            self.players.clear();
            self.effects = crate::interaction::layer(project)?.map(|file| {
                let clip = AudioClip {
                    path: file.path().to_path_buf(),
                    start: 0.,
                    end: project.duration(),
                    source_start: 0.,
                    speed: 1.,
                    volume: 1.,
                    fade_in: 0.,
                    fade_out: 0.,
                    kind: "effect".into(),
                };
                (file, clip)
            });
            self.snapshot = Rc::downgrade(project);
        }
        // Preroll nearby effects without sounding them before their cue.
        let audible = |clip: &AudioClip| {
            clip.volume > 0. && position + rate * 0.15 >= clip.start && position < clip.end
        };
        let effects = self.effects.as_ref().map(|(_, clip)| clip);
        self.players
            .retain(|i, _| project.audio_clips.get(*i).or(effects).is_some_and(audible));
        for (i, clip) in project
            .audio_clips
            .iter()
            .chain(effects)
            .enumerate()
            .filter(|(_, c)| audible(c))
        {
            let player = match self.players.entry(i) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(AudioPlayer::new(&clip.path)?)
                }
            };
            player.sync(clip, position, rate, volume)?;
        }
        Ok(())
    }
}

pub(crate) struct Recording {
    pipeline: gst::Pipeline,
    bus: gst::Bus,
    _temporary: tempfile::TempDir,
    pub(crate) path: PathBuf,
    pub(crate) elapsed: f64,
    peak: f64,
    last_signal: f64,
    last_packet: Instant,
}

impl Drop for Recording {
    fn drop(&mut self) {
        // Cancel, window close, and device failures must all release the mic.
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl Recording {
    pub(crate) fn new(mic: &str) -> Result<Self> {
        if !crate::capture::audio_sources()
            .0
            .iter()
            .any(|name| name == mic)
        {
            return Err("请重新选择可用的麦克风。".into());
        }
        let temp = tempfile::Builder::new()
            .prefix("dogsc-voice-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .map_err(|e| e.to_string())?;
        let path = temp.path().join("voiceover.wav");
        let pipeline = gst::parse_launch(
            "pulsesrc name=mic client-name=DogSC ! audioconvert dithering=none ! audioresample ! \
             audio/x-raw,format=S16LE,rate=48000,channels=1 ! level interval=50000000 ! \
             wavenc ! filesink name=wav",
        )
        .map_err(|e| e.to_string())?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "无法创建录音管线")?;
        pipeline
            .by_name("mic")
            .ok_or("缺少 PulseAudio 插件")?
            .set_property("device", mic);
        pipeline
            .by_name("wav")
            .ok_or("缺少 WAV 编码器")?
            .set_property("location", path.to_str().ok_or("临时文件路径无效")?);
        let bus = pipeline.bus().ok_or("无法启动麦克风")?;
        let recording = Self {
            pipeline,
            bus,
            _temporary: temp,
            path,
            elapsed: 0.,
            peak: 0.,
            last_signal: 0.,
            last_packet: Instant::now(),
        };
        recording
            .pipeline
            .set_state(gst::State::Playing)
            .map_err(|e| e.to_string())?;
        Ok(recording)
    }

    pub(crate) fn poll(&mut self) -> Result<()> {
        while let Some(message) = self.bus.pop() {
            match message.view() {
                gst::MessageView::Element(level) => {
                    if let Some(data) = level.structure().filter(|s| s.name() == "level") {
                        // Count actual PCM samples, excluding device wake-up latency.
                        self.last_packet = Instant::now();
                        self.elapsed +=
                            data.get::<u64>("duration").unwrap_or_default() as f64 / 1e9;
                        if let Ok(peaks) = data.get::<glib::ValueArray>("peak") {
                            let db = peaks
                                .first()
                                .and_then(|v| v.get::<f64>().ok())
                                .unwrap_or(-60.);
                            self.peak = ((db + 60.) / 60.).clamp(0., 1.);
                            if db > -100. {
                                self.last_signal = self.elapsed;
                            }
                        }
                    }
                }
                gst::MessageView::Error(e) => return Err(format!("录音失败 · {}", e.error())),
                gst::MessageView::Eos(_) => return Err("麦克风已断开。".into()),
                _ => {}
            }
        }
        if self.last_packet.elapsed() > Duration::from_secs(6) {
            return Err("未收到麦克风数据。".into());
        }
        Ok(())
    }

    pub(crate) fn finish(&mut self) -> Result<()> {
        if !self.pipeline.send_event(gst::event::Eos::new()) {
            return Err("麦克风已断开。".into());
        }
        let reply = self.bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(2),
            &[gst::MessageType::Error, gst::MessageType::Eos],
        );
        self.pipeline
            .set_state(gst::State::Null)
            .map_err(|e| e.to_string())?;
        let message = reply.ok_or("保存旁白超时。")?;
        if let gst::MessageView::Error(e) = message.view() {
            return Err(e.error().to_string());
        }
        self.elapsed = probe_audio(&self.path)?;
        Ok(())
    }
}

fn title(kind: &str) -> &'static str {
    match kind {
        "music" => "配乐",
        "effect" => "音效",
        _ => "旁白",
    }
}

fn edit_audio(
    editor: &mut Editor,
    index: usize,
    start: f64,
    edit: impl FnOnce(&mut Project) -> Result<()>,
) {
    let previous = editor.project.clone();
    editor.edit(start, edit);
    if !Rc::ptr_eq(&previous, &editor.project) {
        editor.tab(Tab::Sound, Some(index));
    }
}

fn add_file(editor: &mut Editor, kind: &str) {
    let Some(path) = editor.pick(&format!("添加本地{}", title(kind)), None) else {
        return;
    };
    let at = editor.position;
    edit_audio(editor, editor.project.audio_clips.len(), at, |p| {
        p.add_audio(&path, at, kind)
    });
}

fn fit_clip(clip: &mut AudioClip, duration: f64) -> Result<()> {
    let length = (probe_audio(&clip.path)? - clip.source_start) / clip.speed;
    clip.end = clip.end.min(clip.start + length).min(duration);
    if clip.end <= clip.start {
        return Err("请检查音频起点、时长和文件偏移。".into());
    }
    clip.fade_in = clip.fade_in.min(clip.end - clip.start);
    clip.fade_out = clip.fade_out.min(clip.end - clip.start);
    Ok(())
}

pub(super) fn panel(editor: &Editor) -> gtk::Box {
    let panel = gtk::Box::new(Vertical, 6);
    let (handle, side) = (&editor.handle, &editor.inspector);
    if editor.selected.is_none() {
        interaction_controls(editor)
    }
    heading(&panel, "从播放头添加");
    primary(handle, &panel, "● 录制旁白", voiceover);
    for kind in ["music", "effect", "voiceover"] {
        panel.add(&button(
            handle,
            &format!("＋ 本地{}", title(kind)),
            move |e| add_file(e, kind),
        ));
    }
    heading(&panel, "独立音轨");
    if editor.project.audio_clips.is_empty() {
        panel.add(&label("还没有配乐、音效或旁白"));
    }
    for (i, clip) in editor.project.audio_clips.iter().enumerate() {
        let start = clip.start;
        let name = format!("{} {}   {}", title(&clip.kind), i + 1, clock(start));
        let btn = button(handle, &name, move |e| {
            e.seek(start, false);
            e.tab(Tab::Sound, Some(i));
        });
        btn.set_tooltip_text(Some(&format!(
            "{}  —  {}\n{}",
            clock(start),
            clock(clip.end),
            clip.path.display()
        )));
        btn.style_context()
            .add_class(if editor.selected == Some(i) {
                "selected"
            } else {
                "item"
            });
        panel.add(&btn);
    }

    let Some((i, clip)) = editor
        .selected
        .and_then(|i| editor.project.audio_clips.get(i).map(|clip| (i, clip)))
    else {
        return panel;
    };
    heading(side, &format!("{} {}", title(&clip.kind), i + 1));
    let duration = editor.project.duration();
    let start = spin(side, "起点 (秒)", clip.start, 0., duration, 0.05, 3);
    let length = spin(
        side,
        "时长 (秒)",
        clip.end - clip.start,
        0.,
        duration,
        0.05,
        3,
    );
    let offset = spin(
        side,
        "文件偏移 (秒)",
        clip.source_start,
        0.,
        clip.source_start.max(86400.),
        0.05,
        3,
    );
    let speed = spin(side, "速度 (倍)", clip.speed, 0.25, 100., 0.25, 2);
    let gain = spin(side, "音量 (%)", clip.volume * 100., 0., 100., 5., 0);
    let fade_in = spin(side, "淡入 (秒)", clip.fade_in, 0., duration, 0.05, 3);
    let fade_out = spin(side, "淡出 (秒)", clip.fade_out, 0., duration, 0.05, 3);
    primary(handle, side, "应用音频片段", move |e| {
        edit_audio(e, i, start.value(), |p| {
            let clip = &mut p.audio_clips[i];
            clip.start = start.value();
            clip.end = clip.start + length.value();
            clip.source_start = offset.value();
            clip.speed = speed.value();
            clip.volume = gain.value() / 100.;
            clip.fade_in = fade_in.value();
            clip.fade_out = fade_out.value();
            fit_clip(clip, duration)
        })
    });
    side.add(&button(handle, "从片段开头试听混音", move |e| {
        e.seek(e.project.audio_clips[i].start, true)
    }));
    side.add(&button(handle, "复制到播放头", move |e| {
        let at = e.position;
        edit_audio(e, e.project.audio_clips.len(), at, |p| {
            let mut clip = p.audio_clips[i].clone();
            clip.end = at + (clip.end - clip.start);
            clip.start = at;
            fit_clip(&mut clip, duration)?;
            p.audio_clips.push(clip);
            Ok(())
        });
    }));
    side.add(&button(handle, "删除音频片段", Editor::delete));
    panel
}

const SHORT: &str = "录音太短，请至少录制 0.25 秒。";
const SILENT: &str = "麦克风没有收到声音，未添加旁白。请检查麦克风是否静音，或换一个输入设备。";
const INTERRUPTED: &str = "画面播放中断，旁白已在中断处停止。";

// Inspect only the retained interval in our own 48 kHz, mono, S16LE WAV.
// Neither a warm-up click nor trailing noise after the video counts as speech.
fn verify_take(path: &Path, offset: f64, duration: f64) -> Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    if duration < 0.25 {
        return Err(SHORT.into());
    }
    let verify = || -> std::io::Result<bool> {
        let mut file = fs::File::open(path)?;
        file.seek(SeekFrom::Start(12))?;
        loop {
            let mut chunk = [0; 8];
            file.read_exact(&mut chunk)?;
            let size = u32::from_le_bytes(chunk[4..].try_into().unwrap()) as i64;
            if &chunk[..4] == b"data" {
                let from = (offset * 48000.).ceil() as i64 * 2;
                let to = (((offset + duration) * 48000.).floor() as i64 * 2).min(size);
                file.seek(SeekFrom::Current(from))?;
                let mut pcm = file.take((to - from).max(0) as u64);
                let mut block = [0; 8192];
                loop {
                    let n = pcm.read(&mut block)?;
                    if n == 0 {
                        return Ok(false);
                    }
                    if block[..n].iter().any(|v| *v != 0) {
                        return Ok(true);
                    }
                }
            }
            file.seek(SeekFrom::Current(size + (size & 1)))?;
        }
    };
    if verify().map_err(|e| e.to_string())? {
        Ok(())
    } else {
        Err(SILENT.into())
    }
}

struct Take {
    input: Recording,
    project: Rc<Project>,
    start: f64,
    monitor: f64,
    speed: f64,
    looping: bool,
    playing: bool,
    offset: Option<f64>,
    elapsed: f64,
}

impl Take {
    fn new(e: &Editor, mic: &str) -> Result<Self> {
        Ok(Self {
            input: Recording::new(mic)?,
            project: e.project.clone(),
            start: e.position,
            monitor: e.monitor,
            speed: e.playback_rate,
            looping: e.looping,
            playing: false,
            offset: None,
            elapsed: 0.,
        })
    }

    fn update(&mut self, e: &mut Editor) -> Result<bool> {
        self.input.poll()?;
        if !Rc::ptr_eq(&e.project, &self.project) {
            return Err("录音时项目发生变化，未插入旁白。".into());
        }
        if !self.playing {
            if self.input.elapsed > 0. {
                e.monitor = 0.;
                e.playback_rate = 1.;
                e.looping = false;
                e.seek(self.start, true);
                self.playing = true;
            }
            return Ok(false);
        }
        let elapsed = (e.position - self.start).max(0.);
        // Trim hardware warmup and the video's preroll against the actual
        // transport clock, not against the time the record button was clicked.
        if self.offset.is_none() && elapsed > 0.01 {
            self.offset = Some((self.input.elapsed - elapsed).max(0.));
        }
        if self.offset.map_or(self.input.elapsed > 3., |trim| {
            (self.input.elapsed - trim - elapsed).abs() > 0.45
        }) {
            return Err(INTERRUPTED.into());
        }
        self.elapsed = elapsed;
        Ok(!e.preview.playing || e.position >= e.project.duration() - 0.001)
    }

    fn stop(mut self, e: &mut Editor, keep: bool) -> Result<()> {
        e.pause();
        e.monitor = self.monitor;
        e.playback_rate = self.speed;
        e.looping = self.looping;
        if Rc::ptr_eq(&self.project, &e.project) {
            e.seek(self.start, false)
        } else if keep {
            return Err("录音时项目发生变化，未插入旁白。".into());
        }
        if !keep {
            return Ok(());
        }
        if !self.playing {
            return Err(SHORT.into());
        }
        self.input.finish()?;
        let offset = self.offset.unwrap_or_default();
        let length = self.elapsed.min(self.input.elapsed - offset);
        verify_take(&self.input.path, offset, length)?;
        let start = self.start;
        edit_audio(e, e.project.audio_clips.len(), start, |p| {
            p.add_audio(&self.input.path, start, "voiceover")?;
            let clip = p.audio_clips.last_mut().unwrap();
            clip.source_start = offset;
            clip.end = (start + length).min(clip.end);
            Ok(())
        });
        Ok(())
    }
}

fn microphones() -> gtk::ComboBoxText {
    let names = crate::capture::audio_sources().0;
    let recorder = fs::read(glib::user_config_dir().join("dogsc/recorder.json"))
        .ok()
        .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
        .and_then(|settings| settings["mic"].as_str().map(String::from));
    let default = crate::capture::default_microphone();
    let combo = gtk::ComboBoxText::new();
    let mut selected = 0;
    for (i, name) in names.iter().enumerate() {
        let description = if recorder.as_ref() == Some(name) {
            selected = i;
            format!("跟随录制条 · {name}")
        } else if default.as_ref() == Some(name) {
            if !recorder.as_ref().is_some_and(|r| names.contains(r)) {
                selected = i;
            }
            format!("系统默认 · {name}")
        } else {
            name.clone()
        };
        combo.append(Some(name), &description);
    }
    if !names.is_empty() {
        combo.set_active(Some(selected as u32))
    }
    combo
}

pub(super) fn voiceover(editor: &mut Editor) {
    editor.pause();
    if editor.project.duration() - editor.position < 0.25 {
        editor.note("请把播放头移到片尾至少 0.25 秒之前，再开始录音。");
        return;
    }
    let devices = microphones();
    if devices.active_id().is_none() {
        editor.note("没有可用的麦克风。");
        return;
    }
    let dialog = gtk::Dialog::with_buttons(
        Some("录制旁白"),
        editor.window.upgrade().as_ref(),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        &[("取消", Response::Cancel)],
    );
    let record = gtk::Button::with_label("● 开始录音");
    record.set_can_default(true);
    dialog.add_action_widget(&record, Response::Accept);
    dialog.set_default_response(Response::Accept);
    let body = dialog.content_area();
    body.set_margin(14);
    body.set_spacing(8);
    field(&body, "麦克风", &devices);
    let status = label(&format!(
        "从 {} 开始，画面静音播放，旁白录至独立音轨。",
        clock(editor.position)
    ));
    status.set_width_chars(42);
    body.add(&status);
    let wave = gtk::DrawingArea::new();
    wave.set_size_request(320, 48);
    body.add(&wave);
    let peaks = Rc::new(RefCell::new(VecDeque::<f64>::new()));
    let history = peaks.clone();
    wave.connect_draw(move |widget, cr| {
        let w = widget.allocated_width() as f64;
        let h = widget.allocated_height() as f64;
        fill(cr, (0., 0., w, h), 0x202633, 6.);
        for (i, peak) in history.borrow().iter().rev().enumerate() {
            let height = (peak * (h - 8.)).max(2.);
            fill(
                cr,
                (w - 6. - i as f64 * 3., (h - height) / 2., 2., height),
                0xfb6770,
                1.,
            );
        }
        Propagation::Proceed
    });

    // Keep the editor's GLib playback timer running while the dialog is open.
    let state = Rc::new(RefCell::new(None::<Take>));
    let active = state.clone();
    let handle = editor.handle.clone();
    let hint = status.clone();
    dialog.connect_response(move |d, response| {
        if !d.is_visible() {
            return;
        }
        let keep = response == Response::Accept;
        if keep && active.borrow().is_none() {
            if let Some(mic) = devices.active_id() {
                apply(&handle, |e| match Take::new(e, &mic) {
                    Ok(take) => {
                        *active.borrow_mut() = Some(take);
                        devices.set_sensitive(false);
                        record.set_label("■ 停止并添加");
                        hint.set_text("正在准备麦克风…");
                    }
                    Err(msg) => hint.set_text(&msg),
                });
            }
            return;
        }
        if let Some(take) = active.borrow_mut().take() {
            apply(&handle, |e| {
                if let Err(msg) = take.stop(e, keep) {
                    e.note(&msg)
                }
            });
        }
        d.hide();
        if response != Response::DeleteEvent {
            d.close()
        }
    });
    let handle = editor.handle.clone();
    let weak = dialog.downgrade();
    glib::timeout_add_local(Duration::from_millis(40), move || {
        let Some(dialog) = weak.upgrade().filter(|d| d.is_visible()) else {
            return ControlFlow::Break;
        };
        let mut stop = None;
        apply(&handle, |e| {
            let mut binding = state.borrow_mut();
            let Some(take) = binding.as_mut() else { return };
            match take.update(e) {
                Ok(true) => stop = Some((true, None)),
                Err(msg) => stop = Some((msg == INTERRUPTED && take.elapsed >= 0.25, Some(msg))),
                Ok(false) => (),
            }
            if take.playing {
                let warning = take.input.elapsed - take.input.last_signal > 1.5;
                let message = if warning {
                    "未检测到声音"
                } else {
                    "正在录制旁白"
                };
                status.set_text(&format!(
                    "{message}   {}    ·    剩余 {}",
                    clock(take.elapsed),
                    clock(e.project.duration() - e.position)
                ));
                let mut queue = peaks.borrow_mut();
                queue.push_back(take.input.peak);
                if queue.len() > 256 {
                    queue.pop_front();
                }
                wave.queue_draw();
            }
        });
        if let Some((keep, warning)) = stop {
            dialog.response(if keep {
                Response::Accept
            } else {
                Response::Cancel
            });
            if let Some(warning) = warning {
                apply(&handle, |e| e.note(&warning));
            }
            return ControlFlow::Break;
        }
        ControlFlow::Continue
    });
    dialog.show_all();
}

fn interaction_controls(e: &Editor) {
    let side = &e.inspector;
    let settings = &e.project.interaction;
    let mix = &settings.sound_mix;
    heading(side, "操作音效");
    let clicks = gtk::CheckButton::with_label("鼠标点击");
    clicks.set_active(settings.click_sounds);
    side.add(&clicks);
    let tone = gtk::ComboBoxText::new();
    for (id, title) in [
        ("quiet", "轻柔按键"),
        ("crisp", "清脆按键"),
        ("trackpad", "触控板"),
    ] {
        tone.append(Some(id), title);
    }
    if !tone.set_active_id(Some(&mix.click)) {
        tone.set_active(Some(0));
    }
    field(side, "点击音色", &tone);
    let click_gain = spin(
        side,
        "点击音量 (%)",
        mix.click_volume * 100.,
        0.,
        100.,
        5.,
        0,
    );
    let voice = tone.clone();
    let gain = click_gain.clone();
    side.add(&button(&e.handle, "试听点击", move |e| {
        e.pause();
        if let Err(msg) = e
            .mixer
            .listen(voice.active_id().as_deref(), gain.value() / 100.)
        {
            e.note(&msg)
        }
    }));
    let motion = gtk::CheckButton::with_label("低音运镜 · 推进与拉回");
    motion.set_active(settings.motion_sounds);
    side.add(&motion);
    let motion_gain = spin(
        side,
        "运镜音量 (%)",
        mix.motion_volume * 100.,
        0.,
        100.,
        5.,
        0,
    );
    let gain = motion_gain.clone();
    side.add(&button(&e.handle, "试听运镜", move |e| {
        e.pause();
        if let Err(msg) = e.mixer.listen(None, gain.value() / 100.) {
            e.note(&msg)
        }
    }));
    primary(&e.handle, side, "应用操作音效", move |e| {
        e.edit(e.position, |p| {
            p.interaction.click_sounds = clicks.is_active();
            p.interaction.motion_sounds = motion.is_active();
            let mix = &mut p.interaction.sound_mix;
            mix.click = tone.active_id().ok_or("请选择点击音色")?.to_string();
            mix.motion = "bass".into();
            mix.click_volume = click_gain.value() / 100.;
            mix.motion_volume = motion_gain.value() / 100.;
            Ok(())
        });
    });
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/AudioTests.rs"]
mod tests;
