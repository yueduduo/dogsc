//! Preview is only opened for a V4L2 input explicitly selected by the user.
//! Closing or accepting the panel releases the device before FFmpeg starts.
use super::*;
pub(crate) struct Studio {
    pub device: String,
    pub standalone: bool,
    pub mirror: bool,
    pub beauty: studio::Beauty,
    pub image: Option<Arc<RenderImage>>,
    frames: studio::CameraFrames,
}
impl Studio {
    pub fn new(device: String, standalone: bool) -> Result<Self> {
        let frames = studio::CameraFrames::open(&device)?;
        Ok(Self {
            device,
            standalone,
            mirror: studio::mirror_enabled(),
            beauty: studio::beauty(),
            frames,
            image: None,
        })
    }
    pub fn adjust(&mut self, i: usize) {
        let cycle = |n: f64| if n >= 1. { 0. } else { (n + 0.1).min(1.) };
        match i {
            0 => self.mirror = !self.mirror,
            1 => {
                self.beauty = if self.beauty == studio::Beauty::default() {
                    studio::Beauty {
                        smoothing: 0.25,
                        whitening: 0.1,
                    }
                } else {
                    studio::Beauty::default()
                }
            }
            2 => self.beauty.smoothing = cycle(self.beauty.smoothing),
            _ => self.beauty.whitening = cycle(self.beauty.whitening),
        }
    }
    pub fn update(&mut self, w: &mut Window) -> Result<bool> {
        let Some(frame) = self.frames.poll(self.beauty)? else {
            return Ok(false);
        };
        let pixels = texture(&frame, self.mirror)?;
        if let Some(old) = self.image.replace(pixels) {
            crate::workspace::release_image(w, old);
        }
        Ok(true)
    }
}
fn texture(frame: &[u8], mirror: bool) -> Result<Arc<RenderImage>> {
    if frame.len() != 480 * 270 * 3 {
        return Err("摄像头预览尺寸异常".into());
    }
    let pixels = image::RgbaImage::from_fn(480, 270, |x, y| {
        let i = ((y * 480 + if mirror { 479 - x } else { x }) * 3) as usize;
        image::Rgba([frame[i + 2], frame[i + 1], frame[i], 255])
    });
    Ok(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}
impl Recorder {
    pub(in crate::workspace::recorder) fn open_camera(
        &mut self,
        device: String,
        standalone: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Studio::new(device, standalone) {
            Ok(s) => {
                self.camera = Some(s);
                self.show(Page::Preview, w, cx);
            }
            Err(e) => self.error(e, w, cx),
        }
    }
    pub(super) fn accept_camera(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.camera.as_ref().filter(|c| c.image.is_some()) else {
            return;
        };
        studio::apply_camera(s.mirror, s.beauty);
        if s.standalone {
            let mut cfg = self.capture();
            cfg.camera = Some(s.device.clone());
            cfg.camera_only = true;
            self.countdown(cfg, w, cx);
        } else {
            self.prefs.camera = Some(s.device.clone());
            self.show(Page::Setup, w, cx);
            self.persist();
        }
    }
    pub(super) fn camera_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = self.camera.as_ref() else {
            return Empty.into_any_element();
        };
        let p = palette(self.dark);
        let mut tools = row().h(px(34.)).gap(px(8.));
        for (i, (icon, title, active)) in [
            ("mirror", "镜像".into(), s.mirror),
            (
                "sparkle",
                "美颜".into(),
                s.beauty != studio::Beauty::default(),
            ),
            (
                "",
                format!("磨皮 {:.0}%", s.beauty.smoothing * 100.),
                s.beauty.smoothing > 0.,
            ),
            (
                "",
                format!("提亮 {:.0}%", s.beauty.whitening * 100.),
                s.beauty.whitening > 0.,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let color = if active { p.blue } else { p.text };
            tools = tools.child(
                self.button(("camera-setting", i), &title, Tap::Adjust(i), cx)
                    .w(px(104.))
                    .gap(px(5.))
                    .bg(rgb(if active { p.wash } else { p.well }))
                    .text_color(rgb(color))
                    .when(!icon.is_empty(), |v| v.child(glyph(icon, 16., color)))
                    .child(title),
            );
        }
        self.card(502.)
            .h(self.viewport(424.))
            .p(px(10.))
            .gap(px(8.))
            .child(
                row()
                    .h(px(26.))
                    .child("摄像头预览")
                    .child(spacer())
                    .child(secondary(s.device.clone(), p))
                    .child(grip(p)),
            )
            .child(
                row()
                    .w(px(480.))
                    .h(self.viewport(270.))
                    .flex_none()
                    .rounded(px(9.))
                    .bg(rgb(p.well))
                    .overflow_hidden()
                    .justify_center()
                    .when_some(s.image.clone(), |v, image| {
                        v.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    })
                    .when(s.image.is_none(), |v| v.child("正在连接摄像头…")),
            )
            .child(tools)
            .child(
                row()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        self.button("cancel", "关闭摄像头预览", Tap::Close, cx)
                            .w(px(62.))
                            .child("取消"),
                    )
                    .when(s.image.is_some(), |v| {
                        v.child(
                            self.button("accept", "使用当前画面设置", Tap::AcceptCamera, cx)
                                .w(px(106.))
                                .bg(rgb(p.blue))
                                .text_color(rgb(p.panel))
                                .child(if s.standalone {
                                    "继续录制"
                                } else {
                                    "应用出镜设置"
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{studio, texture, Duration, Instant};
    #[test]
    fn camera_preview_converts_rgb_to_mirrored_bgra() {
        gstreamer::init().unwrap();
        let mut camera = studio::CameraFrames::synthetic().unwrap();
        let limit = Instant::now() + Duration::from_secs(9);
        let frame = loop {
            assert!(Instant::now() < limit);
            if let Some(frame) = camera
                .poll(studio::Beauty {
                    smoothing: 0.25,
                    whitening: 0.1,
                })
                .unwrap()
            {
                break frame;
            }
            std::thread::sleep(Duration::from_millis(24));
        };
        let image = texture(&frame, true).unwrap();
        let buf = image.as_bytes(0).unwrap();
        assert_eq!(
            &buf[..4],
            &[frame[479 * 3 + 2], frame[479 * 3 + 1], frame[479 * 3], 255]
        );
        assert_eq!(buf.len(), 480 * 270 * 4);
        assert!(texture(&frame[1..], true).is_err());
    }
}
