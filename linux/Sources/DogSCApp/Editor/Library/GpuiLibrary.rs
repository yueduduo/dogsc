//! Project assets, local imports and thumbnail cards for the GPUI library.
use super::*;
use crate::project::MotionTitle;
use crate::project::{Segment, Source};
#[path = "GpuiMediaCard.rs"]
mod card;
#[path = "GpuiMediaRangeHandles.rs"]
mod handles;
pub(super) use card::MediaState;
use handles::Excerpt;

#[derive(Default)]
pub(super) struct SharedFolder {
    request: u64,
    automatic: HashSet<PathBuf>,
}

impl SharedFolder {
    fn replace(&mut self, files: &mut Vec<PathBuf>, incoming: Vec<PathBuf>) {
        files.retain(|p| !self.automatic.contains(p));
        self.automatic.clear();
        let manual: HashSet<_> = files.iter().cloned().collect();
        for path in incoming {
            if !manual.contains(&path) && self.automatic.insert(path.clone()) {
                files.push(path);
            }
        }
    }
}

pub(in crate::workspace) fn asset_folder_config() -> PathBuf {
    glib::user_config_dir().join("dogsc/asset-folder.json")
}

pub(in crate::workspace) fn asset_folder() -> Option<PathBuf> {
    let data = fs::read(asset_folder_config()).ok()?;
    serde_json::from_slice::<PathBuf>(&data)
        .ok()
        .filter(|p| p.is_absolute())
}

