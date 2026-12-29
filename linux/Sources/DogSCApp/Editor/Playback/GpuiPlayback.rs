//! GStreamer owns the playback clock. Only upload a new texture for a changed
//! video frame or canvas. Retire replaced atlas entries after presentation.
use super::*;
use crate::{
    editor::{
        self,
        audio::Mixer,
        playback::{Preview, Role},
        video::Layers,
    },
    scene,
};
use gdk_pixbuf::Pixbuf;
use std::{collections::HashMap, rc::Rc};

#[path = "../Library/InteractionSoundAudition.rs"]
mod audition;
#[path = "../Canvas/EditorCanvasKeyboardHint.rs"]
mod keyboard_hint;

#[derive(Default)]
pub(super) struct Player {
    hint: Option<keyboard_hint::Target>,
    hint_language: Option<String>,
    playback: Preview,
    audio: Mixer,
    sample: Option<audition::Request>,
    layers: Layers,
    cache: HashMap<PathBuf, Option<Pixbuf>>,
    project: Option<(String, Rc<Project>)>,
    rendered: Option<(u64, bool, bool, u32)>,
    skim: Option<f64>,
    rate: f64,
    volume: f32,
}
impl Workspace {
    pub(super) fn stop_audio_preview(&mut self) {
        self.player.sample = None;
        self.player.audio.stop_audition();
    }

