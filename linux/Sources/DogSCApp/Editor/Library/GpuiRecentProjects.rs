//! Recent-project catalogue and the library rail's three-column chooser.
//! Reading the catalogue never opens a project for editing or runs migrations.
use super::*;
use crate::manifest::inside;
use std::{collections::HashSet, io, time::SystemTime};

const LIMIT: usize = 18;
const HISTORY: usize = 20;

#[derive(Default)]
pub(super) struct State {
    registered: bool,
    generation: usize,
    projects: Option<Vec<Card>>,
    error: Option<String>,
    imported: HashSet<PathBuf>,
    hovered: Option<usize>,
    hover_generation: usize,
    preview: Option<Arc<RenderImage>>,
}

struct Card {
    root: PathBuf,
    title: String,
    modified: String,
    video: Option<PathBuf>,
    thumbnail: Option<Arc<RenderImage>>,
    duration: Option<f64>,
    current: bool,
}

fn history_file() -> PathBuf {
    glib::user_config_dir().join("dogsc/recent-projects.json")
}

fn read_history(file: &Path) -> Vec<PathBuf> {
    fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn manifest(root: &Path) -> Option<PathBuf> {
    let name = if root.join("linux.json").is_file() {
        "linux.json"
    } else {
        "project.json"
    };
    inside(root, name).ok()
}

fn distinct(paths: impl IntoIterator<Item = PathBuf>, limit: usize) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(|p| p.is_absolute())
        .filter_map(|p| p.canonicalize().ok())
        .filter(|p| seen.insert(p.clone()) && manifest(p).is_some())
        .take(limit)
        .collect()
}

// The recorder and separate editor processes may all open projects at once.
fn remember(file: &Path, root: PathBuf) -> io::Result<()> {
    let folder = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(file.with_extension("lock"))?;
    lock.lock()?;
    let list = distinct(std::iter::once(root).chain(read_history(file)), HISTORY);
    let tmp = tempfile::NamedTempFile::new_in(folder)?;
    serde_json::to_writer(&tmp, &list)?;
    tmp.persist(file)?;
    Ok(())
}

impl State {
    fn stop_preview(&mut self, window: &Window) {
        self.hovered = None;
        self.hover_generation = self.hover_generation.wrapping_add(1);
        if let Some(image) = self.preview.take() {
            release_image(window, image);
        }
    }

    pub(super) fn release(&mut self, window: &Window) {
        if self.hovered.is_some() {
            self.stop_preview(window);
        }
        if let Some(cards) = self.projects.take() {
            for image in cards.into_iter().filter_map(|card| card.thumbnail) {
                release_image(window, image);
            }
        }
    }

    pub(super) fn register(&mut self, root: &Path, cx: &Context<Workspace>) {
        if self.registered {
            return;
        }
        self.registered = true;
        let root = root.to_owned();
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = remember(&history_file(), root) {
                    eprintln!("无法保存最近项目 · {error}");
                }
            })
            .detach();
    }
}

fn relative_time(modified: SystemTime) -> String {
    let minutes = modified.elapsed().unwrap_or_default().as_secs() / 60;
    match minutes {
        0 => "刚刚".into(),
        1..=59 => format!("{minutes} 分钟前"),
        60..=1439 => format!("{} 小时前", minutes / 60),
        _ => format!("{} 天前", minutes / 1440),
    }
}

fn card(root: PathBuf, current: &Path) -> Card {
    let file = manifest(&root);
    let modified = file
        .as_ref()
        .and_then(|p| p.metadata().ok())
        .and_then(|m| m.modified().ok())
        .map(relative_time)
        .unwrap_or_default();
    let data: serde_json::Value = file
        .and_then(|p| fs::File::open(p).ok())
        .and_then(|f| serde_json::from_reader(io::BufReader::new(f)).ok())
        .unwrap_or_default();
    let title = data["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            root.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
    let video = data["media"]["screen"]["relativePath"]
        .as_str()
        .and_then(|path| inside(&root, path).ok());
    Card {
        current: root == current,
        title,
        root,
        modified,
        video,
        thumbnail: None,
        duration: None,
    }
}

fn catalogue(current: &Path, history: Vec<PathBuf>, folders: Vec<PathBuf>) -> Vec<Card> {
    let current = current
        .canonicalize()
        .unwrap_or_else(|_| current.to_owned());
    let mut found = Vec::new();
    for folder in folders {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|s| s == "dogscproject")
                && !entry.file_name().to_string_lossy().starts_with('.')
                && entry.file_type().is_ok_and(|t| t.is_dir())
            {
                found.push((entry.metadata().and_then(|m| m.modified()).ok(), path));
            }
        }
    }
    found.sort_unstable_by(|a, b| b.cmp(a));
    let paths = std::iter::once(current.clone())
        .chain(history)
        .chain(found.into_iter().map(|(_, p)| p));
    distinct(paths, LIMIT)
        .into_iter()
        .map(|p| card(p, &current))
        .collect()
}

