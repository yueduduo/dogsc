//! Primary-lane actions operate on the clicked segment. Right-clicking must
//! not move the playhead, which controls split and ripple availability.
use super::*;
use crate::project::{AudioClip, Segment};
use thumbnails::waveform::channels;

const EPS: f64 = 1e-6;

pub(crate) enum Junction {
    Merge,
    Restore(Segment),
}

pub(crate) fn junction(p: &Project, boundary: usize) -> Option<Junction> {
    let previous = boundary.checked_sub(1).and_then(|i| p.segments.get(i));
    let next = p.segments.get(boundary);
    let anchor = previous.or(next)?;
    let source = p.sources.get(anchor.source)?;
    let start = previous.map_or(0., |s| s.start + s.duration);
    let end = next.map_or(source.duration, |s| s.start);
    if let (Some(a), Some(b)) = (previous, next) {
        if a.source != b.source {
            return None;
        }
        if (end - start).abs() < EPS
            && (a.speed - b.speed).abs() < EPS
            && a.audio == b.audio
            && a.crop == b.crop
        {
            return Some(Junction::Merge);
        }
    }
    (end - start > EPS).then_some({
        Junction::Restore(Segment {
            keyboard: anchor.keyboard.clone(),
            crop: anchor.crop,
            source: anchor.source,
            start,
            duration: end - start,
            speed: 1.,
            audio: anchor.audio,
        })
    })
}

// Inverse ripple. An interval spanning the cut grows to keep its end synced.
// An independent video cannot grow past its source, so split and resume it.
fn insert_gap(p: &mut Project, boundary: usize, segment: Segment) {
    let at: f64 = p.segments[..boundary].iter().map(Segment::length).sum();
    let delta = segment.length();
    if boundary < p.segments.len() {
        let shift = |start: &mut f64, end: &mut f64| {
            if *start >= at - EPS {
                *start += delta;
                *end += delta;
            } else if *end > at + EPS {
                *end += delta;
            }
        };
        macro_rules! shift_all {
            ($($items:expr),+) => {
                $(for item in &mut $items { shift(&mut item.start, &mut item.end); })+
            };
        }
        shift_all!(
            p.zooms,
            p.screen_motions,
            p.masks,
            p.stickers,
            p.cues,
            p.audio_clips
        );
        for mark in &mut p.markers {
            if mark.time >= at - EPS {
                mark.time += delta;
            }
        }
        let mut videos = Vec::with_capacity(p.video_clips.len());
        for mut video in p.video_clips.drain(..) {
            if video.start < at - EPS && video.end > at + EPS {
                let mut before = video.clone();
                before.end = at;
                videos.push(before);
                video.source_start = video.source_time(at);
                video.start = at;
            }
            shift(&mut video.start, &mut video.end);
            videos.push(video);
        }
        p.video_clips = videos;
    }
    p.segments.insert(boundary, segment);
}

pub(crate) fn apply_junction(p: &mut Project, boundary: usize) -> Result<()> {
    match junction(p, boundary).ok_or("此处没有可还原或合并的剪切点")? {
        Junction::Merge => {
            let next = p.segments.remove(boundary);
            p.segments[boundary - 1].duration += next.duration;
        }
        Junction::Restore(segment) => insert_gap(p, boundary, segment),
    }
    Ok(())
}

pub(crate) fn start_of(p: &Project, index: usize) -> f64 {
    p.segments[..index].iter().map(Segment::length).sum()
}

pub(crate) fn selection(p: &Project, index: usize) -> Project {
    let mut snapshot = p.clone();
    snapshot.rebuild(vec![(index, snapshot.segments[index].clone())]);
    snapshot
}

fn owned_media(p: &Project, path: &Path) -> Result<PathBuf> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let root = p.root.canonicalize().map_err(|e| e.to_string())?;
    if path.starts_with(&root) {
        Ok(path)
    } else {
        // Clock-aligned sidecars live only as long as the current session.
        Project::copy_media(&root, &path)
    }
}

