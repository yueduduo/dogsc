//! Reuse the editor's GStreamer decoders. Only the scaled preview frame
//! reaches the GPUI atlas. Offline exports continue to use original pixels.
use super::*;
use crate::editor::playback::{Preview, Role};
#[path = "RecordedPackage.rs"]
mod package;

pub(super) struct Take {
    pub project: Project,
    pub position: f64,
    pub active: bool,
    pub image: Option<Arc<RenderImage>>,
    original: Option<std::fs::File>,
    preview: Preview,
    pending_error: Option<String>,
}
impl Take {
    pub fn new(project: Project) -> Self {
        let original = std::fs::File::open(&project.root).ok();
        let mut take = Self {
            project,
            original,
            position: 0.,
            active: false,
            image: None,
            preview: Preview::default(),
            pending_error: None,
        };
        take.go(0., false);
        take
    }
    pub fn unload(mut self, w: &mut Window) {
        if let Some(old) = self.image.take() {
            crate::workspace::release_image(w, old);
        }
    }
    pub fn playing(&self) -> bool {
        self.preview.playing
    }
    pub fn toggle(&mut self) {
        self.active = true;
        self.go(
            if self.position >= self.project.duration() - 0.001 {
                0.
            } else {
                self.position
            },
            !self.playing(),
        );
    }
    pub fn pause(&mut self) {
        if self.playing() {
            self.go(self.position, false)
        }
    }
    pub fn trash(&mut self) -> Result<()> {
        package::discard(&self.project.root, self.original.as_ref())
    }
    pub fn go(&mut self, time: f64, playing: bool) {
        self.position = time.clamp(0., self.project.duration());
        if let Err(e) = self
            .preview
            .seek(&self.project, self.position, playing, 1., 1.)
        {
            self.pending_error = Some(e);
            self.preview = Preview::default();
        }
    }
    pub fn tick(&mut self, w: &mut Window) -> Result<bool> {
        if !self.poll()? {
            return Ok(false);
        }
        if let Some(frame) = self.frame() {
            if let Some(old) = self.image.replace(frame) {
                crate::workspace::release_image(w, old);
            }
        }
        Ok(true)
    }
    fn poll(&mut self) -> Result<bool> {
        if let Some(e) = self.pending_error.take() {
            return Err(e);
        }
        let (updated, end) = self.preview.poll()?;
        if !updated && !self.playing() {
            return Ok(false);
        }
        let (i, _) = self.project.locate(self.position);
        let seg = &self.project.segments[i];
        let start = self.project.segments[..i]
            .iter()
            .map(|s| s.length())
            .sum::<f64>();
        let stamp = self.preview.position();
        if end || stamp.is_some_and(|v| v >= seg.start + seg.duration - 1e-9) {
            let more = i + 1 < self.project.segments.len();
            self.go(
                if more {
                    start + seg.length() + 1e-8
                } else {
                    self.project.duration()
                },
                more,
            );
            return Ok(true);
        }
        if let Some(t) = stamp {
            self.position = start + ((t - seg.start) / seg.speed).clamp(0., seg.length());
        }
        Ok(true)
    }
    fn frame(&self) -> Option<Arc<RenderImage>> {
        let main = self.preview.frame(Role::Main)?;
        let (i, t) = self.project.locate(self.position);
        let source = &self.project.sources[self.project.segments[i].source];
        let (iw, ih) = (f64::from(main.width()), f64::from(main.height()));
        let scale = (676. / iw).min(380. / ih);
        let (w, h) = (
            (iw * scale).round().max(1.) as i32,
            (ih * scale).round().max(1.) as i32,
        );
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
        let cr = cairo::Context::new(&surface).ok()?;
        cr.save().ok()?;
        cr.scale(w as f64 / iw, h as f64 / ih);
        cr.set_source_surface(&main, 0., 0.).ok()?;
        cr.paint().ok()?;
        cr.restore().ok()?;
        let rect = (0., 0., w as f64, h as f64);
        crate::cursor::paint(
            &cr,
            source,
            t,
            &self.project.cursor,
            &self.project.motion,
            rect,
        );
        if let Some(cam) = self.preview.frame(Role::Camera) {
            let dest = crate::scene::camera_rect(
                &self.project,
                rect,
                cam.width() as f64,
                cam.height() as f64,
            );
            crate::scene::paint_camera(&cr, &self.project, rect, dest, &cam);
        }
        drop(cr);
        let data = surface.data().ok()?.to_vec();
        let pixels = image::RgbaImage::from_raw(w as u32, h as u32, data)?;
        Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/CaptureGpuiTakeTests.rs"]
mod tests;
