use super::*;
impl Project {
    pub fn locate(&self, time: f64) -> (usize, f64) {
        let mut t = time.max(0.);
        for (i, s) in self.segments.iter().enumerate() {
            if t + 1e-9 < s.length() || i + 1 == self.segments.len() {
                return (i, s.start + (t * s.speed).min(s.duration));
            }
            t = (t - s.length()).max(0.);
        }
        (0, 0.)
    }

    pub fn split(&mut self, time: f64) -> Result<()> {
        let (index, pos) = self.locate(time);
        let s = self.segments.get_mut(index).ok_or("找不到片段")?;
        let before = pos - s.start;
        if before <= EPS || s.duration - before <= EPS {
            return Err("请在片段内部切分".into());
        }
        let right = s.keyboard.split(pos);
        let after = Segment {
            keyboard: right,
            start: pos,
            duration: s.duration - before,
            ..s.clone()
        };
        s.duration = before;
        self.segments.insert(index + 1, after);
        Ok(())
    }

    // Rebuild the output clock from retained source ranges. An overlay spanning
    // several cuts follows the surviving media, including after ripple delete.
    pub(crate) fn rebuild(&mut self, order: Vec<(usize, Segment)>) {
        let mut starts = Vec::new();
        let mut total = 0.;
        for s in &self.segments {
            starts.push(total);
            total += s.length();
        }
        let mut spans: Vec<(f64, f64, f64, f64)> = vec![];
        let mut offset = 0.;
        let mut marks = vec![];
        for (i, new) in &order {
            let old = &self.segments[*i];
            let a = starts[*i] + (new.start - old.start) / old.speed;
            let b = a + new.duration / old.speed;
            let ratio = old.speed / new.speed;
            for m in &self.markers {
                if (a <= m.time && m.time < b) || ((b - total).abs() < EPS && m.time == total) {
                    marks.push(Marker {
                        time: offset + (m.time - a) * ratio,
                        ..m.clone()
                    });
                }
            }
            if let Some(prev) = spans
                .last_mut()
                .filter(|p| (p.1 - a).abs() < EPS && p.3 == ratio)
            {
                prev.1 = b;
            } else {
                spans.push((a, b, offset, ratio));
            }
            offset += new.length();
        }
        let mut cues = vec![];
        let mut zooms = vec![];
        let mut masks = vec![];
        let mut stickers = vec![];
        let mut audio = vec![];
        let mut videos = vec![];
        let mut shots = vec![];
        for (a, b, dest, rate) in spans {
            let remap = |start: f64, end: f64| {
                let (l, r) = (a.max(start), b.min(end));
                (r - l > EPS).then_some((dest + (l - a) * rate, dest + (r - a) * rate))
            };
            for shot in &self.screen_motions {
                if let Some((start, end)) = remap(shot.start, shot.end) {
                    let lead = (shot.lead_in - (a - shot.start).max(0.)).max(0.) * rate;
                    let tail = shot.return_duration.min((b - shot.end).max(0.)) * rate;
                    shots.push(crate::scene::ScreenMotion {
                        start,
                        end,
                        lead_in: lead.min(end - start),
                        return_duration: tail,
                        ..shot.clone()
                    });
                }
            }
            for clip in &self.video_clips {
                if let Some((start, end)) = remap(clip.start, clip.end) {
                    videos.push(crate::video::VideoClip {
                        start,
                        end,
                        source_start: clip.source_time(a.max(clip.start)),
                        speed: clip.speed / rate,
                        ..clip.clone()
                    });
                }
            }
            for clip in &self.audio_clips {
                if let Some((start, end)) = remap(clip.start, clip.end) {
                    let head = (a - clip.start).max(0.);
                    let tail = (clip.end - b).max(0.);
                    let fade = |t: f64| (t * rate).clamp(0., end - start);
                    audio.push(AudioClip {
                        start,
                        end,
                        source_start: clip.source_start + head * clip.speed,
                        speed: clip.speed / rate,
                        fade_in: fade(clip.fade_in - head),
                        fade_out: fade(clip.fade_out - tail),
                        ..clip.clone()
                    });
                }
            }
            for s in &self.stickers {
                if let Some((start, end)) = remap(s.start, s.end) {
                    stickers.push(Sticker {
                        start,
                        end,
                        ..s.clone()
                    });
                }
            }
            for m in &self.masks {
                if let Some((start, end)) = remap(m.start, m.end) {
                    masks.push(Mask {
                        start,
                        end,
                        ..m.clone()
                    });
                }
            }
            for c in &self.cues {
                if let Some((start, end)) = remap(c.start, c.end) {
                    cues.push(Cue {
                        start,
                        end,
                        ..c.clone()
                    });
                }
            }
            for z in &self.zooms {
                if let Some((start, end)) = remap(z.start, z.end) {
                    zooms.push(Zoom {
                        start,
                        end,
                        ..z.clone()
                    });
                }
            }
        }
        self.segments = order.into_iter().map(|(_, s)| s).collect();
        self.markers = marks;
        self.masks = masks;
        self.stickers = stickers;
        self.audio_clips = audio;
        self.video_clips = videos;
        self.screen_motions = shots;
        self.cues = cues;
        self.zooms = zooms;
    }

    fn order(&self, index: usize) -> Result<Vec<(usize, Segment)>> {
        if index >= self.segments.len() {
            return Err("请先选择片段".into());
        }
        Ok(self.segments.iter().cloned().enumerate().collect())
    }

    pub fn delete(&mut self, index: usize) -> Result<()> {
        if self.segments.len() < 2 {
            return Err("不能删除最后一段视频".into());
        }
        let mut order = self.order(index)?;
        order.remove(index);
        self.rebuild(order);
        Ok(())
    }

    pub fn move_segment(&mut self, index: usize, to: usize) -> Result<()> {
        let mut order = self.order(index)?;
        if to >= order.len() {
            return Err("片段已在边界".into());
        }
        let item = order.remove(index);
        order.insert(to, item);
        self.rebuild(order);
        Ok(())
    }

    pub fn speed(&mut self, index: usize, rate: f64) -> Result<()> {
        if !(1.0..=100.).contains(&rate) {
            return Err("倍速范围为 1–100".into());
        }
        let mut order = self.order(index)?;
        order[index].1.speed = rate;
        self.rebuild(order);
        Ok(())
    }

    pub fn trim(&mut self, index: usize, start: f64, end: f64) -> Result<()> {
        let mut order = self.order(index)?;
        let s = &mut order[index].1;
        if !(start >= s.start - EPS && end <= s.start + s.duration + EPS && end - start > EPS) {
            return Err("修剪范围必须位于所选片段内".into());
        }
        let end = end.min(s.start + s.duration);
        s.start = start.max(s.start);
        s.duration = end - s.start;
        self.rebuild(order);
        Ok(())
    }

    pub fn auto_zoom(&mut self) {
        self.zooms = crate::motion::plan(self);
    }
}