pub(crate) fn overlay(p: &mut Project, index: usize) -> Result<()> {
    let s = &p.segments[index];
    let source = &p.sources[s.source];
    let start = start_of(p, index);
    let (cw, ch) = crate::scene::canvas_size(p);
    let aspect = cw / ch * source.height as f64 / source.width as f64;
    let width = 0.36_f64.min(0.8 / aspect).max(0.02);
    p.video_clips.push(crate::video::VideoClip {
        path: owned_media(p, &source.video)?,
        start,
        end: start + s.length(),
        source_start: s.start,
        source_file_end: source.duration,
        speed: s.speed,
        x: 0.96 - width,
        y: 0.04,
        width,
        height: (width * aspect).min(0.8),
        opacity: 1.,
    });
    Ok(())
}

pub(crate) fn has_audio(p: &Project, index: usize) -> bool {
    let s = &p.segments[index];
    let (system, mic) = s.audio.levels(p);
    channels(&p.sources[s.source])
        .iter()
        .zip([system, system, mic])
        .any(|(path, volume)| path.is_some() && volume > 0.)
}

pub(crate) fn detach(p: &mut Project, index: usize) -> Result<()> {
    let s = &p.segments[index];
    let source = &p.sources[s.source];
    let start = start_of(p, index);
    let (system, mic) = s.audio.levels(p);
    let mut tracks = Vec::new();
    for (i, (path, volume)) in channels(source)
        .into_iter()
        .zip([system, system, mic])
        .enumerate()
    {
        let Some(path) = path.filter(|_| volume > 0.) else {
            continue;
        };
        tracks.push(AudioClip {
            path: owned_media(p, path)?,
            start,
            end: start + s.length(),
            source_start: s.start,
            speed: s.speed,
            volume,
            fade_in: 0.,
            fade_out: 0.,
            kind: if i == 2 { "voiceover" } else { "effect" }.into(),
        });
    }
    if tracks.is_empty() {
        return Err("此片段没有可分离的声音".into());
    }
    let audio = &mut p.segments[index].audio;
    if system > 0. && (source.system.is_some() || source.has_audio) {
        audio.is_system_muted = Some(true);
    }
    if mic > 0. && source.mic.is_some() {
        audio.is_microphone_muted = Some(true);
    }
    p.audio_clips.extend(tracks);
    Ok(())
}

pub(crate) fn rates(current: f64) -> Vec<f64> {
    let mut values = vec![1., 1.5, 2., 4., 8., 12., 20., 50., 100.];
    if !values.iter().any(|n| (current - n).abs() < EPS) {
        values.push(current);
        values.sort_by(f64::total_cmp);
    }
    values
}

struct Popup<'a> {
    menu: gtk::Menu,
    editor: &'a Editor,
}

impl<'a> Popup<'a> {
    fn new(editor: &'a Editor) -> Self {
        let menu = editor.timeline_menu();
        menu.set_reserve_toggle_size(false);
        Self { menu, editor }
    }
    fn rule(&self) {
        self.menu.append(&gtk::SeparatorMenuItem::new());
    }
    fn action(&self, title: &str, enabled: bool, op: impl Fn(&mut Editor) + 'static) {
        let item = gtk::MenuItem::new();
        let row = gtk::Box::new(Horizontal, 12);
        let resolved = shortcuts::hint(title);
        let (title, key) = resolved.rsplit_once("  ").unwrap_or((&resolved, ""));
        let title = gtk::Label::new(Some(&crate::localization::text(title)));
        title.set_xalign(0.);
        row.pack_start(&title, true, true, 0);
        if !key.is_empty() {
            let key = gtk::Label::new(Some(key));
            key.style_context().add_class("dim-label");
            row.add(&key);
        }
        item.add(&row);
        item.set_sensitive(enabled);
        let handle = self.editor.handle.clone();
        let project = Rc::downgrade(&self.editor.project);
        item.connect_activate(move |_| {
            apply(&handle, |e| {
                if project.ptr_eq(&Rc::downgrade(&e.project)) && e.job.is_none() {
                    op(e)
                } else {
                    e.note("工程状态已变化，请重新选择片段。")
                }
            })
        });
        self.menu.append(&item);
    }
}

