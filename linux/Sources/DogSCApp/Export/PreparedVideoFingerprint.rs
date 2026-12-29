//! Only pixels belong to this key. Audio is mixed from the current project
//! after the pictures have been assembled, even on a 100% picture hit.
use super::*;
use std::os::unix::fs::MetadataExt;

fn add(hash: &mut glib::Checksum, item: impl std::fmt::Debug) {
    let bytes = format!("{item:?}");
    hash.update(&(bytes.len() as u64).to_le_bytes());
    hash.update(bytes.as_bytes());
}

fn file(hash: &mut glib::Checksum, path: &Path) -> Option<()> {
    let stat = path.metadata().ok()?;
    if !stat.is_file() {
        return None;
    }
    add(
        hash,
        (
            path,
            stat.dev(),
            stat.ino(),
            stat.len(),
            stat.mtime(),
            stat.mtime_nsec(),
            stat.ctime(),
            stat.ctime_nsec(),
        ),
    );
    Some(())
}

pub(in crate::export) struct Fingerprint {
    base: String,
    pointers: HashMap<usize, String>,
    zooms: Vec<Zoom>,
    hints: Vec<crate::keyboard::Clip>,
    fps: f64,
}

impl Fingerprint {
    pub(in crate::export) fn new(p: &Project, options: &ExportOptions, fps: u32) -> Option<Self> {
        let mut hash = glib::Checksum::new(glib::ChecksumType::Sha256)?;
        // No reuse after a compositor or encoder update.
        // A replacing package can unlink the running binary. That changes
        // ctime without changing the image this process is actually running.
        let exe = fs::metadata("/proc/self/exe").ok()?;
        add(
            &mut hash,
            (
                exe.dev(),
                exe.ino(),
                exe.len(),
                exe.mtime(),
                exe.mtime_nsec(),
            ),
        );
        file(&mut hash, &glib::find_program_in_path("ffmpeg")?)?;
        add(
            &mut hash,
            (options, fps, dimensions(p, options), scene::canvas_size(p)),
        );
        add(
            &mut hash,
            (
                &p.root,
                &p.scene,
                &p.background,
                p.padding,
                p.show_camera,
                &p.cursor,
                &p.motion,
            ),
        );
        let mut zooms = p.zooms.clone();
        zooms.sort_by(|a, b| a.start.total_cmp(&b.start));
        Some(Self {
            base: hash.string()?,
            pointers: HashMap::new(),
            zooms,
            hints: crate::export::keyboard::windows(p),
            fps: f64::from(fps),
        })
    }

    pub(in crate::export) fn key(&mut self, p: &Project, batch: &Batch<'_>) -> Option<String> {
        let mut hash = glib::Checksum::new(glib::ChecksumType::Sha256)?;
        add(&mut hash, (&self.base, batch.start, batch.end));
        if let Some(image) = &p.scene.background_image {
            file(&mut hash, &p.root.join(image))?;
        }
        for edit in batch.segments {
            let s = &p.sources[edit.source];
            add(
                &mut hash,
                (
                    edit.start,
                    edit.duration,
                    edit.speed,
                    edit.crop,
                    s.width,
                    s.height,
                    s.fps,
                    s.crop,
                    &s.kind,
                ),
            );
            if let Some(media) = &s.inserted {
                add(&mut hash, (&media.record, media.framed, &media.appearance));
                if let Some(style) = &media.style {
                    add(&mut hash, style);
                    if let Some(image) = &style.scene.background_image {
                        file(&mut hash, &p.root.join(image))?;
                    }
                }
            }
            file(&mut hash, &s.video)?;
            if let Some(camera) = s.camera.as_ref().filter(|_| p.show_camera) {
                file(&mut hash, camera)?;
            }
            if crate::cursor::enabled(s, &p.cursor) {
                // Hash potentially long, immutable pointer tracks only once per pass.
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    self.pointers.entry(edit.source)
                {
                    let mut track = glib::Checksum::new(glib::ChecksumType::Sha256)?;
                    for samples in s.pointer.chunks(256) {
                        add(&mut track, samples);
                    }
                    entry.insert(track.string()?);
                }
                add(&mut hash, &self.pointers[&edit.source]);
            }
        }
        let first = (batch.start * self.fps).round();
        let last = (batch.end * self.fps).round();
        let overlaps = |start: f64, end: f64| {
            (start * self.fps).floor() < last && (end * self.fps).ceil() > first
        };
        // Both interpolators can depend on the preceding shot even if
        // it falls outside this section. An unrelated later shot is local.
        for (i, z) in self.zooms.iter().enumerate() {
            if overlaps(z.start, z.end) {
                let previous = i
                    .checked_sub(1)
                    .map(|i| &self.zooms[i])
                    .filter(|v| (v.end - z.start).abs() < 1e-6);
                let connected = self
                    .zooms
                    .get(i + 1)
                    .is_some_and(|v| (z.end - v.start).abs() < 1e-6);
                add(&mut hash, (previous, z, connected));
            }
        }
        for motion in &p.screen_motions {
            if overlaps(motion.start, motion.end + motion.return_duration) {
                let previous = p
                    .screen_motions
                    .iter()
                    .find(|v| (v.end - motion.start).abs() < 1e-6);
                add(&mut hash, (previous, motion));
            }
        }
        for mask in &p.masks {
            if overlaps(mask.start, mask.end) {
                add(&mut hash, mask);
            }
        }
        // The final display windows include merged typing runs and authored
        // trims. Sound-only edits never evict prepared pictures. Include the
        // original window onset even when a loop spans multiple batches.
        let from = self.hints.partition_point(|v| v.end * self.fps <= first);
        for hint in self.hints[from..]
            .iter()
            .take_while(|v| v.start * self.fps < last)
        {
            add(
                &mut hash,
                (
                    "keyboard-graphite-v3",
                    p.keyboard_style.normalized(),
                    hint.start,
                    hint.end,
                    hint.activity,
                    crate::export::keyboard::title(hint.activity),
                ),
            );
        }
        for cue in &p.cues {
            if overlaps(cue.start, cue.end) {
                add(&mut hash, (&p.subtitle, cue));
            }
        }
        for sticker in &p.stickers {
            if overlaps(sticker.start, sticker.end) {
                add(&mut hash, sticker);
                file(&mut hash, &sticker.image)?;
            }
        }
        for video in &p.video_clips {
            if overlaps(video.start, video.end) {
                add(&mut hash, video);
                file(&mut hash, &video.path)?;
            }
        }
        hash.string()
    }
}
