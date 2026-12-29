//! Controls for one Swift main-track insert. Editing the recording's global
//! canvas remains available below the per-occurrence section.
use super::*;
use crate::project::{InsertedMedia, ScreenCardAppearance};

fn card(p: &Project, media: &InsertedMedia) -> ScreenCardAppearance {
    media
        .override_card()
        .cloned()
        .unwrap_or_else(|| ScreenCardAppearance {
            corner_radius: p.scene.corner_radius,
            border_width: p.scene.border,
            border_color: p.scene.border_color.clone(),
            shadow_strength: p.scene.shadow,
            screen_frame: p.scene.frame.clone(),
            screen_frame_scale: p.scene.frame_scale,
            screen_frame_title: p.scene.frame_title.clone(),
            screen_frame_browser_address: p.scene.frame_address.clone(),
            ..Default::default()
        })
}

fn media_at(p: &Project, i: usize) -> ProjectResult<&InsertedMedia> {
    p.segments
        .get(i)
        .and_then(|s| p.sources.get(s.source))
        .and_then(|s| s.inserted.as_ref())
        .ok_or_else(|| "请重新选择插入的媒体片段".into())
}

fn edit_card(
    p: &mut Project,
    i: usize,
    change: impl FnOnce(&mut ScreenCardAppearance),
) -> ProjectResult<()> {
    let mut next = card(p, media_at(p, i)?);
    change(&mut next);
    p.set_inserted_appearance(i, true, Some(next))
}

impl Ui<'_, '_> {
    fn card_slider(
        &self,
        i: usize,
        control: (&'static str, &'static str),
        value: f64,
        max: f64,
        set: fn(&mut ScreenCardAppearance, f64),
    ) -> Div {
        let (key, label) = control;
        let value = self
            .state
            .drag
            .filter(|(k, _, _)| *k == key)
            .map_or(value, |(_, _, t)| max * f64::from(t));
        let track = self.track(
            key,
            (value / max).clamp(0., 1.) as f32,
            move |e, t, released| {
                if released {
                    e.edit(|p| edit_card(p, i, |card| set(card, max * f64::from(t))));
                }
            },
        );
        let unit = if key == "insert-shadow" { "%" } else { " px" };
        let input = self
            .button((key, 1usize), move |e, w, cx| {
                e.prompt_text(label, &format!("{value:.1}"), w, cx, move |e, input| {
                    e.edit(|p| {
                        let v = input
                            .trim()
                            .trim_end_matches(unit)
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite() && (0.0..=max).contains(v))
                            .ok_or_else(|| format!("请输入 0 至 {max:.0} 之间的数值"))?;
                        edit_card(p, i, |card| set(card, v))
                    });
                });
            })
            .w(ui(42.))
            .h(ui(20.))
            .ml(ui(8.))
            .bg(rgb(self.p.well))
            .child(format!("{value:.0}{unit}"));
        self.property(label).child(track).child(input)
    }

    pub(super) fn inserted_controls(&self, e: &Workspace, i: usize, media: &InsertedMedia) -> Div {
        let mut fields = column()
            .gap(ui(6.))
            .child(text_line(media.name().to_owned()).text_color(rgb(self.p.muted)));
        if e.timeline.locked(Tab::Clip) {
            fields = fields.child(self.label("主轨已锁定"));
        } else {
            fields = fields.child(self.segment(
                "insert-mode",
                &[
                    if media.is_image() {
                        "原图"
                    } else {
                        "铺满画布"
                    },
                    "使用录屏外框",
                ],
                usize::from(media.uses_frame_style()),
                move |e, j| {
                    e.edit(|p| {
                        let existing = media_at(p, i)?.screen_appearance().cloned();
                        p.set_inserted_appearance(i, j == 1, existing)
                    });
                },
            ));
            if media.uses_frame_style() {
                let current = card(&e.project, media);
                fields = fields
                    .child(
                        self.card_slider(
                            i,
                            ("insert-radius", "圆角"),
                            current
                                .screen_frame_content_corner_radius
                                .unwrap_or(current.corner_radius),
                            500.,
                            |c, v| {
                                c.corner_radius = v;
                                c.screen_frame_content_corner_radius = None;
                            },
                        ),
                    )
                    .child(self.card_slider(
                        i,
                        ("insert-border", "边框"),
                        current.border_width,
                        60.,
                        |c, v| c.border_width = v,
                    ))
                    .child(self.color(
                        "insert-color",
                        "边框颜色",
                        &current.border_color,
                        move |p, color| edit_card(p, i, |c| c.border_color = color),
                    ))
                    .child(self.card_slider(
                        i,
                        ("insert-shadow", "阴影"),
                        current.shadow_strength * 100.,
                        100.,
                        |c, v| c.shadow_strength = v / 100.,
                    ))
                    .child(
                        self.command("insert-inherit", "沿用全片样式", move |e, _, _| {
                            e.edit(|p| p.set_inserted_appearance(i, true, None));
                        }),
                    );
            }
        }
        self.section("insert-card", "插入素材", "frame", fields)
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/GpuiInsertedMediaTests.rs"]
mod tests;
