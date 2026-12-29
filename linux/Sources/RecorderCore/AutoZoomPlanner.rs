//! Camera planning shared by live preview, project persistence and FFmpeg.
//! See Sources/RecorderCore/{AutoZoomPlanner,ZoomAnimation}.swift.
use crate::project::{Project, Zoom};

const ENTER: f64 = 0.7;
const HOLD: f64 = 0.9;
const EXIT: f64 = 0.7;
const GROUP_GAP: f64 = 1.4;
const SCALE: f64 = 1.6;
const INSET: f64 = 0.12;
const ANTICIPATION: f64 = 0.18;
const MIN_STEP: f64 = 0.16;

struct Focus {
    time: f64,
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

impl Focus {
    fn include(&mut self, x: f64, y: f64) -> bool {
        let (l, r, t, b) = (
            self.left.min(x),
            self.right.max(x),
            self.top.min(y),
            self.bottom.max(y),
        );
        if r - l > 0.50 / SCALE || b - t > 0.70 / SCALE {
            return false;
        }
        (self.left, self.right, self.top, self.bottom) = (l, r, t, b);
        true
    }
}

/// The Linux stop shortcut is not a click. Keep the last real interaction.
/// Preserve a continuous zoom when a burst spans several focus regions.
pub fn plan(project: &Project) -> Vec<Zoom> {
    let mut output: Vec<_> = project
        .zooms
        .iter()
        .filter(|z| !z.automatic)
        .cloned()
        .collect();
    let manual = output.len();
    let mut offset = 0.;
    for segment in &project.segments {
        let stop = offset + segment.length();
        let clicks = &project.sources[segment.source].clicks;
        let first = clicks.partition_point(|(t, _, _)| *t < segment.start);
        let mut group: Vec<Focus> = vec![];
        let mut earliest = offset;
        let mut last = offset;
        let mut emit = |group: &mut Vec<Focus>, last: f64| {
            let Some(first) = group.first() else {
                return;
            };
            let mut start = (first.time - ENTER * ANTICIPATION).max(earliest);
            for (i, focus) in group.iter().enumerate() {
                let end = match group.get(i + 1) {
                    Some(next) => (next.time - ENTER).max(start + MIN_STEP),
                    None => (last + HOLD).max(start + ENTER) + EXIT,
                }
                .min(stop);
                if end - start > 0.01
                    && !output[..manual]
                        .iter()
                        .any(|z| z.start < end && z.end > start)
                {
                    output.push(Zoom {
                        start,
                        end,
                        scale: SCALE,
                        automatic: true,
                        x: ((focus.left + focus.right) / 2.).clamp(INSET, 1. - INSET),
                        y: ((focus.top + focus.bottom) / 2.).clamp(INSET, 1. - INSET),
                    });
                }
                start = end;
            }
            earliest = start;
            group.clear();
        };
        for &(time, x, y) in &clicks[first..] {
            if time >= segment.start + segment.duration {
                break;
            }
            let t = offset + (time - segment.start) / segment.speed;
            if t - last > GROUP_GAP {
                emit(&mut group, last);
            }
            if !group.last_mut().is_some_and(|g| g.include(x, y)) {
                group.push(Focus {
                    time: t,
                    left: x,
                    right: x,
                    top: y,
                    bottom: y,
                });
            }
            last = t;
        }
        emit(&mut group, last);
        offset = stop;
    }
    output.sort_by(|a, b| a.start.total_cmp(&b.start));
    output
}

fn touches(a: &Zoom, b: &Zoom) -> bool {
    (a.end - b.start).abs() < 1e-6
}

/// Short clips scale their transitions proportionally. Connected shots pan
/// directly between focus points instead of pulling back to the whole screen.
pub fn transitions(zooms: &[Zoom], i: usize) -> (f64, f64) {
    let z = &zooms[i];
    let next = zooms.get(i + 1).is_some_and(|n| touches(z, n));
    let duration = z.end - z.start;
    let fade = if z.automatic { ENTER } else { 0.3 };
    if next {
        (fade.min(duration), 0.)
    } else {
        let d = fade.min(duration / 2.);
        (d, d)
    }
}

#[derive(Clone, Copy)]
struct Motion {
    start: f64,
    end: f64,
    from: [f64; 3],
    to: [f64; 3],
    enter: f64,
    exit: f64,
}

impl Motion {
    fn new(zooms: &[Zoom], index: usize) -> Self {
        let z = &zooms[index];
        let previous = index
            .checked_sub(1)
            .map(|i| &zooms[i])
            .filter(|p| touches(p, z));
        let from = previous
            .map(|p| [p.scale, p.x, p.y])
            .unwrap_or([1., z.x, z.y]);
        let (enter, exit) = transitions(zooms, index);
        Self {
            start: z.start,
            end: z.end,
            from,
            to: [z.scale, z.x, z.y],
            enter,
            exit,
        }
    }
    fn at(self, t: f64) -> (f64, f64, f64) {
        let ease = |v: f64| {
            let v = v.clamp(0., 1.);
            v * v * (3. - 2. * v)
        };
        let duration = ease((t - self.start) / self.enter);
        let mix = |i: usize| self.from[i] + (self.to[i] - self.from[i]) * duration;
        let scale = if self.exit > 0. && t > self.end - self.exit {
            1. + (self.to[0] - 1.) * ease((self.end - t) / self.exit)
        } else {
            mix(0)
        };
        let edge = |focus: f64| (focus - 0.5 / scale).clamp(0., (1. - 1. / scale).max(0.));
        (edge(mix(1)), edge(mix(2)), scale)
    }

