//! A normalized viewport keeps horizontal scrolling independent of project duration.
use super::*;

const LEFT: f64 = 89.;
const RULER_HEIGHT: f64 = 25.;
pub(super) const ROWS: [(Tab, f64, &str); 8] = [
    (Tab::Subtitle, 33., "字幕"),
    (Tab::Clip, 73., "画面"),
    (Tab::Zoom, 31., "运镜"),
    (Tab::Motion, 31., "3D"),
    (Tab::Mask, 31., "遮罩"),
    (Tab::Sticker, 31., "贴图"),
    (Tab::Video, 31., "叠加"),
    (Tab::Sound, 31., "配乐"),
];

#[derive(Clone, Copy)]
pub(super) struct View {
    start: f64,
    span: f64,
}

impl Default for View {
    fn default() -> Self {
        Self {
            start: 0.,
            span: 1.,
        }
    }
}
impl View {
    fn zoom(&mut self, level: f64, focus: f64) {
        let anchor = ((focus - self.start) / self.span).clamp(0., 1.);
        self.span = 2f64.powf(-level.clamp(0., 7.));
        self.start = (focus - self.span * anchor).clamp(0., 1. - self.span);
    }

    fn time(self, x: f64, width: f64, duration: f64) -> f64 {
        (self.start + (x - LEFT) / width * self.span).clamp(0., 1.) * duration
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    In,
    Out,
    Move,
    Reorder,
    Marker,
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    index: usize,
    tab: Tab,
    action: Action,
    start: f64,
    end: f64,
    press_time: f64,
    delta: f64,
}

impl Drag {
    fn range(self, duration: f64) -> (f64, f64) {
        let (a, b) = (self.start, self.end);
        let min = (b - a).min(0.02);
        let trim_only = matches!(self.tab, Tab::Clip | Tab::Sound | Tab::Video);
        match self.action {
            Action::In => (
                (a + self.delta).clamp(if trim_only { a } else { 0. }, (b - min).max(a)),
                b,
            ),
            Action::Out => (
                a,
                (b + self.delta).clamp(
                    (a + min).min(b),
                    if trim_only { b } else { duration.max(a + min) },
                ),
            ),
            Action::Move | Action::Marker => {
                let delta = self.delta.clamp(-a, (duration - b).max(0.));
                (a + delta, b + delta)
            }
            Action::Reorder => {
                let at = (self.press_time + self.delta).clamp(0., duration);
                (at, at)
            }
        }
    }