fn scan_shared_folder(path: &Path) -> ProjectResult<Vec<PathBuf>> {
    let mut files = vec![];
    for entry in fs::read_dir(path)
        .map_err(|e| format!("无法读取素材库 · {e}"))?
        .flatten()
    {
        if entry.file_type().is_ok_and(|t| t.is_file())
            && !entry.file_name().as_encoded_bytes().starts_with(b".")
            && local_asset(entry.path()).is_some()
        {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

pub(in crate::workspace) fn duration_label(time: f64) -> String {
    let seconds = time.round() as u64;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

fn insert_primary(
    p: &mut Project,
    mut segment: Segment,
    selection: Option<Excerpt>,
    at: f64,
) -> ProjectResult<usize> {
    let duration = p
        .sources
        .get(segment.source)
        .ok_or("原始素材不可用")?
        .duration;
    let range = selection
        .unwrap_or_else(|| Excerpt::full(duration))
        .checked(duration)?;
    segment.start = range.start;
    segment.duration = range.length();
    segment.speed = 1.;
    // The media card inserts the recording, not the occurrence representing
    // it in the library. Follow the recording's crop on this new occurrence.
    segment.crop = None;
    let (index, t) = p.locate(at);
    let clip = &p.segments[index];
    let boundary = if t - clip.start <= 1e-6 {
        index
    } else if clip.start + clip.duration - t <= 1e-6 {
        index + 1
    } else {
        p.split(at)?;
        index + 1
    };
    let end = p.segments.len();
    p.segments.push(segment);
    if boundary < end {
        p.move_segment(end, boundary)?;
    }
    Ok(boundary)
}

impl Workspace {
    fn import_video_excerpt(
        &mut self,
        path: PathBuf,
        selection: Option<Excerpt>,
        cx: &mut Context<Self>,
    ) {
        if self.inspector.media.importing {
            self.status = "正在导入视频…".into();
            return;
        }
        if self.timeline.locked(Tab::Clip) {
            self.status = "请先解锁主轨道。".into();
            return;
        }
        self.inspector.media.importing = true;
        let at = self.position;
        let root = self.project.root.clone();
        let revision = self.revision.clone();
        self.status = "正在导入视频…".into();
        let copy = cx.background_executor().spawn(async move {
            let source = crate::project::probe(&path)?;
            if let Some(bounds) = selection {
                bounds.checked(source.duration)?;
            }
            Project::copy_additional_video(&root, source)
        });
        cx.spawn(async move |entity, cx| {
            let prepared = copy.await;
            // Closing an editor while the background copy is running must
            // not leave an unreferenced file in that project's media folder.
            let copied = prepared.as_ref().ok().map(|source| source.video.clone());
            let applied = entity.update(cx, move |e, cx| {
                e.inspector.media.importing = false;
                match prepared {
                    Ok(source) if revision == e.revision => {
                        e.apply_video_excerpt(source, selection, at)
                    }
                    Ok(source) => {
                        let _ = fs::remove_file(source.video);
                        e.status = "工程已改变，请重新选择插入位置。".into();
                    }
                    Err(error) => e.status = error,
                }
                cx.notify();
            });
            if applied.is_err() {
                if let Some(path) = copied {
                    let _ = fs::remove_file(path);
                }
            }
        })
        .detach();
    }
    fn apply_video_excerpt(&mut self, source: Source, selection: Option<Excerpt>, at: f64) {
        let copied = source.video.clone();
        let mut index = 0;
        if self.edit(|p| {
            let segment = Segment {
                keyboard: Default::default(),
                source: p.sources.len(),
                start: 0.,
                duration: source.duration,
                speed: 1.,
                audio: Default::default(),
                crop: None,
            };
            p.sources.push(source);
            index = insert_primary(p, segment, selection, at)?;
            Ok(())
        }) {
            self.tab(Tab::Clip, Some(index));
            self.seek(at);
        } else {
            let _ = fs::remove_file(copied);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Import {
    Files,
    Folder,
    Title,
    Music,
    Overlay,
    Picture,
    Background,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Recording = 1,
    Video,
    Picture,
    Audio,
    Motion,
}
#[derive(Clone)]
pub(in crate::workspace) struct Asset {
    name: String,
    path: PathBuf,
    pub(super) kind: Kind,
    time: Option<f64>,
    pub(super) selection: Option<(Tab, usize, f64)>,
}
pub(super) fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
pub(super) fn local_asset(path: PathBuf) -> Option<Asset> {
    let kind = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => Kind::Video,
        "jpg" | "jpeg" | "png" => Kind::Picture,
        "wav" | "aac" | "mp3" | "flac" | "m4a" | "ogg" => Kind::Audio,
        "dmhtml" | "html" => Kind::Motion,
        _ => return None,
    };
    Some(Asset {
        name: stem(&path),
        path,
        kind,
        time: None,
        selection: None,
    })
}
pub(in crate::workspace) fn project_assets(p: &Project) -> Vec<Asset> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut t = 0.;
    for (i, s) in p.segments.iter().enumerate() {
        let src = &p.sources[s.source];
        if seen.insert(&src.video) {
            items.push(Asset {
                name: if s.source == 0 {
                    "本项目录制".into()
                } else if let Some(media) = &src.inserted {
                    media.name().to_owned()
                } else {
                    stem(&src.video)
                },
                path: src.video.clone(),
                kind: if s.source == 0 || !src.kind.is_empty() {
                    Kind::Recording
                } else {
                    Kind::Video
                },
                time: Some(src.duration),
                selection: Some((Tab::Clip, i, t)),
            });
        }
        t += s.length();
    }
    for (i, s) in p.stickers.iter().enumerate() {
        if seen.insert(&s.image) {
            let (name, kind) = if let Some(title) = &s.html {
                (stem(Path::new(&title.name)), Kind::Motion)
            } else {
                (
                    s.title
                        .as_ref()
                        .map_or_else(|| stem(&s.image), |c| c.text.clone()),
                    Kind::Picture,
                )
            };
            items.push(Asset {
                name,
                path: s.image.clone(),
                kind,
                time: None,
                selection: Some((Tab::Sticker, i, s.start)),
            });
        }
    }
    for (i, v) in p.video_clips.iter().enumerate() {
        if seen.insert(&v.path) {
            items.push(Asset {
                name: stem(&v.path),
                path: v.path.clone(),
                kind: Kind::Video,
                time: Some(v.source_file_end),
                selection: Some((Tab::Video, i, v.start)),
            });
        }
    }
    for (i, a) in p.audio_clips.iter().enumerate() {
        if seen.insert(&a.path) {
            items.push(Asset {
                name: stem(&a.path),
                path: a.path.clone(),
                kind: Kind::Audio,
                time: Some(a.end - a.start),
                selection: Some((Tab::Sound, i, a.start)),
            });
        }
    }
    items
}
const FRAME_WIDTH: u32 = 320;
const FRAME_HEIGHT: u32 = 200;
const FRAME_BYTES: usize = FRAME_WIDTH as usize * FRAME_HEIGHT as usize * 4;

fn decoder(path: &Path, at: f64, playing: bool) -> std::process::Command {
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args([
        "-v",
        "error",
        "-nostdin",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        crate::video::CONTAINERS,
        "-threads",
        "1",
    ]);
    if at > 0. {
        cmd.arg("-ss").arg(format!("{at:.6}"));
    }
    cmd.arg("-i")
        .arg(path)
        .args(["-map", "0:V:0", "-an", "-sn", "-dn"]);
    if !playing {
        cmd.args(["-frames:v", "1"]);
    }
    let rate = if playing { "fps=10," } else { "" };
    cmd.arg("-vf").arg(format!("{rate}scale={FRAME_WIDTH}:{FRAME_HEIGHT}:force_original_aspect_ratio=increase,crop={FRAME_WIDTH}:{FRAME_HEIGHT}"))
        .args(["-threads","1","-f","rawvideo","-pix_fmt","bgra","pipe:1"]);
    cmd
}

fn frame(bytes: Vec<u8>) -> Option<Arc<RenderImage>> {
    if bytes.len() != FRAME_BYTES {
        return None;
    }
    let pixels = image::RgbaImage::from_raw(FRAME_WIDTH, FRAME_HEIGHT, bytes)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

pub(in crate::workspace) fn thumbnail_at(path: &Path, at: f64) -> Option<Arc<RenderImage>> {
    let data = decoder(path, at, false).output().ok()?;
    if !data.status.success() {
        return None;
    }
    frame(data.stdout)
}

pub(in crate::workspace) fn thumbnail(path: &Path) -> Option<Arc<RenderImage>> {
    thumbnail_at(path, 0.)
}

// Backpressure keeps no more than one future frame queued. Dropping the
// receiver stops the decoder even if the project panel has been dismissed.
pub(in crate::workspace) fn preview_stream(
    path: PathBuf,
) -> std::sync::mpsc::Receiver<Arc<RenderImage>> {
    use std::{io::Read, process::Stdio};
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("dogsc-card".into())
        .spawn(move || {
            let Ok(mut child) = decoder(&path, 0., true)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                return;
            };
            if let Some(mut output) = child.stdout.take() {
                loop {
                    let mut bytes = vec![0; FRAME_BYTES];
                    if output.read_exact(&mut bytes).is_err() {
                        break;
                    }
                    let Some(image) = frame(bytes) else { break };
                    if tx.send(image).is_err() {
                        break;
                    }
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    rx
}
pub(super) fn import_title(p: &mut Project, path: &Path, at: f64) -> ProjectResult<usize> {
    let parsed = crate::editor::html_motion::read(path)?;
    let i = p.add_title(parsed.card.clone(), at)?;
    let total = p.duration();
    let s = &mut p.stickers[i];
    s.end = (s.start + parsed.duration).min(total);
    s.motion = parsed.motion;
    s.html = Some(MotionTitle {
        original: parsed.card,
        duration: parsed.duration,
        width: s.width,
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        style: Default::default(),
    });
    Ok(i)
}
impl Workspace {
    pub(in crate::workspace) fn reload_asset_folder(&mut self, cx: &mut Context<Self>) {
        self.inspector.library_folder.request += 1;
        let request = self.inspector.library_folder.request;
        let task = cx.background_executor().spawn(async {
            asset_folder().map_or_else(|| Ok(Vec::new()), |path| scan_shared_folder(&path))
        });
        cx.spawn(async move |entity, cx| {
            let files = task.await;
            let _ = entity.update(cx, |e, cx| {
                let st = &mut e.inspector;
                if st.library_folder.request != request {
                    return;
                }
                let files = files.unwrap_or_else(|error| {
                    e.status = error;
                    Vec::new()
                });
                st.library_folder.replace(&mut st.files, files);
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn add_external_file(&mut self, path: PathBuf) {
        if !path.is_file() || local_asset(path.clone()).is_none() {
            return;
        }
        self.inspector.library_folder.automatic.remove(&path);
        if !self.inspector.files.contains(&path) {
            self.inspector.files.push(path);
        }
        self.inspector.external = true;
        self.inspector.filter = 0;
        self.inspector.search.clear();
    }

    pub(super) fn choose_media(&mut self, kind: Import, cx: &mut Context<Self>) {
        if self.playing {
            self.toggle_play();
        }
        self.inspector.menu = false;
        let directory = kind == Import::Folder;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: !directory,
            directories: directory,
            multiple: kind == Import::Files,
            prompt: Some("导入".into()),
        });
        cx.spawn(async move |entity, cx| {
            let paths = picker.await;
            let _ = entity.update(cx, |e, cx| {
                match paths {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        if matches!(kind, Import::Files | Import::Folder) {
                            let mut files = if directory {
                                std::fs::read_dir(&paths[0])
                                    .into_iter()
                                    .flatten()
                                    .flatten()
                                    .map(|f| f.path())
                                    .collect()
                            } else {
                                paths
                            };
                            files.sort();
                            for f in files {
                                e.add_external_file(f);
                            }
                        } else {
                            e.import_path(kind, &paths[0]);
                        }
                    }
                    Ok(Err(err)) => e.status = format!("无法打开文件选择器 · {err}"),
                    Err(err) => e.status = err.to_string(),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn import_path(&mut self, kind: Import, path: &Path) {
        let track = match kind {
            Import::Title | Import::Picture => Tab::Sticker,
            Import::Music => Tab::Sound,
            Import::Overlay => Tab::Video,
            Import::Files | Import::Folder => Tab::Clip,
            Import::Background => Tab::Style,
        };
        if self.timeline.locked(track) {
            self.status = "请先解锁目标轨道。".into();
            return;
        }
        let at = self.position.min((self.project.duration() - 0.25).max(0.));
        let mut select = None;
        let ok = self.edit(|p| {
            let (tab, index) = match kind {
                Import::Title => (Tab::Sticker, import_title(p, path, at)?),
                Import::Overlay => (Tab::Video, p.add_video_clip(path, at)?),
                Import::Music => {
                    p.add_audio(path, at, "music")?;
                    (Tab::Sound, p.audio_clips.len() - 1)
                }
                Import::Picture => {
                    p.add_sticker(path, at, (at + 3.).min(p.duration()))?;
                    (Tab::Sticker, p.stickers.len() - 1)
                }
                Import::Background => return p.set_background_image(path),
                Import::Files | Import::Folder => {
                    p.append(path)?;
                    (Tab::Clip, p.segments.len() - 1)
                }
            };
            select = Some((tab, index));
            Ok(())
        });
        if ok {
            if let Some((tab, i)) = select {
                self.tab(tab, Some(i));
                self.seek(match tab {
                    Tab::Clip => self.project.segments[..i].iter().map(|s| s.length()).sum(),
                    Tab::Subtitle => self.project.cues[i].start,
                    _ => at,
                });
            }
        }
    }
    fn insert_asset(&mut self, a: &Asset, cx: &mut Context<Self>) {
        let selection = self.inspector.media.selection(&a.path);
        let Some((tab, i, _)) = a.selection else {
            if matches!(a.kind, Kind::Video | Kind::Recording) {
                self.import_video_excerpt(a.path.clone(), selection, cx);
                return;
            }
            self.import_path(
                match a.kind {
                    Kind::Audio => Import::Music,
                    Kind::Picture => Import::Picture,
                    Kind::Motion => Import::Title,
                    _ => Import::Files,
                },
                &a.path,
            );
            return;
        };
        let at = if tab == Tab::Clip {
            self.position
        } else {
            self.position.min((self.project.duration() - 0.25).max(0.))
        };
        let mut selected = 0;
        let ok = self.edit(|p| {
            let total = p.duration();
            match tab {
                Tab::Clip => {
                    let segment = p.segments.get(i).ok_or("主轨片段已变化")?.clone();
                    selected = insert_primary(p, segment, selection, at)?;
                }
                Tab::Sticker => {
                    let mut clip = p.stickers[i].clone();
                    clip.end = (at + clip.end - clip.start).min(total);
                    clip.start = at;
                    selected = p.stickers.len();
                    p.stickers.push(clip);
                }
                Tab::Video => {
                    let mut clip = p.video_clips[i].clone();
                    let duration = if let Some(bounds) = selection {
                        let bounds = bounds.checked(clip.source_file_end)?;
                        clip.source_start = bounds.start;
                        bounds.length() / clip.speed
                    } else {
                        clip.end - clip.start
                    };
                    clip.end = (at + duration).min(total);
                    clip.start = at;
                    selected = p.video_clips.len();
                    p.video_clips.push(clip);
                }
                Tab::Sound => {
                    let mut clip = p.audio_clips[i].clone();
                    clip.end = (at + clip.end - clip.start).min(total);
                    clip.start = at;
                    clip.fade_in = clip.fade_in.min(clip.end - at);
                    clip.fade_out = clip.fade_out.min(clip.end - at);
                    selected = p.audio_clips.len();
                    p.audio_clips.push(clip);
                }
                _ => return Err("无法插入此素材".into()),
            }
            Ok(())
        });
        if ok {
            self.tab(tab, Some(selected));
            self.seek(at);
        }
    }

    pub(super) fn library_assets(&mut self, cx: &mut Context<Self>) -> (usize, Vec<Asset>) {
        let project = project_assets(&self.project);
        let count = project.len();
        let mut assets = if self.inspector.external {
            self.inspector
                .files
                .iter()
                .cloned()
                .filter_map(local_asset)
                .collect()
        } else {
            project
        };
        let query = self.inspector.search.to_lowercase();
        assets.retain(|a| {
            (self.inspector.filter == 0 || a.kind as usize == self.inspector.filter)
                && a.name.to_lowercase().contains(&query)
        });
        if !self.inspector.decoding {
            if let Some(a) = assets.iter().find(|a| {
                matches!(a.kind, Kind::Recording | Kind::Video)
                    && !self.inspector.thumbs.contains_key(&a.path)
            }) {
                self.inspector.decoding = true;
                let path = a.path.clone();
                let input = path.clone();
                let known = a.time;
                let request = cx.background_executor().spawn(async move {
                    let duration = known.or_else(|| {
                        crate::project::probe(&input)
                            .ok()
                            .map(|source| source.duration)
                    });
                    (thumbnail(&input), duration)
                });
                cx.spawn(async move |entity, cx| {
                    let (frame, duration) = request.await;
                    let _ = entity.update(cx, |e, cx| {
                        if let Some(t) = duration {
                            e.inspector.media.durations.insert(path.clone(), t);
                        }
                        e.inspector.thumbs.insert(path, frame);
                        e.inspector.decoding = false;
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        (count, assets)
    }
}

impl Ui<'_, '_> {
    pub(super) fn library(
        &self,
        count: usize,
        assets: Vec<Asset>,
        layout: MediaGrid,
    ) -> AnyElement {
        let st = self.state;
        let actions = row()
            .gap(ui(4.))
            .child(self.icon("search", "搜索素材", |e, w, cx| {
                let search = e.inspector.search.clone();
                e.prompt_text("搜索素材", &search, w, cx, |e, s| {
                    e.inspector.search = s.trim().into()
                });
            }))
            .child(
                self.button("import-files", |e, _, cx| e.choose_media(Import::Files, cx))
                    .gap(ui(3.))
                    .px(ui(6.))
                    .bg(rgb(self.p.wash))
                    .text_color(rgb(self.p.blue))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(glyph("plus", 10., self.p.blue))
                    .child("导入"),
            );
        let tabs = self
            .segment(
                "lib-source",
                &[
                    &format!("本项目  {count}"),
                    &format!("素材库  {}", st.files.len()),
                ],
                usize::from(st.external),
                |e, i| e.inspector.external = i == 1,
            )
            .flex_1();
        let mut top =
            column()
                .px(ui(10.))
                .pt(ui(9.))
                .gap(ui(6.))
                .child(row().gap(ui(5.)).child(tabs).child(self.icon(
                    "folder-plus",
                    "添加素材文件夹",
                    |e, _, cx| e.choose_media(Import::Folder, cx),
                )));
        let mut filters = row().gap(ui(1.5));
        for (i, name) in ["全部", "录制", "视频", "图片", "音频", "动效"]
            .into_iter()
            .enumerate()
        {
            filters = filters.child(
                self.button(("filter", i), move |e, _, _| e.inspector.filter = i)
                    .flex_1()
                    .min_w_0()
                    .h(ui(19.))
                    .text_size(ui(9.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(self.p.muted))
                    .when(st.filter == i, |s| {
                        s.bg(rgb(self.p.wash)).text_color(rgb(self.p.blue))
                    })
                    .child(name),
            );
        }
        top = top.child(filters);
        if !st.search.is_empty() {
            top = top.child(
                self.button("reset-search", |e, _, _| e.inspector.search.clear())
                    .gap(ui(5.))
                    .child(text(st.search.clone()))
                    .child(glyph("close", 9., self.p.muted)),
            );
        }
        let mut grid = div()
            .id("library-results")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_x_hidden()
            .overflow_y_scroll()
            .p(ui(MediaGrid::EDGE))
            .child(if assets.is_empty() {
                self.label(if st.external && st.files.is_empty() {
                    "导入本地文件或选取素材文件夹"
                } else {
                    "没有匹配的素材"
                })
                .into_any_element()
            } else {
                Empty.into_any_element()
            });
        let (cols, width) = if st.list {
            (1, 47.)
        } else {
            (layout.columns, layout.card)
        };
        for (r, items) in assets.chunks(cols).enumerate() {
            let mut line =
                row()
                    .gap(ui(MediaGrid::GAP))
                    .mb(ui(if st.list { 11. } else { MediaGrid::ROW }));
            for (i, a) in items.iter().enumerate() {
                line = line.child(self.media_card(a.clone(), r * cols + i, width));
            }
            grid = grid.child(line);
        }
        let bottom = row()
            .h(ui(31.))
            .px(ui(7.))
            .gap(ui(3.))
            .border_t_1()
            .border_color(rgb(self.p.line))
            .child(
                self.icon("grid", "网格", |e, _, _| e.inspector.list = false)
                    .when(!st.list, |v| v.bg(rgb(self.p.wash))),
            )
            .child(
                self.icon("list", "列表", |e, _, _| e.inspector.list = true)
                    .when(st.list, |v| v.bg(rgb(self.p.wash))),
            )
            .child(
                self.icon("minus", "缩小缩略图", move |e, _, _| {
                    e.inspector.list = false;
                    e.inspector.preferred_width = layout.preferred(layout.card - MediaGrid::STEP);
                })
                .when(layout.card <= MediaGrid::MIN, |b| b.opacity(0.36)),
            )
            .child(
                self.track("card-size", layout.fraction(), move |e, t, _| {
                    e.inspector.list = false;
                    e.inspector.preferred_width = layout.at(t);
                })
                .tooltip(controls::tooltip("缩略图大小，双击恢复自动排列", self.dark)),
            )
            .child(
                self.icon("plus", "放大缩略图", move |e, _, _| {
                    e.inspector.list = false;
                    e.inspector.preferred_width = layout.preferred(layout.card + MediaGrid::STEP);
                })
                .when(layout.card >= layout.available, |b| b.opacity(0.36)),
            )
            .child(self.icon("more", "更多素材操作", |e, _, _| {
                e.inspector.menu = !e.inspector.menu
            }));
        let mut panel = self
            .shell()
            .child(self.header("素材", false, Some(actions.into_any_element())))
            .child(top)
            .child(grid);
        if st.menu {
            panel = panel.child(
                row()
                    .gap(ui(5.))
                    .justify_center()
                    .pb(ui(6.))
                    .child(self.command("add-picture", "导入图片", |e, _, cx| {
                        e.choose_media(Import::Picture, cx)
                    }))
                    .child(self.command("add-video", "画中画", |e, _, cx| {
                        e.choose_media(Import::Overlay, cx)
                    }))
                    .child(self.command("add-html", "动效", |e, _, cx| {
                        e.choose_media(Import::Title, cx)
                    })),
            );
        }
        panel.child(bottom).into_any_element()
    }
}
