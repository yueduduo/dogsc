use super::*;

impl SettingsView {
    pub(super) fn group(&self, title: &str) -> Div {
        let p = palette(self.dark);
        div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .mt(px(12.))
            .gap(px(12.))
            .when(!title.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .mt(px(5.))
                        .pb(px(7.))
                        .border_b_1()
                        .border_color(rgb(p.line))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(localized(title)),
                )
            })
    }
    pub(super) fn row(&self, title: &str, detail: &str, control: impl IntoElement) -> Div {
        let p = palette(self.dark);
        div()
            .flex_none()
            .flex()
            .items_center()
            .w_full()
            .gap(px(12.))
            .min_h(px(24.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .text_color(rgb(if self.dark { 0xcfd4db } else { 0x3c424b }))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(localized(title)),
                    )
                    .when(!detail.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .line_height(px(16.))
                                .text_color(rgb(p.muted))
                                .child(localized(detail)),
                        )
                    }),
            )
            .child(control)
    }
    pub(super) fn note(&self, text: impl Into<String>) -> Div {
        div()
            .flex_none()
            .mt(px(7.))
            .text_size(px(11.5))
            .line_height(px(17.))
            .text_color(rgb(palette(self.dark).muted))
            .child(localized(&text.into()))
    }
    pub(super) fn toggle(
        &self,
        id: &'static str,
        on: bool,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .flex_none()
            .flex()
            .items_center()
            .w(px(31.))
            .h(px(18.))
            .px(px(2.))
            .rounded_full()
            .bg(rgb(if on {
                palette(self.dark).blue
            } else if self.dark {
                0x363637
            } else {
                0xdcddde
            }))
            .when(on, |d| d.justify_end())
            .cursor_pointer()
            .hover(|d| d.opacity(0.84))
            .child(
                div()
                    .size(px(14.))
                    .rounded_full()
                    .bg(rgb(on_accent(self.dark && on)))
                    .shadow_sm(),
            )
            .on_click(cx.listener(move |s, _, w, cx| {
                action(s, w, cx);
                cx.notify()
            }))
            .into_any_element()
    }
    pub(super) fn choices(
        &self,
        id: &'static str,
        labels: &[&str],
        selected: usize,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        let p = palette(self.dark);
        let action = std::rc::Rc::new(action);
        let mut row = div()
            .flex_none()
            .flex()
            .items_center()
            .bg(rgb(if self.dark { 0x090909 } else { 0xebebeb }))
            .rounded(px(9.))
            .p(px(2.));
        let min = match id {
            "reasoning-effort" if labels.len() <= 7 => 47.,
            "record-rate" => 64.,
            "record-countdown" => 52.,
            "overview-delay" => 71.,
            "overview-quality" => 81.,
            _ => 4.,
        };
        for (i, label) in labels.iter().enumerate() {
            let action = action.clone();
            row = row.child(
                div()
                    .id((id, i))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .items_center()
                    .min_w(px(min - 4.))
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .when(i == selected, |d| {
                        d.bg(rgb(if self.dark { 0x282828 } else { 0xffffff }))
                            .shadow_sm()
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(i != selected, |d| {
                        d.text_color(rgb(p.muted))
                            .hover(|d| d.text_color(rgb(p.text)))
                    })
                    .child(localized(label))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        action(s, i, w, cx);
                        cx.notify()
                    })),
            )
        }
        row
    }
    pub(super) fn button(
        &self,
        id: &'static str,
        label: &str,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = palette(self.dark);
        div()
            .id(id)
            .flex_none()
            .flex()
            .gap(px(6.))
            .items_center()
            .justify_center()
            .h(px(32.))
            .px(px(12.))
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .bg(rgb(p.well))
            .rounded(px(8.))
            .when(id == "replay-intro", |d| {
                d.child(glyph("replay", 16., p.text))
            })
            .hover(|d| d.bg(rgb(p.line)))
            .cursor_pointer()
            .child(localized(label))
            .on_click(cx.listener(move |s, _, w, cx| {
                action(s, w, cx);
                cx.notify()
            }))
            .into_any_element()
    }
    pub(super) fn action_link(
        &self,
        id: &'static str,
        label: &str,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .flex_none()
            .text_size(px(12.))
            .text_color(rgb(palette(self.dark).blue))
            .cursor_pointer()
            .hover(|d| d.underline())
            .child(localized(label))
            .on_click(cx.listener(move |s, _, w, cx| {
                action(s, w, cx);
                cx.notify()
            }))
            .into_any_element()
    }
}
