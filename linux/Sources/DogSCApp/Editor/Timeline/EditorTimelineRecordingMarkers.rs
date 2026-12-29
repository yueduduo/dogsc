//! The marker strip sits above the time ruler. A point and the open ends
//! of a range share the same bookmark silhouette as the Mac editor.
use super::*;
use cairo::Context as Cairo;
use gtk::pango;

pub(super) const HEIGHT: f64 = 13.5;
const HIT: f64 = 6.75;
const INSET_TEXT: f64 = 2.25;

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) struct Display {
    pub(super) selected: Option<usize>,
    pub(super) hovered: Option<usize>,
    pub(super) draft: Option<(usize, f64, f64)>,
}

pub(super) fn current(p: &Project, time: f64) -> Option<usize> {
    let half = frame(p, time) * 0.5 + 1e-6;
    p.markers.iter().position(|m| (time - m.time).abs() <= half)
}

pub(super) fn frame(p: &Project, t: f64) -> f64 {
    let clip = &p.segments[p.locate(t).0];
    1. / (p.sources[clip.source].fps * clip.speed).max(1.)
}

pub(super) fn hit(p: &Project, time: f64, scale: f64) -> Option<usize> {
    let duration = p.duration();
    p.markers
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let a = (time - m.time) * scale;
            let b = (m.end(duration) - time) * scale;
            (a >= -HIT && b >= -HIT).then_some((i, a.abs().min(b.abs())))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|h| h.0)
}

/// The Pango caption and GPUI field occupy the same visible interval.
/// Do not borrow space from a neighbouring handle or a scrolled-out end.
fn caption(start: f64, end: f64, next: Option<f64>, width: f64) -> Option<(f64, f64)> {
    let left = start.max(0.) + INSET_TEXT;
    let limit = next.map_or(width, |x| x - 7.5);
    let size = (end.min(width) - INSET_TEXT).min(limit) - left;
    (size >= 18.).then_some((left, size))
}

struct NameField {
    left: f64,
    width: f64,
    backdrop: Option<(f64, f64)>,
}

fn caps(cr: &Cairo, x: f64, right: f64, solid: bool) {
    let _ = cr.save();
    cr.translate(x, 0.);
    cr.scale(0.75, 0.75);
    let span = (right - x) / 0.75;
    if span <= 0. {
        cr.move_to(0., 15.);
        cr.line_to(-4., 12.);
        cr.line_to(-4., 6.);
        cr.curve_to(-4., 4., -3., 3., -1., 3.);
        cr.line_to(1., 3.);
        cr.curve_to(3., 3., 4., 4., 4., 6.);
        cr.line_to(4., 12.);
        cr.close_path();
    } else {
        for (tip, sign) in [(0., -1.), (span, 1.)] {
            cr.move_to(tip, 2.);
            cr.line_to(tip + sign, 2.);
            cr.curve_to(
                tip + 3. * sign,
                2.,
                tip + 4. * sign,
                3.,
                tip + 4. * sign,
                5.,
            );
            cr.line_to(tip + 4. * sign, 13.);
            cr.line_to(tip, 16.);
            cr.close_path();
        }
    }
    if solid {
        let _ = cr.fill();
    } else {
        cr.set_line_join(cairo::LineJoin::Round);
        cr.set_line_width(1.2);
        let _ = cr.stroke();
    }
    let _ = cr.restore();
}

impl TimelineState {
    fn name_field(&self, p: &Project, index: usize) -> Option<NameField> {
        let m = p.markers.get(index)?;
        let duration = p.duration();
        let scale = self.scale(p);
        let at = |t: f64| (t - self.view.start * duration) * scale;
        let (x, end) = (at(m.time), at(m.end(duration)));
        let width = self.width();
        let next = p.markers.get(index + 1).map(|m| at(m.time));
        if let Some((left, width)) = caption(x, end, next, width) {
            return Some(NameField {
                left,
                width,
                backdrop: None,
            });
        }
        // The temporary backdrop expands a point or very short bar without
        // touching marker times. Clamp to the viewport at both ends.
        let size = width.min(63.);
        let center = (x.max(0.) + end.min(width)) * 0.5;
        let origin = (center - size * 0.5).clamp(0., width - size);
        let padding = (HIT + 3.).min((size - 1.) * 0.5);
        Some(NameField {
            left: origin + padding,
            width: size - 2. * padding,
            backdrop: Some((origin, size)),
        })
    }

