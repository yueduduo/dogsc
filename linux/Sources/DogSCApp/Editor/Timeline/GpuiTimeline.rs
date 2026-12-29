//! GPUI interaction and compositing for the editor timeline. The shared
//! painter owns neither the window nor the event loop.
use super::*;
use crate::{
    editor::{
        clipboard::{self, Selection},
        thumbnails::Thumbnails,
        timeline::{
            at_time, lanes, primary_editing as main,
            selection::{Marquee, MultiSelection},
            Action, Drag, Lane, TimelinePaint, View, ACTION, EYE, INSET, LOCK, ROWS, RULER_HEIGHT,
        },
        Tab as Track,
    },
    project::{Cue, Marker, Result as EditResult},
};
use std::cell::{Cell, RefCell};

#[path = "GpuiTimelineActions.rs"]
mod actions;
#[path = "GpuiTimelineMedia.rs"]
mod media;
#[path = "TimelineReorderProjection.rs"]
mod reorder;
#[path = "GpuiTimelineSelection.rs"]
mod selection;
#[path = "EditorEffectTransfer.rs"]
mod transfer;
use transfer::Clipboard;
#[path = "GpuiTimelineTools.rs"]
mod tools;
use tools::Menu;

const OVERVIEW: f64 = 22.;
const TOOLBAR: f32 = 35.;

fn track(tab: Tab) -> Track {
    match tab {
        Tab::Clip => Track::Clip,
        Tab::Subtitle => Track::Subtitle,
        Tab::Zoom => Track::Zoom,
        Tab::Motion => Track::Motion,
        Tab::Mask => Track::Mask,
        Tab::Sticker | Tab::Title => Track::Sticker,
        Tab::Video => Track::Video,
        Tab::Sound => Track::Sound,
        Tab::Assistant | Tab::Style => Track::Style,
    }
}

fn tab(track: Track) -> Tab {
    match track {
        Track::Clip => Tab::Clip,
        Track::Subtitle => Tab::Subtitle,
        Track::Zoom => Tab::Zoom,
        Track::Motion => Tab::Motion,
        Track::Mask => Tab::Mask,
        Track::Sticker => Tab::Sticker,
        Track::Video => Tab::Video,
        Track::Sound => Tab::Sound,
        Track::Style => Tab::Style,
    }
}

#[derive(Clone, Copy)]
enum Gesture {
    Group(Drag),
    Pick {
        from: (f64, f64),
        at: f64,
        target: (Track, usize),
        extend: bool,
        toggle: bool,
        drag: Option<Drag>,
    },
    Marquee {
        from: (f64, f64),
        additive: bool,
        ruler: bool,
        empty_lane: Option<Track>,
    },
    Pan(f64, f64),
    Resize {
        lane: Track,
        start: f64,
        height: f64,
    },
    Scroll {
        y: f64,
        offset: f64,
        ratio: f64,
    },
    Scrub,
    Overview,
    Edit(Drag),
}

// Cache the expensive filmstrip, waveform and text separately from the
// moving playhead. An idle editor never allocates another atlas entry.
#[derive(PartialEq)]
struct FrameKey {
    revision: String,
    width: f32,
    height: f32,
    dpi: f32,
    dark: bool,
    active: Tab,
    selected: Option<usize>,
    multiple: Option<Arc<MultiSelection>>,
    projected: Option<reorder::Movement>,
    view: View,
    scroll: f64,
    waves: bool,
    hidden: Vec<Track>,
    locks: Vec<Track>,
}

struct Head {
    height: f64,
    dpi: f32,
    image: Arc<RenderImage>,
}

#[derive(Clone, Copy, PartialEq)]
struct FocusedLane {
    track: Track,
    top: f64,
    height: f64,
    viewport: f64,
}

#[derive(Clone, Copy)]
struct ScrollBar {
    top: f64,
    height: f64,
    limit: f64,
    ratio: f64,
}

