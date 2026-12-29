use super::*;
impl Project {
    pub fn copy_video(root: &Path, mut source: Source) -> Result<Source> {
        source.video = Self::copy_media(root, &source.video)?;
        Ok(source)
    }

    /// A newly imported movie starts with its own full frame. The primary
    /// recording alone follows the canvas crop in newly created projects.
    pub(crate) fn copy_additional_video(root: &Path, mut source: Source) -> Result<Source> {
        source.crop.get_or_insert([0., 0., 1., 1.]);
        Self::copy_video(root, source)
    }

    pub(crate) fn copy_media(root: &Path, path: &Path) -> Result<PathBuf> {
        let dir = root.join("media");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        if dir.canonicalize().map_err(|e| e.to_string())? != root.join("media") {
            return Err("工程媒体目录无效".into());
        }
        let mut dest = dir.join(Uuid::new_v4().to_string());
        if let Some(ext) = path.extension() {
            dest.set_extension(ext);
        }
        let mut file = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
        fs::File::open(path)
            .and_then(|mut f| std::io::copy(&mut f, &mut file))
            .map_err(|e| e.to_string())?;
        file.persist_noclobber(&dest).map_err(|e| e.to_string())?;
        Ok(dest)
    }

    pub fn set_background_image(&mut self, path: &Path) -> Result<()> {
        let (format, _, _) = gdk_pixbuf::Pixbuf::file_info(path).ok_or("无法读取背景图")?;
        if !matches!(format.name().as_deref(), Some("png" | "jpeg")) {
            return Err("背景图仅支持 PNG 或 JPEG 格式".into());
        }
        let image = Self::copy_media(&self.root, path)?;
        self.scene.background_image = Some(
            image
                .strip_prefix(&self.root)
                .map_err(|e| e.to_string())?
                .to_owned(),
        );
        Ok(())
    }

    pub fn add_sticker(&mut self, path: &Path, start: f64, end: f64) -> Result<()> {
        if !(0. <= start && start < end && end <= self.duration() + EPS) {
            return Err("贴图时间超出成片范围".into());
        }
        let (fmt, w, h) = gdk_pixbuf::Pixbuf::file_info(path).ok_or("无法读取图片")?;
        if !matches!(fmt.name().as_deref(), Some("png" | "jpeg")) || w <= 0 || h <= 0 {
            return Err("请选择 PNG 或 JPEG 图片".into());
        }
        let (cw, ch) = crate::scene::canvas_size(self);
        let ratio = cw / ch;
        let aspect = h as f64 / w as f64 * ratio;
        let width = (0.38f64).min(0.8 / aspect).max(0.02);
        let height = (width * aspect).min(1.);
        let image = Self::copy_media(&self.root, path)?;
        self.stickers.push(Sticker {
            html: None,
            title: None,
            motion: Default::default(),
            start,
            end,
            x: (1. - width) / 2.,
            y: (1. - height) / 2.,
            width,
            height,
            opacity: 1.,
            image,
        });
        Ok(())
    }

    pub fn add_audio(&mut self, path: &Path, start: f64, kind: &str) -> Result<()> {
        if !(0.0..self.duration()).contains(&start)
            || !matches!(kind, "music" | "voiceover" | "effect")
        {
            return Err("请选择音轨类型和成片内的起点".into());
        }
        let duration = probe_audio(path)?;
        let end = self.duration().min(start + duration);
        let music = kind == "music";
        let path = Self::copy_media(&self.root, path)?;
        self.audio_clips.push(AudioClip {
            path,
            start,
            end,
            source_start: 0.,
            speed: 1.,
            volume: if music { 0.6 } else { 1. },
            fade_in: if music {
                0.5_f64.min((end - start) / 2.)
            } else {
                0.
            },
            fade_out: if music {
                1.0_f64.min((end - start) / 2.)
            } else {
                0.
            },
            kind: kind.into(),
        });
        Ok(())
    }

    pub fn append(&mut self, path: &Path) -> Result<()> {
        if path.is_dir()
            || matches!(
                path.file_name().and_then(|v| v.to_str()),
                Some("project.json" | "linux.json")
            )
        {
            return self.append_project(Self::load(path)?);
        }
        let source = Self::copy_additional_video(&self.root, probe(path)?)?;
        self.segments.push(Segment {
            keyboard: Default::default(),
            crop: None,
            audio: Default::default(),
            source: self.sources.len(),
            start: 0.,
            duration: source.duration,
            speed: 1.,
        });
        self.sources.push(source);
        Ok(())
    }

