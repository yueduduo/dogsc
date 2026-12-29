//! Compact toolbar choices share the delivery sheet's exact settings model.
use super::*;

fn toggle(checked: bool, c: Palette) -> Div {
    row(0.)
        .w(ui(27.))
        .h(ui(16.))
        .p(ui(2.))
        .rounded_full()
        .bg(rgb(if checked { c.blue } else { c.muted }))
        .when(checked, |toggle| toggle.justify_end())
        .child(div().size(ui(12.)).rounded_full().bg(rgb(0xffffff)))
}

impl Workspace {
    pub(super) fn export_preference_view(
        &mut self,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(draft) = self.export.preferences.as_ref() else {
            return Empty.into_any_element();
        };
        let c = palette(self.dark);
        let settings = draft.settings;
        let is_default = settings == draft.baseline;
        let changed = draft.original != settings || draft.remember;
        let compact = f32::from(window.viewport_size().width) / zoom() < 940.;
        let title = row(5.)
            .child(txt("导出偏好", 16., c.text).font_weight(FontWeight::SEMIBOLD))
            .child(div().flex_1())
            .child(
                row(4.)
                    .id("export-defaults")
                    .tooltip(controls::tooltip(
                        &format!(
                            "{} · {} fps · {} · {}",
                            HEIGHTS
                                .iter()
                                .find(|v| v.0 == draft.baseline.resolution)
                                .map_or("原始", |v| v.1),
                            draft.baseline.frame_rate,
                            if draft.baseline.hevc { "HEVC" } else { "H.264" },
                            QUALITY[quality(draft.baseline.crf)].1
                        ),
                        self.dark,
                    ))
                    .px(ui(7.))
                    .h(ui(26.))
                    .opacity(if is_default { 0.45 } else { 1. })
                    .child(glyph("export-again", 13., c.muted))
                    .child(txt("套用默认", 12., c.muted))
                    .when(!is_default, |b| {
                        b.cursor_pointer().on_click(cx.listener(|s, _, _, cx| {
                            if let Some(draft) = s.export.preferences.as_mut() {
                                draft.update(draft.baseline);
                                cx.notify();
                            }
                        }))
                    }),
            )
            .child(
                control("close-preferences", "", "close", c, false, cx, |s, _, _| {
                    s.export.preferences = None
                })
                .size(ui(24.))
                .p_0()
                .rounded_full(),
            );
        while let Ok((slot, frame)) = draft.frames.try_recv() {
            if let Some(previous) = self.export.tiles[slot].replace(frame) {
                release_image(window, previous);
            }
        }
        let mut filmstrip = row(0.)
            .relative()
            .h(ui(40.))
            .w_full()
            .mt(ui(12.))
            .rounded(ui(6.))
            .overflow_hidden();
        for frame in &self.export.tiles {
            let mut tile = div().flex_1().h_full().overflow_hidden().bg(rgb(c.well));
            if let Some(frame) = frame {
                tile = tile.child(img(frame.clone()).size_full().object_fit(ObjectFit::Cover));
            }
            filmstrip = filmstrip.child(tile);
        }
        let duration = self.project.duration();
        let prep = &self.export.preparation;
        let enabled = Preparation::enabled();
        if enabled {
            if prep.rendered > 0. {
                filmstrip = filmstrip.child(
                    div()
                        .absolute()
                        .left_0()
                        .bottom_0()
                        .w(relative(prep.rendered as f32))
                        .h(ui(3.))
                        .bg(rgb(c.blue)),
                );
            }
            for span in &prep.coverage {
                filmstrip = filmstrip.child(
                    div()
                        .absolute()
                        .left(relative((span.start / duration) as f32))
                        .bottom_0()
                        .w(relative(((span.end - span.start) / duration) as f32))
                        .h(ui(3.))
                        .bg(rgb(0x28b574)),
                );
            }
        }
        let info = row(6.)
            .mt(ui(10.))
            .mb(ui(13.))
            .child(
                col(3.)
                    .child(txt("后台预渲染", 13., c.text).font_weight(FontWeight::MEDIUM))
                    .child(txt(prep.status(duration), 11.5, c.muted)),
            )
            .child(div().flex_1())
            .child(if enabled && !changed && prep.storage_paused() {
                txt("缓存设置", 11.5, c.blue)
                    .id("open-cache-settings")
                    .cursor_pointer()
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Err(message) = settings::open(settings::Section::Editor, cx) {
                            s.status = message;
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                txt("所有项目共用", 11., c.muted).into_any_element()
            })
            .child(
                toggle(enabled, c)
                    .id("prepare-when-idle")
                    .cursor_pointer()
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Err(e) = s.export.preparation.toggle() {
                            s.status = format!("无法保存预渲染偏好 · {e}");
                        }
                        cx.notify();
                    })),
            );
        let mut rows = col(10.).py(ui(15.));
        for (title, choice) in [
            ("分辨率", Choice::Resolution),
            ("帧率", Choice::Rate),
            ("编码", Choice::Codec),
            ("画质", Choice::Quality),
        ] {
            rows = rows.child(
                row(10.)
                    .child(
                        txt(title, 12.5, c.text)
                            .w(ui(48.))
                            .font_weight(FontWeight::MEDIUM)
                            .flex_none(),
                    )
                    .child(div().flex_1().child(choices(
                        choice,
                        settings,
                        Some(draft.original.frame_rate),
                        c,
                        cx,
                    ))),
            );
        }
        let remember = if is_default {
            row(6.)
                .child(glyph("export-check", 15., c.muted))
                .child(txt("已是新项目默认", 12.5, c.muted))
                .into_any_element()
        } else if settings.can_remember() {
            row(6.)
                .id("remember-video-settings")
                .tooltip(controls::tooltip(
                    "仅用于以后新录制的项目，其他已有项目保持原设置。",
                    self.dark,
                ))
                .cursor_pointer()
                .child(toggle(draft.remember, c))
                .child(txt("设为新项目默认", 12.5, c.text))
                .on_click(cx.listener(|s, _, _, cx| {
                    if let Some(d) = &mut s.export.preferences {
                        d.remember = !d.remember;
                        cx.notify();
                    }
                }))
                .into_any_element()
        } else {
            txt("旧版帧率仅用于本项目", 12.5, c.muted).into_any_element()
        };
        let actions = row(10.)
            .mt(ui(13.))
            .child(remember)
            .child(div().flex_1())
            .child(
                control(
                    "apply-export-preferences",
                    if changed { "应用" } else { "完成" },
                    "",
                    c,
                    true,
                    cx,
                    |s, _, _| {
                        s.apply_preferences();
                    },
                )
                .w(ui(68.))
                .h(ui(30.)),
            );
        let divider = || div().h(ui(1.)).bg(rgb(c.line));
        let scale = self.layout.zoom;
        col(0.)
            .id("export-preferences")
            .absolute()
            .right(ui(16.))
            .top(ui(43.))
            .w(ui(354.))
            .px(ui(17.))
            .py(ui(14.))
            .rounded(ui(14.))
            .bg(rgb(c.panel))
            .shadow_xl()
            .border_1()
            .border_color(rgb(c.line))
            .occlude()
            .on_mouse_down_out(cx.listener(move |s, ev: &MouseDownEvent, window, cx| {
                // Let a click on Export commit the draft before opening the sheet.
                let right = f32::from(window.viewport_size().width - ev.position.x) / scale;
                if f32::from(ev.position.y) / scale < 39.
                    && (9. ..=if compact { 94. } else { 150. }).contains(&right)
                {
                    return;
                }
                s.export.preferences = None;
                cx.notify();
            }))
            .child(title)
            .child(filmstrip)
            .child(info)
            .child(divider())
            .child(rows)
            .child(divider())
            .child(actions)
            .into_any_element()
    }
}
