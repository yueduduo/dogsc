//! Playback and microphone input use the same GStreamer and FFmpeg engines
//! as export. All dialogs and pointer interaction remain in GPUI.
use super::*;
use crate::editor::{
    audio::Recording,
    playback::{Preview, Role},
    timeline::prerender::{self, Render},
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};

pub(super) struct ClipPreview {
    cancel: Arc<AtomicBool>,
    recv: mpsc::Receiver<Render>,
    player: Preview,
    result: Option<(tempfile::TempDir, Box<Project>)>,
    message: String,
    last_frame: Option<Instant>,
}

impl Drop for ClipPreview {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl ClipPreview {
    pub(super) fn new(project: Project) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = cancel.clone();
        let (send, recv) = mpsc::channel();
        std::thread::spawn(move || {
            let output = prerender::render(&project, &send, &worker);
            let _ = send.send(Render::Ready(output));
        });
        Self {
            cancel,
            recv,
            player: Preview::default(),
            result: None,
            message: "正在预渲染…".into(),
            last_frame: None,
        }
    }

    fn poll(&mut self, volume: f64) -> EditResult<Option<Arc<RenderImage>>> {
        while let Ok(rendered) = self.recv.try_recv() {
            match rendered {
                Render::Fraction(f) => self.message = format!("正在预渲染 · {:.0}%", f * 100.),
                Render::Ready(media) => {
                    let (dir, project) = media?;
                    self.player.seek(&project, 0., true, 1., volume)?;
                    self.result = Some((dir, project));
                    self.message = "片段预览 · 循环播放".into();
                }
            }
        }
        let Some((_, project)) = &self.result else {
            return Ok(None);
        };
        if self.player.poll()?.1 {
            self.player.seek(project, 0., true, 1., volume)?;
        }
        if self
            .last_frame
            .is_some_and(|at| at.elapsed() < Duration::from_millis(30))
        {
            return Ok(None);
        }
        let Some(frame) = self.player.frame(Role::Main) else {
            return Ok(None);
        };
        self.last_frame = Some(Instant::now());
        let w = frame.width() as usize;
        let h = frame.height() as usize;
        let stride = frame.stride() as usize;
        let mut bytes = Vec::with_capacity(w * h * 4);
        frame
            .with_data(|data| {
                for row in data.chunks(stride).take(h) {
                    bytes.extend_from_slice(&row[..w * 4]);
                }
            })
            .map_err(|e| e.to_string())?;
        for alpha in bytes.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        let rgba = ::image::RgbaImage::from_raw(w as u32, h as u32, bytes).ok_or("预览尺寸无效")?;
        Ok(Some(Arc::new(RenderImage::new(vec![::image::Frame::new(
            rgba,
        )]))))
    }
}

impl Workspace {
    pub(in crate::workspace) fn recording_voice(&self) -> bool {
        self.timeline.voice.is_some()
    }

    pub(super) fn timeline_voice(&mut self) {
        if let Some((start, mut input)) = self.timeline.voice.take() {
            if self.playing {
                self.toggle_play();
            }
            if let Err(e) = input.finish() {
                self.status = e;
                return;
            }
            let index = self.project.audio_clips.len();
            if self.edit(|p| p.add_audio(&input.path, start, "voiceover")) {
                self.seek(start);
                self.tab(Tab::Sound, Some(index));
            }
            return;
        }
        let Some(mic) = crate::capture::audio_sources().0.into_iter().next() else {
            self.status = "未检测到麦克风。".into();
            return;
        };
        self.stop_audio_preview();
        match Recording::new(&mic) {
            Err(e) => self.status = e,
            Ok(input) => {
                self.timeline.voice = Some((self.position, input));
                if !self.playing {
                    self.toggle_play();
                }
            }
        }
    }

    pub(super) fn timeline_preview(&mut self, index: usize) {
        if self.playing {
            self.toggle_play();
        }
        self.timeline.preview = Some(ClipPreview::new(main::selection(&self.project, index)));
    }

    pub(super) fn poll_timeline_media(&mut self, window: &mut Window) {
        if let Some((start, ref mut input)) = self.timeline.voice {
            match input.poll() {
                Err(error) => {
                    self.timeline.voice = None;
                    self.status = error;
                }
                Ok(()) if input.elapsed + start >= self.project.duration() => self.timeline_voice(),
                Ok(()) => {
                    self.status = format!(
                        "● 正在录制旁白 {} · 再点麦克风完成 · Esc 取消",
                        clock(input.elapsed)
                    )
                }
            }
        }
        if let Some(media) = &mut self.timeline.preview {
            match media.poll(self.volume as f64) {
                Ok(Some(image)) => {
                    if let Some(old) = self.timeline.preview_image.replace(image) {
                        release_image(window, old);
                    }
                }
                Err(error) => {
                    self.status = error;
                    self.timeline.preview = None;
                }
                _ => {}
            }
        } else if let Some(old) = self.timeline.preview_image.take() {
            release_image(window, old);
        }
    }

    pub(super) fn preview_popup(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let Some(media) = self.timeline.preview.as_ref() else {
            return Empty.into_any_element();
        };
        let p = palette(self.dark);
        if media.result.is_some() {
            window.request_animation_frame();
        }
        let screen = window.viewport_size();
        let mut scene = div()
            .w(screen.width)
            .h(screen.height)
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .bg(rgba(0x00000066));
        let mut frame = div()
            .w(ui(640.))
            .h(ui(360.))
            .flex_none()
            .overflow_hidden()
            .bg(rgb(0x171717));
        if let Some(picture) = &self.timeline.preview_image {
            let picture = picture.clone();
            frame = frame.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let size = ObjectFit::Contain.get_bounds(bounds, picture.size(0));
                        let _ = window.paint_image(size, Default::default(), picture, 0, false);
                    },
                )
                .size_full(),
            );
        }
        let close = div()
            .id("close-rendered-clip")
            .bg(rgb(p.wash))
            .text_color(rgb(p.blue))
            .rounded(ui(6.))
            .px(ui(16.))
            .py(ui(3.))
            .cursor_pointer()
            .child("关闭")
            .on_click(cx.listener(|e, _, _, cx| {
                e.timeline.preview = None;
                cx.notify();
            }));
        scene = scene.child(
            div()
                .bg(rgb(p.panel))
                .rounded(ui(12.))
                .p(ui(12.))
                .flex()
                .flex_col()
                .gap(ui(10.))
                .child(frame)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(media.message.clone())
                        .child(close),
                ),
        );
        deferred(
            anchored()
                .position(point(px(0.), px(0.)))
                .snap_to_window()
                .child(scene),
        )
        .with_priority(2)
        .into_any_element()
    }
}
