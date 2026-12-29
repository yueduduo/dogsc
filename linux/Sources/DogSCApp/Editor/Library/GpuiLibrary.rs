//! Project assets, local imports and thumbnail cards for the GPUI library.
use super::*;
use crate::project::MotionTitle;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Import {
    Files,
    Folder,
    Subtitles,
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
pub(super) struct Asset {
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
pub(super) fn project_assets(p: &Project) -> Vec<Asset> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut t = 0.;
    for (i, s) in p.segments.iter().enumerate() {
        let src = &p.sources[s.source];
        if seen.insert(&src.video) {
            items.push(Asset {
                name: if s.source == 0 {
                    "本项目录制".into()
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
pub(in crate::workspace) fn thumbnail(path: &Path) -> Option<Arc<RenderImage>> {
    let data = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            crate::video::CONTAINERS,
            "-threads",
            "1",
            "-i",
        ])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=176:108:force_original_aspect_ratio=increase,crop=176:108",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "pipe:1",
        ])
        .output()
        .ok()?;
    if !data.status.success() || data.stdout.len() != 176 * 108 * 4 {
        return None;
    }
    let frame = image::RgbaImage::from_raw(176, 108, data.stdout)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(frame)])))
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
    pub(in crate::workspace) fn add_external_file(&mut self, path: PathBuf) {
        if !path.is_file() || local_asset(path.clone()).is_none() {
            return;
        }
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
            prompt: Some(
                if kind == Import::Subtitles {
                    "替换已有字幕"
                } else {
                    "导入"
                }
                .into(),
            ),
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
            Import::Subtitles => Tab::Subtitle,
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
                Import::Subtitles => {
                    p.import_srt(path)?;
                    (Tab::Subtitle, 0)
                }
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
    fn insert_asset(&mut self, a: &Asset) {
        let Some((tab, i, _)) = a.selection else {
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
        let at = self.position.min((self.project.duration() - 0.25).max(0.));
        let mut selected = 0;
        let mut time = at;
        let ok = self.edit(|p| {
            let total = p.duration();
            match tab {
                Tab::Clip => {
                    let mut segment = p.segments[i].clone();
                    segment.start = 0.;
                    segment.duration = p.sources[segment.source].duration;
                    segment.speed = 1.;
                    selected = p.segments.len();
                    p.segments.push(segment);
                    time = total;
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
                    clip.end = (at + clip.end - clip.start).min(total);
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
            self.seek(time);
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
                let request = cx
                    .background_executor()
                    .spawn(async move { thumbnail(&input) });
                cx.spawn(async move |entity, cx| {
                    let frame = request.await;
                    let _ = entity.update(cx, |e, cx| {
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
    fn media_card(&self, a: Asset, i: usize, width: f32) -> Div {
        let height = width / 1.6;
        let mut frame = row()
            .relative()
            .justify_center()
            .w(ui(width))
            .h(ui(height))
            .bg(rgb(self.p.well))
            .rounded(ui(7.))
            .overflow_hidden();
        if let Some(Some(image)) = self.state.thumbs.get(&a.path) {
            frame = frame.child(
                img(image.clone())
                    .rounded(ui(7.))
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            );
        } else if matches!(a.kind, Kind::Picture)
            || (a.kind == Kind::Motion && a.selection.is_some())
        {
            frame = frame.child(
                img(a.path.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        } else {
            frame = frame.child(glyph(
                match a.kind {
                    Kind::Audio => "music",
                    Kind::Motion => "sparkle",
                    _ => "media",
                },
                15.,
                self.p.muted,
            ));
        }
        if let Some(time) = a.time {
            let n = time.round() as usize;
            frame = frame.child(
                div()
                    .absolute()
                    .top(ui(2.))
                    .left(ui(2.))
                    .rounded(ui(3.))
                    .px(ui(2.))
                    .text_size(ui(7.75))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xffffff))
                    .bg(rgba(0x151b26b5))
                    .child(format!("{:02}:{:02}", n / 60, n % 60)),
            );
        }
        let preview = a.clone();
        let button = self
            .button(("asset", i), move |e, _, _| {
                if let Some((tab, index, time)) = preview.selection {
                    e.tab(tab, Some(index));
                    e.seek(time);
                } else {
                    e.insert_asset(&preview);
                }
            })
            .h(ui(height))
            .w(ui(width))
            .child(frame)
            .tooltip(controls::tooltip(&a.name, self.dark));
        let name = text(a.name.clone()).text_size(ui(9.)).flex_1();
        let plus = self
            .button(("insert-asset", i), move |e, _, _| e.insert_asset(&a))
            .w(ui(16.))
            .h(ui(16.))
            .child(glyph("plus", 11., self.p.muted));
        let title = row()
            .min_w_0()
            .h(ui(16.))
            .gap(ui(2.))
            .child(name)
            .child(plus);
        if self.state.list {
            row()
                .w_full()
                .gap(ui(7.))
                .child(button)
                .child(title.flex_1())
        } else {
            column().w(ui(width)).gap(ui(3.)).child(button).child(title)
        }
    }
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
