use super::*;
impl Project {
    pub fn validate(&self) -> Result<()> {
        self.scene.validate(&self.root)?;
        self.cursor.validate()?;
        self.motion.validate()?;
        self.interaction.validate()?;
        if self.segments.is_empty() {
            return Err("时间线至少保留一段视频".into());
        }
        for source in &self.sources {
            if let Some(crop) = source.crop {
                if !crate::scene::valid_crop(crop) {
                    return Err("录制素材裁切范围无效".into());
                }
                let mut scene = self.scene.clone();
                scene.crop = crop;
                scene.validate_source(source)?;
            }
        }
        for s in &self.segments {
            if [s.audio.system_volume, s.audio.microphone_volume]
                .into_iter()
                .flatten()
                .any(|v| !(0.0..=1.).contains(&v))
            {
                return Err("片段音量超出范围".into());
            }
            let src = self.sources.get(s.source).ok_or("找不到录制素材")?;
            if !(s.start >= 0.
                && s.duration > 0.
                && (1.0..=100.).contains(&s.speed)
                && src.duration.is_finite()
                && s.start + s.duration <= src.duration + EPS
                && src.width > 0
                && src.height > 0
                && src.fps > 0.
                && src.fps.is_finite())
            {
                return Err("视频片段超出源文件范围或速度无效".into());
            }
            if s.crop.is_some_and(|crop| !crate::scene::valid_crop(crop)) {
                return Err("片段裁切范围无效".into());
            }
            self.segment_scene(s).validate_source(src)?;
        }
        if !(0.0..=1.).contains(&self.system_volume) || !(0.0..=1.).contains(&self.mic_volume) {
            return Err("音量应介于 0 与 1 之间".into());
        }
        let color = |s: &str| {
            s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
        };
        if self.padding > 1000 || !color(&self.background) {
            return Err("请检查画布边距和背景色".into());
        }
        let duration = self.duration();
        crate::scene::validate_motions(&self.screen_motions, duration)?;
        let valid = |a: f64, b: f64| a >= 0. && a < b && b <= duration + EPS;
        if !(color(&self.subtitle.color)
            && matches!(
                self.subtitle.entrance.as_str(),
                "none" | "fade" | "rise" | "pop" | "typewriter"
            )
            && self.subtitle.font_family.len() <= 180
            && !self.subtitle.font_family.chars().any(|c| {
                c.is_control() || matches!(c, ',' | ':' | '[' | ']' | ';' | '=' | '\'' | '\\')
            })
            && (0.01..=0.15).contains(&self.subtitle.font_scale)
            && (0.0..=0.8).contains(&self.subtitle.bottom_margin)
            && (0.0..=1.).contains(&self.subtitle.background_opacity))
        {
            return Err("字幕样式无效".into());
        }
        for clip in &self.video_clips {
            clip.validate(&self.root, duration)?;
        }
        for a in &self.audio_clips {
            if !(valid(a.start, a.end)
                && (0.25..=100.).contains(&a.speed)
                && a.source_start.is_finite()
                && a.source_start >= 0.
                && (0.0..=1.).contains(&a.volume)
                && (0.0..=a.end - a.start + EPS).contains(&a.fade_in)
                && (0.0..=a.end - a.start + EPS).contains(&a.fade_out)
                && matches!(a.kind.as_str(), "music" | "voiceover" | "effect"))
            {
                return Err("音频片段的位置、类型或混音参数无效".into());
            }
        }
        let mut zooms: Vec<_> = self.zooms.iter().collect();
        zooms.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut last = 0.;
        for z in zooms {
            if !valid(z.start, z.end)
                || !(0.0..=1.).contains(&z.x)
                || !(0.0..=1.).contains(&z.y)
                || !(1.0..=6.).contains(&z.scale)
            {
                return Err("运镜时间、焦点或倍率无效".into());
            }
            if z.start < last - EPS {
                return Err("缩放片段不能重叠".into());
            }
            last = z.end;
        }
        for s in &self.stickers {
            s.motion.validate()?;
            if let Some(html) = &s.html {
                html.style.validate()?;
                if s.title.is_none()
                    || html.name.trim().is_empty()
                    || html.name.contains(['/', '\0'])
                    || html.name.len() > 255
                    || !html.duration.is_finite()
                    || html.duration <= 0.
                    || !(0.02..=1.).contains(&html.width)
                {
                    return Err("动效模板信息无效".into());
                }
                html.original.clone().normalized()?;
            }
            if let Some(title) = &s.title {
                title.clone().normalized()?;
            }
            if !(valid(s.start, s.end)
                && s.x >= 0.
                && s.y >= 0.
                && s.width >= 0.02
                && s.height > 0.
                && s.x + s.width <= 1. + EPS
                && s.y + s.height <= 1. + EPS
                && (0.0..=1.).contains(&s.opacity))
            {
                return Err("贴图超出画面或时间范围，或透明度无效".into());
            }
        }
        for m in &self.masks {
            if !(valid(m.start, m.end)
                && m.x >= 0.
                && m.y >= 0.
                && m.width > 0.
                && m.height > 0.
                && m.x + m.width <= 1. + EPS
                && m.y + m.height <= 1. + EPS)
            {
                return Err("柔化或聚光的选区超出画面或时间范围".into());
            }
        }
        if self.cues.iter().any(|c| !valid(c.start, c.end))
            || self.markers.iter().any(|m| {
                !(0.0..=duration + EPS).contains(&m.time)
                    || m.duration.is_some_and(|d| !d.is_finite() || d <= 0.)
            })
        {
            return Err("标记或字幕时间超出成片范围".into());
        }
        Ok(())
    }
}
