use super::*;
use controls::button;
use inspector::{follow, percent, row, scope};

impl Workspace {
    pub(in crate::workspace) fn crop_transport(
        &self,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let d = self.crop.as_ref().unwrap();
        let dark = self.dark;
        let p = palette(dark);
        let width = f32::from(self.monitor_size(w).width);
        let preview = if d.preview {
            "继续裁切"
        } else {
            "预览选区"
        };
        let top = row()
            .w_full()
            .h(ui(35.))
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .text_size(ui(10.5))
                    .font_family("DejaVu Sans Mono")
                    .child(clock(self.position)),
            )
            .child(
                button(
                    cx,
                    dark,
                    "crop-preview",
                    &format!("{preview}  空格"),
                    |e, _, _| {
                        if let Some(d) = &mut e.crop {
                            d.preview = !d.preview
                        }
                    },
                )
                .gap(ui(5.))
                .h(ui(27.))
                .px(ui(8.))
                .when(d.preview, |b| b.bg(rgb(p.wash)).text_color(rgb(p.blue)))
                .child(glyph(
                    if d.preview { "crop" } else { "eye" },
                    13.,
                    if d.preview { p.blue } else { p.text },
                ))
                .when(width >= 395., |b| b.child(preview)),
            )
            .child(row().flex_1().justify_end().child(if d.choice {
                scope(self, cx, "crop-transport-choice")
                    .w(ui(125.))
                    .into_any_element()
            } else {
                follow(self, cx, "crop-transport-lock").into_any_element()
            }));
        let bottom = row()
            .h(ui(36.))
            .w_full()
            .justify_between()
            .child(
                row()
                    .gap(ui(3.))
                    .child(
                        button(cx, dark, "crop-options", "输入百分比", percent)
                            .px(ui(7.))
                            .gap(ui(6.))
                            .h(ui(25.))
                            .bg(rgb(p.wash))
                            .text_color(rgb(p.blue))
                            .child(glyph("crop", 13., p.blue))
                            .when(width >= 450., |b| b.child(ASPECTS[d.aspect])),
                    )
                    .child(
                        button(cx, dark, "crop-guides", "构图参考线", |e, _, _| {
                            if let Some(d) = e.crop.as_mut().filter(|d| !d.preview) {
                                d.grid = !d.grid;
                            }
                        })
                        .size(ui(25.))
                        .when(d.grid, |b| b.bg(rgb(p.wash)))
                        .when(d.preview, |b| b.opacity(0.45))
                        .child(glyph(
                            "grid",
                            13.,
                            if d.grid { p.blue } else { p.muted },
                        )),
                    )
                    .child(
                        button(
                            cx,
                            dark,
                            "crop-revert",
                            "还原为完整画面",
                            |e, _, _| {
                                if let Some(d) = &mut e.crop {
                                    d.reset()
                                }
                            },
                        )
                        .size(ui(25.))
                        .child(glyph("refresh", 13., p.muted)),
                    ),
            )
            .child(
                div()
                    .text_color(rgb(p.muted))
                    .text_size(ui(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(d.size_text()),
            )
            .child(
                row()
                    .child(
                        button(cx, dark, "crop-cancel", "取消裁切  Esc", |e, w, _| {
                            e.end_crop(false, w)
                        })
                        .h(ui(26.))
                        .px(ui(6.))
                        .child("取消"),
                    )
                    .child(
                        div()
                            .id("crop-confirm")
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .rounded(ui(6.))
                            .tooltip(controls::tooltip("完成裁切  Enter", dark))
                            .on_click(cx.listener(|e, _, w, cx| {
                                e.end_crop(true, w);
                                cx.notify()
                            }))
                            .h(ui(27.))
                            .px(ui(10.))
                            .gap(ui(4.))
                            .bg(rgb(0x216ecb))
                            .hover(|b| b.bg(rgb(0x1858a9)))
                            .active(|b| b.bg(rgb(0x134b93)))
                            .text_color(rgb(0xffffff))
                            .child(glyph("check", 12., 0xffffff))
                            .when(width >= 435., |b| b.child("完成")),
                    ),
            );
        div()
            .flex()
            .flex_none()
            .flex_col()
            .h(ui(84.))
            .px(ui(14.))
            .text_size(ui(11.))
            .bg(rgb(p.bg))
            .justify_center()
            .child(top)
            .child(bottom)
            .into_any_element()
    }
}