impl Editor {
    pub(super) fn primary_menu(&self, index: usize) -> gtk::Menu {
        let p = &self.project;
        let segment = &p.segments[index];
        let at = start_of(p, index);
        let inside = self.position > at + EPS && self.position < at + segment.length() - EPS;
        let edit = !self.locked_tracks.contains(&Tab::Clip);
        let select = move |e: &mut Editor| {
            if e.index() != index {
                e.seek(at + 1e-8, false);
            }
            e.tab(Tab::Clip, None);
        };
        let menu = Popup::new(self);
        menu.action("复制片段  Ctrl+C", true, move |e| {
            e.clipboard = Some(clipboard::Selection::Clip(Box::new(selection(
                &e.project, index,
            ))));
            e.note("已复制片段及关联轨道 · Ctrl+V 粘贴到当前片段后");
        });
        menu.action("制作副本  Ctrl+D", edit, move |e| {
            select(e);
            let clipboard = e.clipboard.take();
            e.copy();
            e.paste();
            e.clipboard = clipboard;
        });
        menu.action("粘贴片段  Ctrl+V", self.clipboard.is_some(), move |e| {
            select(e);
            e.paste();
        });
        let copied = matches!(self.clipboard, Some(clipboard::Selection::Clip(_)));
        menu.action(
            if copied {
                "粘贴属性  Ctrl+Shift+V"
            } else {
                "粘贴属性（请先复制一个片段）  Ctrl+Shift+V"
            },
            edit && copied,
            move |e| {
                select(e);
                e.paste_attributes();
            },
        );
        menu.rule();
        menu.action("预渲染此片段", true, move |e| {
            e.preview_segment(selection(&e.project, index))
        });
        menu.action(
            "复制到画面叠加",
            !self.locked_tracks.contains(&Tab::Video),
            move |e| {
                let i = e.project.video_clips.len();
                e.edit(at, |p| overlay(p, index));
                if e.project.video_clips.len() > i {
                    e.tab(Tab::Video, Some(i));
                }
            },
        );
        menu.action(
            "分离音频",
            edit && !self.locked_tracks.contains(&Tab::Sound) && has_audio(p, index),
            move |e| {
                let i = e.project.audio_clips.len();
                e.edit(at, |p| detach(p, index));
                if e.project.audio_clips.len() > i {
                    e.tab(Tab::Sound, Some(i));
                }
            },
        );
        menu.rule();
        menu.action("在播放头处分割  S", edit && inside, Editor::split);
        menu.rule();
        let speed = Popup::new(self);
        for rate in rates(segment.speed) {
            let current = (rate - segment.speed).abs() < EPS;
            let name = format!("{}{}×", if current { "✓ " } else { "" }, rate);
            speed.action(&name, !current, move |e| {
                e.edit(at + 1e-8, |p| p.speed(index, rate));
            });
        }
        speed.rule();
        speed.action("按住 Ctrl 拖右端自由变速", false, |_| {});
        let submenu = gtk::MenuItem::with_label(&crate::localization::text("片段速度"));
        speed.menu.show_all();
        submenu.set_sensitive(edit);
        submenu.set_submenu(Some(&speed.menu));
        menu.menu.append(&submenu);
        menu.rule();
        menu.action("波纹删除播放头之前  Q", edit && inside, |e| {
            e.trim(true)
        });
        menu.action("波纹删除播放头之后  W", edit && inside, |e| {
            e.trim(false)
        });
        let mut heading = true;
        for boundary in [index, index + 1] {
            let Some(change) = junction(p, boundary) else {
                continue;
            };
            if heading {
                menu.rule();
                heading = false;
            }
            let name = match change {
                Junction::Merge => if boundary == index {
                    "合并与前一片段"
                } else {
                    "合并与后一片段"
                }
                .to_owned(),
                Junction::Restore(s) => {
                    let title = if boundary == 0 {
                        "还原开头剪辑"
                    } else if boundary == p.segments.len() {
                        "还原结尾剪辑"
                    } else if boundary == index {
                        "还原前侧剪切缺口"
                    } else {
                        "还原后侧剪切缺口"
                    };
                    let stamp = clock(s.duration);
                    format!(
                        "{title}（已剪 {}）",
                        stamp.strip_prefix('0').unwrap_or(&stamp)
                    )
                }
            };
            let position = start_of(p, boundary);
            menu.action(&name, edit, move |e| {
                e.edit(position, |p| apply_junction(p, boundary))
            });
        }
        menu.rule();
        menu.action(
            "删除主片段  D",
            edit && p.segments.len() > 1,
            move |e| e.edit(at, |p| p.delete(index)),
        );
        menu.menu.show_all();
        menu.menu
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/TimelinePrimaryEditingTests.rs"]
mod tests;
