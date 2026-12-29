//! Subtitle-only acoustic evidence. The output clock, gain and edit points
//! come from the existing renderer. We never assign a word to another cue.
use super::*;
use std::io::BufReader;

const STEP: f64 = 0.01;
const HOP: usize = 160;
const BAD_WAVE: &str = "无法读取口播音频。";
const NO_SIGNAL: &str = "没有检测到持续的可听声音，请检查音轨和静音设置。";

#[derive(Debug)]
struct Pause {
    from: usize,
    to: usize,
    quiet: usize,
}

#[derive(Debug)]
pub(super) struct Evidence {
    pauses: Vec<Pause>,
    frames: usize,
}

fn percentile(sorted: &[f32], percent: usize) -> f32 {
    sorted[(sorted.len() - 1) * percent / 100]
}

/// The file is generated privately by FFmpeg at a fixed mono 16 kHz s16le
/// format. Walk the RIFF chunks because WAV metadata varies across builds.
fn samples(path: &Path, cancel: &AtomicBool) -> Result<Vec<f32>> {
    let mut file = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
    let mut riff = [0; 12];
    file.read_exact(&mut riff).map_err(|_| BAD_WAVE)?;
    if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
        return Err(BAD_WAVE.into());
    }
    let mut remaining = loop {
        let mut header = [0; 8];
        file.read_exact(&mut header).map_err(|_| BAD_WAVE)?;
        let size = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
        if &header[..4] == b"data" {
            break size;
        }
        file.seek(SeekFrom::Current((size + size % 2) as i64))
            .map_err(|_| BAD_WAVE)?;
    };
    let mut levels = Vec::new();
    let mut buf = [0; HOP * 2];
    while remaining >= buf.len() {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        file.read_exact(&mut buf).map_err(|_| BAD_WAVE)?;
        remaining -= buf.len();
        let sum = buf
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| {
                let sample = i16::from_le_bytes(*v) as f32 / 32768.;
                sample * sample
            })
            .sum::<f32>();
        levels.push(10. * (sum / HOP as f32).max(1e-12).log10());
    }
    Ok(levels)
}

impl Evidence {
    pub(super) fn measure(path: &Path, cancel: &AtomicBool) -> Result<Self> {
        Self::analyze(&samples(path, cancel)?, cancel)
    }

    pub(super) fn analyze(levels: &[f32], cancel: &AtomicBool) -> Result<Self> {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        // A lone impulse or an empty recording must not produce captions
        // through recognizer hallucination, nor a supposed correction.
        if !levels
            .windows(5)
            .any(|window| window.iter().all(|db| *db > -60.))
        {
            return Err(NO_SIGNAL.into());
        }
        let n = levels.len();
        let mut sorted: Vec<_> = levels.iter().copied().step_by((n / 6000).max(1)).collect();
        sorted.sort_unstable_by(f32::total_cmp);
        let floor = percentile(&sorted, 15);
        let peak = percentile(&sorted, 90);
        let reference = if peak - floor >= 12. {
            Some(peak)
        } else {
            // Sparse narration. 1s of evidence above the recording floor
            // is required before extrapolating into long, quiet stretches.
            let mut active: Vec<_> = levels
                .iter()
                .copied()
                .filter(|&db| db >= floor + 12.)
                .collect();
            active.sort_unstable_by(f32::total_cmp);
            (active.len() >= 100).then(|| percentile(&active, 75))
        };
        let mut pauses: Vec<Pause> = Vec::new();
        let mut open = None;
        let mut threshold = -65.;
        for i in 0..=n {
            if i < n && i.is_multiple_of(100) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(CANCELLED.into());
                }
                // As in SpeechAcousticEvidence.swift, sample a 1s block
                // against 2.5s of context on either side.
                let mut window = levels[i.saturating_sub(250)..(i + 350).min(n)].to_vec();
                window.sort_unstable_by(f32::total_cmp);
                let local_floor = percentile(&window, 15);
                let local_peak = percentile(&window, 90);
                let contrast = local_peak - local_floor;
                threshold = if contrast >= 12. {
                    (local_floor + 10.).min(local_peak - 10.).clamp(-65., -38.)
                } else if let Some(r) =
                    reference.filter(|&r| local_peak <= (floor + 10.).min(r - 12.))
                {
                    (local_floor.max(floor) + 10.)
                        .min(r - 10.)
                        .clamp(-65., -38.)
                } else {
                    -65.
                };
                if let Some(r) = reference.filter(|&r| r - floor >= 22.) {
                    let local = contrast >= 12.
                        && (local_peak > r - 14. || (contrast >= 18. && local_peak >= -50.));
                    let voice = if local { r.min(local_peak) } else { r };
                    threshold = threshold.max((-40f32).min(voice - 13.));
                }
            }
            if i < n && levels[i] <= threshold {
                open.get_or_insert(i);
            } else if let Some(from) = open.take().filter(|start| i - start >= 4) {
                let quiet = i - from;
                if let Some(last) = pauses.last_mut() {
                    let tolerance = if last.to - last.from >= 8 && quiet >= 8 {
                        4
                    } else {
                        2
                    };
                    if from - last.to <= tolerance
                        && 100 * (last.quiet + quiet) >= 85 * (i - last.from)
                    {
                        last.to = i;
                        last.quiet += quiet;
                        continue;
                    }
                }
                pauses.push(Pause { from, to: i, quiet });
            }
        }
        Ok(Self { pauses, frames: n })
    }

    pub(super) fn fully_quiet(&self, cue: &Cue) -> bool {
        let i = self
            .pauses
            .partition_point(|p| p.to as f64 * STEP <= cue.start);
        self.pauses.get(i).is_some_and(|p| {
            p.from as f64 * STEP <= cue.start + 0.011 && p.to as f64 * STEP >= cue.end - 0.011
        })
    }

    /// Existing cues use only measured leading/trailing silence. Interior
    /// quiet is left intact and the last 20 ms remain as a tail.
    pub(super) fn settled(&self, cue: &Cue) -> Cue {
        let mut result = cue.clone();
        let first = self
            .pauses
            .partition_point(|p| p.to as f64 * STEP <= cue.start);
        let end = self
            .pauses
            .partition_point(|p| (p.from as f64) * STEP < cue.end);
        let Some(groups) = self.pauses.get(first..end) else {
            return result;
        };
        if let Some(p) = groups.first() {
            let onset = p.to as f64 * STEP;
            if p.from as f64 * STEP <= cue.start + 0.011
                && onset > cue.start + 0.03
                && onset < cue.end - 0.03
            {
                result.start = onset;
            }
        }
        if let Some(p) = groups.last() {
            let offset = p.from as f64 * STEP;
            if p.to < self.frames && p.to as f64 * STEP < cue.end - 0.011 {
                return result;
            }
            if offset < cue.end - 0.03 && offset > result.start + 0.03 {
                result.end = cue.end.min(offset + 0.02);
            }
        }
        result
    }
}