    fn expressions(self, base: f64, fps: f64) -> [String; 3] {
        let start = self.start * fps - base;
        let end = self.end * fps - base;
        let enter = self.enter * fps;
        let exit = self.exit * fps;
        let ease = |t: String, a: f64, b: f64| {
            format!(
                "st(0,clip({t},0,1));{a:.8}+({:.8})*ld(0)*ld(0)*(3-2*ld(0))",
                b - a
            )
        };
        let grow = format!("(in-({start:.8}))/{enter:.8}");
        let mut expr = std::array::from_fn(|i| {
            if self.from[i] == self.to[i] {
                format!("{:.8}", self.to[i])
            } else {
                ease(grow.clone(), self.from[i], self.to[i])
            }
        });
        if self.exit > 0. {
            let release = format!("({end:.8}-in)/{exit:.8}");
            expr[0] = if self.from[0] == 1. {
                ease(format!("min({grow},{release})"), 1., self.to[0])
            } else {
                format!(
                    "if(gt(in,{:.8}),{},({}))",
                    end - exit,
                    ease(release, 1., self.to[0]),
                    expr[0]
                )
            };
        }
        expr
    }
}

pub fn zoom_at(project: &Project, at: f64) -> (f64, f64, f64) {
    zoom_at_with(&project.zooms, at)
}

pub fn zoom_at_with(zooms: &[Zoom], at: f64) -> (f64, f64, f64) {
    if let Some(index) = zooms.iter().position(|z| z.start <= at && at < z.end) {
        Motion::new(zooms, index).at(at)
    } else {
        (0., 0., 1.)
    }
}

// A balanced expression tree avoids parser stack exhaustion for long takes.
fn lookup(items: &[(u64, [String; 3])], component: usize) -> String {
    if items.len() == 1 {
        return items[0].1[component].clone();
    }
    let (left, right) = items.split_at(items.len() / 2);
    format!(
        "if(lt(in,{}),{},{})",
        right[0].0,
        lookup(left, component),
        lookup(right, component)
    )
}

pub fn framing(zooms: &[Zoom], first_frame: u64, frames: u64, fps: u32, w: u32, h: u32) -> String {
    let idle = ["1".to_owned(), "0".to_owned(), "0".to_owned()];
    let mut intervals = vec![(0, idle.clone())];
    let base = first_frame as f64;
    let rate = fps as f64;
    for (i, z) in zooms.iter().enumerate() {
        let begin = (z.start * rate - base).round() as u64;
        let finish = (z.end * rate - base).round() as u64;
        if finish <= begin || begin >= frames {
            continue;
        }
        intervals.push((begin, Motion::new(zooms, i).expressions(base, rate)));
        intervals.push((finish, idle.clone()));
    }
    if intervals.len() == 1 {
        return format!("scale={w}:{h}:flags=lanczos");
    }
    let [z, x, y] = [0, 1, 2].map(|n| lookup(&intervals, n));
    format!("zoompan=z='{z}':x='clip(iw*({x})-iw/zoom/2,0,iw-iw/zoom)':y='clip(ih*({y})-ih/zoom/2,0,ih-ih/zoom)':d=1:s={w}x{h}:fps={fps}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Source;
    #[test]
    fn pan_continuously_between_adjacent_regions() {
        let src = Source {
            duration: 6.,
            clicks: vec![(1., 0.05, 0.1), (1.2, 0.15, 0.3), (2.3, 0.8, 0.7)],
            ..Source::default()
        };
        let mut p = Project::new("demo".into(), src);
        p.auto_zoom();
        let first = &p.zooms[0];
        assert_eq!(p.zooms.len(), 2);
        assert_eq!((first.x, first.y), (0.12, 0.2));
        assert!((first.start - 0.874).abs() < 1e-6);
        assert_eq!(first.end, p.zooms[1].start);
        let (x, _, scale) = zoom_at(&p, first.end);
        assert_eq!((x, scale), (0., 1.6));
        assert!(zoom_at(&p, first.end + 0.5).0 > x);
        assert_eq!(zoom_at(&p, 3.).2, 1.6);
        assert_eq!(zoom_at(&p, 5.).2, 1.);
    }
}
