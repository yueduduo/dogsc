//! Pick the exact animated capsule that was rasterized on the last monitor
//! frame, including when the backing image is downsampled for playback.
use super::*;
use crate::keyboard::Activity;
use std::cell::Cell;

#[derive(Clone, Copy, Debug)]
pub(super) struct Target {
    rect: [f32; 4],
    activity: Activity,
    time: f64,
}

fn inside(x: f32, y: f32, w: f32, h: f32) -> bool {
    let r = w.min(h) * 0.5;
    let near_x = x.clamp(r, w - r);
    let near_y = y.clamp(r, h - r);
    (x - near_x).powi(2) + (y - near_y).powi(2) <= r * r
}

impl Target {
    pub(super) fn new(
        (x, y, w, h): scene::Rect,
        activity: Activity,
        time: f64,
        width: i32,
        height: i32,
    ) -> Self {
        let (sx, sy) = (1. / f64::from(width), 1. / f64::from(height));
        Self {
            rect: [
                (x * sx) as f32,
                (y * sy) as f32,
                (w * sx) as f32,
                (h * sy) as f32,
            ],
            activity,
            time,
        }
    }
    fn clip(self, p: &Project) -> Option<usize> {
        let clips = p.keyboard_clips();
        let index = clips.partition_point(|c| c.end <= self.time);
        let c = clips.get(index)?;
        (!c.hidden && c.activity == self.activity && c.start <= self.time).then_some(index)
    }
}

impl Workspace {
    pub(super) fn keyboard_hint_overlay(&self, cx: &Context<Self>) -> AnyElement {
        let Some(target) = self.player.hint.filter(|_| self.project.show_keyboard) else {
            return Empty.into_any_element();
        };
        let [x, y, w, h] = target.rect;
        let selected = self.active == Tab::Keyboard
            && self.selected.is_some()
            && self.selected == target.clip(&self.project);
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let watch = bounds.clone();
        let accent = palette(self.dark).blue;
        div()
            .id("editor-monitor-keyboard-hint")
            .absolute()
            .left(relative(x))
            .top(relative(y))
            .w(relative(w))
            .h(relative(h))
            .rounded_full()
            .cursor_pointer()
            .hover(move |style| style.border_1().border_color(rgb(accent)))
            .when(selected, |el| el.border_2().border_color(rgb(accent)))
            .tooltip(controls::tooltip(
                &crate::export::keyboard::title(target.activity),
                self.dark,
            ))
            .child(
                canvas(move |b, _, _| watch.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, event: &MouseDownEvent, _, cx| {
                    let b = bounds.get();
                    let point = event.position - b.origin;
                    if !inside(
                        point.x.into(),
                        point.y.into(),
                        b.size.width.into(),
                        b.size.height.into(),
                    ) {
                        return;
                    }
                    let Some(index) = target.clip(&e.project) else {
                        return;
                    };
                    e.playing = false;
                    e.seek(target.time);
                    e.select_keyboard(index);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retina_and_standard_backings_hit_the_same_capsule() {
        let a = Target::new((40., 10., 120., 32.), Activity::Typing, 0.3, 320, 180);
        let b = Target::new((80., 20., 240., 64.), Activity::Typing, 0.3, 640, 360);
        assert_eq!(a.rect, b.rect);
        assert!(inside(2., 16., 120., 32.));
        assert!(inside(116., 16., 120., 32.));
        assert!(!inside(1., 1., 120., 32.));
        assert!(!inside(120., 30., 120., 32.));
    }
}
