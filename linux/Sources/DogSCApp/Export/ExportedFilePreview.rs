//! Isolated playback of the published file, including audio-only M4A.
//! Returning to the editor never changes its playhead or audio routing.
use super::*;

pub(crate) struct Player {
    stream: gst::Element,
    sink: AppSink,
    bus: gst::Bus,
    pub(crate) playing: bool,
}

impl Player {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let sink = AppSink::builder()
            .caps(
                &gst::Caps::builder("video/x-raw")
                    .field("format", "BGRx")
                    .build(),
            )
            .max_buffers(1)
            .drop(true)
            .wait_on_eos(false)
            .sync(true)
            .enable_last_sample(true)
            .build();
        let stream = gst::ElementFactory::make("playbin")
            .property("uri", gio::File::for_path(path).uri().as_str())
            .property("video-sink", &sink)
            .build()
            .map_err(|e| e.to_string())?;
        #[cfg(test)]
        stream.set_property(
            "audio-sink",
            gst::ElementFactory::make("fakesink")
                .property("sync", true)
                .build()
                .unwrap(),
        );
        let bus = stream.bus().ok_or("无法打开成片预览")?;
        let player = Self {
            stream,
            sink,
            bus,
            playing: false,
        };
        player
            .stream
            .set_state(gst::State::Paused)
            .map_err(|e| e.to_string())?;
        Ok(player)
    }

    pub(crate) fn play(&mut self, on: bool) -> Result<()> {
        self.stream
            .set_state(if on {
                gst::State::Playing
            } else {
                gst::State::Paused
            })
            .map_err(|e| e.to_string())?;
        self.playing = on;
        Ok(())
    }

    pub(crate) fn seek(&self, time: f64) -> Result<()> {
        self.stream
            .seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::ClockTime::from_nseconds((time * 1e9) as u64),
            )
            .map_err(|e| e.to_string())
    }

    pub(crate) fn poll(&mut self) -> Result<Option<f64>> {
        let mut refreshed = self.playing;
        while let Some(m) = self.bus.pop() {
            match m.view() {
                gst::MessageView::AsyncDone(_) => refreshed = true,
                gst::MessageView::Eos(_) => {
                    self.play(false)?;
                    self.seek(0.)?;
                    return Ok(Some(0.));
                }
                gst::MessageView::Error(error) => {
                    return Err(format!("成片预览失败 · {}", error.error()))
                }
                _ => {}
            }
        }
        Ok(if refreshed {
            self.stream
                .query_position::<gst::ClockTime>()
                .map(|v| v.nseconds() as f64 / 1e9)
        } else {
            None
        })
    }

    pub(crate) fn frame(&self) -> Option<ImageSurface> {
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

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.stream.set_state(gst::State::Null);
    }
}
