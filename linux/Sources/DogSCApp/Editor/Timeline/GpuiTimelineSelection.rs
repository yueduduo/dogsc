//! Translate GPUI input into timeline selection changes. Delay a modified
//! click until release so Shift-reorder and Ctrl-retime stay available.
use super::*;

impl Workspace {
    fn current_selection(&self) -> MultiSelection {
        if let Some(s) = &self.timeline.multiple {
            return s.as_ref().clone();
        }
        let lane = track(self.active);
        let id = match lane {
            Track::Clip => Some(self.index()),
            Track::Style | Track::Keyboard => None,
            _ => self.selected,
        };
        id.filter(|_| !self.timeline.locks.contains(&lane))
            .map(|i| MultiSelection::single((lane, i)))
            .unwrap_or_default()
    }

    pub(super) fn publish_selection(&mut self, group: Arc<MultiSelection>, at: Option<f64>) {
        self.status.clear();
        if let Some((lane, i)) = group.focus {
            self.tab(tab(lane), (lane != Track::Clip).then_some(i));
            if lane == Track::Clip {
                let at = at
                    .filter(|&t| self.project.locate(t).0 == i)
                    .unwrap_or_else(|| main::start_of(&self.project, i) + 1e-8);
                self.seek(at);
            } else if let Some(at) = at {
                self.seek(at);
            }
        } else {
            self.selected = None;
        }
        self.timeline.multiple = Some(group);
    }

    pub(super) fn pick_clip(&mut self, target: (Track, usize), at: f64, shift: bool, ctrl: bool) {
        if self.timeline.locks.contains(&target.0) {
            self.status = "此轨道已锁定，请先解锁再多选。".into();
            return;
        }
        let mut group = self.current_selection();
        group.pick(&self.project, target, shift, ctrl);
        self.publish_selection(Arc::new(group), Some(at));
    }

    pub(super) fn select_all_timeline(&mut self) {
        let t = &self.timeline;
        let group =
            MultiSelection::all(&self.project, &t.rows(&self.project, self.active), &t.locks);
        if group.len() == 0 {
            self.status = "没有可选的未锁定片段。".into();
            return;
        }
        self.publish_selection(Arc::new(group), Some(self.position));
    }

    pub(super) fn delete_selection(&mut self, group: Arc<MultiSelection>) {
        let locks = self.timeline.locks.clone();
        let mut seek = None;
        if self.edit(|draft| {
            seek = group.remove(draft, &locks)?;
            Ok(())
        }) {
            // All edits, including linked ripple changes, share one undo entry.
            self.tab(
                if seek.is_some() {
                    Tab::Clip
                } else {
                    self.active
                },
                None,
            );
            if let Some(at) = seek {
                self.seek(at.min(self.project.duration()));
            }
        }
    }

    pub(super) fn move_marquee(
        &mut self,
        from: (f64, f64),
        pos: (f64, f64),
        additive: bool,
        ruler: bool,
    ) {
        let t = &self.timeline;
        let (x, y) = pos;
        let at = t.view.time(x, t.width(), self.project.duration());
        let y = y.clamp(RULER_HEIGHT, t.height()) + t.scroll.get();
        let dx = (at - from.0) * t.scale(&self.project);
        let dy = if ruler { 0. } else { y - from.1 };
        if t.marquee.is_none() && dx.hypot(dy) <= 3. {
            return;
        }
        let mut rows = t.rows(&self.project, self.active);
        let (a, b) = if ruler {
            rows.retain(|r| r.tab == Track::Clip);
            let Some(row) = rows.first() else { return };
            (row.top, row.top + row.height)
        } else {
            (from.1, y)
        };
        if t.marquee.is_none() {
            let base = if additive {
                self.current_selection()
            } else {
                MultiSelection::default()
            };
            self.timeline.marquee = Some(Marquee::new(&self.project, &rows, &t.locks, base));
        }
        if let Some(m) = &mut self.timeline.marquee {
            m.update((from.0, a), (at, b));
        }
    }

    pub(super) fn finish_marquee(
        &mut self,
        at: f64,
        additive: bool,
        ruler: bool,
        empty: Option<Track>,
    ) {
        if let Some(m) = self.timeline.marquee.take() {
            self.publish_selection(m.selection, None);
        } else if ruler {
            self.pick_clip(
                (Track::Clip, self.project.locate(at).0),
                at,
                !additive,
                additive,
            );
        } else if !additive {
            self.tab(empty.map(tab).unwrap_or(self.active), None);
            self.timeline.multiple = Some(Arc::default());
            self.seek(at);
        }
    }

    // Draw only the moving edge in GPUI. The expensive filmstrip and
    // waveform texture is reused while the hit set is unchanged.
    pub(super) fn paint_marquee(&self, window: &mut Window) {
        let t = &self.timeline;
        let Some(m) = &t.marquee else { return };
        let (a, y, b, z) = m.rect;
        let x = |time: f64| {
            ((time / self.project.duration() - t.view.start) / t.view.span).clamp(0., 1.)
                * t.width()
                + t.view.left()
        };
        let top = (y - t.scroll.get()).max(RULER_HEIGHT);
        let bottom = (z - t.scroll.get()).min(t.height());
        let unit = |v: f64| px((v * t.magnification()) as f32);
        let bounds = Bounds::new(
            t.bounds.get().origin + point(unit(x(a)), unit(top)),
            size(unit((x(b) - x(a)).max(1.)), unit((bottom - top).max(1.))),
        );
        window.paint_quad(gpui::quad(
            bounds,
            unit(4.5),
            rgba(0x2373df10),
            unit(0.85),
            rgba(0x2373df99),
            Default::default(),
        ));
    }
}
