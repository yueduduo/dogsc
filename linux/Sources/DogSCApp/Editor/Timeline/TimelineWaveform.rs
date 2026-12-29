//! Decode only visible source windows, off the GTK thread. One envelope is
//! reused across edits, zoom levels, and repeated uses of the same media.
use super::*;
use crate::project::{Segment, Source};
use std::process::Command;

const PAGE: usize = 120;
const RATE: usize = 160;
const BINS: usize = PAGE * RATE;
type Page = (PathBuf, usize);

pub(in crate::editor) fn channels(source: &Source) -> [Option<&Path>; 3] {
    [
        source.has_audio.then_some(source.video.as_path()),
        source.system.as_deref(),
        source.mic.as_deref(),
    ]
}

fn decode((path, index): &Page) -> Option<Vec<u8>> {
    let output = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-threads",
            "1",
            "-protocol_whitelist",
            "file",
            "-ss",
            &(index * PAGE).to_string(),
            "-i",
        ])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-t",
            &PAGE.to_string(),
            "-vn",
            "-ac",
            "1",
            "-ar",
            "8000",
            "-f",
            "s16le",
            "pipe:1",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(
        output
            .stdout
            .chunks(2 * 8000 / RATE)
            .take(BINS)
            .map(|block| {
                let peak = block
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|s| i16::from_le_bytes(*s).unsigned_abs())
                    .max()
                    .unwrap_or_default();
                (peak / 128).min(255) as u8
            })
            .collect(),
    )
}

pub(in crate::editor) struct Waveforms {
    pages: HashMap<Page, Vec<u8>>,
    order: VecDeque<Page>,
    pending: HashSet<Page>,
    requests: mpsc::SyncSender<Page>,
    results: mpsc::Receiver<(Page, Vec<u8>)>,
}

impl Waveforms {
    #[cfg(test)]
    pub(in crate::editor) fn ready(&self) -> bool {
        self.pages.values().any(|bins| bins.iter().any(|p| *p > 0))
    }

    pub(super) fn new() -> Self {
        let (requests, rx) = mpsc::sync_channel::<Page>(12);
        let (updates, results) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(page) = rx.recv() {
                let data = decode(&page).unwrap_or_default();
                if updates.send((page, data)).is_err() {
                    break;
                }
            }
        });
        Self {
            pages: HashMap::new(),
            order: VecDeque::new(),
            pending: HashSet::new(),
            requests,
            results,
        }
    }

    pub(super) fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok((page, data)) = self.results.try_recv() {
            self.pending.remove(&page);
            self.order.push_back(page.clone());
            self.pages.insert(page, data);
            // 256 two-minute mono envelopes occupy less than 5 MiB.
            if self.pages.len() > 256 {
                if let Some(old) = self.order.pop_front() {
                    self.pages.remove(&old);
                }
            }
            changed = true;
        }
        changed
    }

    fn peaks(&mut self, path: &Path, gain: f64, start: f64, end: f64, peaks: &mut [f64]) {
        if gain <= 0. || end <= start || peaks.is_empty() {
            return;
        }
        let a = start * RATE as f64;
        let b = end * RATE as f64;
        let step = (b - a) / peaks.len() as f64;
        let indexes = (a as usize / BINS)..=((b.ceil() as usize).saturating_sub(1) / BINS);
        for index in indexes.take(256) {
            let key = (path.to_owned(), index);
            let Some(data) = self.pages.get(&key) else {
                if !self.pending.contains(&key) && self.requests.try_send(key.clone()).is_ok() {
                    self.pending.insert(key);
                }
                continue;
            };
            if data.is_empty() {
                continue;
            }
            let page = (index * BINS) as f64;
            let first = ((page - a) / step).floor().max(0.) as usize;
            let last = (((page + data.len() as f64 - a) / step).ceil() as usize).min(peaks.len());
            for (i, out) in peaks.iter_mut().enumerate().take(last).skip(first) {
                let from = (a + i as f64 * step - page).max(0.) as usize;
                let to = ((a + (i + 1) as f64 * step - page).ceil() as usize).min(data.len());
                if let Some(high) = data.get(from..to).and_then(|s| s.iter().max()) {
                    *out = out.max(*high as f64 * gain / 255.);
                }
            }
        }
    }

    /// The caller clips to the rounded film face. Sampling is always in source
    /// seconds so trimming, changing speed, and scrolling cannot shift peaks.
    pub(in crate::editor) fn draw(
        &mut self,
        cr: &Context,
        p: &Project,
        clip: &Segment,
        (x, y, w, h): Rect,
        viewport: f64,
        dark: bool,
    ) {
        let left = x.max(0.);
        let right = (x + w).min(viewport);
        if right <= left || w <= 0. {
            return;
        }
        let (system, mic) = clip.audio.levels(p);
        let mut bins = vec![0.; ((right - left) * 1.5).ceil() as usize];
        let source_time = |px| clip.start + (px - x) / w * clip.duration;
        for (path, gain) in channels(&p.sources[clip.source])
            .into_iter()
            .zip([system, system, mic])
        {
            if let Some(path) = path {
                self.peaks(path, gain, source_time(left), source_time(right), &mut bins);
            }
        }
        fill(cr, (x, y, w, h), if dark { 0x414754 } else { 0xebeced }, 0.);
        Self::contour(
            cr,
            (left, y, right - left, h),
            &bins,
            if dark { 0xc2c8d4 } else { 0x737987 },
        );
    }

    pub(in crate::editor) fn sound_band(
        &mut self,
        cr: &Context,
        clip: &crate::project::AudioClip,
        (x, y, w, h): Rect,
        viewport: f64,
        color: u32,
    ) {
        let left = x.max(0.);
        let right = (x + w).min(viewport);
        if right <= left || w <= 0. {
            return;
        }
        let source_time =
            |px| clip.source_start + (px - x) / w * (clip.end - clip.start) * clip.speed;
        let mut bins = vec![0.; ((right - left) * 1.5).ceil().min(2400.) as usize];
        self.peaks(
            &clip.path,
            clip.volume,
            source_time(left),
            source_time(right),
            &mut bins,
        );
        Self::contour(cr, (left, y, right - left, h), &bins, color);
    }

    fn contour(cr: &Context, (left, y, w, h): Rect, bins: &[f64], color: u32) {
        let right = left + w;
        let mid = y + h / 2.;
        let point = |i: usize, sign| {
            (
                left + (i as f64 + 0.5) * (right - left) / bins.len() as f64,
                mid + sign * (bins[i].min(1.).sqrt() * h * 0.49).max(0.38),
            )
        };
        cr.move_to(left, mid);
        for i in 0..bins.len() {
            let (x, y) = point(i, -1.);
            cr.line_to(x, y);
        }
        cr.line_to(right, mid);
        for i in (0..bins.len()).rev() {
            let (x, y) = point(i, 1.);
            cr.line_to(x, y);
        }
        cr.close_path();
        rgb(cr, color);
        let _ = cr.fill();
    }
}
