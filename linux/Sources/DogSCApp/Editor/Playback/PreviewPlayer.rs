use super::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    Main,
    Camera,
    Mic,
    System,
}

pub(super) struct Stream {
    pub(super) role: Role,
    player: gst::Element,
    bus: gst::Bus,
    sink: Option<AppSink>,
    pub(super) waiting: bool,
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.player.set_state(gst::State::Null);
    }
}

impl Stream {
    fn new(path: &Path, role: Role) -> Result<Self> {
        let uri = gio::File::for_path(path).uri();
        let player = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .build()
            .map_err(|_| "预览需要 gstreamer1.0-plugins-base")?;
        // Exercise the same decoder and clock in tests without touching a speaker.
        #[cfg(test)]
        player.set_property(
            "audio-sink",
            gst::ElementFactory::make("fakesink")
                .property("sync", true)
                .build()
                .unwrap(),
        );
        let sink = if matches!(role, Role::Main | Role::Camera) {
            let caps = gst::Caps::builder("video/x-raw")
                .field("format", "BGRx")
                .build();
            let sink = AppSink::builder()
                .caps(&caps)
                .max_buffers(1)
                .drop(true)
                .sync(true)
                .wait_on_eos(false)
                .enable_last_sample(true)
                .build();
            player.set_property("video-sink", &sink);
            Some(sink)
        } else {
            None
        };
        if role == Role::Camera {
            player.set_property("mute", true);
        } else if let Ok(tempo) = gst::ElementFactory::make("scaletempo").build() {
            player.set_property("audio-filter", &tempo);
        }
        let bus = player.bus().ok_or("无法创建预览管线")?;
        let stream = Self {
            role,
            player,
            sink,
            bus,
            waiting: true,
        };
        stream
            .player
            .set_state(gst::State::Paused)
            .map_err(|e| e.to_string())?;
        Ok(stream)
    }

    pub(super) fn frame(&self) -> Option<ImageSurface> {
        let sample = self
            .sink
            .as_ref()?
            .property::<Option<gst::Sample>>("last-sample")?;
        let info = gstreamer_video::VideoInfo::from_caps(sample.caps()?).ok()?;
        let map = sample.buffer()?.map_readable().ok()?;
        ImageSurface::create_for_data(
            map.as_slice().to_vec(),
            Format::Rgb24,
            info.width() as i32,
            info.height() as i32,
            info.stride()[0],
        )
        .ok()
    }
}

#[derive(Default)]
pub struct Preview {
    loudness: crate::export::loudness::Monitor,
    pub(super) streams: Vec<Stream>,
    source: Option<(PathBuf, bool)>,
    pub(super) pending: Option<(f64, f64, f64)>,
    pub playing: bool,
}

impl Preview {
    pub fn seek(
        &mut self,
        project: &Project,
        at: f64,
        play: bool,
        rate: f64,
        volume: f64,
    ) -> Result<()> {
        let (index, timestamp) = project.locate(at);
        let clip = &project.segments[index];
        let source = &project.sources[clip.source];
        let key = (source.video.clone(), project.show_camera);
        self.pause();
        if self.source.as_ref() != Some(&key) {
            self.source = None;
            self.streams.clear();
            self.streams.push(Stream::new(&source.video, Role::Main)?);
            for (path, role) in [
                (&source.camera, Role::Camera),
                (&source.mic, Role::Mic),
                (&source.system, Role::System),
            ] {
                if let Some(path) = path {
                    if role != Role::Camera || project.show_camera {
                        self.streams.push(Stream::new(path, role)?);
                    }
                }
            }
            self.source = Some(key);
            self.loudness = Default::default();
        }
        self.loudness.update(source);
        self.volume(project, index, volume);
        let end = clip.start + clip.duration;
        let start = if timestamp >= end {
            (end - 1. / source.fps).max(clip.start)
        } else {
            timestamp
        };
        // Dragging coalesces seeks. Wait for all video/audio streams to preroll first.
        self.pending = Some((start, end, clip.speed * rate));
        self.playing = play;
        self.advance()
    }

    pub(crate) fn update_loudness(&mut self, project: &Project, index: usize) -> bool {
        self.loudness
            .update(&project.sources[project.segments[index].source])
    }

    pub(crate) fn volume(&self, project: &Project, index: usize, volume: f64) {
        let [main, system, mic] = self
            .loudness
            .current
            .gains(project.segments[index].audio.levels(project));
        for stream in &self.streams {
            let gain = match stream.role {
                Role::Mic => mic,
                Role::System => system,
                Role::Main => main,
                Role::Camera => 0.,
            };
            stream.player.set_property("volume", gain * volume);
        }
    }

    fn pause(&mut self) {
        if self.playing {
            for stream in &self.streams {
                let _ = stream.player.set_state(gst::State::Paused);
            }
        }
        self.playing = false;
    }