#[derive(Default)]
pub(super) struct TimelineState {
    multiple: Option<Arc<MultiSelection>>,
    projection: Option<reorder::Projection>,
    marquee: Option<Marquee>,
    bounds: Cell<Bounds<Pixels>>,
    ui_scale: Option<f32>,
    tiles: RefCell<Option<Thumbnails>>,
    image: RefCell<Option<Arc<RenderImage>>>,
    cached: RefCell<Option<FrameKey>>,
    head: RefCell<Option<Head>>,
    view: View,
    last_track: Cell<Option<FocusedLane>>,
    gesture: Option<Gesture>,
    menu: Option<(Menu, Point<Pixels>)>,
    scroll: Cell<f64>,
    resizing: bool,
    tool: u8,
    snap: bool,
    adjusting: bool,
    voice: Option<(f64, crate::editor::audio::Recording)>,
    preview: Option<media::ClipPreview>,
    preview_image: Option<Arc<RenderImage>>,
    gesture_revision: String,
    waves_only: bool,
    hidden: Vec<Track>,
    locks: Vec<Track>,
    clipboard: Option<Clipboard>,
    pub(super) skim: Option<f64>,
}

impl TimelineState {
    pub(super) fn clear_selection(&mut self) {
        self.multiple = None;
        self.marquee = None;
        self.projection = None;
    }

    fn visible_selection(&self) -> Option<&Arc<MultiSelection>> {
        self.projection
            .as_ref()
            .map(|p| &p.selected)
            .or_else(|| self.marquee.as_ref().map(|m| &m.selection))
            .or(self.multiple.as_ref())
    }

    fn magnification(&self) -> f64 {
        self.ui_scale.unwrap_or(1.) as f64
    }

    pub(super) fn locked(&self, tab: Tab) -> bool {
        self.locks.contains(&track(tab))
    }

    pub(super) fn check_tracks(&self, before: &Project, after: &Project) -> EditResult<()> {
        for &locked in &self.locks {
            if locked.changed(before, after) {
                let name = ROWS.iter().find(|r| r.0 == locked).map_or("轨道", |r| r.2);
                return Err(format!("“{name}”已锁定。点击轨道旁的锁即可解锁。"));
            }
        }
        Ok(())
    }

    fn width(&self) -> f64 {
        (f32::from(self.bounds.get().size.width) as f64 / self.magnification()
            - self.view.left()
            - INSET)
            .max(1.)
    }

    fn height(&self) -> f64 {
        (f32::from(self.bounds.get().size.height) as f64 / self.magnification() - OVERVIEW).max(1.)
    }

    fn local(&self, pos: Point<Pixels>) -> (f64, f64) {
        let offset = pos - self.bounds.get().origin;
        let z = self.magnification();
        (
            f32::from(offset.x) as f64 / z,
            f32::from(offset.y) as f64 / z,
        )
    }

    fn time(&self, p: &Project, x: f64) -> f64 {
        self.view.pointer_time(p, x, self.width(), self.snap)
    }

    fn drag_time(&self, p: &Project, drag: Drag, x: f64) -> f64 {
        if matches!(drag.action, Action::Speed(_)) {
            self.view.start * p.duration() + (x - self.view.left()) / self.scale(p)
        } else {
            self.time(p, x)
        }
    }

    fn scale(&self, p: &Project) -> f64 {
        self.width() / self.view.span / p.duration()
    }

    fn zoom(&mut self, delta: f64, focus: f64) {
        self.view.zoom(-self.view.span.log2() + delta, focus);
    }

    fn reset_tracks(&mut self) {
        self.hidden.clear();
        self.waves_only = false;
        self.view.folded_motion = false;
    }

    fn toggle_track(&mut self, track: Track) {
        if track == Track::Clip {
            self.waves_only = !self.waves_only;
        } else {
            toggle(&mut self.hidden, track);
            if self.hidden.contains(&track)
                && self
                    .multiple
                    .as_ref()
                    .is_some_and(|s| !s.on(track).is_empty())
            {
                self.multiple = Some(Arc::default());
            }
        }
    }

    fn fitted_view(&self) -> View {
        let mut view = self.view;
        let space = (self.height() - RULER_HEIGHT).max(34.);
        for (lane, _, _) in ROWS {
            let wanted = view.height(lane);
            if wanted > space {
                view.set_height(lane, Some(space));
            }
        }
        view
    }

