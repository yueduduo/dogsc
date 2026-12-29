//! Shared command dispatch for GPUI keys, the toolbar and context menus.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Command {
    Tool(u8),
    Undo,
    Redo,
    Split,
    Copy,
    Paste,
    Duplicate,
    Attributes,
    Delete,
    Mark,
    Ripple(bool),
    Overlay,
    Detach,
    Repair(usize),
    Rate(f64),
    Menu(Menu),
    Toggle(Track),
    Show,
    Waves(bool),
    Snap,
    Zoom(f64),
    Assist,
    Freeze,
    Subtitle,
    Voice,
    Preview,
}

fn delete_item(p: &mut Project, lane: Track, i: usize) -> EditResult<()> {
    macro_rules! remove {
        ($items:expr) => {{
            if i >= $items.len() {
                return Err("请重新选择片段。".into());
            }
            $items.remove(i);
        }};
    }
    match lane {
        Track::Zoom => remove!(p.zooms),
        Track::Mask => remove!(p.masks),
        Track::Motion => remove!(p.screen_motions),
        Track::Sticker => remove!(p.stickers),
        Track::Sound => remove!(p.audio_clips),
        Track::Video => remove!(p.video_clips),
        Track::Subtitle => remove!(p.cues),
        _ => return Err("请先选择一个片段。".into()),
    }
    Ok(())
}

impl Workspace {
    pub(in crate::workspace) fn timeline_split(&mut self) {
        let at = self.position;
        if self.edit(|p| p.split(at)) {
            self.tab(Tab::Clip, None);
            self.seek(at + 1e-8);
        }
    }

    pub(in crate::workspace) fn timeline_mark(&mut self) {
        let time = self.position;
        self.edit(|p| {
            p.markers.push(Marker {
                time,
                name: format!("标记 {}", p.markers.len() + 1),
            });
            p.markers.sort_by(|a, b| a.time.total_cmp(&b.time));
            Ok(())
        });
    }

    fn timeline_paste(&mut self, selection: Selection, index: usize) {
        if let Selection::Clip(snapshot) = selection {
            let dest = main::start_of(&self.project, index + 1);
            if self.edit(|p| clipboard::insert_clip(p, *snapshot, index)) {
                self.tab(Tab::Clip, None);
                self.seek(dest + 1e-8);
            }
        } else {
            let at = self.position;
            let mut inserted = None;
            if self.edit(|p| {
                inserted = Some(selection.insert(p, at)?);
                Ok(())
            }) {
                if let Some((lane, i)) = inserted {
                    self.tab(tab(lane), Some(i));
                }
            }
        }
    }

    pub(in crate::workspace) fn timeline_modal(&mut self, key: &str) -> bool {
        if self.timeline.preview.is_none() {
            return false;
        }
        if key == "escape" {
            self.timeline.preview = None;
        }
        true
    }

    pub(in crate::workspace) fn timeline_key(
        &mut self,
        key: &str,
        ctrl: bool,
        shift: bool,
    ) -> bool {
        use Command::*;
        if key == "escape" {
            if self.timeline.voice.take().is_some() {
                if self.playing {
                    self.toggle_play();
                }
                self.status.clear();
                return true;
            }
            let menu = self.timeline.menu.take().is_some();
            let gesture = self.timeline.gesture.take().is_some();
            if gesture {
                self.status.clear();
            }
            return menu || gesture;
        }
        let cmd = match (ctrl, key) {
            (true, "c") => Copy,
            (true, "v") if shift => Attributes,
            (true, "v") => Paste,
            (true, "d") => Duplicate,
            (false, "m") => Mark,
            (false, "q") => Ripple(true),
            (false, "w") => Ripple(false),
            (false, "s") => Split,
            (false, "d" | "delete" | "backspace") => Delete,
            _ => return false,
        };
        self.timeline_command(cmd, None, Point::default());
        true
    }

