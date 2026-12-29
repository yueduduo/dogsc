//! Build a disposable interaction track from the current edit. Never insert
//! derived clips into the project: a cut, speed edit or deleted zoom must
//! change both preview and export without touching the user's audio layers.
use crate::project::{Project, Result};
use serde::{Deserialize, Serialize};
use std::{
    io::{Seek, SeekFrom, Write},
    sync::LazyLock,
};
use tempfile::NamedTempFile;

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub motion_sounds: bool,
    pub click_sounds: bool,
    pub sound_mix: SoundMix,
}

impl<'de> Deserialize<'de> for Settings {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(deserializer)?;
        let motion_sounds = v["motionSounds"] == true;
        let click_sounds = v["clickSounds"] == true;
        let mut m = SoundMix::default();
        let saved = &v["soundMix"];
        if saved.is_object() {
            let choice = |field: &str, names: &[&str], default: String| {
                saved[field]
                    .as_str()
                    .filter(|name| names.contains(name))
                    .map(String::from)
                    .unwrap_or(default)
            };
            let level =
                |field: &str, default: f64| saved[field].as_f64().unwrap_or(default).clamp(0., 1.);
            m.motion = choice("motion", &["bass", "original"], m.motion);
            m.click = choice("click", &["quiet", "crisp", "trackpad"], m.click);
            m.typing = choice(
                "typing",
                &["felt", "walnut", "laptop", "typewriter"],
                m.typing,
            );
            m.motion_volume = level("motionVolume", m.motion_volume);
            m.click_volume = level("clickVolume", m.click_volume);
            m.typing_volume = level("typingVolume", m.typing_volume);
        } else {
            // Older Mac projects had a single fader and omitted its default.
            let legacy = |active: bool, default: f64| {
                v["interactionVolume"]
                    .as_f64()
                    .unwrap_or(if active { 0.32 } else { default })
                    .clamp(0., 1.)
            };
            m.motion_volume = legacy(motion_sounds, m.motion_volume);
            m.click_volume = legacy(click_sounds, m.click_volume);
            m.typing_volume = legacy(v["typingSounds"] == true, m.typing_volume);
            if motion_sounds {
                m.motion = "original".into()
            }
            if v["typingSounds"] == true {
                m.typing = "felt".into();
                m.typing_volume *= 0.28 / 0.69
            }
        }
        Ok(Self {
            motion_sounds,
            click_sounds,
            sound_mix: m,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SoundMix {
    pub motion: String,
    pub click: String,
    pub motion_volume: f64,
    pub click_volume: f64,
    // Round-trip Mac preferences without collecting any keyboard events.
    pub typing: String,
    pub typing_volume: f64,
}

impl Default for SoundMix {
    fn default() -> Self {
        Self {
            motion: "bass".into(),
            click: "quiet".into(),
            motion_volume: 0.55,
            click_volume: 0.4,
            typing: "walnut".into(),
            typing_volume: 0.45,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        let mix = &self.sound_mix;
        if !(0.0..=1.).contains(&mix.motion_volume) || !(0.0..=1.).contains(&mix.click_volume) {
            return Err("点击与运镜音量必须介于 0 和 1 之间。".into());
        }
        Ok(())
    }
}

const RATE: usize = 24000;
const FRAME_BYTES: usize = 4;

// Upstream InteractionSoundSamples.swift stores interleaved 24 kHz stereo
// Int16 LE takes. Explicit file names keep the build independent of a
// user's sound library. No soundtrack or keyboard samples are embedded.
macro_rules! bank {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../Resources/Support/Soundtrack/Interaction/",
            $name,
            ".pcm"
        ))
    };
}

#[derive(Clone, Copy)]
struct Take {
    pcm: &'static [u8],
    lead: usize,
}

fn clicks(bytes: &'static [u8]) -> [Take; 2] {
    let (a, b) = bytes.split_at(bytes.len() / 2);
    [a, b].map(|pcm| {
        let mut lead = 0;
        let mut peak = 0;
        for (i, pair) in pcm.as_chunks::<2>().0.iter().enumerate() {
            let value = i16::from_le_bytes(*pair).unsigned_abs();
            if value > peak {
                peak = value;
                lead = i / 2;
            }
        }
        Take { pcm, lead }
    })
}

static QUIET: LazyLock<[Take; 2]> = LazyLock::new(|| clicks(bank!("QuietSwitch")));
static CRISP: LazyLock<[Take; 2]> = LazyLock::new(|| clicks(bank!("CrispSwitch")));
static TRACKPAD: LazyLock<[Take; 2]> = LazyLock::new(|| clicks(bank!("Trackpad")));
const PUSH: Take = Take {
    pcm: bank!("BassPush"),
    lead: 12363,
};
const RETURN: Take = Take {
    pcm: bank!("BassReturn"),
    lead: 6688,
};

fn click_take(name: &str, time: f64) -> Take {
    let bank = match name {
        "trackpad" => &TRACKPAD,
        "crisp" => &CRISP,
        _ => &QUIET,
    };
    let phase = (time * 1000.).round() * 0.61803398875;
    bank[(phase.fract() * 2.) as usize]
}

#[derive(Clone, Copy)]
struct Cue {
    start: i64,
    take: Take,
    gain: f32,
}

impl Cue {
    fn new(at: f64, take: Take, volume: f64) -> Self {
        Self {
            start: (at * RATE as f64).round() as i64 - take.lead as i64,
            take,
            gain: volume as f32,
        }
    }
    fn end(&self) -> i64 {
        self.start + (self.take.pcm.len() / FRAME_BYTES) as i64
    }
}

fn plan(project: &Project) -> Vec<Cue> {
    let settings = &project.interaction;
    let mix = &settings.sound_mix;
    let mut cues = vec![];
    if settings.click_sounds && mix.click_volume > 0. {
        let mut offset = 0.;
        let mut last = f64::NEG_INFINITY;
        for segment in &project.segments {
            let clicks = &project.sources[segment.source].clicks;
            let begin = clicks.partition_point(|v| v.0 < segment.start);
            for &(time, _, _) in &clicks[begin..] {
                if time >= segment.start + segment.duration {
                    break;
                }
                let at = offset + (time - segment.start) / segment.speed;
                let gap = at - last;
                if gap < 0.115 {
                    continue;
                }
                let level = if gap < 0.36 { 0.30 / 0.52 } else { 1. };
                cues.push(Cue::new(
                    at,
                    click_take(&mix.click, at),
                    mix.click_volume * level,
                ));
                last = at;
            }
            offset += segment.length();
        }
    }
    if settings.motion_sounds && mix.motion_volume > 0. {
        let mut zooms = project.zooms.clone();
        zooms.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut events = Vec::<(f64, Cue)>::new();
        let mut movement = |time: f64, length: f64, change: f64| {
            if length < 0.10 || change.abs() < 0.11 || change.abs() / length < 0.085 {
                return;
            }
            let gain = (0.38 + change.abs()).min(1.) * (1.25 / length).min(1.) * mix.motion_volume;
            let at = time + length * 0.5;
            let cue = Cue::new(at, if change > 0. { PUSH } else { RETURN }, gain);
            if let Some(last) = events.last_mut().filter(|(time, _)| at - *time < 0.48) {
                if cue.gain > last.1.gain {
                    *last = (at, cue)
                }
            } else {
                events.push((at, cue))
            }
        };
        for (i, z) in zooms.iter().enumerate() {
            let (enter, exit) = crate::motion::transitions(&zooms, i);
            let from = if i > 0 && (zooms[i - 1].end - z.start).abs() < 1e-6 {
                zooms[i - 1].scale
            } else {
                1.
            };
            movement(z.start, enter, (z.scale / from).ln());
            movement(z.end - exit, exit, -z.scale.ln());
        }
        cues.extend(events.into_iter().map(|(_, cue)| cue));
    }
    cues.sort_by_key(|c| c.start);
    cues
}

fn io_error(e: std::io::Error) -> String {
    format!("无法写入操作音效 · {e}")
}

// Leave silent ranges as sparse holes. Memory consumption depends on the
// number of events, not the length of the recording or the first click time.
fn write_layer(cues: &[Cue], duration: f64) -> Result<NamedTempFile> {
    let frames = (duration * RATE as f64).floor() as i64;
    if frames <= 0 || frames > (u32::MAX as i64 - 36) / 4 {
        return Err("操作音效超出 WAV 文件时长限制。".into());
    }
    let bytes = frames as u32 * 4;
    let mut file = tempfile::Builder::new()
        .prefix("dogsc-interaction-")
        .suffix(".wav")
        .tempfile()
        .map_err(io_error)?;
    let mut header =
        b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\0\0\0\0\0\0\0\0\x04\0\x10\0data\0\0\0\0"
            .to_vec();
    header[4..8].copy_from_slice(&(bytes + 36).to_le_bytes());
    header[24..28].copy_from_slice(&(RATE as u32).to_le_bytes());
    header[28..32].copy_from_slice(&((RATE * FRAME_BYTES) as u32).to_le_bytes());
    header[40..44].copy_from_slice(&bytes.to_le_bytes());
    file.write_all(&header).map_err(io_error)?;
    file.as_file()
        .set_len(44 + u64::from(bytes))
        .map_err(io_error)?;
    let mut first = 0;
    let mut begin = 0;
    const BLOCK: i64 = 4096;
    let mut mix = vec![0f32; BLOCK as usize * 2];
    let mut data = Vec::with_capacity(BLOCK as usize * 4);
    while first < cues.len() && begin < frames {
        begin = begin.max(cues[first].start);
        if begin >= frames {
            break;
        }
        let end = (begin + BLOCK).min(frames);
        mix.fill(0.);
        for cue in &cues[first..] {
            if cue.start >= end {
                break;
            }
            let low = begin.max(cue.start);
            let high = end.min(cue.end());
            if low >= high {
                continue;
            }
            let start = (low - cue.start) as usize * 4;
            let stop = (high - cue.start) as usize * 4;
            let pcm = cue.take.pcm[start..stop].as_chunks::<2>().0;
            for (dst, sample) in mix[(low - begin) as usize * 2..].iter_mut().zip(pcm) {
                *dst += i16::from_le_bytes(*sample) as f32 * cue.gain;
            }
        }
        data.clear();
        for &raw in &mix[..(end - begin) as usize * 2] {
            let sample = raw / 32768.;
            let excess = (sample.abs() - 0.8).max(0.);
            let limited = if excess > 0. {
                (0.8 + excess / (1. + 5. * excess)).copysign(sample)
            } else {
                sample
            };
            data.extend_from_slice(&((limited * 32768.).round() as i16).to_le_bytes());
        }
        file.seek(SeekFrom::Start(44 + begin as u64 * 4))
            .map_err(io_error)?;
        file.write_all(&data).map_err(io_error)?;
        begin = end;
        while first < cues.len() && cues[first].end() <= begin {
            first += 1
        }
    }
    Ok(file)
}

pub fn layer(project: &Project) -> Result<Option<NamedTempFile>> {
    project.interaction.validate()?;
    let cues = plan(project);
    if cues.is_empty() {
        return Ok(None);
    }
    write_layer(&cues, project.duration()).map(Some)
}

pub(crate) fn audition(click: Option<&str>, volume: f64) -> Result<NamedTempFile> {
    if let Some(name) = click {
        let cue = Cue::new(0.12, click_take(name, 0.12), volume);
        write_layer(&[cue], 0.4)
    } else {
        write_layer(
            &[Cue::new(0.55, PUSH, volume), Cue::new(1.3, RETURN, volume)],
            1.8,
        )
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/InteractionSoundTests.rs"]
mod tests;