    pub(super) fn seek(&mut self, at: f64) {
        self.timeline.skim = None;
        self.player.skim = None;
        self.position = at.clamp(0., self.project.duration());
        self.player.rate = self.controls.rate;
        self.player.volume = self.volume;
        if let Err(e) = self.player.playback.seek(
            &self.project,
            self.position,
            self.playing,
            self.controls.rate,
            self.volume.into(),
        ) {
            self.status = e;
            self.playing = false;
        }
        self.player.rendered = None;
    }
    pub(super) fn toggle_play(&mut self) {
        self.stop_audio_preview();
        self.playing = !self.playing;
        let mut at = self.position;
        if self.playing {
            let (a, b) = self
                .timeline
                .marker_loop(&self.project)
                .filter(|_| self.controls.looping)
                .unwrap_or((0., self.project.duration()));
            if at < a || at >= b {
                at = a;
            }
        }
        self.seek(at);
    }
    pub(super) fn poll_player(&mut self, window: &mut Window) -> bool {
        let sample_changed = self.poll_typing_preview(window.is_window_active());
        if self.controls.rate != self.player.rate {
            self.seek(self.position);
        }
        let index = self.index();
        if self.player.playback.update_loudness(&self.project, index)
            || self.volume != self.player.volume
        {
            self.player
                .playback
                .volume(&self.project, index, self.volume.into());
            self.player.volume = self.volume;
        }
        // Hover previews must not move the edit point or change what a
        // shortcut edits. Seek back when leaving the timeline.
        let skim = self
            .timeline
            .skim
            .filter(|_| !self.playing && !self.settings && !self.export.visible);
        if self.player.skim != skim {
            self.player.skim = skim;
            if let Err(e) = self.player.playback.seek(
                &self.project,
                skim.unwrap_or(self.position),
                false,
                self.controls.rate,
                self.volume.into(),
            ) {
                self.status = e;
            }
        }
        let (mut changed, end) = match self.player.playback.poll() {
            Ok(r) => r,
            Err(e) => {
                self.player.playback = Preview::default();
                self.playing = false;
                self.status = e;
                return true;
            }
        };
        let at = self.player.playback.position();
        if self.playing && (at.is_some() || end) {
            let i = self.index();
            let clip = &self.project.segments[i];
            let start = self.project.segments[..i]
                .iter()
                .map(crate::project::Segment::length)
                .sum::<f64>();
            let boundary = end || at.is_some_and(|t| t >= clip.start + clip.duration - 1e-9);
            let next = if boundary {
                start + clip.length()
            } else {
                start
                    + ((at.unwrap_or(clip.start) - clip.start) / clip.speed)
                        .clamp(0., clip.length())
            };
            if let Some((a, _)) = self
                .timeline
                .marker_loop(&self.project)
                .filter(|&(_, b)| self.controls.looping && next >= b - 1e-9)
            {
                self.seek(a);
            } else if boundary {
                if i + 1 < self.project.segments.len() {
                    self.seek(start + clip.length() + 1e-8)
                } else if self.controls.looping {
                    self.seek(0.)
                } else {
                    self.playing = false;
                    self.seek(self.project.duration())
                }
            } else {
                self.position = next;
            }
        }
        let view_time = skim.unwrap_or(self.position);
        let (target_width, target_height) = self.preview_bounds(window);
        let requested = target_width.max(target_height) * self.layout.zoom * window.scale_factor();
        // Round the backing store upwards to avoid rebuilding a 4K texture
        // on every single pixel of a splitter drag.
        let budget = if self.controls.fast {
            720
        } else {
            ((requested / 128.).ceil() as u32 * 128).clamp(1024, 4096)
        };
        let player = &mut self.player;
        if player
            .project
            .as_ref()
            .is_none_or(|(revision, _)| revision != &self.revision)
        {
            player.cache.clear();
            player.project = Some((self.revision.clone(), Rc::new(self.project.clone())));
            player.rendered = None;
        }
        let live = self.playing && at.is_some();
        if let Some((_, p)) = &player.project {
            if let Err(e) = player.audio.sync(
                p,
                self.position,
                live,
                self.controls.rate,
                self.volume.into(),
            ) {
                self.status = e;
            }
        }
        match player
            .layers
            .sync(&self.project, view_time, live, self.controls.rate)
        {
            Ok(b) => changed |= b,
            Err(e) => self.status = e,
        }
        let guides = self.controls.guides && !self.mode.focused;
        let key = (view_time.to_bits(), guides, self.controls.fast, budget);
        // A language change is a preference, not a project edit. Repaint
        // a paused typing badge even when its time and revision are fixed.
        let hint_language = self
            .project
            .show_keyboard
            .then(|| crate::export::keyboard::title(crate::keyboard::Activity::Typing));
        if !changed && player.rendered == Some(key) && player.hint_language == hint_language {
            return sample_changed;
        }
        player.hint_language = hint_language;
        player.rendered = Some(key);
        let frame = if self.crop.is_some() {
            player.raw_frame()
        } else {
            player.compose(&self.project, view_time, self.controls.fast, guides, budget)
        };
        if let Some(frame) = frame {
            if let Some(last) = self.frame.replace(frame) {
                release_image(window, last);
            }
            true
        } else {
            changed
        }
    }
    pub(super) fn preview_bounds(&self, window: &Window) -> (f32, f32) {
        let s = self.monitor_size(window);
        let (w, h) = (f32::from(s.width), f32::from(s.height));
        if let Some(d) = &self.crop {
            let [mut cw, mut ch] = d.pixels.map(|v| v as f32);
            if d.preview {
                let rect = d.aligned();
                cw *= rect[2] as f32;
                ch *= rect[3] as f32;
            }
            let fit = ((w - 22.).max(1.) / cw).min((h - 22.).max(1.) / ch);
            return (cw * fit, ch * fit);
        }
        let (cw, ch) = scene::canvas_size(&self.project);
        let (x, y) = if self.mode.focused {
            (24., 8.)
        } else {
            (32., 27.)
        };
        let scale = ((w - x).max(1.) / cw as f32).min((h - y).max(1.) / ch as f32);
        (cw as f32 * scale, ch as f32 * scale)
    }
    pub(super) fn monitor(&mut self, win: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.crop.is_some() {
            return self.crop_monitor(win, cx);
        }
        let c = palette(self.dark || self.mode.focused);
        let (width, height) = self.preview_bounds(win);
        let mut picture = div()
            .relative()
            .w(ui(width))
            .h(ui(height))
            .rounded(ui(8.))
            .bg(rgb(c.well))
            .overflow_hidden();
        if let Some(frame) = &self.frame {
            picture = picture.child(
                img(frame.clone())
                    .size_full()
                    .rounded(ui(8.))
                    .object_fit(ObjectFit::Contain),
            );
        }
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .pt(ui(5.))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(c.bg))
            .child(picture.when(!self.mode.focused, |b| {
                b.child(self.motion_overlay(cx))
                    .child(self.keyboard_hint_overlay(cx))
            }))
            .into_any_element()
    }
}

