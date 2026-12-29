//! This view transforms a single raw frame. Strokes never seek the player,
//! invalidate the project or allocate new image textures.
use super::*;
use std::{cell::Cell, rc::Rc};

fn coords(bounds: Bounds<Pixels>, pos: Point<Pixels>) -> [f64; 2] {
    [
        f64::from((pos.x - bounds.origin.x) / bounds.size.width),
        f64::from((pos.y - bounds.origin.y) / bounds.size.height),
    ]
}

impl Workspace {
    pub(in crate::workspace) fn begin_crop(&mut self, window: &Window) {
        if self.timeline.locked(Tab::Clip) {
            self.status = "画面轨道已锁定".into();
            return;
        }
        self.settings = false;
        self.typing = false;
        self.status.clear();
        self.playing = false;
        self.crop = Some(Crop::begin(
            &self.project,
            self.index(),
            self.right,
            self.revision.clone(),
        ));
        self.right = true;
        self.seek(self.position);
        if let Some(old) = self.frame.take() {
            release_image(window, old)
        }
    }
    pub(in crate::workspace) fn end_crop(&mut self, save: bool, window: &Window) {
        let Some(mut draft) = self.crop.take() else {
            return;
        };
        draft.stroke = None;
        if save {
            if draft.revision != self.revision {
                self.status = "工程已变更，未应用旧选区".into();
            } else {
                let mut p = self.project.clone();
                if draft.apply(&mut p)
                    && !self.edit(move |project| {
                        *project = p;
                        Ok(())
                    })
                {
                    self.crop = Some(draft);
                    return;
                }
            }
        }
        self.right = draft.old_right;
        self.seek(self.position);
        if let Some(old) = self.frame.take() {
            release_image(window, old)
        }
    }
    pub(in crate::workspace) fn crop_key(&mut self, ev: &KeyDownEvent, window: &Window) {
        let Some(d) = self.crop.as_mut() else { return };
        let key = ev.keystroke.key.as_str();
        let step = if ev.keystroke.modifiers.shift {
            10.
        } else {
            1.
        };
        match key {
            "escape" => {
                if let Some(s) = d.stroke.take() {
                    d.rect = s.original
                } else {
                    self.end_crop(false, window)
                }
            }
            "enter" => self.end_crop(true, window),
            _ if d.stroke.is_some() => (),
            "space" if !ev.is_held => d.preview = !d.preview,
            "left" | "right" | "up" | "down" if !d.preview => {
                let [x, y] = d.pixels.map(|n| step / n);
                d.translate(
                    d.rect,
                    match key {
                        "left" => [-x, 0.],
                        "right" => [x, 0.],
                        "up" => [0., -y],
                        _ => [0., y],
                    },
                )
            }
            _ => (),
        }
    }
    pub(in crate::workspace) fn crop_overlays(&self, root: Div, w: &Window) -> Div {
        let opacity = rgba(if self.dark { 0x16171a66 } else { 0xfafafa66 });
        let block = || div().absolute().occlude().bg(opacity);
        let left = self.panel_width(w, false) + if self.mode.wide.is_some() { 0. } else { 45. };
        let timeline = self.timeline_height(w);
        root.child(block().top_0().left(ui(66.)).right_0().h(ui(39.)))
            .child(
                block()
                    .top(ui(39.))
                    .left_0()
                    .w(ui(left))
                    .bottom(ui(timeline)),
            )
            .child(block().bottom_0().left_0().w_full().h(ui(timeline)))
    }
    pub(in crate::workspace) fn crop_monitor(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let draft = self.crop.as_ref().unwrap();
        let bg = palette(self.dark).bg;
        let (width, height) = self.preview_bounds(w);
        let [x, y, r, b] = draft.aligned().map(|v| v as f32);
        let mut frame = div()
            .relative()
            .w(ui(width))
            .h(ui(height))
            .bg(rgb(0x0e0f11));
        if let Some(image) = &self.frame {
            frame = frame.child(if draft.preview {
                div().relative().size_full().overflow_hidden().child(
                    img(image.clone())
                        .absolute()
                        .w(ui(width / r))
                        .h(ui(height / b))
                        .left(ui(-x * width / r))
                        .top(ui(-y * height / b))
                        .object_fit(ObjectFit::Fill),
                )
            } else {
                div()
                    .size_full()
                    .child(img(image.clone()).size_full().object_fit(ObjectFit::Fill))
            });
        }
        let mut root = div()
            .flex_1()
            .min_h_0()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(bg));
        if draft.preview {
            return root.child(frame).into_any_element();
        }
        let (left, top, sw, sh) = (x * width, y * height, r * width, b * height);
        let rect = |x, y, w, h| div().absolute().left(ui(x)).top(ui(y)).w(ui(w)).h(ui(h));
        let shadow = |x, y, w, h| rect(x, y, w, h).bg(rgba(0x00000091));
        frame = frame
            .cursor(CursorStyle::Crosshair)
            .child(shadow(0., 0., width, top))
            .child(shadow(0., top + sh, width, (height - top - sh).max(0.)))
            .child(shadow(0., top, left, sh))
            .child(shadow(left + sw, top, (width - left - sw).max(0.), sh))
            .child(
                rect(left, top, sw, sh)
                    .border_1()
                    .border_color(rgb(0xffffff))
                    .cursor(if draft.stroke.is_some() {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::OpenHand
                    }),
            );
        if draft.grid && sw > 36. && sh > 36. {
            for f in [1. / 3., 2. / 3.] {
                frame = frame
                    .child(rect(left + sw * f, top, 0.8, sh).bg(rgba(0xffffffab)))
                    .child(rect(left, top + sh * f, sw, 0.8).bg(rgba(0xffffffab)));
            }
        }
        for [a, b] in HANDLES {
            let (x, y) = (
                left + sw * (a + 1) as f32 / 2.,
                top + sh * (b + 1) as f32 / 2.,
            );
            let (hw, hh, cursor) = match (a, b) {
                (0, _) => (18., 4., CursorStyle::ResizeUpDown),
                (_, 0) => (4., 18., CursorStyle::ResizeLeftRight),
                _ if a == b => (8., 8., CursorStyle::ResizeUpLeftDownRight),
                _ => (8., 8., CursorStyle::ResizeUpRightDownLeft),
            };
            frame = frame.child(
                rect(x - 9., y - 9., 18., 18.)
                    .cursor(cursor)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(ui(hw))
                            .h(ui(hh))
                            .rounded(ui(2.))
                            .bg(rgb(0xffffff))
                            .shadow_sm(),
                    ),
            );
        }
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let allocation = bounds.clone();
        frame = frame.child(
            canvas(move |rect, _, _| allocation.set(rect), |_, _, _, _| {})
                .absolute()
                .left_0()
                .top_0()
                .size_full(),
        );
        let down = bounds.clone();
        root = root.child(frame).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |e, ev: &MouseDownEvent, _, cx| {
                let Some(d) = e.crop.as_mut() else { return };
                let b = down.get();
                if !b.dilate(px(9. * e.layout.zoom)).contains(&ev.position) {
                    return;
                }
                let extent =
                    [b.size.width, b.size.height].map(|v| f64::from(f32::from(v) / e.layout.zoom));
                d.start(coords(b, ev.position), extent, ev.modifiers.alt);
                cx.notify();
            }),
        );
        let moved = bounds.clone();
        let release = move |e: &mut Workspace,
                            ev: &MouseUpEvent,
                            _: &mut Window,
                            cx: &mut Context<Workspace>| {
            if let Some(d) = e.crop.as_mut().filter(|d| d.stroke.is_some()) {
                d.drag(coords(bounds.get(), ev.position));
                d.stroke = None;
                cx.notify();
            }
        };
        root.on_mouse_move(cx.listener(move |e, ev: &MouseMoveEvent, _, cx| {
            let Some(d) = e.crop.as_mut().filter(|d| d.stroke.is_some()) else {
                return;
            };
            d.drag(coords(moved.get(), ev.position));
            cx.notify()
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(release.clone()))
        .on_mouse_up_out(MouseButton::Left, cx.listener(release))
        .into_any_element()
    }
}
