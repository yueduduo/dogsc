//! Transition used by the Mac settings page. Keep the header stationary
//! while the incoming page travels 12 logical points over 175 ms.
use super::*;

const DURATION: f32 = 0.175;
fn bezier(t: f32, a: f32, b: f32) -> f32 {
    let s = 1. - t;
    3. * s * s * t * a + 3. * s * t * t * b + t * t * t
}
fn sample(progress: f32, back: bool) -> (f32, f32) {
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..16 {
        let mid = (lo + hi) * 0.5;
        if bezier(mid, 0.25, 0.2) < progress {
            lo = mid
        } else {
            hi = mid
        }
    }
    let visibility = bezier(hi, 0.18, 1.);
    let offset = if back { -12. } else { 12. };
    (
        offset * (1. - visibility),
        ((visibility - 0.44) / 0.56).clamp(0., 1.),
    )
}
pub(super) fn transition(body: Div, w: &Window, start: &mut Option<Instant>, back: bool) -> Div {
    let Some(at) = *start else { return body };
    let progress = at.elapsed().as_secs_f32() / DURATION;
    if progress >= 1. {
        *start = None;
        return body;
    }
    let (x, alpha) = sample(progress, back);
    w.request_animation_frame();
    body.relative().left(px(x)).opacity(alpha)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timing_curve_has_opposite_directions_and_no_overshoot() {
        let mut previous = (12., 0.);
        for tick in 0..=175 {
            let f = tick as f32 / 175.;
            let (x, a) = sample(f, false);
            let (back, b) = sample(f, true);
            assert_eq!((x, a), (-back, b));
            assert!(x <= previous.0 && x >= 0. && a >= previous.1 && a <= 1.);
            previous = (x, a)
        }
        assert_eq!(previous, (0., 1.))
    }
}
