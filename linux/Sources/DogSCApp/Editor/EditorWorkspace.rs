//! GTK3 timeline editor. All edit points are output seconds unless labelled otherwise.
#[path = "Inspector/EditorAnimationInspector.rs"]
mod animation_inspector;
#[path = "../Agent/AgentPanel.rs"]
mod assistant;
#[path = "Inspector/AudioInspector.rs"]
pub(crate) mod audio;
#[path = "Inspector/CursorInspector.rs"]
mod cursor_inspector;
#[path = "../MediaEngine/HTMLMotion.rs"]
pub(crate) mod html_motion;
#[path = "Library/MediaLibrary.rs"]
mod library;
#[path = "Library/EditorMediaReferences.rs"]
mod media;
#[path = "Library/EditorMediaCard.rs"]
mod media_card;
#[path = "Inspector/MotionInspectorViews.rs"]
mod motion_inspector;
#[path = "Playback/PreviewPlayer.rs"]
pub mod playback;
#[path = "Inspector/CanvasInspector.rs"]
pub(crate) mod scene;
#[path = "Library/EditorLibraryPanel.rs"]
mod shelf;
#[path = "Shell/EditorShortcuts.rs"]
pub(crate) mod shortcuts;
use playback::{Preview, Role};
#[path = "Timeline/TimelineClipboard.rs"]
pub(crate) mod clipboard;
#[path = "../Export/EditorExportViews.rs"]
pub(crate) mod export_views;
#[path = "Timeline/TimelineTrackLocks.rs"]
mod locks;
#[path = "Inspector/SubtitleInspector.rs"]
mod subtitles;
#[path = "Timeline/TimelineThumbnails.rs"]
pub(crate) mod thumbnails;
#[path = "Timeline/TimelineView.rs"]
pub(crate) mod timeline;
#[path = "Inspector/TitleInspector.rs"]
mod title_inspector;
#[path = "Shell/EditorToolbar.rs"]
mod toolbar;
#[path = "Inspector/VideoInspector.rs"]
pub(crate) mod video;
use crate::export::{export, ExportOptions};
#[cfg(test)]
use crate::project::Source;
use crate::project::{Cue, Mask, Project, Result, Sticker, Zoom};
use cairo::{Context, Format, ImageSurface};
use gdk::prelude::GdkContextExt;
use gdk_pixbuf::Pixbuf;
use glib::{ControlFlow, Propagation};
use gstreamer::{self as gst, prelude::*};
use gstreamer_app::AppSink;
use gtk::{
    pango,
    prelude::*,
    Orientation::{Horizontal, Vertical},
    ResponseType as Response,
};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

type Handle = Weak<RefCell<Editor>>;
type Rect = (f64, f64, f64, f64);

