//! Non-destructive style controls for the recorded pointer layer.
use super::*;
use crate::cursor::CursorStyle;

fn choice(
    side: &gtk::Box,
    title: &str,
    items: &[(&str, &str)],
    current: &str,
) -> gtk::ComboBoxText {
    let list = gtk::ComboBoxText::new();
    for &(id, name) in items {
        list.append(Some(id), name);
    }
    if !list.set_active_id(Some(current)) {
        list.set_active(Some(0));
    }
    field(side, title, &list);
    list
}

pub(super) fn fields(e: &Editor) {
    let side = &e.inspector;
    heading(side, "鼠标指针");
    if !e
        .project
        .sources
        .iter()
        .any(|s| s.pointer.iter().any(|p| !p.click))
    {
        side.add(&label("此项目没有独立鼠标轨迹"));
        return;
    }
    let style = &e.project.cursor;
    let check = |title: &str, active: bool| {
        let control = gtk::CheckButton::with_label(title);
        control.set_active(active);
        side.add(&control);
        control
    };
    let visible = check("显示指针", style.asset_id != "system.hidden");
    let kind = choice(
        side,
        "样式",
        &[
            ("system.automatic", "跟随系统"),
            ("system.arrow", "系统箭头"),
            ("dogsc.rounded-arrow", "圆角黑箭头"),
            ("dogsc.rounded-arrow.white", "圆角白箭头"),
            ("system.pointing-hand", "指向手势"),
            ("system.crosshair", "十字准星"),
            ("system.ibeam", "文本光标"),
            ("system.touch-dot", "触控圆点"),
            ("system.open-hand", "张开手掌"),
            ("system.closed-hand", "抓取手势"),
            ("system.not-allowed", "禁止"),
        ],
        style.hidden_style.as_deref().unwrap_or(&style.asset_id),
    );
    let size = spin(side, "大小 (倍)", style.size, 0.25, 6., 0.05, 2);
    let tilt = spin(side, "摆动强度", style.motion_tilt_strength, 2., 4., 0.1, 1);
    let hide = check("静止后隐藏", style.hide_when_idle);
    let delay = spin(side, "静止 (秒)", style.idle_delay, 0.2, 8., 0.1, 1);
    let press = check("点击时按下指针", style.presses_on_click);
    let effect = choice(
        side,
        "点击效果",
        &[
            ("ripple", "涟漪扩散"),
            ("glow", "柔和光晕"),
            ("pulse", "弹性双环"),
            ("burst", "聚焦微闪"),
            ("none", "无效果"),
        ],
        &style.click_effect_style,
    );
    let color = gtk::ColorButton::new();
    if let Ok(c) = gdk::RGBA::parse(style.click_color.as_deref().unwrap_or("#4A90FF")) {
        color.set_rgba(&c)
    }
    field(side, "点击颜色", &color);
    let opacity = spin(
        side,
        "不透明度 (%)",
        style.click_opacity * 100.,
        5.,
        100.,
        5.,
        0,
    );
    let scale = spin(side, "光圈 (倍)", style.click_scale, 0.4, 3., 0.1, 1);
    primary(&e.handle, side, "应用鼠标样式", move |e| {
        let Some(asset) = kind.active_id() else {
            return;
        };
        let Some(effect) = effect.active_id() else {
            return;
        };
        let c = color.rgba();
        let channel = |v: f64| (v * 255.).round() as u8;
        let rgb = format!(
            "#{:02X}{:02X}{:02X}",
            channel(c.red()),
            channel(c.green()),
            channel(c.blue())
        );
        e.edit(e.position, |p| {
            p.cursor = CursorStyle {
                asset_id: if visible.is_active() {
                    asset.to_string()
                } else {
                    "system.hidden".into()
                },
                hidden_style: (!visible.is_active()).then(|| asset.to_string()),
                size: size.value(),
                hide_when_idle: hide.is_active(),
                idle_delay: delay.value(),
                motion_tilt_strength: tilt.value(),
                click_effect_style: effect.to_string(),
                click_color: Some(rgb),
                click_opacity: opacity.value() / 100.,
                click_scale: scale.value(),
                presses_on_click: press.is_active(),
            };
            Ok(())
        });
    });
    side.add(&button(&e.handle, "还原默认指针", |e| {
        e.edit(e.position, |p| {
            p.cursor = CursorStyle::default();
            Ok(())
        })
    }));
}
