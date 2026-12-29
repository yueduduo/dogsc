//! RecorderInputPopover and RecorderLevelWave. The list keeps its header and
//! waveform visible while device names scroll on short displays.
use super::*;

impl Recorder {
    pub(in super::super) fn wave_height(&self) -> f32 {
        if self.prefs.mic.is_some() {
            58.
        } else {
            0.
        }
    }
    fn device_height(&self) -> f32 {
        34. * self.meter.devices().len().clamp(1, 8) as f32
    }
    pub(in super::super) fn microphone_height(&self) -> f32 {
        66. + 64. + self.device_height() + self.wave_height()
    }
    fn microphone_failed(&mut self, message: String, w: &mut Window, cx: &mut Context<Self>) {
        self.meter.stop();
        self.prefs.mic = None;
        self.persist();
        self.error(message, w, cx);
    }
    pub(super) fn select_microphone(
        &mut self,
        name: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Mic {
            return;
        }
        if let Err(e) = self.meter.select(name.as_deref()) {
            self.microphone_failed(e, w, cx);
            return;
        }
        self.status.clear();
        self.prefs.mic = name;
        self.persist();
        self.layout(w, cx);
        cx.notify();
    }
    pub(in super::super) fn tick_microphone(
        &mut self,
        now: Instant,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        if self.waiting_for_editor || self.hidden {
            self.meter.dismiss();
            return 120;
        }
        let panel = self.page == Page::Mic;
        // A WM taskbar minimize need not pass through our own hide action.
        if now >= self.meter.next_refresh && selection::visible(w) == Some(false) {
            self.meter.dismiss();
            return 500;
        }
        let result = self.meter.refresh(now, self.prefs.mic.as_deref());
        match result {
            Ok(true) => {
                if panel {
                    self.layout(w, cx);
                }
                cx.notify();
            }
            Err(e) => {
                self.microphone_failed(e, w, cx);
                return 120;
            }
            _ => (),
        }
        match self.meter.tick(now, panel) {
            Ok(true) => cx.notify(),
            Err(e) => self.microphone_failed(e, w, cx),
            _ => (),
        }
        if self.meter.monitoring() {
            50
        } else {
            120
        }
    }
    pub(super) fn level_bars(&self, height: f32) -> Div {
        let p = palette(self.dark);
        let level = self.meter.value;
        row()
            .gap(px(2.))
            .h(px(height))
            .children([0.62, 1., 0.8, 0.5].map(|response| {
                let reach = (level * 1.6 * response).min(1.);
                div()
                    .flex_none()
                    .w(px(2.5))
                    .h(px(3. + (height - 3.) * reach))
                    .rounded_full()
                    .bg(rgb(if level > 0.02 { p.blue } else { p.muted }))
            }))
    }
    fn wave(&self) -> Div {
        let p = palette(self.dark);
        let samples = &self.meter.samples;
        row()
            .h(px(40.))
            .mx(px(10.))
            .mt(px(12.))
            .mb(px(6.))
            .gap(px(2.5))
            .children(samples.iter().enumerate().map(|(index, &value)| {
                let height = (40. * (value * 1.5).min(1.)).max(2.5);
                div()
                    .flex_1()
                    .h(px(height))
                    .rounded_full()
                    .bg(rgb(if value > 0.03 { p.blue } else { p.muted }))
                    .opacity(0.35 + 0.65 * index as f32 / (samples.len() - 1) as f32)
            }))
    }
    pub(super) fn microphone_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(self.dark);
        let enabled = self.prefs.mic.is_some();
        let available = !self.meter.devices().is_empty();
        let header = row()
            .mx(px(8.))
            .h(px(32.))
            .mb(px(4.))
            .gap(px(12.))
            .child(
                self.button(
                    "toggle-mic",
                    if enabled {
                        "关闭麦克风"
                    } else {
                        "开启麦克风"
                    },
                    Tap::ToggleMic,
                    cx,
                )
                .flex_1()
                .justify_between()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(!enabled && !available, |b| b.opacity(0.45).cursor_default())
                .child("麦克风")
                .child(
                    row()
                        .w(px(30.))
                        .h(px(18.))
                        .rounded_full()
                        .px(px(2.))
                        .bg(rgb(if enabled { 0x35bd8b } else { p.muted }))
                        .when(enabled, |v| v.justify_end())
                        .child(div().size(px(14.)).bg(rgb(0xffffff)).rounded_full()),
                ),
            )
            .child(
                self.button("mic-dismiss", "关闭", Tap::Go(Page::Setup), cx)
                    .size(px(24.))
                    .rounded_full()
                    .bg(rgb(p.well))
                    .child(glyph("close", 12., p.muted)),
            );
        let mut devices = stack()
            .id("microphone-devices")
            .overflow_y_scroll()
            .max_h(self.viewport(self.device_height()));
        if !available {
            devices = devices.child(row().h(px(34.)).px(px(10.)).text_color(rgb(p.muted)).child(
                if self.meter.loading {
                    "正在查找麦克风…"
                } else {
                    "未发现设备"
                },
            ));
        }
        for (i, device) in self.meter.devices().iter().enumerate() {
            let id = device.clone();
            let checked = Some(device) == self.prefs.mic.as_ref();
            devices =
                devices.child(
                    row()
                        .id(("mic-device", i))
                        .h(px(34.))
                        .px(px(8.))
                        .gap(px(10.))
                        .flex_none()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgb(p.wash)))
                        .when(device.chars().count() > 24, |row| {
                            row.tooltip(controls::tooltip(device, self.dark))
                        })
                        .child(
                            div()
                                .size(px(16.))
                                .flex_none()
                                .when(checked, |v| v.child(glyph("check", 16., p.blue))),
                        )
                        .child(div().flex_1().truncate().child(device.clone()))
                        // Bind the chosen ID at render time, not a mutable row index.
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.select_microphone(Some(id.clone()), w, cx)
                        })),
                );
        }
        self.card(290.)
            .px(px(11.))
            .py(px(13.))
            .child(header)
            .child(devices)
            .when(enabled, |v| v.child(self.wave()))
            .into_any_element()
    }
}