impl Player {
    fn bitmap(&mut self, path: &Path) -> Option<&Pixbuf> {
        self.cache
            .entry(path.to_owned())
            .or_insert_with(|| Pixbuf::from_file_at_scale(path, 1920, 1080, true).ok())
            .as_ref()
    }
    fn raw_frame(&self) -> Option<Arc<RenderImage>> {
        let source = self.playback.frame(Role::Main)?;
        // Use the native pixels up to 4K, independently of playback quality.
        let scale = (4096. / f64::from(source.width().max(source.height()))).min(1.);
        let w = (source.width() as f64 * scale).round().max(1.) as i32;
        let h = (source.height() as f64 * scale).round().max(1.) as i32;
        let surface = cairo::ImageSurface::create(cairo::Format::Rgb24, w, h).ok()?;
        let cr = cairo::Context::new(&surface).ok()?;
        editor::blit_quality(&cr, &source, (0., 0., w.into(), h.into()), false);
        drop(cr);
        Self::texture(surface)
    }
    fn compose(
        &mut self,
        p: &Project,
        t: f64,
        fast: bool,
        guides: bool,
        budget: u32,
    ) -> Option<Arc<RenderImage>> {
        let source = self.playback.frame(Role::Main)?;
        let (idx, stamp) = p.locate(t);
        let styled = p.inserted_style(&p.segments[idx]);
        let p = styled.as_ref();
        let src = &p.sources[p.segments[idx].source];
        let (cw, ch) = scene::canvas_size(p);
        let factor = f64::from(budget) / cw.max(ch);
        let w = (cw * factor).round().max(1.) as i32;
        let h = (ch * factor).round().max(1.) as i32;
        let surface = cairo::ImageSurface::create(cairo::Format::Rgb24, w, h).ok()?;
        let cr = cairo::Context::new(&surface).ok()?;
        let framing = p.segment_scene(&p.segments[idx]);
        let (canvas, screen) = scene::geometry_with_scene(p, src, &framing, w.into(), h.into());
        let (x, y, width, height) = screen;
        let (left, top, sw, sh) = scene::source_view(p, src, t);
        let rect = (
            x - left * width / sw,
            y - top * height / sh,
            width / sw,
            height / sh,
        );
        let bg = p
            .scene
            .background_image
            .as_ref()
            .and_then(|file| self.bitmap(&p.root.join(file)));
        editor::composite_masks(&source, &p.masks, t);
        scene::paint_screen(&cr, p, canvas, screen, bg, t, |context| {
            editor::blit_quality(context, &source, rect, fast);
            crate::cursor::paint(context, src, stamp, &p.cursor, &p.motion, rect);
        });
        if let Some(cam) = self.playback.frame(Role::Camera) {
            let rect = scene::camera_rect(p, canvas, cam.width().into(), cam.height().into());
            scene::paint_camera(&cr, p, canvas, rect, &cam);
        }
        self.layers.paint(&cr, p, t, canvas);
        for sticker in p.stickers.iter().filter(|s| s.start <= t && t < s.end) {
            if let Some(image) = self.bitmap(&sticker.image) {
                editor::paint_sticker(&cr, image, &crate::title::pose(sticker, t), canvas);
            }
        }
        self.hint = crate::export::keyboard::preview(&cr, p, t, canvas)
            .map(|(rect, activity)| keyboard_hint::Target::new(rect, activity, t, w, h));
        for cue in p.cues.iter().filter(|c| c.start <= t && t < c.end) {
            crate::export::subtitle::paint(
                &cr,
                &p.subtitle,
                &cue.text,
                canvas,
                t - cue.start,
                cue.end - cue.start,
            );
        }
        if guides {
            cr.set_source_rgba(1., 1., 1., 0.7);
            cr.set_line_width(2.);
            for f in [1. / 3., 2. / 3.] {
                let x = f * f64::from(w);
                let y = f * f64::from(h);
                cr.move_to(x, 0.);
                cr.line_to(x, h.into());
                cr.move_to(0., y);
                cr.line_to(w.into(), y);
            }
            let _ = cr.stroke();
        }
        drop(cr);
        Self::texture(surface)
    }
    fn texture(mut surface: cairo::ImageSurface) -> Option<Arc<RenderImage>> {
        let (w, h) = (surface.width(), surface.height());
        let mut bytes = surface.data().ok()?.to_vec();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        let frame = image::RgbaImage::from_raw(w as u32, h as u32, bytes)?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(frame)])))
    }
}
