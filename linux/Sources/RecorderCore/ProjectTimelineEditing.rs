//! Lossless edit decisions. A freeze is an independent, silent source so that
//! subsequent splits, speed changes and undo use the ordinary timeline map.
use crate::project::{probe, Project, Result, Segment};
use std::{path::Path, process::Command};

fn freeze_source(path: &Path, dest: &Path, time: f64, duration: f64, fps: u32) -> Result<()> {
    let frames = (duration * fps as f64).ceil() as u64;
    let out=Command::new("ffmpeg")
        .args(["-v","error","-nostdin","-n","-protocol_whitelist","file","-ss",&format!("{time:.9}"),"-i"])
        .arg(path)
        .args(["-map","0:v:0","-an","-vf",&format!("trim=end_frame=1,setpts=PTS-STARTPTS,tpad=stop_mode=clone:stop=-1,setpts=N/{fps}/TB,pad=ceil(iw/2)*2:ceil(ih/2)*2"),
            "-frames:v",&frames.to_string(),"-r",&fps.to_string(),"-c:v","libx264","-preset","veryfast","-crf","0","-threads","3","-pix_fmt","yuv420p"])
        .arg(dest).output().map_err(|e|e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "定格画面失败 · {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

impl Project {
    /// Join a cut only when the original media is continuous.
    pub fn merge(&mut self, index: usize) -> Result<()> {
        let a = self.segments.get(index).ok_or("未选中片段")?;
        let b = self.segments.get(index + 1).ok_or("这里没有相邻片段")?;
        if a.audio != b.audio
            || a.source != b.source
            || a.crop != b.crop
            || a.speed != b.speed
            || (a.start + a.duration - b.start).abs() > 1e-6
        {
            return Err("只能合并同一素材中连续且倍速相同的片段".into());
        }
        let next = self.segments.remove(index + 1);
        self.segments[index].duration += next.duration;
        self.segments[index].keyboard.merge(next.keyboard);
        Ok(())
    }

    pub fn freeze(&mut self, time: f64, duration: f64) -> Result<()> {
        self.validate()?;
        if !(0.0..=self.duration()).contains(&time) || !(0.05..=120.).contains(&duration) {
            return Err("定格时长应在 0.05 至 120 秒内，且播放头位于主轨".into());
        }
        let (index, at) = self.locate(time);
        let segment = &self.segments[index];
        let source = &self.sources[segment.source];
        let fps = source.fps.round().clamp(1., 120.) as u32;
        let at = at.min((segment.start + segment.duration - 1. / source.fps).max(segment.start));
        let root = self.root.canonicalize().map_err(|e| e.to_string())?;
        let media = root.join("media");
        if media.canonicalize().map_err(|e| e.to_string())? != media {
            return Err("录制媒体目录无效".into());
        }
        let stage = tempfile::Builder::new()
            .prefix("freeze-")
            .tempdir_in(media)
            .map_err(|e| e.to_string())?;
        let video = stage.path().join("screen.mov");
        freeze_source(&source.video, &video, at, duration, fps)?;
        let mut still = probe(&video).map_err(|e| format!("未能读取该处的定格画面 · {e}"))?;
        still.kind.clone_from(&source.kind);
        // A still can also be inserted again from the library. Its source
        // must retain the original occurrence's framing on its own.
        still.crop = Some(self.segment_scene(segment).crop);
        if let Some(camera) = source.camera.as_ref().filter(|_| self.show_camera) {
            let dest = stage.path().join("camera.mov");
            freeze_source(camera, &dest, at, duration, fps)?;
            probe(&dest)?;
            still.camera = Some(dest);
        }
        let mut changed = self.clone();
        let start: f64 = changed.segments[..index].iter().map(Segment::length).sum();
        let head = if time - start <= 1e-6 {
            index
        } else {
            if start + segment.length() - time > 1e-6 {
                changed.split(time)?;
            }
            index + 1
        };
        let length = duration.min(still.duration);
        let mut order: Vec<_> = changed.segments.iter().cloned().enumerate().collect();
        let end = changed.duration();
        let added = Segment {
            keyboard: Default::default(),
            crop: still.crop,
            audio: Default::default(),
            source: changed.sources.len(),
            start: 0.,
            duration: length,
            speed: 1.,
        };
        changed.sources.push(still);
        order.insert(head, (changed.segments.len(), added.clone()));
        changed.segments.push(added);
        // Append the current overlays to the new source before reordering.
        // Privacy masks remain present throughout the still. Audio pauses.
        let frame_time = time.min((end - 1e-7).max(0.));
        macro_rules! hold {
            ($lane:ident) => {
                for item in &self.$lane {
                    if item.start <= frame_time && frame_time < item.end {
                        let mut copy = item.clone();
                        copy.start = end;
                        copy.end = end + length;
                        changed.$lane.push(copy);
                    }
                }
            };
        }
        hold!(masks);
        hold!(stickers);
        hold!(cues);
        hold!(zooms);
        changed.rebuild(order);
        changed.validate()?;
        let _ = stage.keep();
        *self = changed;
        Ok(())
    }
}
