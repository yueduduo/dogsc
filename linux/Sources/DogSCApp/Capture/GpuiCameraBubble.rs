//! A separate GPUI window for the already selected camera. X11 root grabs
//! cannot exclude it, so only XComposite and camera-only takes request frames.
use super::*;

pub(super) struct Bubble {
    image: Arc<RenderImage>,
    radius: f32,
}

// The stream always writes exactly one 320 × 180 packet. Transparent padding
// tells us the negotiated aspect without a second V4L2 query.
fn content(frame: image::RgbaImage) -> Option<image::RgbaImage> {
    let filled = |x, y| frame.get_pixel(x, y)[3] != 0;
    let x = (0..320).find(|&x| filled(x, 90))?;
    let y = (0..180).find(|&y| filled(160, y))?;
    let right = (0..320).rev().find(|&x| filled(x, 90))? + 1;
    let bottom = (0..180).rev().find(|&y| filled(160, y))? + 1;
    if (x, y, right, bottom) == (0, 0, 320, 180) {
        return Some(frame);
    }
    Some(image::imageops::crop_imm(&frame, x, y, right - x, bottom - y).to_image())
}

impl Render for Bubble {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .rounded(px(self.radius))
            .overflow_hidden()
            .cursor(CursorStyle::OpenHand)
            .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
            .child(
                img(self.image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
    }
}

impl Recorder {
    pub(super) fn close_bubble(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.bubble.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
    }
    pub(super) fn update_bubble(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        if session.paused() {
            self.close_bubble(cx);
            return;
        }
        let Some(pixels) = session
            .camera_frame()
            .and_then(|bytes| image::RgbaImage::from_raw(320, 180, bytes))
            .and_then(content)
        else {
            return;
        };
        let aspect = pixels.width() as f32 / pixels.height() as f32;
        let texture = Arc::new(RenderImage::new([image::Frame::new(pixels)]));
        if let Some(handle) = self.bubble {
            // If the user closed the bubble via the WM, leave it closed.
            let _ = handle.update(cx, |bubble, w, cx| {
                crate::workspace::release_image(w, std::mem::replace(&mut bubble.image, texture));
                cx.notify();
            });
            return;
        }
        let shape = self
            .take_preferences
            .as_ref()
            .unwrap_or(&self.prefs)
            .preview_shape;
        let (width, height, radius) = match shape {
            PreviewShape::Circle => (156., 156., 78.),
            PreviewShape::RoundedSquare => (156., 156., 26.),
            PreviewShape::SourceAspect => {
                let height = (224. / aspect).min(180.);
                ((height * aspect).round(), height.round(), 18.)
            }
        };
        let dims = size(px(width), px(height));
        let area = w
            .display(cx)
            .map(|d| d.bounds())
            .unwrap_or_else(|| desktop::current(cx).bounds);
        let origin = selection::position(
            desktop::for_strip(area, self.anchor, w.scale_factor()),
            self.anchor,
            dims,
            w.scale_factor(),
            true,
        );
        let bounds = Bounds::new(origin, dims);
        self.bubble = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    focus: false,
                    kind: WindowKind::Floating,
                    window_decorations: Some(WindowDecorations::Client),
                    window_background: WindowBackgroundAppearance::Transparent,
                    app_id: Some("DogSC".into()),
                    ..Default::default()
                },
                move |w, cx| {
                    w.set_window_title("DogSC · 摄像头悬浮窗");
                    cx.new(|cx| {
                        cx.defer_in(w, move |_: &mut Bubble, w, _| {
                            selection::initialize(w);
                            selection::shape_cards(w, dims, |card| card(0., width, height, radius));
                            selection::place(w, origin);
                        });
                        Bubble {
                            image: texture,
                            radius,
                        }
                    })
                },
            )
            .ok();
    }
}