    pub(in crate::workspace) fn marker_field_bounds(
        &self,
        p: &Project,
        index: usize,
    ) -> Option<Bounds<Pixels>> {
        let field = self.name_field(p, index)?;
        let zoom = self.magnification();
        let origin = self.bounds.get().origin;
        let physical = |v: f64| px((v * zoom) as f32);
        Some(Bounds::new(
            origin + point(physical(self.view.left() + field.left), -physical(HEIGHT)),
            size(physical(field.width), physical(HEIGHT)),
        ))
    }

    pub(super) fn draw_markers(&self, cr: &Cairo, p: &Project, dark: bool, editing: Option<usize>) {
        if p.markers.is_empty() {
            return;
        }
        let palette = palette(dark);
        crate::editor::fill(
            cr,
            (0., 0., self.view.left() + self.width() + INSET, HEIGHT),
            palette.panel,
            0.,
        );
        let _ = cr.save();
        cr.translate(self.view.left(), 0.);
        cr.rectangle(-4., 0., self.width() + 8., HEIGHT);
        cr.clip();
        let duration = p.duration();
        let scale = self.scale(p);
        let at = |t: f64| (t - self.view.start * duration) * scale;
        let mut items: Vec<_> = p
            .markers
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let (a, b) = self
                    .markers
                    .draft
                    .filter(|d| d.0 == i)
                    .map_or((m.time, m.end(duration)), |(_, a, b)| (a, b));
                (i, at(a), at(b))
            })
            .collect();
        items.sort_by(|a, b| a.1.total_cmp(&b.1));
        let color = |rgb: u32, alpha: f64| {
            cr.set_source_rgba(
                ((rgb >> 16) & 255) as f64 / 255.,
                ((rgb >> 8) & 255) as f64 / 255.,
                (rgb & 255) as f64 / 255.,
                alpha,
            )
        };
        for (n, &(i, x, right)) in items.iter().enumerate() {
            if right < -4. || x > self.width() + 4. {
                continue;
            }
            let (x, right) = (x.max(-16.), right.min(self.width() + 16.));
            let selected = self.markers.selected == Some(i);
            let active = selected || self.markers.hovered == Some(i);
            if right > x {
                color(
                    if active { palette.blue } else { palette.text },
                    if active { 0.13 } else { 0.07 },
                );
                cr.rectangle(x, 1.5, right - x, HEIGHT - 3.);
                let _ = cr.fill();
            }
            color(if active { palette.blue } else { palette.muted }, 1.);
            caps(cr, x, right, selected);
            if editing == Some(i) {
                continue;
            }
            let next = items.get(n + 1).map(|r| r.1);
            if let Some((left, width)) = caption(x, right, next, self.width()) {
                let text = pangocairo::functions::create_layout(cr);
                let mut font =
                    pango::FontDescription::from_string("Alibaba PuHuiTi 3.0, Noto Sans CJK SC");
                font.set_absolute_size(8.25 * pango::SCALE as f64);
                font.set_weight(pango::Weight::Medium);
                text.set_font_description(Some(&font));
                text.set_text(&p.markers[i].label());
                text.set_single_paragraph_mode(true);
                text.set_width((width * pango::SCALE as f64) as i32);
                text.set_alignment(pango::Alignment::Center);
                text.set_ellipsize(pango::EllipsizeMode::End);
                color(if active { palette.blue } else { palette.text }, 1.);
                cr.move_to(left, (HEIGHT - f64::from(text.pixel_size().1)) * 0.5);
                pangocairo::functions::show_layout(cr, &text);
            }
        }
        if let Some((x, width)) = editing.and_then(|i| self.name_field(p, i)?.backdrop) {
            crate::editor::fill(cr, (x, 0., width, HEIGHT), palette.panel, 0.);
            color(palette.blue, 0.12);
            cr.rectangle(x + HIT, 1.5, width - 2. * HIT, HEIGHT - 3.);
            let _ = cr.fill();
            color(palette.blue, 1.);
            caps(cr, x + HIT, x + width - HIT, true);
        }
        let _ = cr.restore();
    }

    pub(super) fn marker_hit(&self, p: &Project, x: f64, y: f64) -> Option<usize> {
        let left = self.view.left();
        if y >= 0. || y < -HEIGHT || x < left - 5. || x > left + self.width() + 5. {
            return None;
        }
        let at = self.view.time(x, self.width(), p.duration());
        hit(p, at, self.scale(p))
    }
}