    pub(super) fn timeline_command(
        &mut self,
        cmd: Command,
        target: Option<usize>,
        position: Point<Pixels>,
    ) {
        self.timeline.menu = None;
        self.timeline.gesture = None;
        let index = target.unwrap_or_else(|| self.index());
        if index >= self.project.segments.len() {
            self.status = "目标片段已变化，请重新选择。".into();
            return;
        }
        let (active, selected) = if target.is_some() {
            (Track::Clip, None)
        } else {
            (track(self.active), self.selected)
        };
        let at = self.position;
        let start = main::start_of(&self.project, index);
        use Command::*;
        match cmd {
            Tool(tool) => self.timeline.tool = tool,
            Undo => self.undo(),
            Redo => self.redo(),
            Split => self.timeline_split(),
            Mark => self.timeline_mark(),
            Copy | Duplicate => {
                let copy = Selection::capture(&self.project, active, selected, index);
                if matches!(cmd, Copy) {
                    self.timeline.clipboard = Some(copy);
                    self.status = "已复制片段 · Ctrl+V 粘贴".into();
                } else {
                    self.timeline_paste(copy, index);
                }
            }
            Paste | Attributes => {
                let Some(item) = self.timeline.clipboard.clone() else {
                    self.status = "请先复制片段。".into();
                    return;
                };
                if matches!(cmd, Paste) {
                    self.timeline_paste(item, index);
                } else {
                    self.edit(|p| item.transfer(p, active, selected.unwrap_or(index)));
                }
            }
            Delete => {
                if let Some(i) = selected {
                    if self.edit(|p| delete_item(p, active, i)) {
                        self.tab(tab(active), None);
                    }
                } else if active == Track::Clip && self.edit(|p| p.delete(index)) {
                    self.tab(Tab::Clip, None);
                    self.seek(start.min(self.project.duration()));
                }
            }
            Ripple(before) => {
                let (current, source) = self.project.locate(at);
                let clip = &self.project.segments[index];
                let (a, b) = if before {
                    (source, clip.start + clip.duration)
                } else {
                    (clip.start, source)
                };
                if current == index && self.edit(|p| p.trim(index, a, b)) {
                    self.seek(start + 1e-8);
                }
            }
            Rate(rate) => {
                if self.edit(|p| p.speed(index, rate)) {
                    self.seek(start + 1e-8);
                }
            }
            Repair(boundary) => {
                if boundary <= self.project.segments.len() {
                    let start = main::start_of(&self.project, boundary);
                    if self.edit(|p| main::apply_junction(p, boundary)) {
                        self.seek(start + 1e-8);
                    }
                }
            }
            Overlay | Detach => {
                let (lane, idx, operation) = if matches!(cmd, Overlay) {
                    (
                        Tab::Video,
                        self.project.video_clips.len(),
                        main::overlay as fn(&mut Project, usize) -> EditResult<()>,
                    )
                } else {
                    (
                        Tab::Sound,
                        self.project.audio_clips.len(),
                        main::detach as fn(&mut Project, usize) -> EditResult<()>,
                    )
                };
                if self.edit(|p| operation(p, index)) {
                    self.seek(start + 1e-8);
                    self.tab(lane, Some(idx));
                }
            }
            Menu(menu) => {
                self.timeline.gesture_revision.clone_from(&self.revision);
                self.timeline.menu = Some((menu, position));
            }
            Toggle(lane) => self.timeline.toggle_track(lane),
            Show => self.timeline.reset_tracks(),
            Waves(only) => self.timeline.waves_only = only,
            Snap => self.timeline.snap = !self.timeline.snap,
            Zoom(delta) => self.timeline.zoom(delta, at / self.project.duration()),
            Assist => self.open_assistant(),
            Freeze => {
                self.edit(|p| p.freeze(at, 2.));
            }
            Subtitle => {
                let end = (at + 2.).min(self.project.duration());
                let i = self.project.cues.partition_point(|c| c.start <= at);
                if self.edit(|p| {
                    p.cues.insert(
                        i,
                        Cue {
                            start: at,
                            end,
                            text: "字幕".into(),
                        },
                    );
                    Ok(())
                }) {
                    self.tab(Tab::Subtitle, Some(i));
                }
            }
            Voice => self.timeline_voice(),
            Preview => self.timeline_preview(index),
        }
    }
}