fn discover(current: &Path) -> Vec<Card> {
    #[derive(Default, serde::Deserialize)]
    struct Recorder {
        directory: Option<PathBuf>,
        recent_project: Option<PathBuf>,
    }
    let recorder: Recorder = fs::read(glib::user_config_dir().join("dogsc/recorder.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut recent = read_history(&history_file());
    recent.extend(recorder.recent_project);
    let default = glib::user_special_dir(glib::UserDirectory::Videos)
        .unwrap_or_else(|| glib::home_dir().join("Videos"))
        .join("DogSC/项目");
    let mut folders = vec![default];
    if let Some(folder) = recorder
        .directory
        .filter(|p| p.is_absolute() && p != &folders[0])
    {
        folders.push(folder);
    }
    catalogue(current, recent, folders)
}

pub(super) fn open(editor: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>) {
    if editor.playing {
        editor.toggle_play();
    }
    editor.settings = true;
    editor.controls.menu = Menu::Recent;
    let state = &mut editor.controls.recent;
    state.generation += 1;
    let generation = state.generation;
    state.projects = None;
    state.error = None;
    let current = editor.project.root.clone();
    let discovery = cx
        .background_executor()
        .spawn(async move { discover(&current) });
    cx.spawn(async move |weak, cx| {
        let cards = discovery.await;
        let videos: Vec<_> = cards
            .iter()
            .enumerate()
            .filter_map(|(i, c)| c.video.clone().map(|p| (i, p)))
            .collect();
        let visible = move |e: &Workspace| {
            e.settings
                && e.controls.menu == Menu::Recent
                && e.controls.recent.generation == generation
        };
        if !weak
            .update(cx, |e, cx| {
                if !visible(e) {
                    return false;
                }
                e.controls.recent.projects = Some(cards);
                cx.notify();
                true
            })
            .unwrap_or(false)
        {
            return;
        }
        // Keep the grid usable while decoding one thumbnail at a time.
        for (i, video) in videos {
            let (image, duration) = cx
                .background_executor()
                .spawn(async move {
                    let duration = crate::project::probe(&video)
                        .ok()
                        .map(|source| source.duration);
                    (inspector::library::thumbnail(&video), duration)
                })
                .await;
            if !weak
                .update(cx, |e, cx| {
                    if !visible(e) {
                        return false;
                    }
                    if let Some(card) = e
                        .controls
                        .recent
                        .projects
                        .as_mut()
                        .and_then(|list| list.get_mut(i))
                    {
                        card.thumbnail = image;
                        card.duration = duration;
                        cx.notify();
                    }
                    true
                })
                .unwrap_or(false)
            {
                break;
            }
        }
    })
    .detach();
}

fn close(e: &mut Workspace) {
    e.settings = false;
    e.controls.menu = Menu::Preferences;
}

fn open_card(e: &mut Workspace, root: &Path, cx: &mut Context<Workspace>) {
    if e.project.root == root {
        return;
    }
    // Bring an existing editor forward instead of contending for its lock.
    for handle in cx
        .windows()
        .into_iter()
        .filter_map(|h| h.downcast::<Workspace>())
    {
        if handle
            .read(cx)
            .is_ok_and(|other| other.project.root == root)
        {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            close(e);
            cx.notify();
            return;
        }
    }
    match Project::load(root).and_then(|project| open_editor(project, cx)) {
        Ok(()) => close(e),
        Err(err) => e.controls.recent.error = Some(err),
    }
    cx.notify();
}

fn hover(
    editor: &mut Workspace,
    index: usize,
    path: &Path,
    inside: bool,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let state = &mut editor.controls.recent;
    if !inside && state.hovered != Some(index) {
        return;
    }
    state.stop_preview(window);
    cx.notify();
    if !inside {
        return;
    }
    state.hovered = Some(index);
    let token = state.hover_generation;
    let path = path.to_owned();
    cx.spawn_in(window, async move |weak, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(220))
            .await;
        let active = move |e: &Workspace| {
            e.settings
                && e.controls.menu == Menu::Recent
                && e.controls.recent.hover_generation == token
                && e.controls.recent.hovered == Some(index)
        };
        if !weak.update(cx, |e, _| active(e)).unwrap_or(false) {
            return;
        }
        let receiver = inspector::library::preview_stream(path);
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let showing = weak
                .update_in(cx, |e, w, cx| {
                    if !active(e) {
                        return false;
                    }
                    match receiver.try_recv() {
                        Ok(image) => {
                            if let Some(old) = e.controls.recent.preview.replace(image) {
                                release_image(w, old);
                            }
                            cx.notify();
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => return false,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    }
                    true
                })
                .unwrap_or(false);
            if !showing {
                break;
            }
        }
    })
    .detach();
}

