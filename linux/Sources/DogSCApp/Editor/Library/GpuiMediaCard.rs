//! Poster, source-frame skimming and excerpt state for media cards.
use super::*;
use handles::{Drag, Excerpt};

#[derive(Default)]
pub(in crate::workspace::inspector) struct MediaState {
    pub(super) durations: HashMap<PathBuf, f64>,
    pub(super) ranges: HashMap<PathBuf, Excerpt>,
    pub(super) drag: Option<Drag>,
    pub(super) importing: bool,
    hover: Option<PathBuf>,
    cursor: Option<Skim>,
    decoded: Option<(Skim, Option<Arc<RenderImage>>)>,
    loading: bool,
}

#[derive(Clone)]
struct Skim {
    path: PathBuf,
    duration: f64,
    fraction: f64,
}
impl Skim {
    fn step(&self) -> u32 {
        ((self.fraction * 40.) as u32).min(39)
    }
    fn matches(&self, other: &Self) -> bool {
        self.path == other.path && self.step() == other.step() && self.duration == other.duration
    }
    fn time(&self) -> f64 {
        self.duration * f64::from(self.step()) / 40.
    }
}

impl MediaState {
    pub(super) fn active(&self, path: &Path) -> bool {
        self.hover.as_deref() == Some(path) || self.drag.as_ref().is_some_and(|d| d.path == path)
    }
    pub(super) fn selection(&self, path: &Path) -> Option<Excerpt> {
        self.drag
            .as_ref()
            .filter(|d| d.path == path)
            .map(|d| d.selection)
            .or_else(|| self.ranges.get(path).copied())
    }
    pub(super) fn clear_frame(&mut self, window: &Window) {
        self.cursor = None;
        if let Some((_, Some(image))) = self.decoded.take() {
            release_image(window, image);
        }
    }
    fn pending(&self) -> Option<Skim> {
        self.cursor
            .as_ref()
            .filter(|next| {
                self.decoded
                    .as_ref()
                    .is_none_or(|(last, _)| !next.matches(last))
            })
            .cloned()
    }
}

