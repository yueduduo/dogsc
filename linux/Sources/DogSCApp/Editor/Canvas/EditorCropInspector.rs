use super::*;
use controls::button;

pub(super) fn row() -> Div {
    div().flex().flex_none().items_center().gap(ui(6.))
}
fn section(name: &'static str, icon: &'static str, p: Palette) -> Div {
    row()
        .mt(ui(9.))
        .mb(ui(2.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(glyph(icon, 12., p.muted))
        .child(name)
}
pub(super) fn scope(e: &Workspace, cx: &Context<Workspace>, key: &'static str) -> Div {
    let c = e.crop.as_ref().unwrap();
    let p = palette(e.dark);
    let mut control = row()
        .gap_0()
        .p(ui(2.))
        .rounded(ui(6.))
        .bg(rgb(p.well))
        .text_size(ui(10.5));
    for (i, label) in ["整份录制", "仅这一段"].into_iter().enumerate() {
        let selected = (i == 1) == c.segment_only;
        control = control.child(
            button(
                cx,
                e.dark,
                (key, i),
                if i == 0 {
                    "保留其他片段已有的独立裁切"
                } else {
                    "只裁切当前片段"
                },
                move |e, _, _| {
                    if let Some(c) = &mut e.crop {
                        c.segment_only = i == 1
                    }
                },
            )
            .flex_1()
            .h(ui(21.))
            .rounded(ui(4.))
            .when(selected, |b| {
                b.bg(rgb(p.panel))
                    .shadow_sm()
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .child(label),
        )
    }
    control
}
pub(super) fn follow(e: &Workspace, cx: &Context<Workspace>, key: &'static str) -> Stateful<Div> {
    let c = e.crop.as_ref().unwrap();
    let p = palette(e.dark);
    let disabled = c.choice && c.segment_only;
    let on = c.follows && !disabled;
    button(
        cx,
        e.dark,
        key,
        "同时改变整个工程的画布比例",
        move |e, _, _| {
            if let Some(c) = e.crop.as_mut().filter(|_| !disabled) {
                c.follows = !c.follows
            }
        },
    )
    .h(ui(24.))
    .gap(ui(8.))
    .text_size(ui(10.5))
    .text_color(rgb(p.muted))
    .when(disabled, |v| v.opacity(0.5))
    .child("画布跟随")
    .child(
        div()
            .flex()
            .items_center()
            .w(ui(24.))
            .h(ui(14.))
            .px(ui(2.))
            .rounded_full()
            .bg(rgb(if on { 0x2879d8 } else { 0x9399a0 }))
            .when(on, |t| t.justify_end())
            .child(div().size(ui(10.)).rounded_full().bg(rgb(0xffffff))),
    )
}
pub(super) fn percent(e: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) {
    let Some(d) = e.crop.as_ref() else { return };
    let initial = d
        .rect
        .map(|v| ((v * 10000.).round() / 100.).to_string())
        .join(", ");
    e.prompt_text(
        "裁切 · 左、上、宽、高（%）",
        &initial,
        w,
        cx,
        |e, text| {
            if let Some(rect) = controls::crop_values(&text) {
                if let Some(c) = &mut e.crop {
                    c.rect = rect;
                    c.match_aspect();
                    c.preview = false;
                }
            } else {
                e.status = "请输入 4 个有效百分比，宽和高至少为 2%".into();
            }
        },
    )
}
impl Workspace {
    pub(in crate::workspace) fn crop_inspector(&self, cx: &Context<Self>) -> AnyElement {
        let c = self.crop.as_ref().unwrap();
        let p = palette(self.dark);
        let header = row()
            .h(ui(37.))
            .px(ui(12.))
            .border_b_1()
            .border_color(rgb(p.line))
            .font_weight(FontWeight::SEMIBOLD)
            .child(glyph("crop", 13., p.text))
            .child("裁切主画面")
            .child(div().flex_1())
            .child(
                div()
                    .text_color(rgb(p.muted))
                    .text_size(ui(10.))
                    .child(format!("第 {} 段", c.index + 1)),
            );
        let mut panel = div()
            .id("crop-inspector")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .px(ui(11.))
            .pt(ui(3.))
            .pb(ui(12.))
            .gap(ui(6.))
            .text_size(ui(11.));
        if c.choice {
            panel = panel
                .child(section("范围", "fit-preview", p))
                .child(scope(self, cx, "crop-choice"))
                .child(div().text_size(ui(10.)).text_color(rgb(p.muted)).child(
                    if c.segment_only {
                        format!("仅第 {} 段使用此裁切。", c.index + 1)
                    } else {
                        "已单独裁切的其他片段保留各自的选区。".into()
                    },
                ));
        }
        let mut options = row()
            .p(ui(2.))
            .rounded(ui(6.))
            .gap_0()
            .bg(rgb(p.well))
            .text_size(ui(10.));
        for (i, label) in ASPECTS.into_iter().enumerate() {
            options = options.child(
                button(cx, self.dark, ("crop-ratio", i), label, move |e, _, _| {
                    if let Some(c) = &mut e.crop {
                        c.choose(i);
                    }
                })
                .flex_1()
                .h(ui(21.))
                .rounded(ui(4.))
                .when(i == c.aspect, |b| {
                    b.bg(rgb(p.panel))
                        .shadow_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .child(label),
            );
        }
        panel = panel
            .child(section("比例", "fit-preview", p))
            .child(options)
            .child(section("边距", "grid", p));
        let margins = c.margins();
        for (axis, label) in ["水平", "垂直"].into_iter().enumerate() {
            let mut line = row()
                .text_color(rgb(p.muted))
                .child(div().w(ui(35.)).child(label));
            for i in [2 * axis, 2 * axis + 1] {
                let side = ["左", "右", "上", "下"][i];
                let value = margins[i];
                line = line.child(
                    button(
                        cx,
                        self.dark,
                        ("crop-inset", i),
                        "输入像素边距",
                        move |e, w, cx| {
                            e.prompt_text(
                                &format!("{side}边距（像素）"),
                                &value.to_string(),
                                w,
                                cx,
                                move |e, s| {
                                    if let Ok(px) = s.trim().parse::<u32>() {
                                        if let Some(d) = &mut e.crop {
                                            d.set_margin(i, px)
                                        }
                                    } else {
                                        e.status = "请输入非负整数".into()
                                    }
                                },
                            )
                        },
                    )
                    .h(ui(24.))
                    .flex_1()
                    .px(ui(6.))
                    .justify_between()
                    .bg(rgb(p.well))
                    .child(side)
                    .child(div().text_color(rgb(p.text)).child(value.to_string())),
                );
            }
            panel = panel.child(line)
        }
        if c.choice {
            panel = panel.child(follow(self, cx, "crop-lock").justify_between());
        }
        panel = panel
            .child(
                row()
                    .mt(ui(6.))
                    .h(ui(25.))
                    .justify_between()
                    .text_color(rgb(p.muted))
                    .child("裁切后尺寸")
                    .child(div().font_family("DejaVu Sans Mono").child(c.size_text())),
            )
            .child(
                button(
                    cx,
                    self.dark,
                    "crop-reset",
                    "还原为完整画面",
                    |e, _, _| {
                        if let Some(c) = &mut e.crop {
                            c.reset()
                        }
                    },
                )
                .w_full()
                .h(ui(26.))
                .bg(rgb(p.well))
                .gap(ui(6.))
                .child(glyph("refresh", 12., p.text))
                .child("还原"),
            )
            .child(
                div()
                    .text_color(rgb(p.muted))
                    .mt(ui(4.))
                    .text_size(ui(10.5))
                    .line_height(ui(16.))
                    .child("拖动边缘或四角调整范围，拖动框内移动选区。按住 Alt 拖动可重画。"),
            )
            .child(
                button(
                    cx,
                    self.dark,
                    "crop-percent",
                    "输入左、上、宽、高百分比",
                    percent,
                )
                .h(ui(23.))
                .text_size(ui(10.5))
                .text_color(rgb(p.blue))
                .child("输入百分比…"),
            );
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(panel)
            .into_any_element()
    }
}
