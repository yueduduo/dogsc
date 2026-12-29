//! Screening suspends editing without creating another decoder or changing
//! the workspace theme. Expanded mode keeps the timeline on screen.
use super::*;

#[derive(Default)]
pub(super) struct MonitorMode {
    pub(super) wide: Option<(bool, bool)>,
    pub(super) focused: bool,
}

fn adjacent_cut(lengths: impl Iterator<Item = f64>, position: f64, next: bool) -> f64 {
    const EPS: f64 = 1. / 60000.;
    let (mut start, mut previous) = (0., 0.);
    for length in lengths {
        start += length;
        if next && start > position + EPS {
            return start;
        }
        if start < position - EPS {
            previous = start;
        }
    }
    if next {
        start
    } else {
        previous
    }
}

impl Workspace {
    pub(super) fn toggle_wide(&mut self) {
        if let Some(previous) = self.mode.wide.take() {
            (self.left, self.right) = previous;
        } else {
            self.mode.wide = Some((self.left, self.right));
            self.left = false;
            self.right = false;
        }
        self.settings = false;
    }
    pub(super) fn toggle_focus(&mut self) {
        self.mode.focused = !self.mode.focused;
        self.timeline.skim = None;
        self.settings = false;
    }
    pub(super) fn monitor_key(&mut self, ev: &KeyDownEvent) -> bool {
        let m = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        let shortcut = m.control || m.platform;
        match key {
            "f" | "F" if shortcut && m.shift => {
                if !ev.is_held {
                    self.toggle_focus()
                }
            }
            "escape" if self.mode.focused => self.toggle_focus(),
            "escape" if !self.settings && self.mode.wide.is_some() => self.toggle_wide(),
            _ if shortcut || m.alt => return self.mode.focused,
            "space" => {
                if !ev.is_held {
                    self.toggle_play()
                }
            }
            "home" => self.seek(0.),
            "end" => self.seek(self.project.duration()),
            "left" | "right" => self
                .monitor_step(if key == "left" { -1. } else { 1. } * if m.shift { 5. } else { 1. }),
            "up" | "down" => {
                let target = adjacent_cut(
                    self.project
                        .segments
                        .iter()
                        .map(crate::project::Segment::length),
                    self.position,
                    key == "down",
                );
                self.playing = false;
                self.seek(target)
            }
            _ => return self.mode.focused,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cut_navigation_skips_rounding_noise_and_stops_at_ends() {
        let cut = |time, forward| adjacent_cut([2., 1., 2.5].into_iter(), time, forward);
        assert_eq!(cut(2.000001, false), 0.);
        assert_eq!(cut(1.999999, true), 3.);
        assert_eq!(cut(2.5, false), 2.);
        assert_eq!(cut(5.5, true), 5.5);
        assert_eq!(cut(0., false), 0.);
    }
}