    fn apply(self, p: &mut Project) -> Result<(f64, Option<usize>)> {
        let (a, b) = self.range(p.duration());
        let i = self.index;
        if self.action == Action::Marker {
            p.markers[i].time = a;
            p.markers.sort_by(|a, b| a.time.total_cmp(&b.time));
            return Ok((a, None));
        }
        match self.tab {
            Tab::Clip => {
                if self.action == Action::Reorder {
                    let to = p.locate(a).0;
                    p.move_segment(i, to)?;
                    let at: f64 = p.segments[..to].iter().map(|s| s.length()).sum();
                    return Ok((at + 1e-8, None));
                }
                let clip = &p.segments[i];
                let source = |t: f64| clip.start + (t - self.start) * clip.speed;
                p.trim(i, source(a), source(b))?;
                return Ok((self.start + 1e-8, None));
            }
            Tab::Subtitle => {
                let mut cue = p.cues.remove(i);
                (cue.start, cue.end) = (a, b);
                let to = p.cues.partition_point(|c| c.start <= a);
                p.cues.insert(to, cue);
                return Ok(((a + b) * 0.5, Some(to)));
            }
            Tab::Motion => {
                let mut shot = p.screen_motions.remove(i);
                (shot.start, shot.end) = (a, b);
                shot.lead_in = shot.lead_in.min(b - a);
                let to = p.screen_motions.partition_point(|m| m.start <= a);
                p.screen_motions.insert(to, shot);
                return Ok(((a + b) * 0.5, Some(to)));
            }
            Tab::Zoom => {
                let mut z = p.zooms.remove(i);
                (z.start, z.end) = (a, b);
                let to = p.zooms.partition_point(|z| z.start <= a);
                p.zooms.insert(to, z);
                return Ok(((a + b) * 0.5, Some(to)));
            }
            Tab::Mask => (p.masks[i].start, p.masks[i].end) = (a, b),
            Tab::Sticker => (p.stickers[i].start, p.stickers[i].end) = (a, b),
            Tab::Video => {
                let v = &mut p.video_clips[i];
                if self.action == Action::In {
                    v.source_start += (a - v.start) * v.speed;
                }
                (v.start, v.end) = (a, b);
            }
            Tab::Sound => {
                let audio = &mut p.audio_clips[i];
                if self.action == Action::In {
                    audio.source_start += (a - audio.start) * audio.speed;
                }
                (audio.start, audio.end) = (a, b);
                audio.fade_in = audio.fade_in.min(b - a);
                audio.fade_out = audio.fade_out.min(b - a);
            }
            Tab::Style => return Err("请选择轨道片段".into()),
        }
        Ok(((a + b) * 0.5, Some(i)))
    }
}

fn at_time(p: &Project, tab: Tab, time: f64) -> Option<(usize, f64, f64)> {
    macro_rules! hit {
        ($items:expr) => {
            $items
                .iter()
                .enumerate()
                .rev()
                .find(|(_, c)| c.start <= time && time < c.end)
                .map(|(i, c)| (i, c.start, c.end))
        };
    }
    match tab {
        Tab::Clip => {
            let i = p.locate(time).0;
            let start: f64 = p.segments[..i].iter().map(|s| s.length()).sum();
            Some((i, start, start + p.segments[i].length()))
        }
        Tab::Subtitle => hit!(p.cues),
        Tab::Zoom => hit!(p.zooms),
        Tab::Motion => hit!(p.screen_motions),
        Tab::Mask => hit!(p.masks),
        Tab::Sticker => hit!(p.stickers),
        Tab::Video => hit!(p.video_clips),
        Tab::Sound => hit!(p.audio_clips),
        Tab::Style => None,
    }
}

impl Editor {
    fn ruler_width(&self) -> f64 {
        (self.timeline.allocated_width() as f64 - LEFT - 8.).max(1.)
    }
    fn pointer_time(&self, x: f64) -> f64 {
        let at = self
            .view
            .time(x, self.ruler_width(), self.project.duration());
        if !self.snap {
            return at;
        }
        let (index, _) = self.project.locate(at);
        let clip = &self.project.segments[index];
        let fps = self.project.sources[clip.source].fps * clip.speed;
        let start: f64 = self.project.segments[..index]
            .iter()
            .map(|s| s.length())
            .sum();
        start + (((at - start) * fps).round() / fps).min(clip.length())
    }
    fn scale(&self) -> f64 {
        self.ruler_width() / self.project.duration() / self.view.span
    }

    pub(super) fn follow_playhead(&mut self) {
        let at = self.position / self.project.duration();
        let view = &mut self.view;
        if at < view.start || at > view.start + view.span {
            view.start = (at - view.span * 0.15).clamp(0., 1. - view.span);
            self.timeline_scroll.set_value(view.start);
        }
    }
    pub(super) fn zoom_timeline(&mut self, delta: f64, focus: f64) {
        let level = (self.timeline_zoom.value() + delta).clamp(0., 7.);
        self.timeline_zoom.set_value(level);
        self.view.zoom(level, focus / self.project.duration());
        let s = self.view.span;
        self.timeline_scroll
            .configure(self.view.start, 0., 1., s / 20., s * 0.9, s);
        self.timeline.queue_draw();
    }

