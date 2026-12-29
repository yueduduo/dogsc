//! Shared command dispatch for GPUI keys, the toolbar and context menus.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Command {
    Tool(u8),
    Undo,
    Redo,
    Split,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Attributes,
    Delete,
    DeleteGroup,
    Mark,
    MarkerAction(marker_edit::Command),
    Keyboard(usize, keyboard::KeyAction),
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
    Shortcuts,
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
        Track::Keyboard => return p.edit_keyboard(i, false, false, true),
        _ => return Err("请先选择一个片段。".into()),
    }
    Ok(())
}

impl Workspace {
    pub(in crate::workspace) fn timeline_split(&mut self) {
        if self.active == Tab::Keyboard {
            if let Some(i) = self.selected {
                self.keyboard_action(i, keyboard::KeyAction::Split);
            } else {
                self.status = "请先选择按键提示".into();
            }
            return;
        }
        self.split_primary();
    }

    pub(super) fn split_primary(&mut self) {
        let at = self.position;
        if self.edit(|p| p.split(at)) {
            self.tab(Tab::Clip, None);
            self.seek(at + 1e-8);
        }
    }

    pub(in crate::workspace) fn timeline_mark(&mut self) {
        let time = self.position;
        if let Some(i) = markers::current(&self.project, time) {
            self.marker_command(marker_edit::Command::Remove(i));
            return;
        }
        let mut index = 0;
        if self.edit(|p| {
            let marker = p.new_marker(time, None, String::new());
            index = p.put_marker(marker);
            Ok(())
        }) {
            self.focus_marker(index);
        }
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
        cx: &mut App,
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
                self.timeline.markers.draft = None;
                self.timeline.magnet = Default::default();
                self.timeline.marquee = None;
                self.timeline.projection = None;
                self.status.clear();
            }
            if !menu && !gesture && self.timeline.markers.selected.take().is_some() {
                self.status.clear();
                return true;
            }
            if !menu && !gesture && self.timeline.multiple.as_ref().is_some_and(|s| s.len() > 0) {
                self.timeline.multiple = Some(Arc::default());
                self.selected = None;
                self.status.clear();
                return true;
            }
            return menu || gesture;
        }
        let cmd = match (ctrl, key) {
            (true, "a") => {
                self.timeline.markers.draft = None;
                self.timeline.magnet = Default::default();
                self.timeline.gesture = None;
                self.timeline.marquee = None;
                self.timeline.projection = None;
                self.timeline.menu = None;
                self.select_all_timeline();
                return true;
            }
            (true, "c") => Copy,
            (true, "x") => Cut,
            (true, "v") if shift => Attributes,
            (true, "v") => Paste,
            (true, "d") => Duplicate,
            (false, "a") => Tool(0),
            (false, "b") => Tool(1),
            (false, "h") => Tool(2),
            (false, "f") => Zoom(-View::MAX_LEVEL),
            (false, "m") => Mark,
            (false, "n") => Snap,
            (false, "q") => Ripple(true),
            (false, "w") => Ripple(false),
            (false, "s") => Split,
            (false, "d" | "delete" | "backspace") => Delete,
            _ => return false,
        };
        self.timeline_command(cmd, None, Point::default(), cx);
        true
    }

    pub(super) fn timeline_command(
        &mut self,
        cmd: Command,
        target: Option<usize>,
        position: Point<Pixels>,
        cx: &mut App,
    ) {
        self.timeline.menu = None;
        self.timeline.gesture = None;
        self.timeline.markers.draft = None;
        self.timeline.magnet = Default::default();
        self.timeline.marquee = None;
        self.timeline.projection = None;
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
            Split if target.is_some() => self.split_primary(),
            Split => self.timeline_split(),
            Mark => self.timeline_mark(),
            MarkerAction(op) => self.marker_command(op),
            Keyboard(i, op) => self.keyboard_action(i, op),
            Copy | Cut | Duplicate | Attributes if active == Track::Keyboard => {
                self.status = "按键随主片段复制。可在按键轨上分割、修剪或移除。".into();
            }
            Copy | Cut | Duplicate => {
                if target.is_none()
                    && self
                        .timeline
                        .multiple
                        .as_ref()
                        .is_some_and(|s| s.len() == 0)
                {
                    self.status = "请先选择片段。".into();
                    return;
                }
                if self.transfer_group(cmd, target) {
                    return;
                }
                let copy = Selection::capture(&self.project, active, selected, index);
                if matches!(cmd, Cut | Copy) {
                    if matches!(cmd, Cut) {
                        let id = if active == Track::Clip {
                            (active, index)
                        } else if let Some(i) = selected.filter(|_| active != Track::Style) {
                            (active, i)
                        } else {
                            self.status = "请先选择要剪切的片段。".into();
                            return;
                        };
                        if !self.cut_items(&MultiSelection::single(id)) {
                            return;
                        }
                    }
                    self.timeline.clipboard = Some(Clipboard::Single(Box::new(copy)));
                    let verb = if matches!(cmd, Cut) {
                        "剪切"
                    } else {
                        "复制"
                    };
                    self.status = format!("已{verb}片段 · {} 粘贴", bindings::label("paste"));
                } else {
                    self.timeline_paste(copy, index);
                }
            }
            Paste | Attributes => {
                let Some(item) = self.timeline.clipboard.clone() else {
                    self.status = "请先复制片段。".into();
                    return;
                };
                match item {
                    Clipboard::Single(item) if matches!(cmd, Paste) => {
                        self.timeline_paste(*item, index)
                    }
                    Clipboard::Single(item) => {
                        let group = self
                            .timeline
                            .multiple
                            .clone()
                            .filter(|s| target.is_none_or(|i| s.contains((Track::Clip, i))));
                        let locks = self.timeline.locks.clone();
                        if self.edit(|p| {
                            if let Some(s) = &group {
                                transfer::attributes(p, &item, s, &locks)
                            } else if locks.contains(&active) {
                                Err("请先解锁目标轨道。".into())
                            } else {
                                item.transfer(p, active, selected.unwrap_or(index))
                            }
                        }) {
                            self.timeline.multiple = group;
                        }
                    }
                    Clipboard::Group(items) if matches!(cmd, Paste) => self.place_group(&items, at),
                    Clipboard::Group(_) => self.status = "粘贴属性需要先复制单个片段。".into(),
                }
            }
            Delete | DeleteGroup => {
                if let Some(i) = self.timeline.markers.selected.filter(|_| target.is_none()) {
                    self.marker_command(marker_edit::Command::Remove(i));
                } else if let Some(group) = self
                    .timeline
                    .multiple
                    .clone()
                    .filter(|_| target.is_none() || matches!(cmd, DeleteGroup))
                {
                    self.delete_selection(group);
                } else if matches!(cmd, DeleteGroup) {
                    self.status = "所选片段已变化，请重新选择。".into();
                } else if let Some(i) = selected {
                    if self.edit(|p| delete_item(p, active, i)) {
                        self.tab(tab(active), None);
                    }
                } else if active == Track::Clip && self.edit(|p| p.delete(index)) {
                    self.tab(Tab::Clip, None);
                    self.seek(start.min(self.project.duration()));
                }
            }
            Ripple(before) if active == Track::Keyboard => {
                if let Some(i) = selected {
                    self.keyboard_action(
                        i,
                        if before {
                            keyboard::KeyAction::TrimStart
                        } else {
                            keyboard::KeyAction::TrimEnd
                        },
                    );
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
                if let super::Menu::Keyboard(i) = menu {
                    self.select_keyboard(i)
                }
                self.timeline.gesture_revision.clone_from(&self.revision);
                self.timeline.menu = Some((menu, position));
            }
            Toggle(Track::Keyboard) => self.toggle_keyboard_lane(),
            Toggle(lane) => self.timeline.toggle_track(lane),
            Show => self.timeline.reset_tracks(),
            Waves(only) => self.timeline.waves_only = only,
            Snap => {
                self.timeline.set_snap(!self.timeline.snap);
                settings::set_snap(self.timeline.snap, cx);
            }
            Zoom(delta) => self.timeline.zoom(delta, at / self.project.duration()),
            Assist => self.open_assistant(),
            Shortcuts => {
                self.settings = false;
                if let Err(e) = settings::open(settings::Section::Shortcuts, cx) {
                    self.status = e;
                }
            }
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
