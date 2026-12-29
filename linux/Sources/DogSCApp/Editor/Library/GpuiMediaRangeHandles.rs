//! Map GPUI pointer distances to source time, independently of the timeline.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Excerpt {
    pub start: f64,
    pub end: f64,
}

impl Excerpt {
    pub fn full(duration: f64) -> Self {
        Self {
            start: 0.,
            end: duration,
        }
    }
    pub fn length(self) -> f64 {
        self.end - self.start
    }
    pub fn checked(self, duration: f64) -> ProjectResult<Self> {
        if self.start >= 0.
            && self.end <= duration + 1e-6
            && self.length() + 1e-6 >= duration.min(0.05)
            && duration > 0.
        {
            Ok(Self {
                start: self.start,
                end: self.end.min(duration),
            })
        } else {
            Err("素材时长已变化，请重新选择区间。".into())
        }
    }
}

pub(super) struct Drag {
    pub path: PathBuf,
    pub leading: bool,
    pub duration: f64,
    pub width: f32,
    pub zoom: f32,
    pub x: f32,
    pub selection: Excerpt,
}

impl Drag {
    pub fn edge(&self) -> f64 {
        if self.leading {
            self.selection.start
        } else {
            self.selection.end
        }
    }
    pub fn adjust(&mut self, position: f32, fine: bool) {
        // Integrate incremental movement so switching Alt mid-gesture never jumps.
        let dx = f64::from((position - self.x) / self.zoom);
        self.x = position;
        let per_point = self.duration / f64::from(self.width.max(1.));
        let delta = dx
            * if fine {
                (per_point * 0.25).min(0.01)
            } else {
                per_point
            };
        let min = self.duration.min(0.05);
        let range = &mut self.selection;
        if self.leading {
            range.start = (range.start + delta).clamp(0., (range.end - min).max(0.));
        } else {
            range.end =
                (range.end + delta).clamp((range.start + min).min(self.duration), self.duration);
        }
    }
}

impl Workspace {
    fn adjust_media(&mut self, x: Pixels, fine: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.inspector.media.drag else {
            return;
        };
        drag.adjust(x.into(), fine);
        let (path, duration, at) = (drag.path.clone(), drag.duration, drag.edge());
        self.skim_media(path, duration, at / duration, w, cx);
    }
    pub(in crate::workspace) fn move_media_handle(
        &mut self,
        event: &MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inspector.media.drag.is_some() {
            if event.dragging() {
                self.adjust_media(event.position.x, event.modifiers.alt, w, cx);
            } else {
                self.inspector.media.drag = None;
                cx.notify();
            }
            cx.stop_propagation();
        }
    }
    pub(in crate::workspace) fn release_media_handle(
        &mut self,
        event: &MouseUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inspector.media.drag.is_none() {
            return;
        }
        self.adjust_media(event.position.x, event.modifiers.alt, w, cx);
        let state = &mut self.inspector.media;
        if let Some(drag) = state.drag.take() {
            if drag.selection == Excerpt::full(drag.duration) {
                state.ranges.remove(&drag.path);
            } else {
                state.ranges.insert(drag.path, drag.selection);
            }
        }
        state.clear_frame(w);
        cx.stop_propagation();
        cx.notify();
    }
}

impl Ui<'_, '_> {
    pub(super) fn media_handles(
        &self,
        asset: &Asset,
        index: usize,
        width: f32,
        duration: f64,
        mut layer: Stateful<Div>,
    ) -> Stateful<Div> {
        let media = &self.state.media;
        let marked = media.selection(&asset.path);
        if duration <= 0.05 || (marked.is_none() && !media.active(&asset.path)) {
            return layer;
        }
        let selection = marked.unwrap_or_else(|| Excerpt::full(duration));
        let start = (selection.start / duration) as f32 * width;
        let end = (selection.end / duration) as f32 * width;
        let height = width / 1.6;
        let hit = height.min(31.5);
        let ear = hit.min((width * 0.11).clamp(13., 20.));
        let side = (MediaGrid::GAP / 2.).min(if width < 75. { 4. } else { 5. });
        let inset = ((end - start - 8.) / 2.).clamp(0., 4.);
        let ink = self.p.blue;
        layer = layer.child(
            div()
                .absolute()
                .top(ui(-1.))
                .left(ui(start - 1.))
                .w(ui(end - start + 2.))
                .h(ui(height + 2.))
                .rounded(ui(6.))
                .border_1()
                .border_color(rgb(ink)),
        );
        for (leading, x) in [(true, start), (false, end)] {
            let outer = if leading { x } else { width - x };
            let outer = (outer + MediaGrid::GAP * 0.5).min(11.);
            let path = asset.path.clone();
            let left = if leading { x - outer } else { x - inset };
            let label = if leading { "入点" } else { "出点" };
            let mut grip = column()
                .w(ui(side))
                .h(ui(ear))
                .rounded(ui(2.))
                .bg(rgb(ink))
                .gap(ui(1.5))
                .items_center()
                .justify_center();
            for _ in 0..3 {
                grip = grip.child(div().size(ui(1.4)).rounded_full().bg(rgb(0xffffff)));
            }
            layer = layer.child(
                row()
                    .id((if leading { "media-in" } else { "media-out" }, index))
                    .absolute()
                    .top(ui((height - hit) / 2.))
                    .left(ui(left))
                    .h(ui(hit))
                    .w(ui(outer + inset))
                    .when(leading, |item| item.justify_end().pr(ui(inset)))
                    .when(!leading, |item| item.justify_start().pl(ui(inset)))
                    .cursor(CursorStyle::ResizeLeftRight)
                    .tooltip(controls::tooltip(
                        &format!("{label} · 按住 Alt 拖动微调，双击恢复整段"),
                        self.dark,
                    ))
                    .child(grip)
                    .on_mouse_down(
                        MouseButton::Left,
                        self.cx.listener(move |e, ev: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            let media = &mut e.inspector.media;
                            if ev.click_count >= 2 {
                                media.drag = None;
                                media.ranges.remove(&path);
                                media.clear_frame(w);
                            } else {
                                media.drag = Some(Drag {
                                    path: path.clone(),
                                    leading,
                                    duration,
                                    width,
                                    zoom: e.layout.zoom,
                                    x: ev.position.x.into(),
                                    selection,
                                });
                            }
                            cx.notify();
                        }),
                    ),
            );
        }
        layer
    }
}
