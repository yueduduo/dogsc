//! Meter-only input for the setup panel. Audio flows to a GStreamer
//! fakesink, never to a file, speaker or editor. During a recording this
//! pipeline is stopped and FFmpeg reports levels from the actual take.
use crate::{capture, project::Result};
use gstreamer::{self as gst, prelude::*};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

const SAMPLES: usize = 44;
struct Preview {
    pipeline: gst::Pipeline,
    source: gst::Element,
    bus: gst::Bus,
    device: String,
    last_packet: Instant,
}

impl Drop for Preview {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}
impl Preview {
    fn start(name: &str) -> Result<Self> {
        gst::init().map_err(|e| e.to_string())?;
        let pipeline = gst::parse_launch(
            "pulsesrc name=mic client-name=DogSC buffer-time=100000 latency-time=20000 ! \
             audioconvert dithering=none ! audio/x-raw,format=S16LE,channels=1 ! \
             level interval=50000000 ! fakesink sync=false enable-last-sample=false",
        )
        .map_err(|_| "无法预览麦克风，请检查 GStreamer PulseAudio 插件。")?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "无法创建麦克风电平管线。")?;
        let source = pipeline.by_name("mic").ok_or("未安装 PulseAudio 插件。")?;
        source.set_property("device", name);
        let preview = Self {
            bus: pipeline.bus().ok_or("无法打开麦克风。")?,
            pipeline,
            source,
            device: name.to_owned(),
            last_packet: Instant::now(),
        };
        preview
            .pipeline
            .set_state(gst::State::Playing)
            .map_err(|_| "无法连接所选麦克风。")?;
        Ok(preview)
    }
    fn poll(&mut self, now: Instant) -> Result<f32> {
        let mut current = 0f32;
        while let Some(msg) = self.bus.pop() {
            match msg.view() {
                gst::MessageView::Error(_) | gst::MessageView::Eos(_) => {
                    return Err("麦克风已断开，请重新选择。".into());
                }
                gst::MessageView::Element(element) => {
                    let Some(data) = element.structure().filter(|s| s.name() == "level") else {
                        continue;
                    };
                    let level = data
                        .get::<glib::ValueArray>("rms")
                        .ok()
                        .and_then(|v| v.first().and_then(|n| n.get::<f64>().ok()))
                        .ok_or("无法读取麦克风电平。")?;
                    self.last_packet = now;
                    current = current.max(capture::microphone_level(level) as f32);
                }
                _ => (),
            }
        }
        // PulseAudio can rescue a stream to a new device on USB unplug.
        // Never follow a move to a microphone the user didn't select.
        if self
            .source
            .property::<Option<String>>("current-device")
            .is_some_and(|device| !device.is_empty() && device != self.device)
        {
            return Err("麦克风输入已变更，请重新选择。".into());
        }
        if now.saturating_duration_since(self.last_packet) >= Duration::from_secs(5) {
            return Err("未收到麦克风数据，请重新选择设备。".into());
        }
        Ok(current)
    }
}

#[derive(Default, PartialEq)]
struct Catalog {
    devices: Vec<String>,
    default: Option<String>,
}

pub(super) struct InputMeter {
    preview: Option<Preview>,
    pub value: f32,
    pub samples: [f32; SAMPLES],
    catalog: Catalog,
    preferred: Option<String>,
    refresh: Option<Receiver<Catalog>>,
    pub next_refresh: Instant,
    pub loading: bool,
}
impl Default for InputMeter {
    fn default() -> Self {
        Self {
            preview: None,
            value: 0.,
            samples: [0.; SAMPLES],
            catalog: Catalog::default(),
            preferred: None,
            refresh: None,
            next_refresh: Instant::now(),
            loading: false,
        }
    }
}
impl InputMeter {
    pub fn devices(&self) -> &[String] {
        &self.catalog.devices
    }
    pub fn preferred(&self) -> Option<String> {
        self.preferred
            .as_ref()
            .filter(|id| self.devices().contains(id))
            .or(self.catalog.default.as_ref())
            .or_else(|| self.devices().first())
            .cloned()
    }
    pub fn monitoring(&self) -> bool {
        self.preview.is_some()
    }
    pub fn stop(&mut self) {
        self.preview = None;
        self.samples.fill(0.);
        self.value = 0.;
    }
    pub fn dismiss(&mut self) {
        self.refresh = None;
        self.loading = false;
        self.stop();
    }
    pub fn select(&mut self, device: Option<&str>) -> Result<()> {
        self.stop();
        if let Some(name) = device {
            if !self.devices().iter().any(|id| id == name)
                || name.ends_with(".monitor")
                || name.is_empty()
            {
                return Err("未找到所选麦克风，请重新选择。".into());
            }
            self.preview = Some(Preview::start(name)?);
            self.preferred = Some(name.to_owned());
        }
        Ok(())
    }
    pub fn open(&mut self) {
        self.loading = self.catalog.devices.is_empty();
        self.request(Instant::now());
    }
    fn request(&mut self, now: Instant) {
        if self.refresh.is_some() {
            return;
        }
        self.next_refresh = now + Duration::from_secs(1);
        let (tx, rx) = mpsc::channel();
        self.refresh = Some(rx);
        // Enumeration must not block frame dispatch if PulseAudio is down.
        std::thread::spawn(move || {
            let devices = capture::audio_sources().0;
            let default = (!devices.is_empty())
                .then(capture::default_microphone)
                .flatten()
                .filter(|id| devices.contains(id));
            let _ = tx.send(Catalog { devices, default });
        });
    }
    pub fn refresh(&mut self, now: Instant, selected: Option<&str>) -> Result<bool> {
        if now >= self.next_refresh {
            self.request(now);
        }
        let Some(rx) = &self.refresh else {
            return Ok(false);
        };
        let next = match rx.try_recv() {
            Ok(devices) => devices,
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => Catalog::default(),
        };
        self.refresh = None;
        let changed = self.loading || next != self.catalog;
        self.loading = false;
        self.catalog = next;
        if let Some(name) = selected {
            if !self.devices().iter().any(|id| id == name) {
                self.stop();
                return Err("未找到所选麦克风，请重新选择。".into());
            }
            if self.preview.is_none() {
                self.select(Some(name))?;
                return Ok(true);
            }
        }
        Ok(changed)
    }
    pub fn tick(&mut self, now: Instant, wave: bool) -> Result<bool> {
        let Some(preview) = &mut self.preview else {
            return Ok(false);
        };
        let value = preview.poll(now)?;
        let changed = self.update(value);
        if wave {
            let last = self.samples[SAMPLES - 1];
            let changed = self.samples.iter().any(|&v| v != last) || last != self.value;
            self.samples.rotate_left(1);
            self.samples[SAMPLES - 1] = self.value;
            return Ok(changed);
        }
        Ok(changed)
    }
    pub fn update(&mut self, value: f32) -> bool {
        let level = value.max(self.value * 0.72).clamp(0., 1.);
        let next = if level < 0.002 { 0. } else { level };
        if next == self.value || (next > self.value && next - self.value < 0.002) {
            return false;
        }
        self.value = next;
        true
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/CaptureMicrophoneTests.rs"]
mod tests;
