//! Independent picture-in-picture decoders. A silent video-only playbin is
//! kept only while its clip overlaps the playhead, including paused seeks.
use super::*;
use crate::video::VideoClip;
use std::time::Instant;

struct Decoder {
    player: gst::Element,
    bus: gst::Bus,
    sink: AppSink,
    waiting: bool,
    target: Option<(f64, f64, bool, Instant)>,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.player.set_state(gst::State::Null);
    }
}

impl Decoder {
    fn open(path: &Path) -> Result<Self> {
        let sink = AppSink::builder()
            .caps(
                &gst::Caps::builder("video/x-raw")
                    .field("format", "BGRx")
                    .build(),
            )
            .max_buffers(1)
            .drop(true)
            .sync(true)
            .wait_on_eos(false)
            .enable_last_sample(true)
            .build();
        let player = gst::ElementFactory::make("playbin")
            .property("uri", gio::File::for_path(path).uri().as_str())
            .property_from_str("flags", "video")
            .property("video-sink", &sink)
            .build()
            .map_err(|e| e.to_string())?;
        let bus = player.bus().ok_or("找不到画中画播放器")?;
        let result = Self {
            player,
            bus,
            sink,
            waiting: true,
            target: None,
        };
        result
            .player
            .set_state(gst::State::Paused)
            .map_err(|e| e.to_string())?;
        Ok(result)
    }

    fn sync(&mut self, time: f64, rate: f64, play: bool) -> Result<bool> {
        let mut changed = false;
        while let Some(msg) = self.bus.pop() {
            match msg.view() {
                gst::MessageView::AsyncDone(_) => {
                    self.waiting = false;
                    changed = true;
                }
                gst::MessageView::Error(e) => {
                    return Err(format!("画中画解码失败 · {}", e.error()))
                }
                _ => {}
            }
        }
        if self.waiting {
            return Ok(false);
        }
        let seek = match self.target {
            None => true,
            Some((_, previous_rate, was_playing, _))
                if rate != previous_rate || play != was_playing =>
            {
                true
            }
            Some((at, _, _, _)) if !play => (time - at).abs() > 1e-7,
            Some((_, _, _, last)) => {
                last.elapsed() > Duration::from_millis(350)
                    && self
                        .player
                        .query_position::<gst::ClockTime>()
                        .is_some_and(|t| {
                            (time - t.nseconds() as f64 / 1e9).abs() > 0.12 * rate.max(1.)
                        })
            }
        };
        if seek {
            if !play {
                self.player
                    .set_state(gst::State::Paused)
                    .map_err(|e| e.to_string())?;
            }
            self.player
                .seek(
                    rate,
                    gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                    gst::SeekType::Set,
                    gst::ClockTime::from_nseconds((time * 1e9).round() as u64),
                    gst::SeekType::None,
                    gst::ClockTime::NONE,
                )
                .map_err(|_| "画中画视频无法定位")?;
            if play {
                self.player
                    .set_state(gst::State::Playing)
                    .map_err(|e| e.to_string())?;
            }
            self.target = Some((time, rate, play, Instant::now()));
            self.waiting = true;
            changed = true;
        }
        Ok(changed)
    }

