//! Bookmark moves, stretches, names and range playback. A drag updates only
//! the strip until release. Both directions can cross the anchored end.
use super::*;

pub(super) fn changed_name(mark: &crate::project::Marker, text: &str) -> Option<String> {
    // The generated label is a display fallback. Confirming it must not
    // turn an unnamed marker into one with a manually assigned name.
    let value = text.trim();
    (value != mark.label() && value != mark.name).then(|| value.to_owned())
}

#[derive(Clone, Copy)]
pub(super) enum Command {
    Select(usize),
    Remove(usize),
    Clear,
    Range(usize),
    Loop(usize),
    Preview(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Press {
    pub(super) index: usize,
    pub(super) option: bool,
    start: f64,
    end: f64,
    at: f64,
    anchor: Option<f64>,
}

impl Press {
    pub(super) fn new(
        index: usize,
        start: f64,
        end: f64,
        at: f64,
        scale: f64,
        option: bool,
    ) -> Self {
        let left = (at - start).abs() * scale;
        let right = (at - end).abs() * scale;
        let inner = ((end - start) * scale / 3.).min(4.5);
        let grip = end > start && (at < start || at > end || left.min(right) <= inner);
        let anchor = (option || grip).then_some(if left < right { end } else { start });
        Self {
            index,
            option,
            start,
            end,
            at,
            anchor,
        }
    }

    pub(super) fn edges(self, target: f64, duration: f64) -> (f64, f64) {
        if let Some(anchor) = self.anchor {
            let edge = target.clamp(0., duration);
            (anchor.min(edge), anchor.max(edge))
        } else {
            let length = self.end - self.start;
            let start = target.clamp(0., (duration - length).max(0.));
            (start, start + length)
        }
    }

    pub(super) fn update(self, t: &mut TimelineState, p: &Project, x: f64, playhead: f64) {
        let at = t.view.time(x, t.width(), p.duration());
        let delta = at - self.at;
        if delta.abs() * t.scale(p) <= 3. && t.markers.draft.is_none() {
            return;
        }
        let edge = if self.anchor == Some(self.start) {
            self.end
        } else {
            self.start
        };
        let offsets = [0., self.end - self.start];
        let count = if self.anchor.is_some() { 1 } else { 2 };
        let target = t.magnetic(
            p,
            edge + delta,
            &offsets[..count],
            Some(edge),
            Some(playhead),
        );
        let (a, b) = self.edges(target, p.duration());
        t.magnet.validate(&[a, b]);
        t.markers.draft = Some((self.index, a, b));
    }
}

pub(super) fn open_range(at: f64, duration: f64) -> (f64, f64) {
    let span = duration.min(2.);
    if duration - at >= span || duration - at >= at {
        (at, (at + span).min(duration))
    } else {
        ((at - span).max(0.), at)
    }
}

/// Rebuild like a normal trim so the proxy uses the correct source offset,
/// clip speed, audio fades and crop on both sides of a cut.
pub(super) fn range_project(p: &Project, start: f64, end: f64) -> Option<Project> {
    let mut time = 0.;
    let mut order = Vec::new();
    for (i, clip) in p.segments.iter().enumerate() {
        let next = time + clip.length();
        let (a, b) = (start.max(time), end.min(next));
        if b - a > 1e-6 {
            let mut part = clip.clone();
            part.start += (a - time) * clip.speed;
            part.duration = (b - a) * clip.speed;
            order.push((i, part));
        }
        time = next;
    }
    if order.is_empty() {
        return None;
    }
    let mut draft = p.clone();
    draft.rebuild(order);
    Some(draft)
}

impl TimelineState {
    pub(in crate::workspace) fn marker_loop(&self, p: &Project) -> Option<(f64, f64)> {
        let marker = p.markers.get(self.markers.selected?)?;
        let end = marker.end(p.duration());
        (end - marker.time >= markers::frame(p, marker.time) * 0.5).then_some((marker.time, end))
    }
}

impl Workspace {
    pub(super) fn focus_marker(&mut self, index: usize) {
        self.timeline.multiple = Some(Arc::default());
        self.timeline.markers.selected = Some(index);
        self.timeline.markers.hovered = None;
        self.selected = None;
    }

    pub(super) fn rename_marker(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(mark) = self.project.markers.get(index).cloned() else {
            return;
        };
        let original = mark.label();
        self.prompt_marker(index, &original, w, cx, move |editor, name| {
            let Some(name) = changed_name(&mark, &name) else {
                return;
            };
            if editor.edit(|p| {
                if p.markers.get(index) != Some(&mark) {
                    return Err("标记已变化，请重新选择。".into());
                }
                p.rename_marker(index, name);
                Ok(())
            }) {
                editor.focus_marker(index);
            }
        });
    }

    pub(super) fn begin_marker(
        &mut self,
        index: usize,
        at: f64,
        ev: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_marker(index);
        if ev.button == MouseButton::Right {
            self.timeline.menu = Some((Menu::Marker(index), ev.position));
        } else if ev.click_count >= 2 && !ev.modifiers.alt && !ev.modifiers.shift {
            self.rename_marker(index, w, cx);
        } else {
            let marker = &self.project.markers[index];
            let end = marker.end(self.project.duration());
            self.timeline.markers.hovered = Some(index);
            self.timeline.gesture = Some(Gesture::Marker(Press::new(
                index,
                marker.time,
                end,
                at,
                self.timeline.scale(&self.project),
                // Some X11 window managers reserve Alt-drag for moving windows.
                ev.modifiers.alt || ev.modifiers.shift,
            )));
        }
    }

    fn write_marker(&mut self, index: usize, start: f64, end: f64, stretch: bool) {
        let Some(mut mark) = self.project.markers.get(index).cloned() else {
            return;
        };
        mark.time = start;
        if stretch {
            mark.duration =
                (end - start >= markers::frame(&self.project, start) * 0.5).then_some(end - start);
        }
        if mark == self.project.markers[index] {
            return;
        }
        let mut selected = index;
        if self.edit(|p| {
            selected = p.put_marker(mark);
            Ok(())
        }) {
            self.focus_marker(selected);
            self.seek(start);
        }
    }

    pub(super) fn finish_marker(&mut self, press: Press) {
        if let Some((index, a, b)) = self.timeline.markers.draft.take() {
            self.write_marker(index, a, b, press.anchor.is_some());
        } else if press.option && press.start == press.end {
            self.marker_command(Command::Range(press.index));
        } else {
            self.marker_command(Command::Select(press.index));
        }
    }

    pub(super) fn marker_command(&mut self, cmd: Command) {
        use Command::*;
        let i = match cmd {
            Clear => {
                if !self.project.markers.is_empty() {
                    self.edit(|p| {
                        p.markers.clear();
                        Ok(())
                    });
                }
                return;
            }
            Select(i) | Remove(i) | Range(i) | Loop(i) | Preview(i) => i,
        };
        let Some(mark) = self.project.markers.get(i) else {
            return;
        };
        let a = mark.time;
        let b = mark.end(self.project.duration());
        match cmd {
            Clear => {}
            Remove(_) => {
                self.edit(|p| {
                    p.remove_marker(i);
                    Ok(())
                });
            }
            Range(_) => {
                let (a, b) = if b > a {
                    (a, a)
                } else {
                    open_range(a, self.project.duration())
                };
                self.write_marker(i, a, b, true);
            }
            Select(_) => {
                self.focus_marker(i);
                let fraction = a / self.project.duration();
                let v = &mut self.timeline.view;
                if fraction < v.start || fraction > v.start + v.span {
                    v.start = (fraction - v.span * 0.4).clamp(0., 1. - v.span);
                }
                self.seek(a);
            }
            Loop(_) => {
                if b <= a {
                    return;
                }
                self.focus_marker(i);
                self.controls.looping = !self.controls.looping;
                if self.controls.looping {
                    self.seek(a);
                    if !self.playing {
                        self.toggle_play();
                    }
                    self.status = format!("循环播放 {} – {}", clock(a), clock(b));
                } else {
                    self.status.clear();
                }
            }
            Preview(_) => {
                if let Some(project) = range_project(&self.project, a, b) {
                    if self.playing {
                        self.toggle_play();
                    }
                    self.timeline.preview = Some(media::ClipPreview::new(project));
                }
            }
        }
    }
}