impl Workspace {
    pub(super) fn skim_media(
        &mut self,
        path: PathBuf,
        duration: f64,
        fraction: f64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.inspector.media;
        state.cursor = Some(Skim {
            path,
            duration,
            fraction: fraction.clamp(0., 1.),
        });
        if !state.loading && state.pending().is_some() {
            state.loading = true;
            cx.spawn_in(w, async move |weak, cx| {
                // Coalesce rapid mouse movements. There is at most one outstanding
                // decode request per editor and no queue of obsolete positions.
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(18))
                        .await;
                    let Ok(Some(request)) = weak.update(cx, |e, _| {
                        let state = &mut e.inspector.media;
                        let pending = state.pending();
                        if pending.is_none() {
                            state.loading = false;
                        }
                        pending
                    }) else {
                        break;
                    };
                    let target = request.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move { thumbnail_at(&target.path, target.time()) })
                        .await;
                    if weak
                        .update_in(cx, |e, window, cx| {
                            let state = &mut e.inspector.media;
                            if state
                                .cursor
                                .as_ref()
                                .is_some_and(|point| point.matches(&request))
                            {
                                if let Some((_, Some(previous))) =
                                    state.decoded.replace((request, result))
                                {
                                    release_image(window, previous);
                                }
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.notify();
    }
}

impl Ui<'_, '_> {
    pub(super) fn media_card(&self, a: Asset, i: usize, width: f32) -> Div {
        let height = width / 1.6;
        let media = &self.state.media;
        let duration = a.time.or_else(|| media.durations.get(&a.path).copied());
        let video = matches!(a.kind, Kind::Recording | Kind::Video);
        let active = media.active(&a.path);
        let range = media.selection(&a.path);
        let trim = media.drag.as_ref().filter(|d| d.path == a.path);
        let mut frame = row()
            .relative()
            .justify_center()
            .w(ui(width))
            .h(ui(height))
            .bg(rgb(self.p.well))
            .rounded(ui(7.))
            .overflow_hidden();
        let skim = media
            .decoded
            .as_ref()
            .filter(|(req, _)| active && req.path == a.path)
            .and_then(|(_, img)| img.as_ref());
        if let Some(image) =
            skim.or_else(|| self.state.thumbs.get(&a.path).and_then(Option::as_ref))
        {
            frame = frame.child(
                img(image.clone())
                    .rounded(ui(7.))
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            );
        } else if matches!(a.kind, Kind::Picture)
            || (a.kind == Kind::Motion && a.selection.is_some())
        {
            frame = frame.child(
                img(a.path.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        } else {
            frame = frame.child(glyph(
                match a.kind {
                    Kind::Audio => "music",
                    Kind::Motion => "sparkle",
                    _ => "media",
                },
                15.,
                self.p.muted,
            ));
        }
        if let Some(time) = duration {
            if let Some(r) = range {
                frame = frame
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .h_full()
                            .w(relative((r.start / time) as f32))
                            .bg(rgba(0x0000006b)),
                    )
                    .child(
                        div()
                            .absolute()
                            .right_0()
                            .top_0()
                            .h_full()
                            .w(relative((1. - r.end / time) as f32))
                            .bg(rgba(0x0000006b)),
                    );
            }
            if let Some(cursor) = media
                .cursor
                .as_ref()
                .filter(|c| trim.is_none() && c.path == a.path)
            {
                frame = frame.child(
                    div()
                        .absolute()
                        .left(relative(cursor.fraction as f32))
                        .ml(ui(-0.5))
                        .top(ui(4.))
                        .w(ui(1.1))
                        .h(ui(height - 8.))
                        .bg(rgb(0xffffff))
                        .shadow_sm(),
                );
            }
            let stamp = if let Some(t) = trim.map(Drag::edge).or_else(|| range.map(Excerpt::length))
            {
                if width < 78. && t < 10. {
                    format!("{t:.2} s")
                } else {
                    clock(t)
                }
            } else {
                duration_label(time)
            };
            frame = frame.child(
                div()
                    .absolute()
                    .when(width < 78., |b| b.top(ui(2.)).left(ui(2.)))
                    .when(width >= 78., |b| b.bottom(ui(3.)).right(ui(3.)))
                    .rounded(ui(3.))
                    .px(ui(2.))
                    .text_size(ui(7.75))
                    .line_height(ui(12.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xffffff))
                    .bg(rgba(0x151b26b5))
                    .child(stamp),
            );
        }
        let preview = a.clone();
        let button = self
            .button(("asset", i), move |e, _, cx| {
                if let Some((tab, index, time)) = preview.selection {
                    e.tab(tab, Some(index));
                    e.seek(time);
                } else {
                    e.insert_asset(&preview, cx);
                }
            })
            .h(ui(height))
            .w(ui(width))
            .child(frame);
        let path = a.path.clone();
        let mut layer = div()
            .id(("artwork", i))
            .flex_none()
            .relative()
            .w(ui(width))
            .h(ui(height))
            .child(button);
        if let Some(duration) = duration.filter(|v| *v > 0. && v.is_finite() && video) {
            let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
            let target = bounds.clone();
            let hover = path.clone();
            layer = layer.child(
                canvas(move |b, _, _| target.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            );
            layer = self.media_handles(&a, i, width, duration, layer);
            // The handles extend into the inter-column gap. Keep hover alive
            // outside the poster, but measure media time only inside the image.
            let bleed = MediaGrid::GAP * 0.5;
            layer = div()
                .id(("asset-hit-area", i))
                .flex_none()
                .w(ui(width + 2. * bleed))
                .h(ui(height))
                .mx(ui(-bleed))
                .px(ui(bleed))
                .child(layer)
                .on_hover(self.cx.listener(move |e, inside: &bool, w, cx| {
                    let state = &mut e.inspector.media;
                    if *inside {
                        state.hover = Some(hover.clone());
                    } else if state.hover.as_deref() == Some(&hover) {
                        state.hover = None;
                        if state.drag.is_none() {
                            state.clear_frame(w);
                        }
                    }
                    cx.notify();
                }))
                .on_mouse_move(self.cx.listener(move |e, ev: &MouseMoveEvent, w, cx| {
                    if e.inspector.media.drag.is_some() || ev.dragging() {
                        return;
                    }
                    let b = bounds.get();
                    let fraction =
                        f32::from(ev.position.x - b.left()) / f32::from(b.size.width).max(1.);
                    e.skim_media(path.clone(), duration, fraction.into(), w, cx);
                }));
        } else {
            layer = layer.tooltip(controls::tooltip(&a.name, self.dark));
        }
        let name = text(a.name.clone()).text_size(ui(9.)).flex_1();
        let plus = self
            .button(("insert-asset", i), move |e, _, cx| e.insert_asset(&a, cx))
            .w(ui(16.))
            .h(ui(16.))
            .tooltip(controls::tooltip("添加到播放头", self.dark))
            .when(active, |b| b.bg(rgb(self.p.blue)))
            .child(glyph(
                "plus",
                11.,
                if active { 0xffffff } else { self.p.muted },
            ));
        let title = row()
            .min_w_0()
            .h(ui(16.))
            .gap(ui(2.))
            .child(name)
            .child(plus);
        if self.state.list {
            row()
                .w_full()
                .gap(ui(7.))
                .child(layer)
                .child(title.flex_1())
        } else {
            column().w(ui(width)).gap(ui(3.)).child(layer).child(title)
        }
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/GpuiMediaCardTests.rs"]
mod tests;
