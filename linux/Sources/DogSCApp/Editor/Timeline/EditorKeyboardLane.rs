//! Layout in timeline points. All displayed strings come from Activity.
use super::*;
use crate::keyboard::{Activity, Clip};

fn compact_label(c: Clip, room: f64) -> Option<String> {
    let typing = c.activity == Activity::Typing;
    let available = room
        - if c.hidden || typing { 18. } else { 0. }
        - if typing && c.muted && room >= 42. {
            16.
        } else {
            0.
        };
    if available < if typing { 50. } else { 12. } {
        return None;
    }
    let Some(text) = c.activity.shortcut() else {
        return Some(crate::localization::text("正在输入"));
    };
    Some(if available < 24. {
        text.chars().last()?.to_string()
    } else if available < 46. {
        text.replace(' ', "")
    } else {
        text.into()
    })
}

impl TimelinePaint<'_> {
    pub(super) fn draw_keyboard_lane(
        &self,
        cr: &Context,
        row: Lane,
        scale: f64,
        offset: f64,
        hover: Option<usize>,
    ) {
        let clips = self.project.keyboard_clips();
        let ink = if self.dark { 0xf4f6f9 } else { 0x191e27 };
        let mid = row.middle();
        let h = row.height - 6. * UNIT;
        if clips.is_empty() {
            let msg = label(
                cr,
                &crate::localization::text("按键已移除，可撤销"),
                11.,
                false,
            );
            paint_label(cr, &msg, 6. * UNIT, mid, self.width - 12. * UNIT, ink);
        }
        let mut selected_grip = None;
        for (index, &clip) in clips.iter().enumerate() {
            let (start, end) = self
                .timeline_drag
                .filter(|d| d.tab == Tab::Keyboard && d.index == index)
                .map_or((clip.start, clip.end), |d| d.range(self.project.duration()));
            let x = start * scale - offset;
            let length = (end - start) * scale;
            let w = (length - (3. * UNIT).min(length * 0.12)).max(2. * UNIT);
            if x > self.width || x + w < 0. {
                continue;
            }
            let selected = self.picked(Tab::Keyboard, index);
            let hovered = hover == Some(index);
            let face = if selected {
                ACCENT
            } else if self.dark {
                if w < 21. * UNIT {
                    0x55575c
                } else {
                    0x34353a
                }
            } else if w < 21. * UNIT {
                0xc7c8cc
            } else {
                0xededee
            };
            let (left, width) = visible_face(x, w, self.width);
            let faded = clip.hidden && !selected;
            if faded {
                cr.push_group()
            }
            fill(
                cr,
                (left, mid - h * 0.5, width, h),
                face,
                (6. * UNIT).min(w / 2.),
            );
            let color = if selected { 0xffffff } else { ink };
            let inset = (if (selected || hovered) && w >= 36. * UNIT {
                10.
            } else {
                7.
            } * UNIT)
                .min(width * 0.22);
            let room = (width - 2. * inset) / UNIT;
            let typing = clip.activity == Activity::Typing;
            let mut cursor = left + inset;
            if room >= 12. {
                if typing || clip.hidden {
                    let (symbol, size) = if clip.hidden {
                        ("eye-off", 13.)
                    } else {
                        ("keyboard", 14.)
                    };
                    glyph(
                        cr,
                        symbol,
                        cursor + 7. * UNIT,
                        mid,
                        (room * 0.72).min(size) * UNIT,
                        color,
                    );
                    cursor += 18. * UNIT;
                }
                if typing && clip.muted && room >= 42. {
                    glyph(cr, "mute", cursor + 6. * UNIT, mid, 12. * UNIT, color);
                    cursor += 16. * UNIT;
                }
                if let Some(text) = compact_label(clip, room) {
                    let title = label(cr, &text, 11.5, false);
                    paint_label(
                        cr,
                        &title,
                        cursor,
                        mid,
                        left + width - inset - cursor,
                        color,
                    );
                }
            }
            if faded {
                let _ = cr.pop_group_to_source();
                let _ = cr.paint_with_alpha(0.58);
            }
            if selected {
                selected_grip = Some((x, w))
            } else if hovered {
                if w < 36. * UNIT {
                    grips(cr, x, w, mid, h, false)
                } else {
                    let mark = (h * 0.4).min(10.);
                    for cx in [x + 3., x + w - 3.] {
                        fill(
                            cr,
                            (cx - 0.6, mid - mark / 2., 1.2, mark),
                            if self.dark { 0xcfd4db } else { 0x596273 },
                            0.6,
                        );
                    }
                }
            }
        }
        if let Some((x, w)) = selected_grip {
            grips(cr, x, w, mid, h, false)
        }
    }
}