    fn rows(&self, p: &Project, active: Tab) -> Vec<Lane> {
        self.fitted_view().layout(p, track(active), &self.hidden)
    }

    fn scroll_limit(&self, rows: &[Lane]) -> f64 {
        (rows.last().map_or(RULER_HEIGHT, |r| r.top + r.height) - self.height()).max(0.)
    }

    fn scrollbar(&self, rows: &[Lane]) -> Option<ScrollBar> {
        let space = self.height() - RULER_HEIGHT;
        let limit = self.scroll_limit(rows);
        if limit < 0.25 || space <= 0. {
            return None;
        }
        let height = (space * space / (space + limit)).max(16.).min(space * 0.9);
        let ratio = limit / (space - height);
        Some(ScrollBar {
            top: RULER_HEIGHT + self.scroll.get() / ratio,
            height,
            limit,
            ratio,
        })
    }

    fn resize_edge(&self, rows: &[Lane], x: f64, y: f64) -> Option<Track> {
        if x < 0. || x >= self.view.left() - INSET || y <= RULER_HEIGHT || y >= self.height() {
            return None;
        }
        let pos = y + self.scroll.get();
        rows.iter()
            .find(|row| {
                (row.top + row.height - pos).abs() < 3.
                    && !(self.view.folded_motion && row.icon == "timeline-spark")
            })
            .map(|row| row.tab)
    }

    fn reveal_selected(&self, p: &Project, active: Tab) {
        let rows = self.rows(p, active);
        let current = rows
            .iter()
            .find(|r| r.tab == track(active))
            .or_else(|| rows.iter().find(|r| r.tab == Track::Clip))
            .map(|row| FocusedLane {
                track: row.tab,
                top: row.top,
                height: row.height,
                viewport: self.height(),
            });
        let mut scroll = self.scroll.get();
        if self.last_track.replace(current) != current
            && !matches!(
                self.gesture,
                Some(Gesture::Resize { .. } | Gesture::Scroll { .. })
            )
        {
            if let Some(row) = current {
                let upper = (row.top - RULER_HEIGHT).max(0.);
                let lower = (row.top + row.height - row.viewport).clamp(0., upper);
                scroll = if row.track == Track::Clip || row.track == Track::Subtitle {
                    lower
                } else {
                    scroll.clamp(lower, upper)
                };
            }
        }
        self.scroll.set(scroll.clamp(0., self.scroll_limit(&rows)));
    }

    fn follow(&mut self, p: &Project, at: f64, playing: bool) {
        if playing && self.gesture.is_none() {
            let focus = at / p.duration();
            let view = &mut self.view;
            if focus < view.start || focus > view.start + view.span {
                view.start = (focus - view.span * 0.15).clamp(0., 1. - view.span);
            }
        }
    }
}

fn toggle(items: &mut Vec<Track>, item: Track) {
    if items.contains(&item) {
        items.retain(|t| *t != item);
    } else {
        items.push(item);
    }
}

