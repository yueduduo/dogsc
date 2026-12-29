use super::*;

impl SettingsView {
    fn quality_row(&self, compact: bool, cx: &Context<Self>) -> Div {
        self.row(
            "预览画质",
            if compact {
                ""
            } else {
                "只影响预览，导出画质不变。"
            },
            self.choices(
                "overview-quality",
                &["流畅", "原画"],
                usize::from(!self.prefs.fast),
                cx,
                |s, i, _, cx| {
                    s.prefs.fast = i == 0;
                    s.save_preferences(cx);
                },
            ),
        )
    }
    fn snap_row(&self, compact: bool, cx: &Context<Self>) -> Div {
        self.row(
            "时间线吸附",
            if compact {
                ""
            } else {
                "拖动时吸附到播放头和片段边缘"
            },
            self.toggle("overview-snap", self.prefs.snap, cx, |s, _, cx| {
                s.prefs.snap = !s.prefs.snap;
                s.save_preferences(cx)
            }),
        )
    }
    fn skim_row(&self, compact: bool, cx: &Context<Self>) -> Div {
        self.row(
            "悬停扫视",
            if compact {
                ""
            } else {
                "鼠标经过片段时临时预览对应画面。"
            },
            self.toggle("overview-skim", self.prefs.skimming, cx, |s, _, cx| {
                s.prefs.skimming = !s.prefs.skimming;
                s.save_preferences(cx)
            }),
        )
    }
    pub(super) fn editor_controls(&self, cx: &Context<Self>) -> Div {
        self.group("编辑")
            .child(self.quality_row(false, cx))
            .child(self.snap_row(false, cx))
            .child(self.skim_row(false, cx))
    }
    pub(super) fn overview(&self, w: &Window, cx: &Context<Self>) -> Div {
        let p = palette(self.dark);
        let height = f32::from(w.viewport_size().height) - 158.;
        let compact = height < 274.;
        let gap = if compact {
            ((height - 196.) / 6.).clamp(5., 12.)
        } else {
            ((height - 239.) / 6.).clamp(5., 15.)
        };
        let identity = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(glyph("dog-mark", if compact { 40. } else { 46. }, p.text))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("DogSC"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(format!(
                                "{} {}",
                                localized("版本"),
                                env!("CARGO_PKG_VERSION")
                            )),
                    ),
            )
            .child(self.button("replay-intro", "重播开场", cx, |s, w, cx| {
                match recorder::replay_intro(cx) {
                    Ok(()) => w.remove_window(),
                    Err(e) => s.status = e,
                }
            }));
        div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .pt(px(if compact { 9. } else { gap + 4. }))
            .pb(px(if compact { 9. } else { gap.min(14.) }))
            .gap(px(gap))
            .child(identity)
            .child(div().h(px(1.)).bg(rgb(p.line)))
            .child(
                self.row(
                    "倒计时",
                    "",
                    self.choices(
                        "overview-delay",
                        &["关闭", "3 秒", "5 秒"],
                        [0, 3, 5]
                            .iter()
                            .position(|v| *v == self.recorder.delay)
                            .unwrap_or(0),
                        cx,
                        |s, i, _, cx| {
                            s.recorder.delay = [0, 3, 5][i];
                            s.save_recorder(cx)
                        },
                    ),
                ),
            )
            .child(self.quality_row(compact, cx))
            .child(self.row(
                "录完直接进入剪辑台",
                "",
                self.toggle(
                    "overview-open",
                    self.recorder.open_editor,
                    cx,
                    |s, _, cx| {
                        s.recorder.open_editor = !s.recorder.open_editor;
                        s.save_recorder(cx)
                    },
                ),
            ))
            .child(self.snap_row(compact, cx))
            .child(self.skim_row(compact, cx))
    }
    pub(super) fn footer(&self, cx: &Context<Self>) -> Div {
        let p = palette(self.dark);
        let mut actions = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM);
        for (section, icon) in [
            (Section::Recording, "record"),
            (Section::Editor, "editor-layout"),
            (Section::Shortcuts, "keyboard"),
        ] {
            actions = actions.child(
                div()
                    .id(("details", section as usize))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .h(px(32.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .bg(rgb(p.well))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(p.line)))
                    .child(glyph(icon, 16., p.text))
                    .child(localized(section.label()))
                    .on_click(cx.listener(move |s, _, w, cx| s.navigate(section, w, cx))),
            );
        }
        actions = actions.child(div().flex_1()).child(
            div()
                .id("done")
                .flex_none()
                .flex()
                .items_center()
                .h(px(32.))
                .px(px(16.))
                .gap(px(6.))
                .rounded(px(8.))
                .bg(rgb(p.blue))
                .hover(|d| d.opacity(0.9))
                .cursor_pointer()
                .text_color(rgb(on_accent(self.dark)))
                .child(glyph("check", 17., on_accent(self.dark)))
                .child(localized("完成"))
                .on_click(|_, w, _| w.remove_window()),
        );
        let mut more = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(12.))
            .text_color(rgb(p.muted));
        for section in [
            Section::General,
            Section::Ai,
            Section::Permissions,
            Section::About,
        ] {
            if section != Section::General {
                more = more.child(div().h(px(11.)).w(px(1.)).bg(rgb(p.line)))
            }
            more = more.child(
                div()
                    .id(("more", section as usize))
                    .h(px(26.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .rounded(px(6.))
                    .hover(|d| d.bg(rgb(p.well)))
                    .child(localized(if section == Section::About {
                        "关于"
                    } else {
                        section.label()
                    }))
                    .on_click(cx.listener(move |s, _, w, cx| s.navigate(section, w, cx))),
            );
        }
        div().flex_none().flex().justify_center().px(px(23.)).child(
            div()
                .w_full()
                .max_w(px(664.))
                .border_t_1()
                .border_color(rgb(p.line))
                .pt(px(15.))
                .pb(px(14.))
                .flex()
                .flex_col()
                .gap(px(9.))
                .child(actions)
                .child(
                    more.child(div().flex_1())
                        .child(div().text_size(px(11.5)).child(localized("设置自动保存"))),
                ),
        )
    }
}
