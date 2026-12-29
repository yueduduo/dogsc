//! GPUI controls for the non-destructive pointer layer.
//! All parameters map straight into Project::cursor and share rendering with export.
use super::*;
use crate::cursor::CursorStyle;
use std::sync::OnceLock;

const STYLES: [(&str, &str); 11] = [
    ("system.automatic", "自动"),
    ("dogsc.rounded-arrow", "圆角黑"),
    ("dogsc.rounded-arrow.white", "圆角白"),
    ("system.arrow", "箭头"),
    ("system.pointing-hand", "手势"),
    ("system.ibeam", "文本"),
    ("system.crosshair", "十字"),
    ("system.touch-dot", "圆点"),
    ("system.open-hand", "张手"),
    ("system.closed-hand", "抓取"),
    ("system.not-allowed", "禁止"),
];

const EFFECTS: [(&str, &str); 5] = [
    ("none", "无"),
    ("ripple", "涟漪"),
    ("glow", "光晕"),
    ("pulse", "双环"),
    ("burst", "微闪"),
];

const CLICK_COLORS: [&str; 6] = [
    "#4A90FF", "#FF5A5F", "#F5A623", "#22C55E", "#A855F7", "#FFFFFF",
];

fn preview_for(asset_id: &str) -> Option<Arc<RenderImage>> {
    static CACHE: OnceLock<HashMap<&'static str, Option<Arc<RenderImage>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        let mut map = HashMap::new();
        for &(id, _) in &STYLES {
            let rendered = crate::cursor::preview_image(id, 48).and_then(|bytes| {
                let image = image::RgbaImage::from_raw(48, 48, bytes)?;
                Some(Arc::new(RenderImage::new([image::Frame::new(image)])))
            });
            map.insert(id, rendered);
        }
        map
    });
    cache.get(asset_id).cloned().flatten()
}