    fn track_visible(&self, tab: Tab) -> bool {
        if self.hidden_tracks.contains(&tab) {
            return false;
        }
        if self.active == tab {
            return true;
        }
        match tab {
            Tab::Clip | Tab::Subtitle | Tab::Zoom => true,
            Tab::Motion => !self.project.screen_motions.is_empty(),
            Tab::Sticker => !self.project.stickers.is_empty(),
            Tab::Sound => !self.project.audio_clips.is_empty(),
            Tab::Video => !self.project.video_clips.is_empty(),
            Tab::Mask => !self.project.masks.is_empty(),
            Tab::Style => false,
        }
    }

    fn layout(&self) -> Vec<(Tab, f64, &'static str)> {
        let mut y = RULER_HEIGHT;
        ROWS.into_iter()
            .filter(|r| self.track_visible(r.0))
            .map(|(tab, height, name)| {
                let row = (tab, y, name);
                y += height;
                row
            })
            .collect()
    }

    pub(super) fn size_tracks(&self) {
        let h = ROWS
            .iter()
            .filter(|r| self.track_visible(r.0))
            .map(|r| r.1)
            .sum::<f64>();
        self.timeline
            .set_size_request(-1, (RULER_HEIGHT + h) as i32);
        self.timeline.queue_draw();
    }

    pub(super) fn reset_tracks(&mut self) {
        self.hidden_tracks.clear();
        self.show_thumbnails = true;
        self.size_tracks();
        self.show_track(Tab::Clip);
    }

    pub(super) fn hide_track(&mut self, tab: Tab) {
        if tab == Tab::Clip {
            self.show_thumbnails = !self.show_thumbnails;
            self.timeline.queue_draw();
        } else if !self.hidden_tracks.contains(&tab) {
            self.hidden_tracks.push(tab);
            self.size_tracks();
            self.note("已隐藏轨道，成片内容保留。点击顶部眼睛图标显示全部。");
        }
    }

    pub(super) fn show_track(&mut self, tab: Tab) {
        if self.hidden_tracks.contains(&tab) {
            self.hidden_tracks.retain(|hidden| *hidden != tab);
            self.size_tracks();
        }
        if let Some((_, y, _)) = self.layout().iter().find(|r| r.0 == tab) {
            let scroll = self.tracks.vadjustment();
            if tab == Tab::Subtitle || tab == Tab::Clip {
                scroll.set_value(0.);
            } else {
                scroll.clamp_page(*y, *y + 31.);
            }
        }
    }

