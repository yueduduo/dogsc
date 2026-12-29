//! The shelf references project-owned objects or local files explicitly picked
//! by this editor. Only insertion into the timeline copies an external asset.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Recording,
    Video,
    Picture,
    Audio,
    Motion,
    Title,
}
#[derive(Clone)]
pub(super) struct Item {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub duration: Option<f64>,
    pub at: Option<(Tab, usize, f64)>,
}

impl Item {
    pub(super) fn local(path: PathBuf) -> Option<Self> {
        let kind = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "png" | "jpg" | "jpeg" => Kind::Picture,
            "html" | "dmhtml" => Kind::Motion,
            "mov" | "m4v" | "mp4" | "webm" | "mkv" | "avi" => Kind::Video,
            "wav" | "aac" | "mp3" | "m4a" | "flac" | "ogg" => Kind::Audio,
            _ => return None,
        };
        Some(Self {
            name: path.file_stem()?.to_string_lossy().into_owned(),
            path,
            kind,
            duration: None,
            at: None,
        })
    }
    pub(super) fn matches(&self, filter: usize, text: &str) -> bool {
        let active = match filter {
            1 => self.kind == Kind::Recording,
            2 => self.kind == Kind::Video,
            3 => matches!(self.kind, Kind::Picture | Kind::Title),
            4 => self.kind == Kind::Audio,
            5 => self.kind == Kind::Motion,
            _ => true,
        };
        active
            && self
                .name
                .to_lowercase()
                .contains(&text.trim().to_lowercase())
    }
}

pub(super) fn project_items(p: &Project) -> Vec<Item> {
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let stem = |path: &Path| {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let mut t = 0.;
    for (i, seg) in p.segments.iter().enumerate() {
        let src = &p.sources[seg.source];
        if seen.insert(src.video.clone()) {
            let name = if seg.source == 0 {
                "本项目录制".into()
            } else {
                stem(&src.video)
            };
            items.push(Item {
                name,
                path: src.video.clone(),
                kind: if seg.source == 0 || !src.kind.is_empty() {
                    Kind::Recording
                } else {
                    Kind::Video
                },
                duration: Some(src.duration),
                at: Some((Tab::Clip, i, t)),
            });
        }
        t += seg.length();
    }
    for (i, s) in p.stickers.iter().enumerate() {
        if !seen.insert(s.image.clone()) {
            continue;
        }
        let (kind, name) = if let Some(source) = &s.html {
            (Kind::Motion, stem(Path::new(&source.name)))
        } else if let Some(card) = &s.title {
            (Kind::Title, card.text.clone())
        } else {
            (Kind::Picture, stem(&s.image))
        };
        items.push(Item {
            name,
            path: s.image.clone(),
            kind,
            duration: None,
            at: Some((Tab::Sticker, i, s.start)),
        });
    }
    for (i, v) in p.video_clips.iter().enumerate() {
        if seen.insert(v.path.clone()) {
            items.push(Item {
                name: stem(&v.path),
                path: v.path.clone(),
                kind: Kind::Video,
                duration: Some(v.source_file_end),
                at: Some((Tab::Video, i, v.start)),
            });
        }
    }
    for (i, a) in p.audio_clips.iter().enumerate() {
        if seen.insert(a.path.clone()) {
            items.push(Item {
                name: stem(&a.path),
                path: a.path.clone(),
                kind: Kind::Audio,
                duration: Some(a.end - a.start),
                at: Some((Tab::Sound, i, a.start)),
            });
        }
    }
    items
}

impl Editor {
    pub(super) fn insert_media(&mut self, item: &Item) {
        let at = self.position.min((self.project.duration() - 0.25).max(0.));
        if let Some((tab, index, _)) = item.at {
            // A selection retained by a popup may predate undo or a cut.
            let current = match tab {
                Tab::Clip => self
                    .project
                    .segments
                    .get(index)
                    .and_then(|s| self.project.sources.get(s.source))
                    .map(|s| &s.video),
                Tab::Video => self.project.video_clips.get(index).map(|s| &s.path),
                Tab::Sound => self.project.audio_clips.get(index).map(|s| &s.path),
                Tab::Sticker => self.project.stickers.get(index).map(|s| &s.image),
                _ => None,
            };
            if current != Some(&item.path) {
                self.note("素材已改变，请重新选择。");
                return;
            }
            if tab == Tab::Clip {
                // Reuse the exact project media and its pointer/audio sidecars.
                let seg = &self.project.segments[index];
                let src = &self.project.sources[seg.source];
                let segment = crate::project::Segment {
                    keyboard: Default::default(),
                    crop: seg.crop,
                    source: seg.source,
                    start: 0.,
                    duration: src.duration,
                    speed: 1.,
                    audio: seg.audio,
                };
                self.edit(self.project.duration(), |p| {
                    p.segments.push(segment);
                    Ok(())
                });
            } else {
                let selection = match tab {
                    Tab::Video => {
                        clipboard::Selection::Video(self.project.video_clips[index].clone())
                    }
                    Tab::Sound => {
                        clipboard::Selection::Audio(self.project.audio_clips[index].clone())
                    }
                    Tab::Sticker => {
                        clipboard::Selection::Sticker(self.project.stickers[index].clone())
                    }
                    _ => return,
                };
                let old = self.clipboard.replace(selection);
                self.paste();
                self.clipboard = old;
            }
            return;
        }
        match item.kind {
            Kind::Motion => self.import_html_path(&item.path),
            Kind::Picture => self.edit(at, |p| {
                p.add_sticker(&item.path, at, (at + 3.).min(p.duration()))
            }),
            Kind::Audio => self.edit(at, |p| p.add_audio(&item.path, at, "music")),
            Kind::Video => self.start_job(
                item.path.clone(),
                Work::Append,
                self.project.as_ref().clone(),
            ),
            _ => {}
        }
    }
}