impl Ui<'_, '_> {
    pub(super) fn cursor_controls(&self, p: &Project) -> Div {
        let style = &p.cursor;
        let visible = style.asset_id != "system.hidden";
        let current_asset = style.hidden_style.as_deref().unwrap_or(&style.asset_id);
        let has_track = p
            .sources
            .iter()
            .any(|s| s.pointer.iter().any(|sample| !sample.click));
        let mut fields = column()
            .gap(ui(6.))
            .child(self.switch("显示指针", visible, |p| {
                if p.cursor.asset_id == "system.hidden" {
                    p.cursor.asset_id = p
                        .cursor
                        .hidden_style
                        .take()
                        .unwrap_or_else(|| "system.automatic".into());
                } else {
                    let prev = std::mem::replace(&mut p.cursor.asset_id, "system.hidden".into());
                    p.cursor.hidden_style = Some(prev);
                }
            }));
        if !has_track {
            fields = fields.child(
                div()
                    .text_size(ui(9.5))
                    .text_color(rgb(self.p.muted))
                    .child("此项目没有独立鼠标轨迹，设置仍会随工程保存。"),
            );
        }
        if !visible {
            return fields;
        }
        let mut grid = column().gap(ui(4.));
        for (row_idx, chunk) in STYLES.chunks(3).enumerate() {
            let mut line = row().gap(ui(4.)).w_full();
            for (col_idx, &(id, label)) in chunk.iter().enumerate() {
                let selected = current_asset == id;
                let border = if selected { self.p.blue } else { self.p.line };
                let bg = if selected { self.p.wash } else { self.p.well };
                let fg = if selected { self.p.blue } else { self.p.text };
                let preview = preview_for(id)
                    .map(|icon| img(icon).size(ui(18.)).object_fit(ObjectFit::Contain));
                line = line.child(
                    self.button(("cursor-asset", row_idx * 3 + col_idx), move |e, _, _| {
                        e.edit(|p| {
                            p.cursor.asset_id = id.into();
                            p.cursor.hidden_style = None;
                            Ok(())
                        });
                    })
                    .flex_1()
                    .min_w_0()
                    .h(ui(44.))
                    .flex_col()
                    .gap(ui(2.))
                    .px(ui(3.))
                    .py(ui(4.))
                    .rounded(ui(7.))
                    .bg(rgb(bg))
                    .border_1()
                    .border_color(rgb(border))
                    .children(preview)
                    .child(text(label).text_size(ui(9.)).text_color(rgb(fg))),
                );
            }
            for _ in chunk.len()..3 {
                line = line.child(div().flex_1().min_w_0());
            }
            grid = grid.child(line);
        }
        fields = fields
            .child(self.label("指针样式"))
            .child(grid)
            .child(self.slider(
                "pointer",
                "光标大小",
                style.size * 100.,
                (25., 600.),
                |p, v| p.cursor.size = v / 100.,
            ))
            .child(self.slider(
                "cursor-tilt",
                "摆动强度",
                style.motion_tilt_strength * 100.,
                (200., 400.),
                |p, v| p.cursor.motion_tilt_strength = v / 100.,
            ))
            .child(self.switch("空闲时隐藏光标", style.hide_when_idle, |p| {
                p.cursor.hide_when_idle = !p.cursor.hide_when_idle
            }));
        if style.hide_when_idle {
            fields = fields.child(self.slider(
                "cursor-idle-delay",
                "静止延迟",
                style.idle_delay * 10.,
                (2., 80.),
                |p, v| p.cursor.idle_delay = v / 10.,
            ));
        }
        let effect_index = EFFECTS
            .iter()
            .position(|(id, _)| *id == style.click_effect_style)
            .unwrap_or(0);
        fields = fields
            .child(self.line())
            .child(self.switch("点击按压", style.presses_on_click, |p| {
                p.cursor.presses_on_click = !p.cursor.presses_on_click
            }))
            .child(self.label("点击效果"))
            .child(self.segment(
                "cursor-click-effect",
                &["无", "涟漪", "光晕", "双环", "微闪"],
                effect_index,
                |e, idx| {
                    e.edit(|p| {
                        p.cursor.click_effect_style = EFFECTS[idx].0.into();
                        Ok(())
                    });
                },
            ));
        if style.click_effect_style != "none" {
            let active_hex = style.click_color.as_deref().unwrap_or("#4A90FF");
            let mut swatches = row().gap(ui(5.)).flex_1().justify_end();
            for (i, &hex) in CLICK_COLORS.iter().enumerate() {
                let ink = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0x4a90ff);
                let chosen = active_hex.eq_ignore_ascii_case(hex);
                let ring = if chosen { self.p.blue } else { self.p.line };
                swatches = swatches.child(
                    self.button(("cursor-color", i), move |e, _, _| {
                        e.edit(|p| {
                            p.cursor.click_color = Some(hex.into());
                            Ok(())
                        });
                    })
                    .size(ui(18.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(ring))
                    .child(
                        div()
                            .size(ui(12.))
                            .rounded_full()
                            .bg(rgb(ink))
                            .border_1()
                            .border_color(rgba(0x00000022)),
                    ),
                );
            }
            fields = fields
                .child(self.property("点击颜色").child(swatches))
                .child(self.slider(
                    "cursor-click-opacity",
                    "不透明度",
                    style.click_opacity * 100.,
                    (5., 100.),
                    |p, v| p.cursor.click_opacity = v / 100.,
                ))
                .child(self.slider(
                    "cursor-click-scale",
                    "光圈大小",
                    style.click_scale * 100.,
                    (40., 300.),
                    |p, v| p.cursor.click_scale = v / 100.,
                ));
        }
        fields.child(row().justify_end().child(self.command(
            "cursor-reset",
            "还原默认指针",
            |e, _, _| {
                if e.project.cursor != CursorStyle::default() {
                    e.edit(|p| {
                        p.cursor = CursorStyle::default();
                        Ok(())
                    });
                }
            },
        )))
    }
}
