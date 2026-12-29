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
        if name.is_some() {
            self.prefs.preferred_mic.clone_from(&name);
        }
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

// RecorderSavePopover.filePage. The segmented control is always visible,
// including on a host where a codec is missing from its FFmpeg build.
impl Recorder {
    fn can_compact(&self) -> bool {
        self.prefs.source_mode == 1 && self.prefs.encoding.codec == CaptureCodec::Hevc
    }
    pub(in super::super) fn quality_extra(&self) -> f32 {
        let choices = if self.resolution_open { 3. * 34. } else { 0. };
        let compact = if self.can_compact() { 34. } else { 0. };
        42. + 36. + choices + compact
    }
    pub(super) fn capture_quality(&self, cx: &mut Context<Self>) -> Div {
        let p = palette(self.dark);
        let current = self.prefs.encoding;
        let mut codecs = row()
            .mx(px(6.))
            .my(px(4.))
            .p(px(2.))
            .h(px(34.))
            .flex_none()
            .rounded(px(8.))
            .bg(rgb(p.well));
        for (i, codec) in CaptureCodec::ALL.into_iter().enumerate() {
            let selected = codec == current.codec;
            let label = if codec == CaptureCodec::ProRes422 {
                "ProRes"
            } else {
                codec.label()
            };
            let support = self.codec_support.map(|v| v[i]);
            let description = match support {
                Some(false) => "当前 FFmpeg 不支持此录制编码",
                Some(true) => match codec {
                    CaptureCodec::H264 => "H.264 · 最高 4096 × 2304，兼容性好",
                    CaptureCodec::Hevc => "HEVC · 支持原始分辨率，软件编码占用较多 CPU",
                    CaptureCodec::ProRes422 => "ProRes 422 · 10 位编码，录制文件较大",
                },
                None => "正在检查录制编码…",
            };
            codecs = codecs.child(
                self.button(("capture-codec", i), description, Tap::Codec(codec), cx)
                    .flex_1()
                    .h(px(30.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if selected { p.text } else { p.muted }))
                    .when(selected, |b| {
                        b.bg(rgb(p.panel)).border_1().border_color(rgb(p.line))
                    })
                    .when(support != Some(true), |b| b.opacity(0.45).cursor_default())
                    .child(label),
            );
        }
        let mut view = stack().flex_none().child(codecs).child(
            self.button("resolution", "录制画质", Tap::ExpandResolution, cx)
                .h(px(36.))
                .px(px(8.))
                .gap(px(9.))
                .child(glyph("sparkle", 16., p.muted))
                .child(current.resolution.label())
                .child(spacer())
                .child(glyph(
                    if self.resolution_open {
                        "chevron-up"
                    } else {
                        "chevron-down"
                    },
                    10.,
                    p.muted,
                )),
        );
        if self.resolution_open {
            for (i, limit) in CaptureResolution::ALL.into_iter().enumerate() {
                let selected = current.resolution == limit;
                view = view.child(
                    self.button(
                        ("resolution-option", i),
                        limit.label(),
                        Tap::Resolution(limit),
                        cx,
                    )
                    .h(px(34.))
                    .ml(px(20.))
                    .px(px(8.))
                    .gap(px(9.))
                    .justify_start()
                    .child(
                        div()
                            .size(px(16.))
                            .when(selected, |v| v.child(glyph("check", 16., p.blue))),
                    )
                    .child(limit.label()),
                );
            }
        }
        if self.can_compact() {
            view = view.child(
                self.button(
                    "compact-window",
                    "仅用于 HEVC 单窗口录制。保持分辨率和帧率，压缩更强，细节可能略有损失。",
                    Tap::CompactWindow,
                    cx,
                )
                .h(px(34.))
                .px(px(8.))
                .gap(px(9.))
                .child(div().size(px(16.)).when(current.compact_window, |v| {
                    v.child(glyph("check", 16., p.blue))
                }))
                .child("窗口录制节省空间")
                .child(spacer())
                .child(secondary(
                    if current.compact_window { "开" } else { "关" },
                    p,
                )),
            );
        }
        view
    }
}