impl Workspace {
    fn timeline_surface(&self, bounds: Bounds<Pixels>, dpi: f32) -> Option<Arc<RenderImage>> {
        let t = &self.timeline;
        t.bounds.set(bounds);
        let zoom = t.magnification() as f32;
        let width = f32::from(bounds.size.width) / zoom;
        let height = f32::from(bounds.size.height) / zoom;
        if width <= 0. || height <= OVERVIEW as f32 {
            return None;
        }
        t.reveal_selected(&self.project, self.active);
        let view = t.fitted_view();
        let dpi = dpi * zoom;
        let mut cache = t.tiles.borrow_mut();
        let tiles = cache.get_or_insert_with(Thumbnails::new);
        let changed = tiles.poll();
        let key = (!matches!(t.gesture, Some(Gesture::Edit(_)))).then(|| FrameKey {
            revision: self.revision.clone(),
            width,
            height,
            dpi,
            dark: self.dark,
            active: self.active,
            multiple: t.visible_selection().cloned(),
            projected: t.projection.as_ref().map(|p| p.movement.clone()),
            view,
            scroll: t.scroll.get(),
            selected: if self.active == Tab::Clip {
                Some(self.index())
            } else {
                self.selected
            },
            waves: t.waves_only,
            hidden: t.hidden.clone(),
            locks: t.locks.clone(),
        });
        if !changed && key.is_some() && key == *t.cached.borrow() {
            return t.image.borrow().clone();
        }
        // GPUI's image atlas and little-endian Cairo ARGB surfaces both
        // consume BGRA bytes. No PNG conversion or channel shuffle is needed.
        let w = (f32::from(bounds.size.width) * dpi / zoom).round().max(1.) as i32;
        let h = (f32::from(bounds.size.height) * dpi / zoom).round().max(1.) as i32;
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
        surface.set_device_scale(dpi as f64, dpi as f64);
        {
            let cr = cairo::Context::new(&surface).ok()?;
            let scene = TimelinePaint {
                project: t.projection.as_ref().map_or(&self.project, |p| &p.project),
                multiple: t.visible_selection().map(Arc::as_ref),
                active: track(self.active),
                selected: self.selected,
                position: self.position,
                skim_time: None,
                view,
                timeline_drag: match t.gesture {
                    Some(Gesture::Edit(drag)) => Some(drag),
                    _ => None,
                },
                hidden_tracks: t.hidden.clone(),
                locked_tracks: t.locks.clone(),
                show_thumbnails: !t.waves_only,
                width: t.width(),
                height: t.height(),
                scroll_y: t.scroll.get(),
                background: palette(self.dark).panel,
                dark: self.dark,
            };
            cr.save().ok()?;
            cr.rectangle(0., 0., width as f64, t.height());
            cr.clip();
            scene.draw(&cr, tiles, false);
            cr.restore().ok()?;
            if let Some(bar) = t.scrollbar(&t.rows(&self.project, self.active)) {
                crate::editor::fill(
                    &cr,
                    (width as f64 - 6., bar.top, 3.5, bar.height),
                    if self.dark { 0x636772 } else { 0xc3c6cb },
                    1.75,
                );
            }
            cr.translate(0., t.height());
            let palette = palette(self.dark);
            crate::editor::fill(
                &cr,
                (0., 0., width as f64, OVERVIEW + 1.),
                palette.panel,
                0.,
            );
            crate::editor::fill(&cr, (0., 0., width as f64, 0.6), palette.line, 0.);
            scene.draw_overview(&cr, OVERVIEW, false);
        }
        let bytes = surface.take_data().ok()?;
        let frame = image::RgbaImage::from_raw(w as u32, h as u32, bytes.to_vec())?;
        t.cached.replace(key);
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(frame)])))
    }

    fn paint_playhead(&self, window: &mut Window) -> Option<()> {
        let t = &self.timeline;
        let zoom = t.magnification() as f32;
        let dpi = window.scale_factor() * zoom;
        let height = t.height();
        let duration = self.project.duration();
        let view = t.view;
        let origin = t.bounds.get().origin;
        let left = view.left();
        let x = |time| (time / duration - view.start) * t.width() / view.span;
        let pos = |x: f64, y: f64| origin + point(px(x as f32 * zoom), px(y as f32 * zoom));
        let line = |window: &mut Window, x: f64, y: f64, h: f64, color| {
            window.paint_quad(gpui::fill(
                Bounds::new(pos(x.round(), y), size(px(zoom), px(h as f32 * zoom))),
                rgb(color),
            ));
        };
        if let Some(rest) = t.skim.map(x).filter(|p| (0.0..=t.width()).contains(p)) {
            line(window, left + rest, 5., height - 5., 0x798293);
        }
        line(
            window,
            left + self.position / duration * t.width(),
            height,
            OVERVIEW - 3.,
            0x0954b8,
        );
        let at = x(self.position);
        if !(0.0..=t.width()).contains(&at) {
            return Some(());
        }
        let mut cache = t.head.borrow_mut();
        if cache
            .as_ref()
            .is_none_or(|h| (h.height, h.dpi) != (height, dpi))
        {
            let w = (15. * dpi).ceil() as i32;
            let h = (height * dpi as f64).ceil() as i32;
            let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
            surface.set_device_scale(dpi as f64, dpi as f64);
            {
                let cr = cairo::Context::new(&surface).ok()?;
                crate::editor::timeline::playhead(&cr, 7.5, height);
            }
            let bytes = surface.take_data().ok()?;
            let frame = image::RgbaImage::from_raw(w as u32, h as u32, bytes.to_vec())?;
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(frame)]));
            if let Some(old) = cache.replace(Head { height, dpi, image }) {
                release_image(window, old.image);
            }
        }
        let rect = Bounds::new(
            pos(left + at - 7., 0.),
            size(px(15. * zoom), px(height as f32 * zoom)),
        );
        window
            .paint_image(
                rect,
                Default::default(),
                cache.as_ref()?.image.clone(),
                0,
                false,
            )
            .ok()
    }

    pub(super) fn show_shortcuts(&mut self, w: &Window) {
        self.settings = false;
        let size = w.viewport_size();
        self.timeline.gesture_revision.clone_from(&self.revision);
        self.timeline.menu = Some((
            Menu::Keys,
            point(
                size.width - px(20. * self.layout.zoom),
                size.height - px(216. * self.layout.zoom),
            ),
        ));
    }

    pub(super) fn timeline_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.poll_timeline_media(window);
        self.timeline.ui_scale = Some(self.layout.zoom);
        if self.timeline.gesture_revision != self.revision {
            self.timeline.gesture = None;
            self.timeline.marquee = None;
            self.timeline.projection = None;
            self.timeline.menu = None;
        }
        self.timeline
            .follow(&self.project, self.position, self.playing);
        let owner = cx.entity();
        let tracks = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let editor = owner.read(cx);
                if let Some(frame) = editor.timeline_surface(bounds, window.scale_factor()) {
                    if let Some(old) = editor.timeline.image.replace(Some(frame.clone())) {
                        if !Arc::ptr_eq(&old, &frame) {
                            release_image(window, old);
                        }
                    }
                    let _ = window.paint_image(bounds, Default::default(), frame, 0, false);
                    editor.paint_marquee(window);
                    editor.paint_playhead(window);
                }
            },
        )
        .size_full();
        let body = div()
            .id("timeline-tracks")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(
                self.timeline.resizing
                    || matches!(self.timeline.gesture, Some(Gesture::Resize { .. })),
                |b| b.cursor(CursorStyle::ResizeRow),
            )
            .on_any_mouse_down(cx.listener(Self::track_down))
            .on_mouse_move(cx.listener(Self::track_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::track_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::track_up))
            .on_scroll_wheel(cx.listener(Self::track_scroll))
            .on_hover(cx.listener(|this, entered: &bool, _, cx| {
                if !entered && this.timeline.skim.take().is_some() {
                    cx.notify();
                }
            }))
            .child(tracks);
        let mut result = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(palette(self.dark).panel))
            .child(self.timeline_toolbar(window, cx))
            .child(body);
        if let Some((menu, position)) = self.timeline.menu {
            result = result.child(self.timeline_popup(menu, position, cx));
        }
        if self.timeline.preview.is_some() {
            result = result.child(self.preview_popup(window, cx));
        }
        result.into_any_element()
    }

    fn track_scroll(&mut self, ev: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let t = &mut self.timeline;
        let d = ev.delta.pixel_delta(px(32. * self.layout.zoom));
        let z = t.magnification();
        let (dx, dy) = (f32::from(d.x) as f64 / z, f32::from(d.y) as f64 / z);
        let rows = t.rows(&self.project, self.active);
        let limit = t.scroll_limit(&rows);
        if ev.modifiers.control || ev.modifiers.platform {
            let focus = t.time(&self.project, t.local(ev.position).0) / self.project.duration();
            t.zoom(dy / 80., focus);
        } else if limit > 0. && dy.abs() > dx.abs() && !ev.modifiers.shift {
            t.scroll.set((t.scroll.get() - dy).clamp(0., limit));
        } else {
            let delta = if dx.abs() > dy.abs() { dx } else { dy };
            t.view.start =
                (t.view.start - delta / t.width() * t.view.span).clamp(0., 1. - t.view.span);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn track_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(ev.button, MouseButton::Right | MouseButton::Left) {
            return;
        }
        window.focus(&self.focus);
        cx.stop_propagation();
        cx.notify();
        self.timeline.gesture = None;
        self.timeline.marquee = None;
        self.timeline.projection = None;
        self.timeline.skim = None;
        if self.playing {
            self.toggle_play();
        }
        self.timeline.gesture_revision.clone_from(&self.revision);
        let right = ev.button == MouseButton::Right;
        let t = &mut self.timeline;
        let (x, y) = t.local(ev.position);
        if y >= t.height() {
            if !right {
                t.gesture = Some(Gesture::Overview);
                self.track_update(x, y);
            }
            return;
        }
        let rows = t.rows(&self.project, self.active);
        if !right {
            if let Some(lane) = t.resize_edge(&rows, x, y) {
                if ev.click_count >= 2 {
                    t.view.set_height(lane, None);
                } else {
                    t.gesture = Some(Gesture::Resize {
                        lane,
                        start: y,
                        height: t.fitted_view().height(lane),
                    });
                }
                return;
            }
            if x >= t.view.left() + t.width() && y >= RULER_HEIGHT {
                if let Some(bar) = t.scrollbar(&rows) {
                    if y < bar.top || y > bar.top + bar.height {
                        t.scroll.set(
                            ((y - RULER_HEIGHT - bar.height / 2.) * bar.ratio).clamp(0., bar.limit),
                        );
                    }
                    t.gesture = Some(Gesture::Scroll {
                        y,
                        offset: t.scroll.get(),
                        ratio: bar.ratio,
                    });
                    return;
                }
            }
        }
        let y = if y < RULER_HEIGHT {
            y
        } else {
            y + t.scroll.get()
        };
        let row = rows.into_iter().find(|r| r.contains(y));
        let left = t.view.left();
        if x < left {
            let lock = !t.view.collapsed && (x - LOCK).abs() <= ACTION / 2.;
            let eye = !t.view.collapsed && (x - EYE).abs() <= ACTION / 2.;
            if right {
                t.menu = Some((Menu::Tracks, ev.position));
            } else if let Some(row) = row {
                if lock {
                    toggle(&mut t.locks, row.tab);
                } else if eye {
                    t.toggle_track(row.tab);
                } else if row.icon == "timeline-spark" && x < INSET && !t.view.collapsed {
                    t.view.folded_motion = !t.view.folded_motion;
                } else {
                    self.tab(tab(row.tab), None);
                }
            } else if y < RULER_HEIGHT {
                if lock && !t.locks.is_empty() {
                    t.locks.clear();
                } else if eye && (!t.hidden.is_empty() || t.waves_only) {
                    t.reset_tracks();
                } else if t.view.collapsed || eye {
                    t.view.collapsed = !t.view.collapsed;
                } else {
                    t.menu = Some((Menu::Tracks, ev.position));
                }
            }
            return;
        }
        if !right && t.tool == 2 {
            t.gesture = Some(Gesture::Pan(x, t.view.start));
            return;
        }
        let at = t.time(&self.project, x);
        let scale = t.scale(&self.project);
        let ctrl = ev.modifiers.control || ev.modifiers.platform;
        let shift = ev.modifiers.shift;
        if y < RULER_HEIGHT {
            if let Some((index, marker)) = self
                .project
                .markers
                .iter()
                .enumerate()
                .find(|(_, m)| (m.time - at).abs() * scale <= 6.)
            {
                if right {
                    self.edit(|p| {
                        p.markers.remove(index);
                        Ok(())
                    });
                } else {
                    let time = marker.time;
                    t.gesture = Some(Gesture::Edit(Drag {
                        index,
                        tab: Track::Clip,
                        action: Action::Marker,
                        start: time,
                        end: time,
                        press_time: at,
                        delta: 0.,
                    }));
                    self.seek(time);
                }
                return;
            }
        }
        if right {
            if let Some(row) = row.filter(|_| x <= left + t.width()) {
                let time = t.view.time(x, t.width(), self.project.duration());
                if let Some((index, _, _)) = at_time(&self.project, row.tab, time) {
                    let menu = if row.tab == Track::Clip {
                        Menu::Primary(index)
                    } else {
                        Menu::Item(row.tab, index)
                    };
                    t.menu = Some((menu, ev.position));
                }
            }
            return;
        }
        if self.timeline.tool == 1 || ev.modifiers.alt {
            self.seek(at);
            self.timeline_split();
            return;
        }
        if y < RULER_HEIGHT && (shift || ctrl) {
            self.timeline.gesture = Some(Gesture::Marquee {
                from: (at, y),
                additive: ctrl,
                ruler: true,
                empty_lane: None,
            });
            return;
        }
        let Some(row) = row else {
            if y >= RULER_HEIGHT {
                self.timeline.gesture = Some(Gesture::Marquee {
                    from: (at, y),
                    additive: shift || ctrl,
                    ruler: false,
                    empty_lane: None,
                });
                return;
            }
            self.timeline.clear_selection();
            self.seek(at);
            if ev.click_count >= 2 && y < RULER_HEIGHT {
                self.timeline_mark();
            } else {
                self.timeline.gesture = Some(Gesture::Scrub);
            }
            return;
        };
        let lane = row.tab;
        let Some((index, start, end)) = at_time(&self.project, lane, at) else {
            self.timeline.gesture = Some(Gesture::Marquee {
                from: (at, y),
                additive: shift || ctrl,
                ruler: false,
                empty_lane: Some(lane),
            });
            return;
        };
        let edge = (7. / scale).min((end - start) / 3.);
        if self.timeline.locks.contains(&lane) {
            if shift || ctrl {
                self.status = "此轨道已锁定，请先解锁再多选。".into();
                return;
            }
            self.tab(tab(lane), (lane != Track::Clip).then_some(index));
            self.seek(at);
            self.timeline.gesture = Some(Gesture::Scrub);
            return;
        }
        let grouped = self
            .timeline
            .multiple
            .as_ref()
            .is_some_and(|s| s.len() > 1 && s.contains((lane, index)));
        let action = if grouped && !ctrl {
            Some(if lane == Track::Clip {
                Action::Reorder
            } else {
                Action::Move
            })
        } else if at - start < edge {
            Some(Action::In)
        } else if end - at < edge && lane == Track::Clip && ctrl {
            Some(Action::Speed(self.project.segments[index].duration))
        } else if end - at < edge {
            Some(Action::Out)
        } else if lane != Track::Clip {
            Some(Action::Move)
        } else if shift {
            Some(Action::Reorder)
        } else {
            None
        };
        let drag = action.map(|action| Drag {
            index,
            tab: lane,
            action,
            start,
            end,
            press_time: at,
            delta: 0.,
        });
        if shift || ctrl || grouped {
            self.timeline.gesture = Some(Gesture::Pick {
                from: (x, y),
                at,
                target: (lane, index),
                extend: shift,
                toggle: ctrl,
                drag,
            });
        } else {
            self.seek(at);
            self.tab(tab(lane), (lane != Track::Clip).then_some(index));
            self.timeline.gesture = Some(drag.map_or(Gesture::Scrub, Gesture::Edit));
        }
    }

    fn track_update(&mut self, x: f64, y: f64) {
        let t = &mut self.timeline;
        match t.gesture {
            Some(Gesture::Pick {
                from,
                at,
                target,
                drag,
                ..
            }) => {
                if (x - from.0).hypot(y + t.scroll.get() - from.1) > 3. {
                    if let Some(drag) = drag.filter(|d| {
                        matches!(d.action, Action::Reorder | Action::Move)
                            && t.multiple
                                .as_ref()
                                .is_some_and(|s| s.len() > 1 && s.contains(target))
                    }) {
                        t.gesture = Some(Gesture::Group(drag));
                        self.update_group(drag, x);
                        return;
                    }
                    self.seek(at);
                    self.tab(tab(target.0), (target.0 != Track::Clip).then_some(target.1));
                    self.timeline.gesture = Some(drag.map_or(Gesture::Scrub, Gesture::Edit));
                    self.track_update(x, y);
                }
            }
            Some(Gesture::Group(drag)) => self.update_group(drag, x),
            Some(Gesture::Marquee {
                from,
                additive,
                ruler,
                ..
            }) => {
                self.move_marquee(from, (x, y), additive, ruler);
            }
            Some(Gesture::Resize {
                lane,
                start,
                height,
            }) => {
                let wanted = (height + y - start).min(t.height() - RULER_HEIGHT);
                t.view.set_height(lane, Some(wanted));
            }
            Some(Gesture::Scroll {
                y: start,
                offset,
                ratio,
            }) => {
                let limit = t.scroll_limit(&t.rows(&self.project, self.active));
                t.scroll
                    .set((offset + (y - start) * ratio).clamp(0., limit));
            }
            Some(Gesture::Pan(origin, start)) => {
                t.view.start =
                    (start + (origin - x) / t.width() * t.view.span).clamp(0., 1. - t.view.span);
            }
            Some(Gesture::Overview) => {
                let center = ((x - t.view.left()) / t.width()).clamp(0., 1.);
                if t.view.span >= 1. {
                    self.seek(center * self.project.duration());
                } else {
                    t.view.start = (center - t.view.span / 2.).clamp(0., 1. - t.view.span);
                }
            }
            Some(Gesture::Scrub) => {
                let at = t.time(&self.project, x);
                self.seek(at);
            }
            Some(Gesture::Edit(mut drag)) => {
                drag.delta = t.drag_time(&self.project, drag, x) - drag.press_time;
                t.gesture = Some(Gesture::Edit(drag));
                let (start, end) = drag.range(self.project.duration());
                self.status = format!(
                    "{} – {}    {:.2} 秒 · Esc 取消",
                    clock(start),
                    clock(end),
                    end - start
                );
            }
            None => {}
        }
    }

    fn track_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let t = &mut self.timeline;
        let (x, y) = t.local(ev.position);
        if ev.dragging() {
            self.track_update(x, y);
        } else {
            t.resizing = t
                .resize_edge(&t.rows(&self.project, self.active), x, y)
                .is_some();
            t.skim = (x >= t.view.left() && x < t.view.left() + t.width() && y < t.height())
                .then(|| t.time(&self.project, x));
        }
        cx.notify();
    }

    fn track_up(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.timeline.gesture_revision != self.revision {
            self.timeline.gesture = None;
            self.timeline.marquee = None;
            self.timeline.projection = None;
        }
        if self.timeline.gesture.is_none() {
            return;
        }
        cx.notify();
        let (x, y) = self.timeline.local(ev.position);
        self.track_update(x, y);
        self.timeline.resizing = false;
        let drag = match self.timeline.gesture.take() {
            Some(Gesture::Group(_)) => {
                self.commit_group();
                return;
            }
            Some(Gesture::Pick {
                target,
                at,
                extend,
                toggle,
                ..
            }) => {
                self.pick_clip(target, at, extend, toggle);
                return;
            }
            Some(Gesture::Marquee {
                from,
                additive,
                ruler,
                empty_lane,
            }) => {
                self.finish_marquee(from.0, additive, ruler, empty_lane);
                return;
            }
            Some(Gesture::Edit(drag)) => drag,
            _ => return,
        };
        self.status.clear();
        if drag.delta.abs() * self.timeline.scale(&self.project) < 3. {
            return;
        }
        let mut changed = None;
        if self.edit(|p| {
            changed = Some(drag.apply(p)?);
            Ok(())
        }) {
            if let Some((at, selection)) = changed {
                self.seek(at);
                if selection.is_some() {
                    self.tab(tab(drag.tab), selection);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/GpuiTimelineTests.rs"]
mod tests;