    fn frame(&self) -> Option<ImageSurface> {
        if self.waiting || self.target.is_none() {
            return None;
        }
        let sample = self.sink.property::<Option<gst::Sample>>("last-sample")?;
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
pub(crate) struct Layers(HashMap<usize, (PathBuf, Option<Decoder>)>);

fn active(v: &VideoClip, time: f64) -> bool {
    v.opacity > 0. && time >= v.start && time < v.end
}

impl Layers {
    pub(crate) fn sync(&mut self, p: &Project, time: f64, play: bool, rate: f64) -> Result<bool> {
        self.0.retain(|&i, (path, _)| {
            p.video_clips
                .get(i)
                .is_some_and(|v| active(v, time) && v.path == *path)
        });
        let mut changed = false;
        for (i, v) in p
            .video_clips
            .iter()
            .enumerate()
            .filter(|(_, v)| active(v, time))
        {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.0.entry(i) {
                let (_, decoder) = slot.insert((v.path.clone(), None));
                v.validate(&p.root, p.duration())?;
                *decoder = Some(Decoder::open(&v.path)?);
            }
            let Some((_, decoder)) = self.0.get_mut(&i) else {
                continue;
            };
            if let Some(player) = decoder {
                match player.sync(v.source_time(time), v.speed * rate, play) {
                    Ok(updated) => changed |= updated,
                    Err(error) => {
                        *decoder = None;
                        return Err(error);
                    }
                }
            }
        }
        Ok(changed)
    }

    pub(crate) fn paint(&self, cr: &Context, p: &Project, time: f64, (x, y, w, h): Rect) {
        for (i, v) in p
            .video_clips
            .iter()
            .enumerate()
            .filter(|(_, v)| active(v, time))
        {
            let Some((path, Some(player))) = self.0.get(&i) else {
                continue;
            };
            if path != &v.path {
                continue;
            }
            let Some(image) = player.frame() else {
                continue;
            };
            let _ = cr.save();
            cr.translate(x + w * v.x, y + h * v.y);
            cr.scale(
                w * v.width / f64::from(image.width()),
                h * v.height / f64::from(image.height()),
            );
            let _ = cr.set_source_surface(&image, 0., 0.);
            let _ = cr.paint_with_alpha(v.opacity);
            let _ = cr.restore();
        }
    }
}

impl Editor {
    pub(super) fn sync_video_layers(&mut self) {
        let playing = self.preview.playing && !self.preview.streams.iter().any(|s| s.waiting);
        match self.video_layers.sync(
            &self.project,
            self.preview_time(),
            playing,
            self.playback_rate,
        ) {
            Ok(true) => self.viewer.queue_draw(),
            Err(error) => self.note(&error),
            _ => {}
        }
    }

    fn import_overlay(&mut self) {
        if self.locked_tracks.contains(&Tab::Video) {
            self.note("请先解锁画中画轨");
            return;
        }
        let Some(path) = self.pick("选择画中画视频（静音）", None) else {
            return;
        };
        let at = self.position.min((self.project.duration() - 0.25).max(0.));
        self.start_job(path, Work::Video(at), self.project.as_ref().clone());
    }

    pub(super) fn video_fields(&self) {
        let (h, panel, side) = (&self.handle, &self.panel, &self.inspector);
        heading(panel, "画中画");
        panel.add(&button(h, "＋  添加视频", Self::import_overlay));
        panel.add(&label("仅使用画面，不混入素材声音。"));
        for (i, v) in self.project.video_clips.iter().enumerate() {
            let time = v.start;
            let name = v.path.file_name().unwrap_or_default().to_string_lossy();
            self.list_item(
                &format!("{}  {}", clock(time), name),
                self.selected == Some(i),
                move |editor| {
                    editor.seek(time, false);
                    editor.tab(Tab::Video, Some(i));
                },
            );
        }
        let Some(i) = self.selected else {
            side.add(&label("在左侧添加或选择视频。"));
            return;
        };
        let Some(v) = self.project.video_clips.get(i) else {
            return;
        };
        heading(side, "视频画中画");
        let duration = self.project.duration();
        let start = spin(side, "开始 (秒)", v.start, 0., duration, 0.1, 3);
        let end = spin(side, "结束 (秒)", v.end, 0., duration, 0.1, 3);
        let source = spin(
            side,
            "素材起点 (秒)",
            v.source_start,
            0.,
            v.source_file_end,
            0.1,
            3,
        );
        side.add(&label(&format!("素材总时长 {:.3} 秒", v.source_file_end)));
        let speed = spin(side, "倍速", v.speed, 0.25, 100., 0.25, 2);
        let opacity = spin(side, "不透明度 (%)", v.opacity * 100., 0., 100., 1., 1);
        let fields = self.region_fields([v.x, v.y, v.width, v.height]);
        primary(h, side, "应用画中画", move |editor| {
            let [x, y, width, height] = fields.each_ref().map(|v| v.value() / 100.);
            let start = start.value();
            editor.edit(start, |p| {
                let clip = p.video_clips.get_mut(i).ok_or("视频片段已变更")?;
                *clip = VideoClip {
                    start,
                    end: end.value(),
                    source_start: source.value(),
                    speed: speed.value(),
                    opacity: opacity.value() / 100.,
                    x,
                    y,
                    width,
                    height,
                    ..clip.clone()
                };
                Ok(())
            });
            if editor.selected.is_none() {
                editor.tab(Tab::Video, Some(i));
            }
        });
        side.add(&button(h, "删除画中画", Self::delete));
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/VideoInspectorTests.rs"]
mod tests;
