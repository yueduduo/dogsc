//! Decode a bounded set of frames on a separate muted GStreamer pipeline.
//! The GTK thread never waits for a seek and only requests visible cells.
use super::*;
use std::collections::HashSet;

#[path = "TimelineWaveform.rs"]
pub(super) mod waveform;

// One native 2× film tile. The image cache stays below 24 MiB at 192 frames.
const WIDTH: i32 = 236;
const HEIGHT: i32 = 132;
const STRIDE: i32 = WIDTH * 4;
const FRAME_BYTES: usize = (STRIDE * HEIGHT) as usize;

/// Round shared edges in backing pixels. Cropping to the source aspect keeps
/// a portrait or ultrawide recording undistorted inside the film strip.
pub(super) fn paint_tile(cr: &Context, image: &ImageSurface, rect: Rect, aspect: f64) {
    let (x, y, w, h) = rect;
    let scale = cr.target().device_scale().0.max(1.);
    let origin = cr.user_to_device(0., 0.).0;
    let snap = |x: f64| ((origin + x) * scale).round() / scale - origin;
    let left = snap(x);
    let right = snap(x + w);
    let sw = w.max(h * aspect);
    let sh = h.max(w / aspect);
    let _ = cr.save();
    cr.rectangle(left, y.floor(), right - left, (y + h).ceil() - y.floor());
    cr.clip();
    cr.translate(x + (w - sw) / 2., y + (h - sh) / 2.);
    cr.scale(sw / image.width() as f64, sh / image.height() as f64);
    let _ = cr.set_source_surface(image, 0., 0.);
    cr.source().set_extend(cairo::Extend::Pad);
    let _ = cr.paint();
    let _ = cr.restore();
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    path: PathBuf,
    time_ms: u64,
}

struct Decoder {
    path: PathBuf,
    player: gst::Element,
    sink: AppSink,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.player.set_state(gst::State::Null);
    }
}

impl Decoder {
    fn open(path: &Path) -> Option<Self> {
        let player = gst::ElementFactory::make("playbin")
            .property("uri", gio::File::for_path(path).uri().as_str())
            .build()
            .ok()?;
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "BGRx")
            .field("width", WIDTH)
            .field("height", HEIGHT)
            .build();
        let sink = AppSink::builder()
            .caps(&caps)
            .max_buffers(1)
            .drop(true)
            .sync(false)
            .wait_on_eos(false)
            .build();
        player.set_property("video-sink", &sink);
        player.set_property(
            "audio-sink",
            gst::ElementFactory::make("fakesink").build().ok()?,
        );
        player.set_property("mute", true);
        let reader = Self {
            path: path.to_owned(),
            player,
            sink,
        };
        reader.player.set_state(gst::State::Paused).ok()?;
        reader
            .sink
            .try_pull_preroll(gst::ClockTime::from_seconds(3))?;
        Some(reader)
    }

    fn read(&self, time_ms: u64) -> Option<Vec<u8>> {
        self.player
            .seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::ClockTime::from_mseconds(time_ms),
            )
            .ok()?;
        let sample = self
            .sink
            .try_pull_preroll(gst::ClockTime::from_seconds(2))?;
        let bytes = sample.buffer()?.map_readable().ok()?;
        Some(bytes.as_slice().get(..FRAME_BYTES)?.to_vec())
    }
}

pub(crate) struct Thumbnails {
    pub(super) waves: waveform::Waveforms,
    frames: VecDeque<(Key, Option<ImageSurface>)>,
    pending: HashSet<Key>,
    requests: mpsc::SyncSender<Key>,
    results: mpsc::Receiver<(Key, Option<Vec<u8>>)>,
}

impl Thumbnails {
    pub(crate) fn new() -> Self {
        let (requests, rx) = mpsc::sync_channel::<Key>(16);
        let (updates, results) = mpsc::channel();
        thread::spawn(move || {
            let mut current: Option<Decoder> = None;
            while let Ok(key) = rx.recv() {
                if current.as_ref().is_none_or(|d| d.path != key.path) {
                    current = Decoder::open(&key.path);
                }
                let data = current.as_ref().and_then(|d| d.read(key.time_ms));
                if updates.send((key, data)).is_err() {
                    break;
                }
            }
        });
        Self {
            waves: waveform::Waveforms::new(),
            frames: VecDeque::new(),
            pending: HashSet::new(),
            requests,
            results,
        }
    }

    pub(crate) fn poll(&mut self) -> bool {
        let mut changed = self.waves.poll();
        while let Ok((key, data)) = self.results.try_recv() {
            let image = data.and_then(|bytes| {
                ImageSurface::create_for_data(bytes, Format::Rgb24, WIDTH, HEIGHT, STRIDE).ok()
            });
            self.pending.remove(&key);
            self.frames.push_back((key, image));
            if self.frames.len() > 192 {
                self.frames.pop_front();
            }
            changed = true;
        }
        changed
    }

    pub(super) fn request(&mut self, path: &Path, time: f64) -> Option<&ImageSurface> {
        let key = Key {
            path: path.to_owned(),
            time_ms: (time * 1000.).floor() as u64,
        };
        if let Some((_, frame)) = self.frames.iter().find(|(k, _)| *k == key) {
            return frame.as_ref();
        }
        if !self.pending.contains(&key) && self.requests.try_send(key.clone()).is_ok() {
            self.pending.insert(key);
        }
        None
    }

    #[cfg(test)]
    pub(super) fn count(&self) -> usize {
        self.frames
            .iter()
            .filter(|(_, image)| image.is_some())
            .count()
    }
}