pub(crate) fn clock(t: f64) -> String {
    let cs = (t * 100.).round() as u64;
    format!("{:02}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}

#[cfg(test)]
use crate::motion::zoom_at;

use crate::scene::{camera_rect, geometry_with_scene};

fn rgb(cr: &Context, color: u32) {
    let channel = |n| ((color >> n) & 255u32) as f64 / 255.;
    cr.set_source_rgb(channel(16), channel(8), channel(0));
}

fn rounded(cr: &Context, (x, y, w, h): Rect, radius: f64) {
    let r = radius.min(w / 2.).min(h / 2.);
    cr.new_sub_path();
    for (i, (a, b)) in [
        (x + w - r, y + h - r),
        (x + r, y + h - r),
        (x + r, y + r),
        (x + w - r, y + r),
    ]
    .iter()
    .enumerate()
    {
        let angle = i as f64 * std::f64::consts::FRAC_PI_2;
        cr.arc(*a, *b, r, angle, angle + std::f64::consts::FRAC_PI_2);
    }
    cr.close_path();
}

pub(crate) fn fill(cr: &Context, rect: Rect, color: u32, radius: f64) {
    rounded(cr, rect, radius);
    rgb(cr, color);
    let _ = cr.fill();
}

fn blit(cr: &Context, image: &ImageSurface, rect: Rect) {
    blit_quality(cr, image, rect, false);
}
pub(crate) fn blit_quality(cr: &Context, image: &ImageSurface, (x, y, w, h): Rect, fast: bool) {
    let _ = cr.save();
    cr.translate(x, y);
    cr.scale(w / image.width() as f64, h / image.height() as f64);
    let _ = cr.set_source_surface(image, 0., 0.);
    if fast {
        cr.source().set_filter(cairo::Filter::Fast);
    }
    let _ = cr.paint();
    let _ = cr.restore();
}

pub(crate) fn paint_sticker(cr: &Context, pixbuf: &Pixbuf, s: &Sticker, (x, y, w, h): Rect) {
    let _ = cr.save();
    cr.translate(x + s.x * w, y + s.y * h);
    cr.scale(
        w * s.width / pixbuf.width() as f64,
        h * s.height / pixbuf.height() as f64,
    );
    cr.set_source_pixbuf(pixbuf, 0., 0.);
    let _ = cr.paint_with_alpha(s.opacity);
    let _ = cr.restore();
}

// Masks follow the source, before camera moves, padding, PiP and captions.
pub(crate) fn composite_masks(image: &ImageSurface, masks: &[Mask], time: f64) {
    let (w, h) = (image.width() as f64, image.height() as f64);
    for spotlight in [true, false] {
        for m in masks
            .iter()
            .filter(|m| m.spotlight == spotlight && m.start <= time && time < m.end)
        {
            let Ok(cr) = Context::new(image) else { return };
            let x = (m.x * w / 2.).floor() * 2.;
            let y = (m.y * h / 2.).floor() * 2.;
            let width = (((m.x + m.width) * w / 2.).ceil() * 2.).min(w) - x;
            let height = (((m.y + m.height) * h / 2.).ceil() * 2.).min(h) - y;
            cr.rectangle(x, y, width, height);
            if spotlight {
                cr.rectangle(0., 0., w, h);
                cr.set_fill_rule(cairo::FillRule::EvenOdd);
                cr.set_source_rgba(0., 0., 0., 0.62);
                let _ = cr.fill();
            } else {
                cr.clip();
                let cols = (width / 24.).floor().clamp(1., 8.);
                let rows = (height / 24.).floor().clamp(1., 8.);
                let Ok(small) = ImageSurface::create(Format::Rgb24, cols as i32, rows as i32)
                else {
                    fill(&cr, (x, y, width, height), 0, 0.);
                    continue;
                };
                if let Ok(shrink) = Context::new(&small) {
                    shrink.scale(cols / width, rows / height);
                    let _ = shrink.set_source_surface(image, -x, -y);
                    shrink.source().set_filter(cairo::Filter::Good);
                    let _ = shrink.paint();
                }
                cr.translate(x, y);
                cr.scale(width / cols, height / rows);
                let _ = cr.set_source_surface(&small, 0., 0.);
                cr.source().set_filter(cairo::Filter::Bilinear);
                cr.source().set_extend(cairo::Extend::Pad);
                let _ = cr.paint();
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tab {
    Clip,
    Subtitle,
    Zoom,
    Motion,
    Mask,
    Sticker,
    Video,
    Style,
    Sound,
    Keyboard,
}

struct Editor {
    window: glib::WeakRef<gtk::Window>,
    handle: Handle,
    project: Rc<Project>,
    saved: Rc<Project>,
    back: VecDeque<(Rc<Project>, f64)>,
    forward: Vec<(Rc<Project>, f64)>,
    shelf: shelf::Shelf,
    clipboard: Option<clipboard::Selection>,
    subtitle_panel: RefCell<Option<subtitles::Panel>>,
    mixer: audio::Mixer,
    playback_rate: f64,
    monitor: f64,
    looping: bool,
    guides: bool,
    camera_drag: Option<scene::CameraDrag>,
    scene_edit: Option<(&'static str, std::time::Instant)>,
    backdrop: Option<(PathBuf, Option<Pixbuf>)>,
    view: timeline::View,
    timeline_drag: Option<timeline::Drag>,
    timeline_tool: usize,
    timeline_pan: Option<(f64, f64)>,
    snap: bool,
    fast_preview: bool,
    export_preferences: Option<ExportOptions>,
    locked_tracks: Vec<Tab>,
    hidden_tracks: Vec<Tab>,
    timeline_zoom: gtk::Scale,
    timeline_scroll: gtk::Adjustment,
    tracks: gtk::ScrolledWindow,
    muted: f64,
    rail_panel: gtk::ScrolledWindow,
    right_panel: gtk::ScrolledWindow,
    preview: Preview,
    video_layers: video::Layers,
    position: f64,
    skim_time: Option<f64>,
    active: Tab,
    rail: RefCell<Vec<(Tab, gtk::Button)>>,
    region_drag: Option<Rect>,
    sticker_offset: Option<Rect>,
    region_spins: RefCell<Option<[gtk::SpinButton; 4]>>,
    sticker_cache: HashMap<PathBuf, Option<Pixbuf>>,
    selected: Option<usize>,
    panel: gtk::Box,
    inspector: gtk::Box,
    viewer: gtk::DrawingArea,
    timeline: gtk::DrawingArea,
    overview: gtk::DrawingArea,
    show_thumbnails: bool,
    clock: gtk::Label,
    status: gtk::Label,
    play: gtk::Button,
    title: gtk::Label,
    seekbar: gtk::Scale,
    thumbnails: thumbnails::Thumbnails,
    job: Option<Job>,
}

impl Editor {
    fn content(&self) -> (Rect, Rect) {
        let segment = &self.project.segments[self.project.locate(self.preview_time()).0];
        geometry_with_scene(
            &self.project,
            &self.project.sources[segment.source],
            &self.project.segment_scene(segment),
            self.viewer.allocated_width() as f64,
            self.viewer.allocated_height() as f64,
        )
    }

    fn source_view(&self) -> Rect {
        let time = self.preview_time();
        let source =
            &self.project.sources[self.project.segments[self.project.locate(time).0].source];
        crate::scene::source_view(&self.project, source, time)
    }

    fn draw_video(&mut self, cr: &Context) {
        let time = self.preview_time();
        let (canvas, (x, y, w, h)) = self.content();
        let _ = cr.save();
        rounded(cr, canvas, 8.);
        cr.clip();
        self.update_backdrop();
        let backdrop = self.backdrop.as_ref().and_then(|(_, image)| image.as_ref());
        let Some(image) = self.preview.frame(Role::Main) else {
            crate::scene::paint_background(cr, &self.project, canvas, (x, y, w, h), backdrop);
            let _ = cr.restore();
            return;
        };
        composite_masks(&image, &self.project.masks, time);
        let (left, top, sw, sh) = self.source_view();
        let image_rect = (x - left * w / sw, y - top * h / sh, w / sw, h / sh);
        let (idx, source_time) = self.project.locate(time);
        let source = &self.project.sources[self.project.segments[idx].source];
        crate::scene::paint_screen(
            cr,
            &self.project,
            canvas,
            (x, y, w, h),
            backdrop,
            time,
            |cr| {
                blit_quality(cr, &image, image_rect, self.fast_preview);
                crate::cursor::paint(
                    cr,
                    source,
                    source_time,
                    &self.project.cursor,
                    &self.project.motion,
                    image_rect,
                );
            },
        );
        if let Some(pip) = self.preview.frame(Role::Camera) {
            let mut rect = camera_rect(
                &self.project,
                canvas,
                pip.width() as f64,
                pip.height() as f64,
            );
            if let Some(drag) = &self.camera_drag {
                rect = drag.rect;
            }
            crate::scene::paint_camera(cr, &self.project, canvas, rect, &pip);
            if self.active == Tab::Style && !self.project.scene.camera_fullscreen {
                rounded(
                    cr,
                    rect,
                    if self.project.scene.camera_shape == "circle" {
                        rect.2.min(rect.3) / 2.
                    } else {
                        rect.2.min(rect.3) * self.project.scene.camera_roundness / 2.
                    },
                );
                cr.set_line_width(2.);
                rgb(cr, 0x1769d3);
                let _ = cr.stroke();
            }
        }
        self.video_layers.paint(cr, &self.project, time, canvas);
        // The overlay plane is the finished canvas, independent of source zoom.
        let visible = |s: &Sticker| s.start <= time && time < s.end;
        self.sticker_cache.retain(|path, _| {
            self.project
                .stickers
                .iter()
                .any(|s| visible(s) && s.image == *path)
        });
        for sticker in self.project.stickers.iter().filter(|s| visible(s)) {
            let pixbuf = self
                .sticker_cache
                .entry(sticker.image.clone())
                .or_insert_with(|| {
                    let (_, width, height) = Pixbuf::file_info(&sticker.image)?;
                    if width > 1920 || height > 1080 {
                        Pixbuf::from_file_at_scale(&sticker.image, 1920, 1080, true).ok()
                    } else {
                        Pixbuf::from_file(&sticker.image).ok()
                    }
                });
            if let Some(pixbuf) = pixbuf {
                let placed = crate::title::pose(sticker, time);
                paint_sticker(cr, pixbuf, &placed, canvas);
            } else {
                self.note("无法读取贴图，请检查工程图片是否完整。")
            }
        }
        subtitles::paint(self, cr, canvas);
        if self.guides {
            let (x, y, w, h) = canvas;
            cr.set_source_rgba(1., 1., 1., 0.75);
            cr.set_line_width(1.);
            for f in [1. / 3., 2. / 3.] {
                cr.move_to(x + w * f, y);
                cr.line_to(x + w * f, y + h);
                cr.move_to(x, y + h * f);
                cr.line_to(x + w, y + h * f);
            }
            let _ = cr.stroke();
        }
        let _ = cr.restore();
        if let Some((a, b, c, d)) = self.region_drag {
            if matches!(self.active, Tab::Sticker | Tab::Video) {
                cr.rectangle(a, b, c - a, d - b);
            } else {
                for (i, (px, py)) in [(a, b), (c, b), (c, d), (a, d)].into_iter().enumerate() {
                    let (sx, sy) =
                        crate::scene::project(&self.project, time, canvas, (x, y, w, h), px, py);
                    if i == 0 {
                        cr.move_to(sx, sy);
                    } else {
                        cr.line_to(sx, sy);
                    }
                }
                cr.close_path();
            }
            cr.set_source_rgba(0.04, 0.37, 0.83, 0.28);
            let _ = cr.fill_preserve();
            cr.set_line_width(2.);
            rgb(cr, 0x155fc3);
            let _ = cr.stroke();
        }
        self.draw_motion_selection(cr);
    }
}

fn apply(handle: &Handle, action: impl FnOnce(&mut Editor)) {
    // Modal GTK dialogs may dispatch nested draw/timer signals.
    if let Some(editor) = handle.upgrade() {
        if let Ok(mut editor) = editor.try_borrow_mut() {
            action(&mut editor)
        }
    }
}

fn button(handle: &Handle, name: &str, action: impl Fn(&mut Editor) + 'static) -> gtk::Button {
    let button = gtk::Button::with_label(name);
    button.set_focus_on_click(false);
    let weak = handle.clone();
    button.connect_clicked(move |_| apply(&weak, &action));
    button
}

fn label(name: &str) -> gtk::Label {
    let value = gtk::Label::new(Some(name));
    value.set_xalign(0.);
    value.set_ellipsize(pango::EllipsizeMode::End);
    value
}

fn heading(panel: &gtk::Box, name: &str) {
    let title = label(name);
    title.style_context().add_class("heading");
    panel.add(&title);
}

fn field(panel: &gtk::Box, title: &str, widget: &impl IsA<gtk::Widget>) {
    let line = gtk::Box::new(Horizontal, 5);
    line.pack_start(&label(title), true, true, 0);
    line.pack_end(widget, false, false, 0);
    panel.add(&line);
}

fn spin(
    panel: &gtk::Box,
    title: &str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    digits: u32,
) -> gtk::SpinButton {
    let spin = gtk::SpinButton::with_range(min, max, step);
    spin.set_digits(digits);
    spin.set_numeric(true);
    spin.set_width_chars(6);
    spin.set_value(value);
    field(panel, title, &spin);
    spin
}

fn primary(handle: &Handle, panel: &gtk::Box, title: &str, action: impl Fn(&mut Editor) + 'static) {
    let btn = button(handle, title, action);
    btn.style_context().add_class("primary");
    panel.add(&btn);
}

impl Editor {
    fn index(&self) -> usize {
        self.project.locate(self.position).0
    }
    fn clip_start(&self) -> f64 {
        self.project.segments[..self.index()]
            .iter()
            .map(|s| s.length())
            .sum()
    }
    fn dirty(&self) -> bool {
        !Rc::ptr_eq(&self.project, &self.saved)
    }
    fn note(&self, message: &str) {
        self.status.set_text(message);
        self.status.set_tooltip_text(Some(message));
    }

    fn commit(&mut self, candidate: Project, at: f64) {
        if let Err(message) = self.check_tracks(&candidate) {
            self.note(&message);
            return;
        }
        self.back.push_back((self.project.clone(), self.position));
        if self.back.len() > 50 {
            self.back.pop_front();
        }
        self.forward.clear();
        self.project = Rc::new(candidate);
        self.changed(at);
    }

    fn changed(&mut self, at: f64) {
        self.scene_edit = None;
        self.selected = None;
        self.camera_drag = None;
        self.timeline_drag = None;
        self.note("");
        self.seek(at, false);
        self.refresh();
    }

    fn edit(&mut self, at: f64, action: impl FnOnce(&mut Project) -> Result<()>) {
        self.pause();
        let mut candidate = self.project.as_ref().clone();
        match action(&mut candidate).and_then(|_| candidate.validate()) {
            Ok(()) => self.commit(candidate, at),
            Err(error) => self.note(&error),
        }
    }

    fn undo(&mut self) {
        if let Some((p, _)) = self.back.back() {
            if let Err(message) = self.check_tracks(p) {
                self.note(&message);
                return;
            }
        }
        if let Some((previous, time)) = self.back.pop_back() {
            self.forward.push((self.project.clone(), self.position));
            self.project = previous;
            self.changed(time);
        }
    }

    fn redo(&mut self) {
        if let Some((p, _)) = self.forward.last() {
            if let Err(message) = self.check_tracks(p) {
                self.note(&message);
                return;
            }
        }
        if let Some((next, time)) = self.forward.pop() {
            self.back.push_back((self.project.clone(), self.position));
            self.project = next;
            self.changed(time);
        }
    }

    fn split(&mut self) {
        let t = self.position;
        self.edit(t + 1e-8, |p| p.split(t));
    }

    fn current_segment(&self) -> Project {
        let mut selection = self.project.as_ref().clone();
        let i = self.index();
        selection.rebuild(vec![(i, selection.segments[i].clone())]);
        selection
    }

    fn delete(&mut self) {
        if let Some(index) = self.selected {
            let tab = self.active;
            self.edit(self.position, |p| {
                match tab {
                    Tab::Motion => {
                        p.screen_motions.remove(index);
                    }
                    Tab::Zoom => {
                        p.zooms.remove(index);
                    }
                    Tab::Mask => {
                        p.masks.remove(index);
                    }
                    Tab::Sticker => {
                        p.stickers.remove(index);
                    }
                    Tab::Video => {
                        p.video_clips.remove(index);
                    }
                    Tab::Sound => {
                        p.audio_clips.remove(index);
                    }
                    Tab::Subtitle => {
                        p.cues.remove(index);
                    }
                    _ => return Err("请先选择片段".into()),
                }
                Ok(())
            });
            return;
        }
        let i = self.index();
        self.edit(self.clip_start() + 1e-8, |p| p.delete(i));
    }

    fn trim(&mut self, start: bool) {
        let (index, t) = self.project.locate(self.position);
        let clip = &self.project.segments[index];
        let a = if start { t } else { clip.start };
        let b = if start { clip.start + clip.duration } else { t };
        self.edit(self.clip_start() + 1e-8, |p| p.trim(index, a, b));
    }

    fn reorder(&mut self, right: bool) {
        let i = self.index();
        let next = if right { i + 1 } else { i.saturating_sub(1) };
        if next == i || next >= self.project.segments.len() {
            return;
        }
        let shift = self.project.segments[next].length();
        let start = self.clip_start() + if right { shift } else { -shift };
        self.edit(start + 1e-8, |p| p.move_segment(i, next));
    }

    fn mark(&mut self) {
        let time = self.position;
        self.edit(time, |p| {
            p.put_marker(p.new_marker(time, None, String::new()));
            Ok(())
        });
    }

    fn jump_to_marker(&mut self, next: bool) {
        let target = self
            .project
            .markers
            .iter()
            .map(|m| m.time)
            .filter(|t| {
                if next {
                    *t > self.position + 1e-6
                } else {
                    *t < self.position - 1e-6
                }
            })
            .min_by(|a, b| {
                (a - self.position)
                    .abs()
                    .total_cmp(&(b - self.position).abs())
            });
        if let Some(t) = target {
            self.seek(t, false)
        } else {
            self.note("此方向没有更多标记。")
        }
    }

    fn tab(&mut self, tab: Tab, selected: Option<usize>) {
        self.camera_drag = None;
        self.scene_edit = None;
        self.active = tab;
        self.show_track(tab);
        self.note("");
        self.right_panel.vadjustment().set_value(0.);
        self.selected = selected;
        self.viewer.queue_draw();
        self.refresh();
    }

    fn refresh(&self) {
        self.subtitle_panel.take();
        self.size_tracks();
        self.update_rail();
        self.title.set_text(&format!(
            "{}{}",
            self.project.title,
            if self.dirty() { "  •" } else { "" }
        ));
        for panel in [&self.inspector, &self.panel] {
            for child in panel.children() {
                panel.remove(&child)
            }
        }
        match self.active {
            Tab::Clip => self.clip_fields(),
            Tab::Video => self.video_fields(),
            Tab::Motion => self.motion_fields(),
            Tab::Subtitle => {
                self.subtitle_headers();
                self.subtitle_fields();
            }
            Tab::Sticker if self.selected_motion().is_some() => {
                self.library_panel();
                if let Some(index) = self.selected_motion() {
                    self.animation_fields(index)
                }
            }
            Tab::Zoom | Tab::Mask | Tab::Sticker => self.interval_fields(None),
            Tab::Sound | Tab::Style | Tab::Keyboard => self.style_fields(),
        }
        self.panel.show_all();
        self.inspector.show_all();
        self.timeline.queue_draw();
    }

    fn selected_motion(&self) -> Option<usize> {
        self.selected.filter(|&i| {
            self.active == Tab::Sticker
                && self
                    .project
                    .stickers
                    .get(i)
                    .is_some_and(Sticker::is_html_motion)
        })
    }
    fn update_rail(&self) {
        let active = if self.selected_motion().is_some() {
            Tab::Clip
        } else {
            self.active
        };
        for (tab, button) in self.rail.borrow().iter() {
            let style = button.style_context();
            if active == *tab {
                style.add_class("selected")
            } else {
                style.remove_class("selected")
            }
        }
    }

    fn list_item(&self, name: &str, selected: bool, action: impl Fn(&mut Editor) + 'static) {
        self.list_item_in(&self.panel, name, selected, action)
    }
    fn list_item_in(
        &self,
        panel: &gtk::Box,
        name: &str,
        selected: bool,
        action: impl Fn(&mut Editor) + 'static,
    ) {
        let btn = button(&self.handle, "", action);
        if let Some(child) = btn.child() {
            btn.remove(&child)
        }
        let title = label(name);
        title.set_max_width_chars(19);
        btn.add(&title);
        btn.set_tooltip_text(Some(name));
        btn.style_context()
            .add_class(if selected { "selected" } else { "item" });
        panel.add(&btn);
    }

    fn style_fields(&self) {
        let (h, panel, side) = (&self.handle, &self.panel, &self.inspector);
        let p = &self.project;
        if self.active == Tab::Style {
            self.scene_fields();
        } else {
            heading(side, "声音");
            let system = spin(side, "系统 (%)", p.system_volume * 100., 0., 100., 5., 0);
            let mic = spin(side, "麦克风 (%)", p.mic_volume * 100., 0., 100., 5., 0);
            let mute = |text: &str, active: bool| {
                let check = gtk::CheckButton::with_label(text);
                check.set_active(active);
                side.add(&check);
                check
            };
            let system_mute = mute("静音系统声音", p.system_muted);
            let mic_mute = mute("静音麦克风", p.mic_muted);
            primary(h, side, "应用音量", move |e| {
                e.edit(e.position, |p| {
                    p.system_volume = system.value() / 100.;
                    p.mic_volume = mic.value() / 100.;
                    p.mic_muted = mic_mute.is_active();
                    p.system_muted = system_mute.is_active();
                    Ok(())
                })
            });
            panel.add(&audio::panel(self));
        }
    }

    fn focus_zoom(&mut self, point: (f64, f64)) {
        self.pause();
        if self.active != Tab::Zoom {
            self.selected = None
        }
        self.active = Tab::Zoom;
        self.update_rail();
        for panel in [&self.inspector, &self.panel] {
            for child in panel.children() {
                panel.remove(&child)
            }
        }
        self.interval_fields(Some(point));
        self.panel.show_all();
        self.inspector.show_all();
        self.note("已设置焦点 · 点击「应用运镜」保存");
    }

    fn interval_fields(&self, focus: Option<(f64, f64)>) {
        let (h, panel, side) = (&self.handle, &self.panel, &self.inspector);
        let tab = self.active;
        let zoom = tab == Tab::Zoom;
        let name = if zoom {
            "运镜"
        } else if tab == Tab::Mask {
            "遮罩"
        } else {
            "贴图"
        };
        heading(panel, name);
        if tab == Tab::Sticker {
            panel.add(&button(h, "＋  添加标题", Self::add_title));
            panel.add(&button(h, "导入 HTML 标题…", Self::import_html_motion));
            panel.add(&button(h, "＋  添加 PNG / JPEG", Self::add_sticker));
        } else {
            panel.add(&button(h, "＋  在播放头添加", move |e| {
                e.pause();
                e.tab(tab, None)
            }));
        }
        let p = &self.project;
        let selected = self.selected;
        let mut range = (
            self.position.min((p.duration() - 0.01).max(0.)),
            (self.position + 2.).min(p.duration()),
        );
        let mut interval = |i: usize, start: f64, end: f64, label: &str| {
            if selected == Some(i) {
                range = (start, end)
            }
            self.list_item(
                &format!("{}    {}", clock(start), label),
                selected == Some(i),
                move |e| {
                    e.seek((start + end) / 2., false);
                    e.tab(tab, Some(i))
                },
            );
        };
        if zoom {
            panel.add(&button(h, "按点击记录生成运镜", |e| {
                if e.project.sources.iter().any(|s| !s.clicks.is_empty()) {
                    e.edit(e.position, |p| {
                        p.auto_zoom();
                        Ok(())
                    });
                } else {
                    e.note("素材没有点击记录，请手动添加运镜。")
                }
            }));
            for (i, z) in p.zooms.iter().enumerate() {
                interval(
                    i,
                    z.start,
                    z.end,
                    &format!(
                        "{}  {:.1}×",
                        if z.automatic { "自动" } else { "手动" },
                        z.scale
                    ),
                );
            }
        } else if tab == Tab::Mask {
            for (i, m) in p.masks.iter().enumerate() {
                interval(i, m.start, m.end, if m.spotlight { "聚光" } else { "柔化" });
            }
        } else if tab == Tab::Sticker {
            for (i, s) in p.stickers.iter().enumerate() {
                let fallback = format!("贴图 {}", i + 1);
                interval(
                    i,
                    s.start,
                    s.end,
                    s.title
                        .as_ref()
                        .map_or(fallback.as_str(), |t| t.text.as_str()),
                );
            }
            if selected.is_none() {
                heading(side, "贴图");
                side.add(&label("添加图片或选择左侧已有贴图"));
                side.add(&label("拖动画面调整区域和位置"));
                return;
            }
        }
        heading(side, name);
        let start = spin(side, "开始 (秒)", range.0, 0., p.duration(), 0.1, 3);
        let end = spin(side, "结束 (秒)", range.1, 0., p.duration(), 0.1, 3);
        if zoom {
            let z = selected.map(|i| &p.zooms[i]);
            let (x, y) = focus
                .or_else(|| z.map(|z| (z.x, z.y)))
                .unwrap_or((0.5, 0.5));
            let scale = spin(side, "倍率", z.map_or(1.8, |z| z.scale), 1., 6., 0.1, 2);
            let x = spin(side, "焦点 X (%)", x * 100., 0., 100., 1., 1);
            let y = spin(side, "焦点 Y (%)", y * 100., 0., 100., 1., 1);
            side.add(&label("点击预览画面设置焦点"));
            primary(h, side, "应用运镜", move |e| {
                let (start, end) = (start.value(), end.value());
                e.edit((start + end) / 2., |p| {
                    if let Some(i) = selected {
                        p.zooms.remove(i);
                    }
                    p.zooms
                        .retain(|z| !z.automatic || z.start >= end || z.end <= start);
                    p.zooms.push(Zoom {
                        start,
                        end,
                        x: x.value() / 100.,
                        y: y.value() / 100.,
                        scale: scale.value(),
                        automatic: false,
                    });
                    p.zooms.sort_by(|a, b| a.start.total_cmp(&b.start));
                    Ok(())
                })
            });
        } else if tab == Tab::Mask {
            let item = selected.map(|i| &p.masks[i]);
            let spotlight = gtk::CheckButton::with_label("聚光 · 压暗选区外部");
            spotlight.set_active(item.is_some_and(|m| m.spotlight));
            side.add(&spotlight);
            side.add(&label("拖动画面框选柔化或聚光区域"));
            let fields = self.region_fields(
                item.map_or([0.35, 0.35, 0.30, 0.30], |m| [m.x, m.y, m.width, m.height]),
            );
            primary(h, side, "应用遮罩", move |e| {
                let (start, end) = (start.value(), end.value());
                let [x, y, width, height] = fields.each_ref().map(|spin| spin.value() / 100.);
                e.edit((start + end) / 2., |p| {
                    if let Some(i) = selected {
                        p.masks.remove(i);
                    }
                    p.masks.push(Mask {
                        start,
                        end,
                        x,
                        y,
                        width,
                        height,
                        spotlight: spotlight.is_active(),
                    });
                    p.masks.sort_by(|a, b| a.start.total_cmp(&b.start));
                    Ok(())
                });
            });
        } else if tab == Tab::Sticker {
            let index = selected.unwrap();
            let item = &p.stickers[index];
            self.title_fields(index);
            let opacity = spin(side, "不透明度 (%)", item.opacity * 100., 0., 100., 1., 1);
            side.add(&label("拖动贴图移动，拖动空白处框选"));
            let fields = self.region_fields([item.x, item.y, item.width, item.height]);
            primary(h, side, "应用贴图", move |e| {
                let (start, end) = (start.value(), end.value());
                let [x, y, width, height] = fields.each_ref().map(|s| s.value() / 100.);
                e.edit((start + end) / 2., |p| {
                    p.stickers[index] = Sticker {
                        html: p.stickers[index].html.clone(),
                        title: p.stickers[index].title.clone(),
                        motion: p.stickers[index].motion,
                        start,
                        end,
                        x,
                        y,
                        width,
                        height,
                        opacity: opacity.value() / 100.,
                        image: p.stickers[index].image.clone(),
                    };
                    Ok(())
                });
                if e.selected.is_none() {
                    e.tab(Tab::Sticker, Some(index));
                }
            });
        } else {
            unreachable!("subtitle fields handled above")
        }
        if selected.is_some() {
            side.add(&button(h, &format!("删除{name}"), Self::delete));
        }
        if zoom {
            cursor_inspector::fields(self);
        }
    }

    fn region_fields(&self, rect: [f64; 4]) -> [gtk::SpinButton; 4] {
        let fields = std::array::from_fn(|i| {
            spin(
                &self.inspector,
                ["左 (%)", "上 (%)", "宽 (%)", "高 (%)"][i],
                rect[i] * 100.,
                0.,
                100.,
                1.,
                2,
            )
        });
        self.region_spins.replace(Some(fields.clone()));
        fields
    }

    fn add_sticker(&mut self) {
        if let Some(path) = self.pick("选择 PNG 或 JPEG 图片", None) {
            let index = self.project.stickers.len();
            let start = self.position.min((self.project.duration() - 0.01).max(0.));
            let end = (start + 3.).min(self.project.duration());
            self.edit(start, |p| p.add_sticker(&path, start, end));
            if self.project.stickers.len() > index {
                self.tab(Tab::Sticker, Some(index));
            }
        }
    }

    fn screen_position(&self, px: f64, py: f64) -> (f64, f64) {
        if matches!(self.active, Tab::Sticker | Tab::Video) {
            return (px, py);
        }
        let (canvas, screen) = self.content();
        crate::scene::unproject(&self.project, self.position, canvas, screen, px, py)
    }

    fn drag_bounds(&self) -> Rect {
        if matches!(self.active, Tab::Sticker | Tab::Video) {
            self.content().0
        } else {
            self.content().1
        }
    }

    fn start_region(&mut self, px: f64, py: f64) {
        self.pause();
        self.sticker_offset = None;
        let (x, y, w, h) = self.drag_bounds();
        if matches!(self.active, Tab::Sticker | Tab::Video) {
            let u = (px - x) / w;
            let v = (py - y) / h;
            let hit = |start: f64, end: f64, rect: Rect| {
                start <= self.position
                    && self.position < end
                    && u >= rect.0
                    && u <= rect.0 + rect.2
                    && v >= rect.1
                    && v <= rect.1 + rect.3
            };
            macro_rules! pick {
                ($items:expr) => {{
                    let items = &$items;
                    self.selected
                        .into_iter()
                        .chain((0..items.len()).rev())
                        .find_map(|i| {
                            let layer = items.get(i)?;
                            let rect = (layer.x, layer.y, layer.width, layer.height);
                            hit(layer.start, layer.end, rect).then_some((i, rect))
                        })
                }};
            }
            let selected = if self.active == Tab::Video {
                pick!(self.project.video_clips)
            } else {
                pick!(self.project.stickers)
            };
            if let Some((i, (sx, sy, width, height))) = selected {
                self.sticker_offset = Some((u - sx, v - sy, width, height));
                if self.selected != Some(i) {
                    self.tab(self.active, Some(i));
                }
            } else if self.selected.is_none() {
                self.note("请先选择左侧叠加素材。");
                return;
            }
        }
        self.region_drag = Some((px, py, px, py));
    }

    fn drag_region(&mut self, px: f64, py: f64) {
        let Some((a, b, _, _)) = self.region_drag else {
            return;
        };
        let (x, y, w, h) = self.drag_bounds();
        self.region_drag = Some(if let Some((dx, dy, width, height)) = self.sticker_offset {
            let left = x + ((px - x) / w - dx).clamp(0., (1. - width).max(0.)) * w;
            let top = y + ((py - y) / h - dy).clamp(0., (1. - height).max(0.)) * h;
            (left, top, left + width * w, top + height * h)
        } else {
            (a, b, px.clamp(x, x + w), py.clamp(y, y + h))
        });
        self.viewer.queue_draw();
    }

    fn finish_region(&mut self, px: f64, py: f64) {
        self.drag_region(px, py);
        self.sticker_offset = None;
        let Some((a, b, c, d)) = self.region_drag.take() else {
            return;
        };
        let (x, y, w, h) = self.drag_bounds();
        let (left, top, sw, sh) = if matches!(self.active, Tab::Sticker | Tab::Video) {
            (0., 0., 1., 1.)
        } else {
            self.source_view()
        };
        if (a - c).abs() < 2. || (b - d).abs() < 2. {
            return;
        }
        let rect = [
            left + (a.min(c) - x) / w * sw,
            top + (b.min(d) - y) / h * sh,
            (a - c).abs() / w * sw,
            (b - d).abs() / h * sh,
        ];
        if let Some(index) = self.selected_motion() {
            self.move_motion(index, rect);
            return;
        }
        if self.active == Tab::Style {
            self.edit(self.position, |p| {
                p.scene.crop = rect;
                Ok(())
            });
            return;
        }
        if let Some(fields) = self.region_spins.borrow().as_ref() {
            for (spin, value) in fields.iter().zip(rect) {
                spin.set_value(value * 100.)
            }
        }
        self.note("已框选区域 · 点击右侧的应用按钮预览效果");
    }
}

enum Work {
    Append,
    Video(f64),
    Freeze(f64, f64),
    Render(ExportOptions),
    Recognize(String),
}

enum Update {
    Progress(f64),
    Finished(Result<Option<Box<Project>>>),
}
struct Job {
    panel: Option<Rc<export_views::Panel>>,
    dialog: gtk::Dialog,
    bar: gtk::ProgressBar,
    updates: mpsc::Receiver<Update>,
    cancelled: Arc<AtomicBool>,
    path: PathBuf,
    position: f64,
    pulse: bool,
    select_video: bool,
}

fn options(
    parent: &gtk::Window,
    previous: Option<&ExportOptions>,
    preferences: bool,
) -> Option<ExportOptions> {
    let dialog = gtk::Dialog::with_buttons(
        Some(if preferences {
            "导出偏好"
        } else {
            "导出成片"
        }),
        Some(parent),
        gtk::DialogFlags::MODAL,
        &[
            ("取消", Response::Cancel),
            (
                if preferences {
                    "保存"
                } else {
                    "选择保存位置…"
                },
                Response::Ok,
            ),
        ],
    );
    let area = dialog.content_area();
    area.set_spacing(12);
    area.set_margin(14);
    let choices = |name: &str, labels: &[&str]| {
        let list = gtk::ComboBoxText::new();
        for value in labels {
            list.append_text(value)
        }
        list.set_active(Some(0));
        field(&area, name, &list);
        list
    };
    let codec = choices("格式", &["H.264  ·  MP4", "HEVC  ·  MP4", "仅音频  ·  M4A"]);
    let height = choices("画面高度", &["原始画布", "720", "1080", "1440", "2160"]);
    let fps = choices("帧率", &["原始帧率", "24", "25", "30", "50", "60"]);
    let crf = spin(&area, "CRF · 越小越清晰", 19., 0., 51., 1., 0);
    let rows = [height.parent(), fps.parent(), crf.parent()];
    codec.connect_changed(move |c| {
        for widget in rows.iter().flatten() {
            widget.set_sensitive(c.active() != Some(2))
        }
    });
    if let Some(opts) = previous {
        codec.set_active(
            ["h264", "hevc", "aac"]
                .iter()
                .position(|v| *v == opts.codec)
                .map(|i| i as u32),
        );
        height.set_active(
            [0, 720, 1080, 1440, 2160]
                .iter()
                .position(|v| *v == opts.height)
                .map(|i| i as u32),
        );
        fps.set_active(
            [0, 24, 25, 30, 50, 60]
                .iter()
                .position(|v| *v == opts.fps)
                .map(|i| i as u32),
        );
        crf.set_value(opts.crf as f64);
    }
    dialog.show_all();
    let numeric =
        |list: &gtk::ComboBoxText| list.active_text().and_then(|s| s.parse().ok()).unwrap_or(0);
    let answer = (dialog.run() == Response::Ok).then(|| ExportOptions {
        codec: ["h264", "hevc", "aac"][codec.active().unwrap_or_default() as usize].to_owned(),
        height: numeric(&height),
        fps: numeric(&fps),
        crf: crf.value_as_int() as u32,
    });
    dialog.close();
    answer
}

impl Editor {
    fn pick(&mut self, title: &str, name: Option<&str>) -> Option<PathBuf> {
        self.pause();
        let mode = if name.is_some() {
            gtk::FileChooserAction::Save
        } else {
            gtk::FileChooserAction::Open
        };
        let dialog = gtk::FileChooserDialog::with_buttons(
            Some(title),
            self.window.upgrade().as_ref(),
            mode,
            &[
                ("取消", Response::Cancel),
                (if name.is_some() { "保存" } else { "打开" }, Response::Ok),
            ],
        );
        if let Some(name) = name {
            dialog.set_current_name(name);
            dialog.set_do_overwrite_confirmation(true);
        }
        let path = if dialog.run() == Response::Ok {
            dialog.filename()
        } else {
            None
        };
        dialog.close();
        path
    }

    fn save(&mut self) -> bool {
        match self.project.save() {
            Ok(()) => {
                self.saved = self.project.clone();
                self.scene_edit = None;
                self.title.set_text(&self.project.title);
                self.note(&format!("工程已保存 · {}", self.project.root.display()));
                true
            }
            Err(error) => {
                self.note(&error);
                false
            }
        }
    }

    fn load_srt(&mut self) {
        if let Some(path) = self.pick("导入 SRT · 替换已有字幕", None) {
            self.edit(self.position, |p| p.import_srt(&path));
        }
    }

    fn save_srt(&mut self) {
        if self.project.cues.is_empty() {
            self.note("当前时间线没有字幕。");
            return;
        }
        let name = format!("{}.srt", self.project.title);
        if let Some(path) = self.pick("导出 SRT", Some(&name)) {
            match fs::write(&path, self.project.srt()) {
                Ok(()) => self.note(&format!("已保存字幕 · {}", path.display())),
                Err(e) => self.note(&e.to_string()),
            }
        }
    }

    fn transcribe(&mut self) {
        self.pause();
        if glib::find_program_in_path("whisper-cli").is_none() {
            self.note("本地识别需安装 whisper.cpp 的 whisper-cli，并准备本地模型文件。");
            return;
        }
        let dialog = gtk::FileChooserDialog::with_buttons(
            Some("选择 whisper.cpp 本地模型文件"),
            self.window.upgrade().as_ref(),
            gtk::FileChooserAction::Open,
            &[("取消", Response::Cancel), ("开始识别", Response::Ok)],
        );
        let controls = gtk::Box::new(Horizontal, 10);
        let language = gtk::ComboBoxText::new();
        for (id, name) in [
            ("auto", "自动检测"),
            ("zh", "中文"),
            ("en", "英语"),
            ("ja", "日语"),
            ("ko", "韩语"),
            ("fr", "法语"),
            ("de", "德语"),
            ("es", "西班牙语"),
        ] {
            language.append(Some(id), name);
        }
        language.set_active(Some(0));
        controls.add(&label("语音语言"));
        controls.add(&language);
        controls.add(&label("识别成功后替换已有字幕，可撤销"));
        controls.show_all();
        dialog.set_extra_widget(&controls);
        let answer = (dialog.run() == Response::Ok)
            .then(|| dialog.filename())
            .flatten();
        dialog.close();
        if let Some(model) = answer {
            let language = language
                .active_id()
                .map(|id| id.to_string())
                .unwrap_or_else(|| "auto".into());
            self.start_job(
                model,
                Work::Recognize(language),
                self.project.as_ref().clone(),
            );
        }
    }

    fn render(&mut self) {
        self.render_video(false)
    }

    fn render_video(&mut self, single: bool) {
        export_views::Panel::present(self, single);
    }

    fn start_job(&mut self, path: PathBuf, work: Work, project: Project) {
        self.start_delivery(path, work, project, None);
    }

    fn start_delivery(
        &mut self,
        path: PathBuf,
        work: Work,
        mut project: Project,
        panel: Option<Rc<export_views::Panel>>,
    ) {
        if self.job.is_some() {
            return;
        }
        let bar = gtk::ProgressBar::new();
        let (dialog, cancel) = if let Some(sheet) = &panel {
            (sheet.dialog.clone(), sheet.cancellation())
        } else {
            let title = match work {
                Work::Render(_) => "正在导出",
                Work::Append => "正在添加视频",
                Work::Video(_) => "正在导入画中画",
                Work::Freeze(_, _) => "正在生成定格画面",
                Work::Recognize(_) => "正在本地识别语音",
            };
            let dialog = gtk::Dialog::with_buttons(
                Some(title),
                self.window.upgrade().as_ref(),
                gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
                &[],
            );
            bar.set_show_text(true);
            bar.set_margin(20);
            bar.set_text(Some(title));
            bar.set_size_request(320, -1);
            dialog.content_area().add(&bar);
            let cancel = Arc::new(AtomicBool::new(false));
            if !matches!(work, Work::Append | Work::Video(_) | Work::Freeze(..)) {
                dialog.add_button("取消", Response::Cancel);
                let (flag, progress) = (cancel.clone(), bar.clone());
                dialog.connect_response(move |d, _| {
                    flag.store(true, Ordering::Relaxed);
                    d.set_response_sensitive(Response::Cancel, false);
                    progress.set_text(Some("正在取消…"));
                });
            }
            dialog.set_deletable(false);
            dialog.show_all();
            (dialog, cancel)
        };
        let (send, updates) = mpsc::channel();
        self.job = Some(Job {
            panel,
            dialog,
            bar,
            updates,
            cancelled: cancel.clone(),
            path: path.clone(),
            position: if matches!(work, Work::Append) {
                self.project.duration() + 1e-8
            } else {
                self.position
            },
            pulse: !matches!(work, Work::Render(_)),
            select_video: matches!(work, Work::Video(_)),
        });
        thread::spawn(move || {
            let result = match work {
                Work::Render(options) => export(
                    &project,
                    &path,
                    &options,
                    |progress| {
                        let _ = send.send(Update::Progress(progress));
                    },
                    &cancel,
                )
                .map(|_| None),
                Work::Freeze(at, duration) => project
                    .freeze(at, duration)
                    .and_then(|_| project.validate())
                    .map(|_| Some(Box::new(project))),
                Work::Video(at) => project
                    .add_video_clip(&path, at)
                    .and_then(|_| project.validate())
                    .map(|_| Some(Box::new(project))),
                Work::Append => project
                    .append(&path)
                    .and_then(|_| project.validate())
                    .map(|_| Some(Box::new(project))),
                Work::Recognize(language) => {
                    crate::transcribe::recognize(&mut project, &path, &language, &cancel)
                        .and_then(|_| project.validate())
                        .map(|_| Some(Box::new(project)))
                }
            };
            let _ = send.send(Update::Finished(result));
        });
    }

    fn poll_job(&mut self) {
        let Some(job) = &self.job else { return };
        if job.pulse {
            job.bar.pulse();
        }
        let result = loop {
            match job.updates.try_recv() {
                Ok(Update::Progress(value)) => {
                    if !job.cancelled.load(Ordering::Relaxed) {
                        if let Some(panel) = &job.panel {
                            panel.progress(value);
                        } else {
                            job.bar.set_fraction(value);
                            job.bar.set_text(Some(&format!("{:.0}%", value * 100.)));
                        }
                    }
                }
                Ok(Update::Finished(result)) => break result,
                Err(mpsc::TryRecvError::Disconnected) => break Err("任务意外中止".into()),
                Err(mpsc::TryRecvError::Empty) => return,
            }
        };
        let job = self.job.take().unwrap();
        if let Some(panel) = &job.panel {
            panel.finish(result.as_ref().err().map(String::as_str));
        } else {
            job.dialog.close();
        }
        match result {
            Ok(Some(project)) => {
                let count = self.project.video_clips.len();
                self.commit(*project, job.position);
                if job.select_video && self.project.video_clips.len() > count {
                    let i = self.project.video_clips.len() - 1;
                    self.seek(self.project.video_clips[i].start, false);
                    self.tab(Tab::Video, Some(i));
                }
            }
            Ok(None) => self.note(&format!("导出完成 · {}", job.path.display())),
            Err(error) => self.note(&error),
        }
    }

    fn close_requested(&mut self) -> Propagation {
        if self.job.is_some() {
            return Propagation::Stop;
        }
        if !self.dirty() {
            return Propagation::Proceed;
        }
        self.pause();
        let dialog = gtk::Dialog::with_buttons(
            Some("保存对工程的修改？"),
            self.window.upgrade().as_ref(),
            gtk::DialogFlags::MODAL,
            &[
                ("放弃修改", Response::No),
                ("返回", Response::Cancel),
                ("保存", Response::Yes),
            ],
        );
        dialog.set_default_response(Response::Yes);
        let result = dialog.run();
        dialog.close();
        if result == Response::No || (result == Response::Yes && self.save()) {
            Propagation::Proceed
        } else {
            Propagation::Stop
        }
    }
}

fn scroll(pane: &gtk::ScrolledWindow, content: &gtk::Box, width: i32) {
    pane.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    pane.set_size_request(width, 220);
    content.set_margin(10);
    pane.add(content);
}

const CSS: &str = concat!(
    include_str!("../DesignSystem/EditorTheme.css"),
    "\n",
    include_str!("../Export/EditorExportViews.css"),
    "\n",
    include_str!("Inspector/SubtitleInspector.css"),
    "\n",
    include_str!("Library/EditorLibraryPanel.css"),
    "\n",
    include_str!("Inspector/EditorAnimationInspector.css"),
    "\n",
    include_str!("Timeline/TimelineMenu.css")
);

/// The editor and MCP share a directory lock. Reload after acquiring it to
/// avoid overwriting a revision committed between the file picker and here.
pub fn try_open(project: Project) -> Result<gtk::Window> {
    try_open_at(project, 0.)
}

/// Resume the review card's time after the editor obtains its project lock.
pub fn try_open_at(project: Project, position: f64) -> Result<gtk::Window> {
    let lock = fs::File::open(&project.root).map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|e| format!("无法独占工程，请先关闭其他剪辑台或 MCP 会话 · {e}"))?;
    let project = Project::load(&project.root)?;
    let (window, state) = build(project);
    if position.is_finite() && position > 0. {
        state.borrow_mut().seek(position, false);
    }
    state.borrow().enable_mcp(&window);
    let lock = RefCell::new(Some(lock));
    window.connect_destroy(move |_| {
        lock.take();
    });
    Ok(window)
}

fn build(project: Project) -> (gtk::Window, Rc<RefCell<Editor>>) {
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_widget_name("dogsc-editor");
    window.set_title("DogSC · 剪辑台");
    window.set_default_size(1170, 725);
    let css = gtk::CssProvider::new();
    if let Some(screen) = gdk::Screen::default() {
        if css.load_from_data(CSS.as_bytes()).is_ok() {
            gtk::StyleContext::add_provider_for_screen(
                &screen,
                &css,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    }
    let project = Rc::new(project);
    let editor = Rc::new_cyclic(|weak| {
        RefCell::new(Editor {
            window: window.downgrade(),
            handle: weak.clone(),
            project: project.clone(),
            saved: project.clone(),
            back: VecDeque::new(),
            forward: Vec::new(),
            shelf: Default::default(),
            clipboard: None,
            subtitle_panel: RefCell::new(None),
            mixer: audio::Mixer::default(),
            playback_rate: 1.,
            monitor: 1.,
            looping: false,
            guides: false,
            camera_drag: None,
            scene_edit: None,
            backdrop: None,
            view: timeline::View::default(),
            timeline_drag: None,
            timeline_tool: 0,
            timeline_pan: None,
            snap: false,
            fast_preview: false,
            export_preferences: None,
            locked_tracks: Vec::new(),
            hidden_tracks: Vec::new(),
            timeline_zoom: gtk::Scale::with_range(Horizontal, 0., 7., 0.05),
            timeline_scroll: gtk::Adjustment::new(0., 0., 1., 0.01, 0.1, 1.),
            tracks: gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE),
            muted: 1.,
            rail_panel: gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE),
            right_panel: gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE),
            preview: Preview::default(),
            video_layers: Default::default(),
            position: 0.,
            skim_time: None,
            active: Tab::Clip,
            rail: RefCell::new(Vec::new()),
            region_drag: None,
            sticker_offset: None,
            region_spins: RefCell::new(None),
            sticker_cache: HashMap::new(),
            selected: None,
            panel: gtk::Box::new(Vertical, 6),
            inspector: gtk::Box::new(Vertical, 6),
            viewer: gtk::DrawingArea::new(),
            timeline: gtk::DrawingArea::new(),
            overview: gtk::DrawingArea::new(),
            show_thumbnails: true,
            clock: label(""),
            status: label(""),
            play: button(weak, "", Editor::toggle),
            title: label(""),
            seekbar: gtk::Scale::with_range(Horizontal, 0., 1., 0.001),
            thumbnails: thumbnails::Thumbnails::new(),
            job: None,
        })
    });
    let e = editor.borrow();
    let h = &e.handle;
    e.build_header(&window);
    let split = gtk::Paned::new(Vertical);
    window.add(&split);
    let main = gtk::Box::new(Horizontal, 0);
    let root = gtk::Box::new(Vertical, 0);
    split.pack1(&main, true, false);
    split.pack2(&root, false, false);
    split.set_position(483);
    e.build_rail(&main);
    scroll(&e.rail_panel, &e.panel, 220);
    main.add(&e.rail_panel);
    let stage = gtk::Box::new(Vertical, 3);
    stage.set_widget_name("stage");
    main.pack_start(&stage, true, true, 0);
    e.viewer.set_size_request(260, 180);
    let viewport = gtk::Overlay::new();
    viewport.add(&e.viewer);
    e.motion_toolbar(&viewport);
    stage.pack_start(&viewport, true, true, 0);
    e.seekbar.set_draw_value(false);
    stage.add(&e.seekbar);
    e.build_transport(&stage);
    scroll(&e.right_panel, &e.inspector, 240);
    main.add(&e.right_panel);
    e.build_tools(&root);
    e.build_timeline(&root);
    let weak = h.clone();
    e.viewer.connect_draw(move |_, cr| {
        apply(&weak, |e| e.draw_video(cr));
        Propagation::Stop
    });
    e.viewer.add_events(
        gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK
            | gdk::EventMask::BUTTON1_MOTION_MASK,
    );
    let weak = h.clone();
    e.viewer.connect_button_press_event(move |_, ev| {
        apply(&weak, |e| {
            let (raw_x, raw_y) = ev.position();
            let (px, py) = e.screen_position(raw_x, raw_y);
            let (x, y, w, h) = e.drag_bounds();
            if e.active == Tab::Motion {
                if let Some(index) = e.selected {
                    let (cx, cy, cw, ch) = e.content().0;
                    let point = (
                        ((raw_x - cx) / cw).clamp(0., 1.),
                        ((raw_y - cy) / ch).clamp(0., 1.),
                    );
                    e.scene_change("运镜中心", |p| {
                        p.screen_motions[index].x = point.0;
                        p.screen_motions[index].y = point.1;
                    });
                    e.refresh();
                }
                return;
            }
            if e.active == Tab::Style {
                if ev.state().contains(gdk::ModifierType::SHIFT_MASK) {
                    if px >= x && py >= y && px <= x + w && py <= y + h {
                        e.start_region(px, py);
                    }
                } else {
                    e.start_camera_drag(raw_x, raw_y);
                }
                return;
            }
            if px >= x && py >= y && px <= x + w && py <= y + h {
                if matches!(e.active, Tab::Mask | Tab::Sticker | Tab::Video) {
                    e.start_region(px, py);
                    return;
                }
                let (left, top, sw, sh) = e.source_view();
                e.focus_zoom((left + (px - x) / w * sw, top + (py - y) / h * sh));
            }
        });
        Propagation::Stop
    });
    let weak = h.clone();
    e.viewer.connect_motion_notify_event(move |_, ev| {
        apply(&weak, |e| {
            let (px, py) = ev.position();
            if let Some(drag) = &mut e.camera_drag {
                drag.update(px, py);
                e.viewer.queue_draw();
            } else {
                let (px, py) = e.screen_position(px, py);
                e.drag_region(px, py);
            }
        });
        Propagation::Stop
    });
    let weak = h.clone();
    e.viewer.connect_button_release_event(move |_, ev| {
        let (px, py) = ev.position();
        apply(&weak, |e| {
            if e.camera_drag.is_some() {
                e.finish_camera_drag(px, py);
            } else {
                let (px, py) = e.screen_position(px, py);
                e.finish_region(px, py);
            }
        });
        Propagation::Stop
    });
    let weak = h.clone();
    e.seekbar.connect_change_value(move |_, _, value| {
        apply(&weak, |e| e.seek(value * e.project.duration(), false));
        Propagation::Stop
    });
    let weak = h.clone();
    window.connect_key_press_event(move |w, key| {
        if w.focused_widget()
            .is_some_and(|v| v.is::<gtk::Entry>() || v.is::<gtk::TextView>())
        {
            return Propagation::Proceed;
        }
        let mut result = Propagation::Proceed;
        apply(&weak, |e| result = e.key(key));
        result
    });
    let weak = h.clone();
    window.connect_delete_event(move |_, _| {
        let mut result = Propagation::Stop;
        apply(&weak, |e| result = e.close_requested());
        result
    });
    let weak = h.clone();
    let timer = glib::timeout_add_local(Duration::from_millis(24), move || {
        apply(&weak, Editor::tick);
        ControlFlow::Continue
    });

    e.refresh();
    drop(e);
    if let Err(error) = gst::init() {
        editor.borrow().note(&error.to_string());
    } else {
        editor.borrow_mut().seek(0., false)
    }
    let timer = RefCell::new(Some(timer));
    let state = editor.clone();
    window.connect_destroy(move |_| {
        if let Some(timer) = timer.take() {
            timer.remove()
        }
        let mut e = editor.borrow_mut();
        e.preview = Preview::default();
        e.video_layers = Default::default();
        e.mixer.clear();
        if let Some(job) = e.job.take() {
            job.cancelled.store(true, Ordering::Relaxed)
        }
        if let Some(screen) = gdk::Screen::default() {
            gtk::StyleContext::remove_provider_for_screen(&screen, &css)
        }
    });
    (window, state)
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/EditorWorkspaceTests.rs"]
pub(crate) mod tests;