    fn advance(&mut self) -> Result<()> {
        if self.streams.iter().any(|s| s.waiting) {
            return Ok(());
        }
        if let Some((start, end, speed)) = self.pending.take() {
            let time = |seconds: f64| gst::ClockTime::from_nseconds((seconds * 1e9).round() as u64);
            for stream in &mut self.streams {
                stream.waiting = stream
                    .player
                    .seek(
                        speed,
                        gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                        gst::SeekType::Set,
                        time(start),
                        gst::SeekType::Set,
                        time(end),
                    )
                    .is_ok();
                if !stream.waiting && stream.role == Role::Main {
                    return Err("当前素材不支持定位，请检查解码器。".into());
                }
            }
        } else if self.playing {
            for stream in &self.streams {
                stream
                    .player
                    .set_state(gst::State::Playing)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn poll(&mut self) -> Result<(bool, bool)> {
        let (mut updated, mut eos) = (false, false);
        for stream in &mut self.streams {
            while let Some(message) = stream.bus.pop() {
                match message.view() {
                    gst::MessageView::AsyncDone(_) if stream.waiting => {
                        stream.waiting = false;
                        updated = true;
                    }
                    gst::MessageView::Eos(_)
                        if stream.role == Role::Main
                            && self.playing
                            && !stream.waiting
                            && self.pending.is_none() =>
                    {
                        eos = true
                    }
                    gst::MessageView::Error(error) => {
                        return Err(format!("预览失败 · {}", error.error()))
                    }
                    _ => {}
                }
            }
        }
        if updated {
            self.advance()?
        }
        Ok((updated, eos))
    }

    pub fn position(&self) -> Option<f64> {
        if !self.playing || self.streams.iter().any(|s| s.waiting) {
            return None;
        }
        let t = self
            .streams
            .first()?
            .player
            .query_position::<gst::ClockTime>()?;
        Some(t.nseconds() as f64 / 1e9)
    }

    pub fn frame(&self, role: Role) -> Option<ImageSurface> {
        self.streams.iter().find(|s| s.role == role)?.frame()
    }
}

impl Editor {
    pub(super) fn preview_time(&self) -> f64 {
        self.skim_time.unwrap_or(self.position)
    }

    // Skimming changes the paused decoders and composition time only.
    // Editing shortcuts and the playhead always use the committed position.
    pub(super) fn skim(&mut self, time: Option<f64>) {
        if self.preview.playing || self.timeline_drag.is_some() || self.timeline_pan.is_some() {
            return;
        }
        let time = time.map(|t| t.clamp(0., self.project.duration()));
        if time == self.skim_time {
            return;
        }
        self.skim_time = time;
        let at = self.preview_time();
        if let Err(message) =
            self.preview
                .seek(&self.project, at, false, self.playback_rate, self.monitor)
        {
            self.skim_time = None;
            self.note(&message);
            self.seek(self.position, false);
        }
        self.timeline.queue_draw();
    }

    pub(super) fn show_position(&mut self, time: f64) {
        self.position = time.clamp(0., self.project.duration());
        self.clock.set_text(&format!(
            "{}  /  {}",
            clock(self.position),
            clock(self.project.duration())
        ));
        self.seekbar
            .set_value(self.position / self.project.duration());
        self.viewer.queue_draw();
        self.follow_playhead();
        self.timeline.queue_draw();
    }

    pub(super) fn pause(&mut self) {
        self.preview.pause();
        self.mixer.clear();
        self.play.queue_draw();
    }

    pub(super) fn seek(&mut self, time: f64, play: bool) {
        self.skim_time = None;
        let old = self.index();
        self.show_position(time);
        if old != self.index() && self.active == Tab::Clip {
            self.refresh()
        }
        self.play.queue_draw();
        self.mixer.clear();
        if let Err(error) = self.preview.seek(
            &self.project,
            self.position,
            play,
            self.playback_rate,
            self.monitor,
        ) {
            self.preview = Preview::default();
            self.play.queue_draw();
            self.note(&error);
        }
    }

    pub(super) fn toggle(&mut self) {
        if self.preview.playing {
            self.pause()
        } else {
            self.seek(
                if self.position >= self.project.duration() {
                    0.
                } else {
                    self.position
                },
                true,
            )
        }
    }

    pub(super) fn step(&mut self, delta: f64) {
        let clip = &self.project.segments[self.index()];
        let fps = self.project.sources[clip.source].fps;
        self.seek(self.position + delta / fps / clip.speed, false);
    }

    pub(super) fn tick(&mut self) {
        self.poll_job();
        self.sync_video_layers();
        if self.thumbnails.poll() {
            self.panel.queue_draw();
            self.timeline.queue_draw();
        }
        let (updated, eos) = match self.preview.poll() {
            Ok(state) => state,
            Err(error) => {
                self.preview = Preview::default();
                self.play.queue_draw();
                self.note(&error);
                return;
            }
        };
        if updated {
            self.viewer.queue_draw()
        }
        let playing = self.preview.playing && !self.preview.streams.iter().any(|s| s.waiting);
        if let Err(error) = self.mixer.sync(
            &self.project,
            self.position,
            playing,
            self.playback_rate,
            self.monitor,
        ) {
            self.pause();
            self.note(&error);
        }
        let stamp = self.preview.position();
        let index = self.index();
        let clip = &self.project.segments[index];
        if eos || stamp.is_some_and(|t| t >= clip.start + clip.duration - 1e-9) {
            if index + 1 < self.project.segments.len() {
                self.seek(self.clip_start() + clip.length() + 1e-8, true);
            } else if self.looping {
                self.seek(0., true);
            } else {
                self.pause();
                self.show_position(self.project.duration());
            }
        } else if let Some(t) = stamp {
            self.show_position(self.clip_start() + ((t - clip.start) / clip.speed).max(0.));
        }
    }
}