    pub(super) fn build_timeline(&self, root: &gtk::Box) {
        self.size_tracks();
        self.timeline.set_can_focus(true);
        self.timeline.set_tooltip_text(Some("点击锁保护轨道，点击顶部锁全部解锁。拖动标尺定位，双击标记，右键移除标记。拖动片段两端修剪，Shift+拖动画面片段调整顺序。Ctrl+滚轮缩放。"));
        self.tracks
            .set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        self.tracks.set_size_request(-1, 100);
        self.tracks.add(&self.timeline);
        root.pack_start(&self.tracks, true, true, 0);
        let strip = gtk::Box::new(Horizontal, 0);
        strip.set_widget_name("overview");
        strip.set_size_request(-1, 23);
        self.overview
            .set_tooltip_text(Some("全览 · 拖动移动时间线视野，双击显示全部"));
        self.overview
            .add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON1_MOTION_MASK);
        let weak = self.handle.clone();
        self.overview.connect_draw(move |_, cr| {
            apply(&weak, |e| e.draw_overview(cr));
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.overview.connect_button_press_event(move |_, ev| {
            apply(&weak, |e| {
                if ev.event_type() == gdk::EventType::DoubleButtonPress {
                    e.zoom_timeline(-7., e.position);
                } else {
                    e.move_overview(ev.position().0);
                }
            });
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.overview.connect_motion_notify_event(move |_, ev| {
            if ev.state().contains(gdk::ModifierType::BUTTON1_MASK) {
                apply(&weak, |e| e.move_overview(ev.position().0));
            }
            Propagation::Stop
        });
        strip.pack_start(&self.overview, true, true, 0);
        root.add(&strip);

        let weak = self.handle.clone();
        self.timeline.connect_draw(move |_, cr| {
            apply(&weak, |e| e.draw_timeline(cr));
            Propagation::Stop
        });
        self.timeline.add_events(
            gdk::EventMask::BUTTON_PRESS_MASK
                | gdk::EventMask::POINTER_MOTION_MASK
                | gdk::EventMask::LEAVE_NOTIFY_MASK
                | gdk::EventMask::BUTTON_RELEASE_MASK
                | gdk::EventMask::BUTTON1_MOTION_MASK
                | gdk::EventMask::SCROLL_MASK
                | gdk::EventMask::SMOOTH_SCROLL_MASK,
        );
        let weak = self.handle.clone();
        self.timeline.connect_button_press_event(move |_, ev| {
            apply(&weak, |e| e.timeline_press(ev));
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.timeline.connect_motion_notify_event(move |_, ev| {
            if ev.state().contains(gdk::ModifierType::BUTTON1_MASK) {
                apply(&weak, |e| e.timeline_motion(ev.position().0));
            } else {
                let x = ev.position().0;
                apply(&weak, |e| {
                    e.skim((x >= LEFT && e.timeline_tool == 0).then(|| e.pointer_time(x)))
                });
            }
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.timeline.connect_leave_notify_event(move |_, _| {
            apply(&weak, |e| e.skim(None));
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.timeline.connect_button_release_event(move |_, ev| {
            if ev.button() == 1 {
                apply(&weak, |e| e.timeline_release(ev.position().0));
            }
            Propagation::Stop
        });
        let weak = self.handle.clone();
        self.timeline_zoom.connect_value_changed(move |_| {
            apply(&weak, |e| e.zoom_timeline(0., e.position));
        });
        let weak = self.handle.clone();
        self.timeline_scroll.connect_value_changed(move |scroll| {
            apply(&weak, |e| {
                e.view.start = scroll.value();
                e.timeline.queue_draw();
            });
        });
        let weak = self.handle.clone();
        self.timeline.connect_scroll_event(move |_, ev| {
            if !ev
                .state()
                .intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK)
                && !matches!(
                    ev.direction(),
                    gdk::ScrollDirection::Left | gdk::ScrollDirection::Right
                )
                && ev.delta().0.abs() < 0.01
            {
                return Propagation::Proceed;
            }
            let delta = match ev.direction() {
                gdk::ScrollDirection::Down | gdk::ScrollDirection::Right => 1.,
                gdk::ScrollDirection::Up | gdk::ScrollDirection::Left => -1.,
                _ => ev.delta().0 + ev.delta().1,
            };
            apply(&weak, |e| {
                if ev.state().contains(gdk::ModifierType::CONTROL_MASK) {
                    e.zoom_timeline(-delta * 0.4, e.pointer_time(ev.position().0));
                } else {
                    e.view.start =
                        (e.view.start + e.view.span * 0.12 * delta).clamp(0., 1. - e.view.span);
                    e.timeline_scroll.set_value(e.view.start);
                    e.timeline.queue_draw();
                }
            });
            Propagation::Stop
        });
    }

    fn timeline_press(&mut self, event: &gdk::EventButton) {
        self.skim(None);
        self.timeline_drag = None;
        let (x, y) = event.position();
        let row = self
            .layout()
            .iter()
            .rev()
            .find(|(_, top, _)| y >= *top)
            .map(|r| r.0);
        if x < LEFT {
            if x >= 61. && event.button() == 1 {
                if let Some(tab) = row {
                    self.hide_track(tab);
                } else {
                    self.reset_tracks();
                    self.note("已显示全部轨道");
                }
            } else if x >= 45. && event.button() == 1 {
                if let Some(tab) = row {
                    self.toggle_lock(tab);
                } else {
                    self.locked_tracks.clear();
                    self.timeline.queue_draw();
                    self.note("已解锁全部轨道");
                }
            } else if let Some(tab) = row {
                self.tab(tab, None);
            }
            return;
        }
        if self.timeline_tool == 2 && event.button() == 1 {
            self.timeline_pan = Some((x, self.view.start));
            return;
        }
        let mut time = self.pointer_time(x);
        let scale = self.scale();
        if row.is_none() {
            if let Some((i, m)) = self
                .project
                .markers
                .iter()
                .enumerate()
                .find(|(_, m)| (m.time - time).abs() * scale < 7.)
            {
                if event.button() == 3 {
                    self.edit(time, |p| {
                        p.markers.remove(i);
                        Ok(())
                    });
                    return;
                }
                time = m.time;
                if event.button() == 1 {
                    self.timeline_drag = Some(Drag {
                        tab: self.active,
                        index: i,
                        start: time,
                        end: time,
                        action: Action::Marker,
                        press_time: self.pointer_time(x),
                        delta: 0.,
                    });
                }
            }
        }
        if event.button() != 1 {
            return;
        }
        self.timeline.grab_focus();
        self.seek(time, false);
        if self.timeline_tool == 1 || event.state().contains(gdk::ModifierType::MOD1_MASK) {
            self.split();
            return;
        }
        let Some(tab) = row else {
            if event.event_type() == gdk::EventType::DoubleButtonPress
                && self.timeline_drag.is_none()
            {
                self.mark();
            }
            return;
        };
        let Some((index, start, end)) = at_time(&self.project, tab, time) else {
            self.tab(tab, None);
            return;
        };
        self.tab(tab, (tab != Tab::Clip).then_some(index));
        let edge = (7. / scale).min((end - start) / 3.);
        let action = if time - start < edge {
            Action::In
        } else if end - time < edge {
            Action::Out
        } else if tab != Tab::Clip {
            Action::Move
        } else if event.state().contains(gdk::ModifierType::SHIFT_MASK) {
            Action::Reorder
        } else {
            return;
        };
        self.timeline_drag = Some(Drag {
            tab,
            index,
            action,
            start,
            end,
            press_time: time,
            delta: 0.,
        });
    }

    fn timeline_motion(&mut self, x: f64) {
        if let Some((origin, start)) = self.timeline_pan {
            self.view.start = (start + (origin - x) / self.ruler_width() * self.view.span)
                .clamp(0., 1. - self.view.span);
            self.timeline_scroll.set_value(self.view.start);
            self.timeline.queue_draw();
            return;
        }
        if self.timeline_tool != 0 {
            return;
        }
        let t = self.pointer_time(x);
        if let Some(drag) = &mut self.timeline_drag {
            drag.delta = t - drag.press_time;
            let (a, b) = drag.range(self.project.duration());
            self.note(&format!(
                "{} – {}    {:.2} 秒 · 松开应用，Esc 取消",
                clock(a),
                clock(b),
                b - a
            ));
            self.timeline.queue_draw();
        } else {
            self.seek(t, false)
        }
    }

    fn timeline_release(&mut self, x: f64) {
        self.timeline_pan = None;
        let Some(mut drag) = self.timeline_drag.take() else {
            return;
        };
        drag.delta = self.pointer_time(x) - drag.press_time;
        self.timeline.queue_draw();
        if drag.delta.abs() * self.scale() < 3. {
            return;
        }
        let mut candidate = self.project.as_ref().clone();
        match drag.apply(&mut candidate).and_then(|result| {
            candidate
                .validate()
                .and_then(|_| self.check_tracks(&candidate))
                .map(|_| result)
        }) {
            Ok((at, selection)) => {
                self.commit(candidate, at);
                if selection.is_some() {
                    self.tab(drag.tab, selection);
                }
            }
            Err(message) => self.note(&message),
        }
    }

    fn move_overview(&mut self, x: f64) {
        let center = ((x - LEFT) / self.ruler_width()).clamp(0., 1.);
        if self.view.span >= 1. {
            self.seek(center * self.project.duration(), false);
        } else {
            self.view.start = (center - self.view.span * 0.5).clamp(0., 1. - self.view.span);
            self.timeline_scroll.set_value(self.view.start);
            self.timeline.queue_draw();
        }
    }

    fn draw_overview(&self, cr: &Context) {
        let width = self.ruler_width();
        let h = self.overview.allocated_height() as f64;
        let ratio = width / self.project.duration();
        text(
            cr,
            &crate::localization::text("全览"),
            10.,
            (h - 13.) / 2.,
            64.,
            0x68707c,
        );
        let y = (h - 11.) / 2.;
        fill(cr, (LEFT, y, width, 11.), 0xe5e6e8, 3.);
        let mut x = LEFT;
        for clip in &self.project.segments {
            let px = clip.length() * ratio;
            fill(cr, (x + 1., y + 5., (px - 2.).max(0.), 2.), 0xa6aaae, 1.);
            x += px;
        }
        for cue in &self.project.cues {
            fill(
                cr,
                (
                    LEFT + cue.start * ratio,
                    y + 2.,
                    (cue.end - cue.start) * ratio,
                    1.4,
                ),
                0xb7b9bd,
                1.,
            );
        }
        let play = LEFT + self.position * ratio;
        fill(cr, (play - 0.6, 0., 1.2, y + 12.), 0x1562be, 0.);
        rounded(
            cr,
            (
                LEFT + self.view.start * width,
                y,
                self.view.span * width,
                11.,
            ),
            3.,
        );
        rgb(cr, 0x9b9fa5);
        cr.set_line_width(0.9);
        let _ = cr.stroke();
    }

    fn draw_timeline(&mut self, cr: &Context) {
        self.overview.queue_draw();
        let p = &self.project;
        let width = self.ruler_width();
        let ratio = self.scale();
        let offset = self.view.start * p.duration() * ratio;
        let dark = self
            .window
            .upgrade()
            .is_some_and(|w| w.style_context().has_class("dark"));
        let (base, ink, line, chip) = if dark {
            (0x242630, 0xe9ebee, 0x3e4350, 0x454856)
        } else {
            (0xfbfbfc, 0x414b5b, 0xe5e7eb, 0xe9ebee)
        };
        rgb(cr, base);
        let _ = cr.paint();
        let translate = crate::localization::text;
        let rows = self.layout();
        let height = self.timeline.allocated_height() as f64;
        let glyph = |name: &str, x: f64, y: f64, color: u32| {
            rgb(cr, color);
            crate::icons::draw(cr, name, x, y, 11.);
        };
        glyph("layers", 9., 7., ink);
        text(cr, &translate("轨道"), 24., 6., 29., ink);
        if self.locked_tracks.is_empty() {
            glyph("chevron-left", 61., 7., ink);
        } else {
            glyph("lock", 48., 7., 0x155fc3);
        }
        if !self.hidden_tracks.is_empty() || !self.show_thumbnails {
            glyph("eye-off", 64., 7., 0x155fc3);
        }
        for &(tab, y, name) in &rows {
            let center = y + if tab == Tab::Clip { 36. } else { 16. };
            let symbol = match tab {
                Tab::Clip => "media",
                Tab::Subtitle => "subtitle",
                Tab::Zoom => "target",
                Tab::Motion => "frame",
                Tab::Sound => "waveform",
                Tab::Mask => "eye-off",
                Tab::Sticker => "image",
                Tab::Video => "camera",
                Tab::Style => "layers",
            };
            glyph(symbol, 9., center - 5.5, ink);
            text(cr, &translate(name), 23., center - 6., 26., ink);
            let locked = self.locked_tracks.contains(&tab);
            glyph(
                if locked { "lock" } else { "unlock" },
                48.,
                center - 5.5,
                if locked { 0x155fc3 } else { 0x707987 },
            );
            glyph(
                if tab == Tab::Clip && !self.show_thumbnails {
                    "eye-off"
                } else {
                    "eye"
                },
                63.,
                center - 5.5,
                0x626b76,
            );
            fill(cr, (0., y, width + LEFT + 8., 0.6), line, 0.);
        }
        fill(cr, (LEFT - 9., 0., 0.6, height), line, 0.);
        cr.rectangle(LEFT - 2., 0., width + 9., height);
        cr.clip();
        cr.translate(LEFT, 0.);
        let tick = 90. / ratio;
        let mag = 10f64.powf(tick.log10().floor());
        let spacing = if tick <= 2. * mag {
            2.
        } else if tick <= 5. * mag {
            5.
        } else {
            10.
        } * mag;
        let first = (offset / ratio / spacing).floor();
        for i in 0..=(width / (spacing * ratio)).ceil() as usize + 1 {
            let t = (first + i as f64) * spacing;
            let x = t * ratio - offset;
            if x > width - 32. {
                break;
            }
            let stamp = if spacing >= 1. {
                let sec = t.round() as u64;
                format!("{:02}:{:02}", sec / 60, sec % 60)
            } else {
                clock(t)
            };
            text(cr, &stamp, x + 8., 6., 66., ink);
            fill(cr, (x, 18., 0.85, 7.), 0xc9cdd1, 0.);
            for j in 1..5 {
                fill(
                    cr,
                    (x + j as f64 * spacing * ratio / 5., 21., 1., 4.),
                    line,
                    0.,
                );
            }
        }
        let tag = |tab: Tab, i: usize, a: f64, b: f64, value: &str| {
            let Some((_, top, _)) = rows.iter().find(|row| row.0 == tab) else {
                return;
            };
            let y = top + 5.;
            let x = a * ratio - offset;
            let length = ((b - a) * ratio - 2.).max(1.);
            if x > width || x + length < 0. {
                return;
            }
            let selected = self.active == tab && self.selected == Some(i);
            fill(
                cr,
                (x, y, length, 24.),
                if selected { 0x165fc1 } else { chip },
                4.,
            );
            let left = x.max(0.);
            text(
                cr,
                value,
                left + 7.,
                y + 6.,
                x + length - left - 14.,
                if selected { 0xffffff } else { ink },
            );
            if selected && length > 18. {
                fill(cr, (x, y - 6., length, 2.), 0x155fc3, 1.);
                for dx in [3., length - 4.] {
                    fill(cr, (x + dx, y + 7., 1.1, 10.), 0xf6fbff, 0.5);
                }
            }
        };
        for (i, c) in p.cues.iter().enumerate() {
            tag(
                Tab::Subtitle,
                i,
                c.start,
                c.end,
                c.text.lines().next().unwrap_or_default(),
            );
        }
        for (i, z) in p.zooms.iter().enumerate() {
            tag(Tab::Zoom, i, z.start, z.end, &format!("{:.1}×", z.scale));
        }
        for (i, m) in p.screen_motions.iter().enumerate() {
            tag(
                Tab::Motion,
                i,
                m.start,
                m.end,
                &format!("{:.1}×   {:.1}°", m.scale, m.rotation_y),
            );
        }
        for (i, m) in p.masks.iter().enumerate() {
            tag(
                Tab::Mask,
                i,
                m.start,
                m.end,
                &translate(if m.spotlight { "聚光" } else { "柔化" }),
            );
        }
        for (i, s) in p.stickers.iter().enumerate() {
            tag(
                Tab::Sticker,
                i,
                s.start,
                s.end,
                s.title
                    .as_ref()
                    .map_or(&format!("{} {}", translate("贴图"), i + 1), |t| {
                        t.text.as_str()
                    }),
            );
        }
        for (i, v) in p.video_clips.iter().enumerate() {
            tag(
                Tab::Video,
                i,
                v.start,
                v.end,
                &v.path.file_name().unwrap_or_default().to_string_lossy(),
            );
        }
        for (i, a) in p.audio_clips.iter().enumerate() {
            tag(
                Tab::Sound,
                i,
                a.start,
                a.end,
                &a.path.file_name().unwrap_or_default().to_string_lossy(),
            );
        }
        let _ = cr.save();
        let main_top = rows
            .iter()
            .find(|r| r.0 == Tab::Clip)
            .map_or(RULER_HEIGHT, |r| r.1);
        cr.translate(0., main_top + 3.);
        let mut x = -offset;
        let current = self.index();
        for (i, clip) in p.segments.iter().enumerate() {
            if x > width {
                break;
            }
            let size = (clip.length() * ratio - 2.).max(1.);
            if x + size >= 0. {
                fill(
                    cr,
                    (x, 0., size, 66.),
                    if i == current && self.active == Tab::Clip {
                        0x1461c5
                    } else {
                        0xc8d1dd
                    },
                    5.,
                );
                let _ = cr.save();
                let inset = if i == current && self.active == Tab::Clip {
                    1.8
                } else {
                    0.
                };
                rounded(
                    cr,
                    (
                        x + inset,
                        inset,
                        (size - 2. * inset).max(0.),
                        66. - 2. * inset,
                    ),
                    5.,
                );
                cr.clip();
                if self.show_thumbnails {
                    let cell = 117.;
                    let from = (-x / cell).floor().max(0.) as usize;
                    let to = (size.min(width - x) / cell).ceil() as usize;
                    let source = &p.sources[clip.source];
                    for j in from..to {
                        let step = cell * j as f64;
                        let at = clip.start
                            + (step + (size - step).min(cell) * 0.5) / ratio * clip.speed;
                        let last = (clip.start + clip.duration - 1. / source.fps).max(clip.start);
                        if let Some(thumb) = self.thumbnails.request(&source.video, at.min(last)) {
                            blit(cr, thumb, (x + step, 0., cell, 66.));
                        }
                    }
                }
                let left = x.max(0.);
                fill(cr, (left + 4., 4., 34., 15.), 0x25374f, 3.);
                text(
                    cr,
                    &translate(&format!("第 {} 段", i + 1)),
                    left + 7.,
                    5.,
                    30.,
                    0xffffff,
                );
                let end = (x + size).min(width);
                if end - left > 112. {
                    fill(cr, (end - 33., 4., 29., 15.), 0x25374f, 3.);
                    text(
                        cr,
                        &format!("{:.1}s", clip.length()),
                        end - 30.,
                        5.,
                        25.,
                        0xffffff,
                    );
                }
                if i == current && self.active == Tab::Clip {
                    for dx in [4., size - 6.] {
                        fill(cr, (x + dx, 25., 1.5, 16.), 0xffffff, 1.);
                    }
                }
                let _ = cr.restore();
            }
            x += clip.length() * ratio;
        }
        let _ = cr.restore();
        for m in &p.markers {
            fill(
                cr,
                (m.time * ratio - offset - 4., 14., 8., 13.),
                0xfb9c22,
                2.,
            );
        }
        if let Some(drag) = self.timeline_drag.filter(|d| d.delta.abs() * ratio >= 3.) {
            let (a, b) = drag.range(p.duration());
            let top = if drag.action == Action::Marker {
                0.
            } else {
                rows.iter().find(|r| r.0 == drag.tab).map_or(0., |r| r.1)
            };
            cr.rectangle(
                a * ratio - offset,
                top + 2.,
                ((b - a) * ratio).max(2.),
                if drag.tab == Tab::Clip { 60. } else { 27. },
            );
            cr.set_source_rgba(0.1, 0.6, 0.96, 0.5);
            let _ = cr.fill_preserve();
            cr.set_line_width(2.);
            rgb(cr, 0x1461c5);
            let _ = cr.stroke();
        }
        if let Some(at) = self.skim_time {
            let x = at * ratio - offset;
            fill(cr, (x - 0.5, 5., 1., height), 0x798293, 0.);
        }
        let x = self.position * ratio - offset;
        fill(cr, (x - 0.6, 16., 1.2, height), 0x155fc3, 0.);
        fill(cr, (x - 5., 5., 10., 12.), 0x155fc3, 3.);
        fill(cr, (x - 1.5, 8., 3., 3.), 0xffffff, 1.5);
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/TimelineViewTests.rs"]
mod tests;
