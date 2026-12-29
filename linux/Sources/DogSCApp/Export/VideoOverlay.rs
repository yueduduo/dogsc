//! Silent, locally owned picture-in-picture layers. Place them after the
//! recording/camera but before sticker titles and subtitles.
use super::{even, Batch, Graph};
use crate::{
    project::Result,
    video::{media, CONTAINERS},
};

impl Graph<'_> {
    pub(super) fn video_overlays(&mut self, batch: &Batch<'_>, chain: &mut String) -> Result<()> {
        let rate = f64::from(self.fps);
        let first = (batch.start * rate).round() as u64;
        let last = (batch.end * rate).round() as u64;
        for (i, clip) in self.project.video_clips.iter().enumerate() {
            let frame = |seconds: f64| (seconds * rate - 1e-8).ceil() as u64;
            let start = first.max(frame(clip.start));
            let end = last.min(frame(clip.end));
            if clip.opacity == 0. || end <= start {
                continue;
            }
            clip.validate(&self.project.root, self.project.duration())?;
            let src = media(&clip.path)?;
            if clip.source_time(clip.end) > src.duration + 1. / 120000. {
                return Err("画中画视频已变更，素材时长不足".into());
            }
            // Use the first selected source frame, even for a final partial
            // frame. Compute the clock from absolute output time across batches.
            let time = clip.source_time(start as f64 / rate).max(0.);
            let seek = ((time * src.fps).floor() / src.fps - 1e-6).max(0.);
            let duration =
                (clip.source_time(clip.end.min(end as f64 / rate)) - seek).max(1. / src.fps);
            let input = self.input_count;
            self.input_count += 1;
            self.ffmpeg
                .args([
                    "-ss",
                    &format!("{seek:.9}"),
                    "-t",
                    &format!("{duration:.9}"),
                    "-threads",
                    "2",
                    "-protocol_whitelist",
                    "file",
                    "-format_whitelist",
                    CONTAINERS,
                    "-an",
                    "-sn",
                    "-dn",
                    "-i",
                ])
                .arg(src.video);
            let (w, h) = (
                even(clip.width * f64::from(self.width)),
                even(clip.height * f64::from(self.height)),
            );
            let (x, y) = (
                (clip.x * f64::from(self.width)).round() as i64,
                (clip.y * f64::from(self.height)).round() as i64,
            );
            let (fps, offset, frames) = (self.fps, start - first, end - start);
            let (speed, opacity) = (clip.speed, clip.opacity);
            self.entries.push(format!("{chain}[basevideo{i}]"));
            self.entries.push(format!(
                "[{input}:V:0]setpts=(PTS-STARTPTS)/{speed:.9},fps={fps}:eof_action=pass,\
                 tpad=stop_mode=clone:stop={frames},trim=end_frame={frames},settb=1/{fps},setpts=N+{offset},\
                 scale={w}:{h}:flags=lanczos,setsar=1,format=rgba,colorchannelmixer=aa={opacity:.9}[pipvideo{i}]"
            ));
            let from = offset as f64 - 0.5;
            let until = (end - first) as f64 - 0.5;
            *chain=format!(
                "[basevideo{i}][pipvideo{i}]overlay=x={x}:y={y}:enable='between(t*{fps},{from},{until})'"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/VideoOverlayTests.rs"]
mod tests;