fn tile(entry: &Card, index: usize, editor: &Workspace, cx: &Context<Workspace>) -> Stateful<Div> {
    let p = palette(editor.dark);
    let mut frame = div()
        .relative()
        .flex_none()
        .w_full()
        .h(ui(77.))
        .rounded(ui(6.))
        .overflow_hidden()
        .bg(rgb(p.panel))
        .flex()
        .items_center()
        .justify_center();
    let state = &editor.controls.recent;
    let preview = state
        .preview
        .as_ref()
        .filter(|_| state.hovered == Some(index));
    if let Some(image) = preview.or(entry.thumbnail.as_ref()).cloned() {
        frame = frame.child(img(image).size_full().object_fit(ObjectFit::Cover));
    } else {
        frame = frame.child(glyph("shelf-media", 18., p.muted));
    }
    if let Some(t) = entry.duration {
        frame = frame.child(
            div()
                .absolute()
                .bottom(ui(4.))
                .right(ui(4.))
                .rounded(ui(4.))
                .px(ui(4.))
                .text_size(ui(9.))
                .line_height(ui(13.))
                .bg(rgba(0x00000094))
                .text_color(rgb(0xffffff))
                .child(inspector::library::duration_label(t)),
        );
    }
    let mut open = div()
        .id(("recent-open", index))
        .flex()
        .flex_col()
        .gap(ui(5.))
        .w_full()
        .child(frame)
        .when_some(entry.video.clone(), |area, path| {
            area.on_hover(
                cx.listener(move |e, inside: &bool, w, cx| hover(e, index, &path, *inside, w, cx)),
            )
        })
        .child(
            div()
                .truncate()
                .text_size(ui(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(entry.title.clone()),
        );
    let mut footer = div()
        .flex()
        .items_center()
        .w_full()
        .h(ui(18.))
        .text_size(ui(9.))
        .text_color(rgb(p.blue))
        .child(
            div()
                .flex_1()
                .truncate()
                .text_color(rgb(p.muted))
                .child(entry.modified.clone()),
        );
    if entry.current {
        footer = footer.child("当前项目");
    } else {
        let root = entry.root.clone();
        open = open
            .cursor_pointer()
            .tooltip(tooltip(
                &format!("打开项目 · {}", root.display()),
                editor.dark,
            ))
            .on_click(cx.listener(move |e, _, _, cx| open_card(e, &root, cx)));
        if let Some(video) = entry.video.clone() {
            if editor.controls.recent.imported.contains(&video) {
                footer = footer.child("已导入");
            } else {
                footer = footer.child(
                    button(
                        cx,
                        editor.dark,
                        ("recent-import", index),
                        "导入素材",
                        move |e, _, _| {
                            if !video.is_file() {
                                e.controls.recent.error = Some("原始录制不可用".into());
                                return;
                            }
                            e.add_external_file(video.clone());
                            e.controls.recent.imported.insert(video.clone());
                            e.tab(Tab::Clip, None);
                            close(e);
                        },
                    )
                    .h(ui(18.))
                    .px(ui(5.))
                    .gap(ui(3.))
                    .bg(rgb(p.wash))
                    .child(glyph("plus", 9., p.blue))
                    .child("导入素材"),
                );
            }
        } else {
            footer = footer.child("无可用录制");
        }
    }
    div()
        .id(("recent-card", index))
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(ui(4.))
        .p(ui(6.))
        .rounded(ui(10.))
        .border_1()
        .border_color(rgb(if entry.current { p.blue } else { p.line }))
        .bg(rgb(p.well))
        .child(open)
        .child(footer)
}

pub(super) fn panel(editor: &Workspace, cx: &Context<Workspace>) -> AnyElement {
    let p = palette(editor.dark);
    let state = &editor.controls.recent;
    let mut grid = div()
        .id("recent-grid")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(ui(10.));
    match &state.projects {
        None => grid = grid.child("正在读取最近项目…"),
        Some(entries) if entries.is_empty() => grid = grid.child("暂无最近项目"),
        Some(entries) => {
            for (row, cards) in entries.chunks(3).enumerate() {
                let mut line = div().flex_none().flex().gap(ui(9.)).w_full();
                for (i, entry) in cards.iter().enumerate() {
                    line = line.child(tile(entry, row * 3 + i, editor, cx));
                }
                for _ in cards.len()..3 {
                    line = line.child(div().flex_1());
                }
                grid = grid.child(line);
            }
        }
    }
    let header = div()
        .flex_none()
        .flex()
        .items_center()
        .w_full()
        .pb(ui(10.))
        .border_b_1()
        .border_color(rgb(p.line))
        .child(
            div()
                .flex_1()
                .text_size(ui(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("最近项目"),
        )
        .child(
            button(cx, editor.dark, "recent-close", "关闭", |e, _, _| {
                close(e)
            })
            .size(ui(22.))
            .bg(rgb(p.well))
            .child(glyph("close", 11., p.text)),
        );
    let footer = div()
        .flex_none()
        .pt(ui(9.))
        .border_t_1()
        .border_color(rgb(p.line))
        .text_size(ui(10.))
        .text_color(rgb(if state.error.is_some() {
            0xd43434
        } else {
            p.muted
        }))
        .child(state.error.clone().unwrap_or_else(|| {
            "悬停预览原始录制。导入素材会添加到素材库，保留当前时间线。".to_owned()
        }));
    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000044))
        .child(
            div()
                .id("recent-projects")
                .w(ui(522.))
                .h(ui(406.))
                .flex()
                .flex_col()
                .gap(ui(11.))
                .p(ui(16.))
                .rounded(ui(14.))
                .text_color(rgb(p.text))
                .bg(rgb(p.panel))
                .shadow_lg()
                .occlude()
                .on_mouse_down_out(cx.listener(|e, _, _, cx| {
                    close(e);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(header)
                .child(grid)
                .child(footer),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{catalogue, read_history, remember, HISTORY, LIMIT};
    use std::{
        fs,
        os::unix::fs::symlink,
        path::{Path, PathBuf},
    };

    fn project(dir: &Path, name: &str) -> PathBuf {
        let root = dir.join(format!("{name}.dogscproject"));
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join("project.json"),
            format!(r#"{{"title":"{name}","media":{{"screen":{{"relativePath":"screen.mov"}}}}}}"#),
        )
        .unwrap();
        fs::write(root.join("screen.mov"), b"sample").unwrap();
        root
    }

    #[test]
    fn current_project_appears_once_even_with_aliases_and_recorder_history() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let first = project(dir, "current");
        let alias = dir.join("alias.dogscproject");
        symlink(&first, &alias).unwrap();
        let second = project(dir, "another");
        let third = project(dir, "older");
        let cards = catalogue(
            &first,
            vec![
                alias,
                second.clone(),
                first.clone(),
                second.clone(),
                dir.join("deleted"),
            ],
            vec![dir.into(), dir.into()],
        );
        assert_eq!(cards.len(), 3);
        assert_eq!(cards.iter().filter(|c| c.current).count(), 1);
        assert!(cards[0].current);
        assert_eq!(cards[0].root, first);
        assert_eq!(cards[1].root, second);
        assert_eq!(cards[2].root, third);
        assert_eq!(
            cards[1].video.as_deref(),
            Some(second.join("screen.mov").as_path())
        );
    }

    #[test]
    fn recent_catalogue_prefer_linux_sidecar_and_reject_external_media() {
        let tmp = tempfile::tempdir().unwrap();
        let first = project(tmp.path(), "base");
        let second = project(tmp.path(), "other");
        fs::write(
            first.join("linux.json"),
            r#"{"title":"Linux 编辑版","media":{"screen":{"relativePath":"link.mov"}}}"#,
        )
        .unwrap();
        symlink(second.join("screen.mov"), first.join("link.mov")).unwrap();
        let cards = catalogue(&first, vec![], vec![]);
        assert_eq!(cards[0].title, "Linux 编辑版");
        assert!(cards[0].video.is_none());
    }

    #[test]
    fn project_registration_moves_to_front_drops_stale_entries_and_limits_history() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let file = dir.join("prefs/recent.json");
        let mut paths = vec![];
        for i in 0..HISTORY + 2 {
            let path = project(dir, &format!("project-{i}"));
            remember(&file, path.clone()).unwrap();
            paths.push(path);
        }
        let stored = read_history(&file);
        assert_eq!(stored.len(), HISTORY);
        assert_eq!(stored.first(), paths.last());
        assert!(!stored.contains(&paths[0]));
        fs::remove_file(paths[3].join("project.json")).unwrap();
        remember(&file, paths[5].clone()).unwrap();
        let stored = read_history(&file);
        assert_eq!(stored.len(), HISTORY - 1);
        assert_eq!(stored[0], paths[5]);
        assert_eq!(catalogue(&paths[4], stored, vec![dir.into()]).len(), LIMIT);
    }
}