    // Copy every referenced file, including audio and pointer data, before
    // committing any edits. Failed imports leave no partial media directory.
    fn append_project(&mut self, mut other: Project) -> Result<()> {
        use std::collections::HashMap;
        let root = self.root.canonicalize().map_err(|e| e.to_string())?;
        if root == other.root {
            return Err("不能将当前工程追加到自身".into());
        }
        // A clip inherits from the original project's mixer. Freeze only
        // differing values, and never bypass a muted destination on import.
        for segment in &mut other.segments {
            let keep = |gain: &mut Option<f64>,
                        muted: &mut Option<bool>,
                        from: (f64, bool),
                        to: (f64, bool)| {
                if from.0 != to.0 {
                    gain.get_or_insert(from.0);
                }
                if to.1 || to.0 == 0. {
                    *muted = Some(true);
                } else if from.1 {
                    muted.get_or_insert(true);
                }
            };
            let a = &mut segment.audio;
            keep(
                &mut a.system_volume,
                &mut a.is_system_muted,
                (other.system_volume, other.system_muted),
                (self.system_volume, self.system_muted),
            );
            keep(
                &mut a.microphone_volume,
                &mut a.is_microphone_muted,
                (other.mic_volume, other.mic_muted),
                (self.mic_volume, self.mic_muted),
            );
        }
        let dir = root.join("media");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        if dir.canonicalize().map_err(|e| e.to_string())? != dir {
            return Err("工程媒体目录无效".into());
        }
        let stage = tempfile::Builder::new()
            .prefix("import-")
            .tempdir_in(&dir)
            .map_err(|e| e.to_string())?;
        let mut copied = HashMap::<PathBuf, PathBuf>::new();
        let mut copy = |path: &mut PathBuf| -> Result<()> {
            if let Some(dest) = copied.get(path) {
                path.clone_from(dest);
            } else {
                let dest = Self::copy_media(stage.path(), path)?;
                copied.insert(std::mem::replace(path, dest.clone()), dest);
            }
            Ok(())
        };
        for source in &mut other.sources {
            source.aligned.clear();
            if !other.show_camera {
                source.camera = None;
            }
            if let Some(inserted) = &mut source.inserted {
                // Copy original assets only. A generated still proxy has its
                // own lifetime and never belongs in a project manifest.
                copy(&mut inserted.movie)?;
                if let Some(image) = &mut inserted.image {
                    copy(image)?;
                }
                if let Some(style) = &mut inserted.style {
                    let style = std::sync::Arc::make_mut(style);
                    if let Some(path) = &mut style.scene.background_image {
                        let mut image = crate::manifest::inside(
                            &other.root,
                            path.to_str().ok_or("独立背景图路径无效")?,
                        )?;
                        copy(&mut image)?;
                        *path = image
                            .strip_prefix(&root)
                            .map_err(|e| e.to_string())?
                            .to_owned();
                        style.record["canvas"]["backgroundSource"]["relativePath"] =
                            serde_json::json!(path);
                    }
                }
                if inserted.proxy.is_none() {
                    source.video.clone_from(&inserted.movie);
                }
            } else {
                copy(&mut source.video)?;
            }
            for path in [
                &mut source.mic,
                &mut source.system,
                &mut source.camera,
                &mut source.events,
            ]
            .into_iter()
            .flatten()
            {
                copy(path)?;
            }
        }
        for sticker in &mut other.stickers {
            copy(&mut sticker.image)?;
        }
        for clip in &mut other.video_clips {
            copy(&mut clip.path)?;
        }
        for clip in &mut other.audio_clips {
            copy(&mut clip.path)?;
        }
        let mut merged = self.clone();
        merged.join_timeline(other);
        merged.validate()?;
        let _ = stage.keep();
        *self = merged;
        Ok(())
    }

    pub(crate) fn join_timeline(&mut self, mut other: Project) {
        let offset = self.duration();
        // An insert clock may span several source records after a style edit.
        // Scope it to one import so a second append cannot link its markers.
        let mut origins = std::collections::HashMap::new();
        // Preserve the old primary recording's framing (and that of legacy
        // sources inheriting it) on both project imports and recovered takes.
        for source in &mut other.sources {
            source.crop.get_or_insert(other.scene.crop);
            if let Some(media) = &mut source.inserted {
                let old = std::mem::take(&mut media.origin);
                let fresh = origins
                    .entry(old)
                    .or_insert_with(|| Uuid::new_v4().to_string().to_uppercase());
                media.origin.clone_from(fresh);
                media.record["markerOriginID"] = serde_json::json!(media.origin);
            }
        }
        for segment in &mut other.segments {
            segment.source += self.sources.len();
        }
        self.sources.extend(other.sources);
        self.segments.extend(other.segments);
        // The same package may be appended twice. Allocate one fresh
        // identity per incoming anchor, retaining all its occurrences.
        let mut next = self
            .markers
            .iter()
            .map(|m| m.number)
            .max()
            .unwrap_or_default();
        let mut ids = std::collections::HashMap::new();
        for marker in &mut other.markers {
            marker.time += offset;
            (marker.id, marker.number) = *ids.entry(marker.id).or_insert_with(|| {
                next = next.saturating_add(1);
                (uuid::Uuid::new_v4(), next)
            });
        }
        self.markers.extend(other.markers);
        macro_rules! append_lane {
            ($lane:ident) => {
                for item in &mut other.$lane {
                    item.start += offset;
                    item.end += offset;
                }
                self.$lane.extend(other.$lane);
            };
        }
        append_lane!(audio_clips);
        append_lane!(video_clips);
        append_lane!(screen_motions);
        append_lane!(stickers);
        append_lane!(zooms);
        append_lane!(cues);
        append_lane!(masks);
    }
}
