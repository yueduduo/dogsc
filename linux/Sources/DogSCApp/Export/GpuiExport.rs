//! GPUI export sheet. Only a project snapshot and encoder options cross
//! into the worker thread. The live workspace stays editable in the background.
use super::*;
use crate::editor::export_views::{preview::Player, settings::*};
use crate::export::{export_editor as export, ExportOptions, VideoSettings};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, LazyLock,
    },
    time::Instant,
};

#[path = "EditorExportPreparation.rs"]
mod preparation;
use preparation::Preparation;

#[path = "EditorExportPreferencesPanel.rs"]
mod preference_panel;
#[path = "EditorExportPreferences.rs"]
mod preferences;
use preferences::{Choice, Draft};

#[derive(Default)]

pub(super) struct ExportState {
    pub(super) visible: bool,
    project: Option<Project>,
    selected: Option<usize>,
    offset: f64,
    hover_origin: Option<f64>,
    options: ExportOptions,
    hevc: bool,
    dir: PathBuf,
    name: String,
    mix: bool,
    error: String,
    job: Option<Worker>,
    preparation: Preparation,
    reused: f64,
    fraction: f64,
    finished: Option<PathBuf>,
    elapsed: f64,
    size: u64,
    player: Option<Player>,
    frame: Option<Arc<RenderImage>>,
    current: f64,
    support: bool,
    scroll: ScrollHandle,
    preferences: Option<Draft>,
    tiles: [Option<Arc<RenderImage>>; 6],
}

/// Sheet dimensions are in design points. Keep the original two-column
/// arrangement as long as both columns fit, even on a short display.
#[derive(Clone, Copy)]
struct SheetLayout {
    width: f32,
    height: f32,
    stacked: bool,
    preview: f32,
}

impl SheetLayout {
    const HEADER: f32 = 44.;
    const FOOTER: f32 = 66.;
    const OPTIONS: f32 = 420.;

    fn new(viewport_width: f32, viewport_height: f32) -> Self {
        let mut width = (viewport_width - 24.).clamp(344., 760.);
        let stacked = width < 676.;
        if stacked {
            width = width.min(438.);
        }
        Self {
            width,
            height: (viewport_height - 16.).clamp(236., 562.),
            stacked,
            preview: width - if stacked { 44. } else { 366. },
        }
    }

    fn body(self) -> f32 {
        self.height - Self::HEADER - Self::FOOTER
    }

    fn padding(self) -> f32 {
        if self.stacked {
            16.
        } else {
            ((self.body() - Self::OPTIONS) * 0.5).clamp(4., 16.)
        }
    }

    fn scrollable(self) -> bool {
        self.stacked || self.body() < Self::OPTIONS + self.padding() * 2.
    }
}

/// Both hover previews and the finished player's scrub bar use their
/// actual measured bounds, including scroll, window and UI scale.
fn pointer_fraction(bounds: Bounds<Pixels>, x: Pixels) -> f64 {
    f64::from(((x - bounds.origin.x) / bounds.size.width.max(px(1.))).clamp(0., 1.))
}

enum Update {
    Progress(f64),
    Reused(f64),
    Finished(crate::project::Result<()>),
}
struct Worker {
    started: Instant,
    path: PathBuf,
    stop: Arc<AtomicBool>,
    updates: mpsc::Receiver<Update>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The encoder owns the FFmpeg child and its temporary directory.
        // Wait for kill + wait and cleanup before GPUI can quit the process.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl ExportState {
    fn show_editor(&mut self, project: Project, selected: Option<usize>, offset: f64) {
        if self.job.is_some() || self.finished.is_some() {
            self.visible = true;
            return;
        }
        let folder = settings::editor::export_directory();
        if let Ok(path) = &folder {
            self.dir = path.clone();
        }
        self.show(project, selected, offset);
        if let Err(error) = folder {
            self.error = error;
        }
    }

    fn show(&mut self, p: Project, selected: Option<usize>, offset: f64) {
        self.visible = true;
        self.scroll.set_offset(Default::default());
        if self.job.is_some() || self.finished.is_some() {
            return;
        }
        // Output kind is local to this sheet. It must never overwrite the
        // project's video codec when exporting a mix and reopening the sheet.
        let audio = self.audio();
        self.options = p.export_settings.options();
        if audio {
            self.options.codec = "aac".into();
        }
        self.hevc = p.export_settings.hevc;
        self.selected = selected;
        self.offset = offset;
        if !self.dir.is_dir() {
            self.dir = [glib::UserDirectory::Desktop, glib::UserDirectory::Videos]
                .into_iter()
                .filter_map(glib::user_special_dir)
                .find(|d| d.is_dir())
                .unwrap_or_else(glib::home_dir);
        }
        let base =
            selected.map_or_else(|| p.title.clone(), |i| format!("{}-片段{}", p.title, i + 1));
        self.name = suggest(&self.dir, &base, extension(&self.options));
        self.error.clear();
        self.mix = has_mix(&p);
        self.project = Some(p);
    }

    fn audio(&self) -> bool {
        self.options.codec == "aac"
    }

    fn destination(&self) -> crate::project::Result<PathBuf> {
        if self.audio() && !self.mix {
            return Err("当前剪辑没有可导出的声音。".into());
        }
        destination(&self.dir, &self.name, extension(&self.options))
    }

    fn start(&mut self) {
        if self.job.is_some() || self.finished.is_some() {
            return;
        }
        let Some(project) = self.project.clone() else {
            return;
        };
        let path = match self.destination() {
            Ok(v) => v,
            Err(e) => {
                self.error = e;
                return;
            }
        };
        self.error.clear();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let options = self.options.clone();
        let output = path.clone();
        let (tx, updates) = mpsc::channel();
        self.fraction = 0.;
        self.elapsed = 0.;
        self.reused = 0.;
        let idle = self.preparation.take_worker();
        let complete_video = self.selected.is_none() && !self.audio();
        match std::thread::Builder::new()
            .name("dogsc-export".into())
            .spawn(move || {
                use crate::export::prepared::{Pass, Task, Vault};
                // Await the cancelled idle encoder off the window thread.
                drop(idle);
                let progress = |f| {
                    let _ = tx.send(Update::Progress(f));
                };
                let result = if complete_video {
                    let vault = Vault::automatic();
                    let duration = project.duration();
                    let pass = Pass {
                        task: if Preparation::enabled() {
                            Task::Deliver
                        } else {
                            Task::ReuseOnly
                        },
                        vault: Some(&vault),
                        covered: &|span| {
                            if span.reused {
                                let _ = tx.send(Update::Reused((span.end - span.start) / duration));
                            }
                        },
                    };
                    pass.run(&project, &options, Some(&output), &progress, &cancel)
                } else {
                    export(&project, &output, &options, progress, &cancel)
                };
                let _ = tx.send(Update::Finished(result));
            }) {
            Ok(thread) => {
                self.scroll.set_offset(Default::default());
                self.job = Some(Worker {
                    started: Instant::now(),
                    path,
                    stop,
                    updates,
                    thread: Some(thread),
                })
            }
            Err(e) => self.error = e.to_string(),
        }
    }

    fn poll(&mut self) -> Option<String> {
        let job = self.job.as_ref()?;
        self.elapsed = job.started.elapsed().as_secs_f64();
        let result = loop {
            match job.updates.try_recv() {
                Ok(Update::Reused(fraction)) => self.reused += fraction,
                Ok(Update::Progress(v)) => self.fraction = v.clamp(0., 0.99),
                Ok(Update::Finished(result)) => break result,
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => break Err("导出任务意外停止。".into()),
            }
        };
        let job = self.job.take()?;
        self.scroll.set_offset(Default::default());
        match result {
            Ok(()) => {
                self.size = job.path.metadata().map(|v| v.len()).unwrap_or_default();
                self.finished = Some(job.path.clone());
                self.fraction = 1.;
                let reused = if self.reused > 0. {
                    format!(" · 已复用 {:.0}% 画面", self.reused * 100.)
                } else {
                    String::new()
                };
                Some(format!("导出完成{reused} · {}", job.path.display()))
            }
            Err(e) => {
                self.error = e.clone();
                Some(e)
            }
        }
    }

    fn dismiss(&mut self) {
        if self.support {
            self.support = false;
            return;
        }
        self.visible = false;
        if self.job.is_none() {
            self.project = None;
            self.finished = None;
            self.player = None;
            self.current = 0.;
            self.error.clear();
        }
    }

    fn poll_player(&mut self, window: &mut Window) {
        let Some(path) = &self.finished else { return };
        if self.player.is_none() && self.error.is_empty() {
            match Player::open(path) {
                Ok(v) => self.player = Some(v),
                Err(e) => self.error = e,
            }
        }
        let Some(player) = &mut self.player else {
            return;
        };
        match player.poll() {
            Ok(Some(t)) => {
                self.current = t;
                if let Some(frame) = player.frame().and_then(preview_image) {
                    if let Some(old) = self.frame.replace(frame) {
                        release_image(window, old);
                    }
                }
            }
            Ok(None) => {}
            Err(e) => {
                self.error = e;
                self.player = None;
            }
        }
    }
}

// Cairo RGB24 uses native BGRx on little endian Linux. GPUI takes BGRA.
fn preview_image(source: cairo::ImageSurface) -> Option<Arc<RenderImage>> {
    let (sw, sh) = (source.width() as f64, source.height() as f64);
    let scale = (788. / sw).min(444. / sh).min(1.);
    let (w, h) = (
        (sw * scale).round().max(1.) as i32,
        (sh * scale).round().max(1.) as i32,
    );
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    {
        let cr = cairo::Context::new(&surface).ok()?;
        cr.scale(w as f64 / sw, h as f64 / sh);
        cr.set_source_surface(&source, 0., 0.).ok()?;
        // Keep opaque boundary pixels opaque during downsampling.
        cr.source().set_extend(cairo::Extend::Pad);
        cr.paint().ok()?;
    }
    let data = surface.data().ok()?.to_vec();
    let img = ::image::RgbaImage::from_raw(w as u32, h as u32, data)?;
    Some(Arc::new(RenderImage::new(vec![::image::Frame::new(img)])))
}

impl Workspace {
    pub(super) fn exporting(&self) -> bool {
        self.export.job.is_some()
    }

    pub(super) fn stop_export(&mut self) {
        drop(self.export.preparation.take_worker());
        drop(self.export.job.take());
    }

    fn restore_export_playhead(&mut self) {
        if let Some(at) = self.export.hover_origin.take() {
            self.seek(at);
        }
    }

    pub(super) fn begin_export(&mut self) {
        if !self.apply_preferences() {
            return;
        }
        if self.playing {
            self.toggle_play();
        }
        self.export.show_editor(self.project.clone(), None, 0.);
    }

    pub(super) fn begin_selected_export(&mut self) {
        if !self.apply_preferences() {
            return;
        }
        if self.playing {
            self.toggle_play();
        }
        let i = self.index();
        let offset = self.project.segments[..i].iter().map(|s| s.length()).sum();
        let mut selection = self.project.clone();
        selection.rebuild(vec![(i, selection.segments[i].clone())]);
        self.export.show_editor(selection, Some(i), offset);
    }

    pub(super) fn export_key(&mut self, key: &str) -> bool {
        if self.export.preferences.is_some() {
            match key {
                "escape" => self.export.preferences = None,
                "enter" => {
                    self.apply_preferences();
                }
                _ => return false,
            }
            return true;
        }

        if !self.export.visible {
            return false;
        }
        if matches!(key, "escape" | "enter") {
            self.restore_export_playhead();
        }
        match key {
            "escape" => self.export.dismiss(),
            "enter"
                if self.export.support
                    || self.export.finished.is_some()
                    || self.export.job.is_some() =>
            {
                self.export.dismiss()
            }
            "enter" => self.export.start(),
            "pageup" | "pagedown" | "home" | "end" if !self.export.support => {
                let scroll = &self.export.scroll;
                let max = scroll.max_offset().height;
                let step = scroll.bounds().size.height * 0.85;
                let y = match key {
                    "pageup" => scroll.offset().y + step,
                    "pagedown" => scroll.offset().y - step,
                    "end" => -max,
                    _ => px(0.),
                };
                scroll.set_offset(point(px(0.), y.clamp(-max, px(0.))));
            }
            _ => {}
        }
        true
    }

    pub(super) fn export_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.export.preparation.tick(
            &self.project,
            &self.revision,
            self.export.preferences.as_ref().map(|d| d.settings),
            self.playing
                || self.timeline.skim.is_some()
                || self.crop.is_some()
                || self.typing
                || self.export.job.is_some(),
        );
        if self.export.preferences.is_some() {
            return self.export_preference_view(window, cx);
        }
        for frame in self.export.tiles.iter_mut().filter_map(Option::take) {
            release_image(window, frame);
        }
        if let Some(message) = self.export.poll() {
            if self.export.finished.is_some() {
                settings::editor::play_completion();
            }
            self.status = message;
        }
        if self.export.job.is_some() {
            window.request_animation_frame();
        }
        if self.export.finished.is_none() {
            if let Some(old) = self.export.frame.take() {
                release_image(window, old);
            }
        }
        if !self.export.visible {
            return Empty.into_any_element();
        }
        self.export.poll_player(window);
        if self.export.player.is_some() {
            window.request_animation_frame();
        }
        let colors = palette(self.dark);
        let Some(project) = self.export.project.as_ref() else {
            return Empty.into_any_element();
        };
        let done = self.export.finished.is_some();
        let running = self.export.job.is_some();
        let viewport = window.viewport_size();
        let height = f32::from(viewport.height) / zoom();
        let sheet = SheetLayout::new(f32::from(viewport.width) / zoom(), height);
        let title = if !done && !running && self.export.selected.is_some() {
            "导出选区"
        } else {
            "导出"
        };
        let header = row(8.)
            .flex_none()
            .h(ui(SheetLayout::HEADER))
            .pt(ui(16.))
            .pl(ui(22.))
            .pr(ui(16.))
            .justify_between()
            .child(txt(title, 17., colors.text).font_weight(FontWeight::SEMIBOLD))
            .when(sheet.scrollable(), |header| {
                header.child(txt("滚动查看更多", 12., colors.muted))
            })
            .child(
                control("export-close", "", "close", colors, false, cx, |s, _, _| {
                    s.export.dismiss()
                })
                .size(ui(28.))
                .p_0()
                .rounded_full(),
            );
        let right = if running || done {
            self.export_status(project, colors, cx)
        } else {
            self.export_options(project, colors, cx)
        };
        let columns = if sheet.stacked {
            col(16.)
        } else {
            row(22.).items_start()
        };
        let content = columns
            .flex_none()
            .w_full()
            .px(ui(22.))
            .py(ui(sheet.padding()))
            .child(self.export_preview(project, colors, sheet.preview, cx))
            .child(
                div()
                    .w(ui(if sheet.stacked { sheet.preview } else { 300. }))
                    .flex_none()
                    .h(ui(SheetLayout::OPTIONS))
                    .child(right),
            );
        let scroll = col(0.)
            .id("export-scroll")
            .w_full()
            .flex_none()
            .h(ui(sheet.body()))
            .overflow_y_scroll()
            .track_scroll(&self.export.scroll)
            .child(content);
        let panel = col(0.)
            .flex_none()
            .w(ui(sheet.width))
            .h(ui(sheet.height))
            .rounded(ui(16.))
            .bg(rgb(colors.panel))
            .shadow_xl()
            .overflow_hidden()
            .child(header)
            .child(scroll)
            .child(self.export_footer(project, colors, sheet.stacked, cx));
        let mut backdrop = div()
            .id("export-sheet")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x16191e50))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(panel);
        if self.export.support {
            let photo_h = (height - 100.).clamp(110., 390.);
            static PHOTO: LazyLock<Arc<Image>> = LazyLock::new(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Jpeg,
                    include_bytes!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../Resources/Support/AppreciationCode.jpg"
                    ))
                    .to_vec(),
                ))
            });
            backdrop = backdrop.child(
                div()
                    .id("support-image")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x00000077))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        col(12.)
                            .p(ui(14.))
                            .rounded(ui(12.))
                            .bg(rgb(colors.panel))
                            .child(
                                img(PHOTO.clone())
                                    .w(ui(photo_h * 340. / 390.))
                                    .h(ui(photo_h))
                                    .object_fit(ObjectFit::Contain),
                            )
                            .child(control(
                                "hide-support",
                                "关闭",
                                "",
                                colors,
                                true,
                                cx,
                                |s, _, _| s.export.support = false,
                            )),
                    ),
            );
        }
        backdrop.into_any_element()
    }
}

fn middle_ellipsis(value: &str, limit: usize) -> String {
    let cost = |c: char| if c.is_ascii() { 1 } else { 2 };
    if value.chars().map(cost).sum::<usize>() <= limit {
        return value.into();
    }
    let mut left = String::new();
    let mut right = String::new();
    let mut remaining = limit / 2 - 1;
    for c in value.chars() {
        if cost(c) > remaining {
            break;
        }
        left.push(c);
        remaining -= cost(c);
    }
    let mut remaining = limit / 2 - 1;
    for c in value.chars().rev() {
        if cost(c) > remaining {
            break;
        }
        right.insert(0, c);
        remaining -= cost(c);
    }
    format!("{left}…{right}")
}

fn row(gap: f32) -> Div {
    div().flex().flex_row().items_center().gap(ui(gap))
}
fn col(gap: f32) -> Div {
    div().flex().flex_col().gap(ui(gap))
}
fn txt(s: impl Into<SharedString>, size: f32, ink: u32) -> Div {
    div()
        .text_size(ui(size))
        .line_height(ui(size + 4.))
        .text_color(rgb(ink))
        .whitespace_nowrap()
        .child(s.into())
}

fn control(
    id: &'static str,
    title: &'static str,
    name: &'static str,
    c: Palette,
    primary: bool,
    cx: &Context<Workspace>,
    action: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> Stateful<Div> {
    let ink = if primary {
        if c.blue > 0x7fffff {
            0x09182f
        } else {
            0xffffff
        }
    } else {
        c.text
    };
    let mut b = row(6.)
        .id(id)
        .cursor_pointer()
        .justify_center()
        .h(ui(32.))
        .px(ui(12.))
        .rounded(ui(8.))
        .bg(rgb(if primary { c.blue } else { c.well }))
        .hover(|s| s.opacity(0.8))
        .on_click(cx.listener(move |s, _, w, cx| {
            s.restore_export_playhead();
            action(s, w, cx);
            cx.notify();
        }));
    if !name.is_empty() {
        b = b.child(glyph(name, if primary { 16. } else { 13. }, ink));
    }
    if !title.is_empty() {
        b = b.child(txt(title, 13., ink).font_weight(FontWeight::MEDIUM));
    }
    b
}

fn choices(
    choice: Choice,
    settings: VideoSettings,
    saved_rate: Option<u32>,
    c: Palette,
    cx: &Context<Workspace>,
) -> Div {
    let compact = saved_rate.is_some();
    let (id, labels, current) =
        choice.values(settings, saved_rate.unwrap_or(settings.frame_rate), compact);
    let mut group = row(0.)
        .w_full()
        .h(ui(if compact { 28. } else { 32. }))
        .p(ui(3.))
        .rounded(ui(8.))
        .bg(rgb(c.well));
    for (i, title) in labels.iter().enumerate() {
        let selected = i == current;
        group = group.child(
            row(0.)
                .id((id, i))
                .flex_1()
                .h_full()
                .justify_center()
                .rounded(ui(6.))
                .when(selected, |el| el.bg(rgb(c.panel)).shadow_sm())
                .cursor_pointer()
                .child(
                    txt(
                        *title,
                        if compact { 12. } else { 13.5 },
                        if selected { c.text } else { c.muted },
                    )
                    .font_weight(FontWeight::MEDIUM),
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.choose_video_option(choice, i);
                    cx.notify();
                })),
        );
    }
    group
}

fn section(title: &str, hint: String, c: Palette) -> Div {
    col(6.).child(
        row(4.)
            .w_full()
            .justify_between()
            .h(ui(16.))
            .child(txt(title.to_owned(), 12.5, c.muted))
            .child(txt(
                hint,
                11.5,
                if title == "画质" || title == "文件" {
                    c.text
                } else {
                    c.muted
                },
            )),
    )
}

impl Workspace {
    fn export_options(&self, p: &Project, c: Palette, cx: &Context<Self>) -> AnyElement {
        let s = &self.export;
        let o = &s.options;
        let audio = s.audio();
        let mut cards = row(8.).w_full().h(ui(56.));
        for (id, title, hint, name, is_audio) in [
            (
                "export-video-card",
                "视频",
                "画面和混音 · MP4",
                "export-video",
                false,
            ),
            (
                "export-sound-card",
                "仅声音",
                "剪辑后的混音 · M4A",
                "export-audio",
                true,
            ),
        ] {
            let selected = audio == is_audio;
            let ink = if selected { c.blue } else { c.text };
            cards = cards.child(
                col(2.)
                    .id(id)
                    .flex_1()
                    .h_full()
                    .justify_center()
                    .px(ui(11.))
                    .rounded(ui(12.))
                    .border_1()
                    .border_color(rgb(if selected { c.blue } else { c.line }))
                    .when(selected, |el| el.bg(rgb(c.wash)))
                    .cursor_pointer()
                    .child(
                        row(6.)
                            .child(glyph(name, 13., ink))
                            .child(txt(title, 13.5, ink).font_weight(FontWeight::MEDIUM)),
                    )
                    .child(txt(hint, 11.5, c.muted))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let x = &mut s.export;
                        x.options.codec = if is_audio {
                            "aac"
                        } else if x.hevc {
                            "hevc"
                        } else {
                            "h264"
                        }
                        .into();
                        x.error.clear();
                        cx.notify();
                    })),
            );
        }
        let mut body = col(15.)
            .w_full()
            .child(section("导出", String::new(), c).child(cards));
        let approx = format!("约 {}", bytes(estimate(p, o, s.mix)));
        if audio {
            body = body.child(
                div()
                    .text_size(ui(12.5))
                    .text_color(rgb(c.muted))
                    .child("将时间线上启用的声音混合为一个 M4A 文件。"),
            );
        } else {
            let picker = |choice| choices(choice, p.export_settings, None, c, cx);
            let heights = picker(Choice::Resolution);
            let rate = picker(Choice::Rate);
            let codec = picker(Choice::Codec);
            let quality_group = picker(Choice::Quality);
            let fps_note = if o.fps == 30 { "更小" } else { "更流畅" };
            let codec_note = if s.hevc { "更省空间" } else { "兼容好" };
            let mut saving = String::new();
            if s.hevc {
                let mut h264 = o.clone();
                h264.codec = "h264".into();
                let original = estimate(p, &h264, s.mix);
                if original > estimate(p, o, s.mix) {
                    saving = format!(
                        "预计省约 {:.0}%   ",
                        100. - 100. * estimate(p, o, s.mix) as f64 / original as f64
                    );
                }
            }
            body = body
                .child(section("分辨率", String::new(), c).child(heights))
                .child(
                    row(10.)
                        .w_full()
                        .child(section("帧率", fps_note.into(), c).w(ui(122.)).child(rate))
                        .child(section("编码", codec_note.into(), c).flex_1().child(codec)),
                )
                .child(
                    section("画质", format!("{saving}{approx}"), c)
                        .child(quality_group)
                        .child(txt(QUALITY[quality(o.crf)].2, 11.5, c.muted)),
                );
        }
        let filename = row(5.)
            .id("export-filename")
            .cursor_pointer()
            .w_full()
            .h(ui(34.))
            .px(ui(10.))
            .bg(rgb(c.well))
            .rounded(ui(8.))
            .child(
                txt(middle_ellipsis(&s.name, 32), 13.5, c.text)
                    .flex_1()
                    .truncate(),
            )
            .child(txt(format!(".{}", extension(o)), 14., c.muted))
            .child(glyph("export-file", 13., c.muted))
            .on_click(cx.listener(|s, _, window, cx| {
                let initial = s.export.name.clone();
                s.prompt_text("文件名", &initial, window, cx, |s, mut name| {
                    name = name.trim().to_owned();
                    if [".mp4", ".m4a"]
                        .iter()
                        .any(|e| name.to_ascii_lowercase().ends_with(e))
                    {
                        name.truncate(name.len() - 4);
                    }
                    s.export.name = name;
                    s.export.error.clear();
                });
            }));
        let folder = s
            .dir
            .file_name()
            .unwrap_or(s.dir.as_os_str())
            .to_string_lossy()
            .into_owned();
        let location = row(6.)
            .w_full()
            .child(
                row(8.)
                    .id("export-location")
                    .flex_1()
                    .h(ui(32.))
                    .px(ui(10.))
                    .rounded(ui(8.))
                    .border_1()
                    .border_color(rgb(c.line))
                    .cursor_pointer()
                    .child(glyph("export-folder", 13., c.muted))
                    .child(txt(folder, 13., c.muted).flex_1().truncate())
                    .child(txt("更改", 12., c.muted))
                    .on_click(cx.listener(|_, _, _, cx| {
                        let selection = cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: Some("选择导出文件夹".into()),
                        });
                        cx.spawn(async move |this, cx| {
                            let result = selection.await;
                            let _ = this.update(cx, |s, cx| {
                                match result {
                                    Ok(Ok(Some(paths))) => {
                                        if let Some(path) = paths.into_iter().next() {
                                            match settings::editor::remember_directory(&path) {
                                                Ok(()) => {
                                                    s.export.dir = path;
                                                    s.export.error.clear();
                                                }
                                                Err(message) => s.export.error = message,
                                            }
                                        }
                                    }
                                    Ok(Ok(None)) => {}
                                    _ => {
                                        s.export.error =
                                            "无法打开文件选择器，请检查桌面文件门户。".into()
                                    }
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    })),
            )
            .child(
                control(
                    "export-reveal",
                    "",
                    "export-reveal",
                    c,
                    false,
                    cx,
                    |s, _, cx| cx.open_with_system(&s.export.dir),
                )
                .w(ui(32.))
                .p_0(),
            );
        body.child(
            section("文件", if audio { approx } else { String::new() }, c)
                .child(filename)
                .child(location),
        )
        .into_any_element()
    }

    fn export_preview(
        &self,
        p: &Project,
        c: Palette,
        width: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let s = &self.export;
        let o = &s.options;
        let done = s.finished.is_some();
        let running = s.job.is_some();
        let duration = p.duration();
        let fraction = (if done {
            s.current / duration
        } else if running {
            s.fraction
        } else {
            (self.position - s.offset) / duration
        })
        .clamp(0., 1.);
        let height = (width * 9. / 16.).round();
        let mut surface = div()
            .relative()
            .flex_none()
            .w(ui(width))
            .h(ui(height))
            .rounded(ui(10.))
            .overflow_hidden()
            .bg(rgb(0x17191d));
        if let Some(frame) = if done { &s.frame } else { &self.frame } {
            surface = surface.child(
                img(frame.clone())
                    .absolute()
                    .inset_0()
                    .w(ui(width))
                    .h(ui(height))
                    .rounded(ui(10.))
                    .object_fit(ObjectFit::Contain),
            );
        }
        if s.audio() {
            surface = surface.child(
                row(7.)
                    .absolute()
                    .inset_0()
                    .justify_center()
                    .bg(rgba(0x0000004c))
                    .child(
                        row(7.)
                            .rounded_full()
                            .px(ui(12.))
                            .py(ui(7.))
                            .bg(rgba(0x00000099))
                            .child(glyph("export-audio", 17., 0xffffff))
                            .child(txt("AAC · M4A", 13., 0xffffff)),
                    ),
            );
        }
        if !done {
            surface = surface
                .child(
                    txt(stamp(fraction * duration), 11.5, 0xffffff)
                        .absolute()
                        .top(ui(10.))
                        .left(ui(10.))
                        .px(ui(6.))
                        .py(ui(1.))
                        .rounded(ui(5.))
                        .bg(rgba(0x00000065)),
                )
                .child(
                    div()
                        .absolute()
                        .left(ui(10.))
                        .right(ui(10.))
                        .bottom(ui(10.))
                        .h(ui(3.))
                        .rounded_full()
                        .bg(rgba(0xffffff77))
                        .child(
                            div()
                                .w(relative(fraction as f32))
                                .h_full()
                                .rounded_full()
                                .bg(rgb(0xffffff)),
                        ),
                );
        }
        let surface = surface
            .id("export-preview")
            .when(!running && !done, |area| {
                let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
                let assign = bounds.clone();
                area.child(
                    canvas(move |b, _, _| assign.set(b), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .on_mouse_move(cx.listener(move |s, event: &MouseMoveEvent, _, cx| {
                    let fraction = pointer_fraction(bounds.get(), event.position.x);
                    let at =
                        s.export.offset + (duration * fraction).min((duration - 0.001).max(0.));
                    s.export.hover_origin.get_or_insert(s.position);
                    s.seek(at);
                    cx.notify();
                }))
                .on_hover(cx.listener(|s, inside: &bool, _, cx| {
                    if !*inside {
                        s.restore_export_playhead();
                        cx.notify();
                    }
                }))
            });
        let mut left = col(0.).w(ui(width)).flex_none().child(surface);
        if done {
            let playing = s.player.as_ref().is_some_and(|v| v.playing);
            let play = control(
                "export-play",
                "",
                if playing { "pause" } else { "play" },
                c,
                true,
                cx,
                |s, _, _| {
                    if let Some(v) = s.export.player.as_mut() {
                        if let Err(error) = v.play(!v.playing) {
                            s.export.error = error;
                        }
                    }
                },
            )
            .p_0()
            .size(ui(28.))
            .rounded_full()
            .bg(rgb(0x23282e));
            let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
            let assign = bounds.clone();
            let seek = div()
                .id("export-scrub")
                .relative()
                .cursor_pointer()
                .h(ui(16.))
                .flex()
                .items_center()
                .flex_1()
                .child(
                    div()
                        .w_full()
                        .h(ui(3.))
                        .rounded_full()
                        .bg(rgb(c.well))
                        .child(div().h_full().w(relative(fraction as f32)).bg(rgb(c.blue)))
                        .child(
                            div()
                                .absolute()
                                .top(ui(-3.))
                                .left(relative(fraction as f32))
                                .size(ui(9.))
                                .rounded_full()
                                .bg(rgb(c.panel))
                                .border_1()
                                .border_color(rgb(c.line)),
                        ),
                )
                .child(
                    canvas(move |b, _, _| assign.set(b), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .on_click(cx.listener(move |s, event: &ClickEvent, _, _| {
                    if let Some(v) = &s.export.player {
                        let fraction = pointer_fraction(bounds.get(), event.position().x);
                        if let Err(error) = v.seek(fraction * duration) {
                            s.export.error = error;
                        }
                    }
                }));
            left = left.child(
                row(8.)
                    .mt(ui(8.))
                    .child(play)
                    .child(txt(stamp(s.current), 12., c.muted).w(ui(32.)))
                    .child(seek)
                    .child(txt(stamp(duration), 12., c.muted).w(ui(36.))),
            );
        }
        let (w, h) = dimensions(p, o);
        let mut facts = row(if width < 340. { 8. } else { 14. })
            .mt(ui(12.))
            .pl(ui(2.));
        for (key, value) in [
            ("时长", stamp(duration)),
            ("分辨率", format!("{w} × {h}")),
            ("帧率", o.fps.to_string()),
            (
                "编码",
                if s.audio() {
                    "AAC"
                } else if s.hevc {
                    "HEVC"
                } else {
                    "H.264"
                }
                .into(),
            ),
            ("格式", extension(o).to_uppercase()),
        ] {
            if s.audio() && matches!(key, "分辨率" | "帧率") {
                continue;
            }
            facts = facts.child(
                col(0.)
                    .child(txt(key, 12.5, c.muted))
                    .child(txt(value, 13.5, c.text).font_weight(FontWeight::MEDIUM)),
            );
        }
        left = left.child(facts);
        if !s.audio()
            && s.selected.is_none()
            && !running
            && duration >= 10.
            && (Preparation::enabled() || (done && s.reused > 0.))
        {
            let status = if done {
                format!("本次导出复用 {:.0}% 画面", s.reused * 100.)
            } else {
                s.preparation.status(duration)
            };
            left = left.child(
                row(6.)
                    .mt(ui(10.))
                    .child(glyph("bolt-circle", 14., c.blue))
                    .child(txt(status, 12., c.muted)),
            );
        }
        let error = if !s.error.is_empty() {
            Some(s.error.clone())
        } else if !done && !running {
            s.destination().err()
        } else {
            None
        };
        let ink = match (error.is_some(), self.dark) {
            (false, _) => c.muted,
            (true, true) => 0xff9d97,
            (true, false) => 0xb02e24,
        };
        let notice = error.or_else(|| {
            let requested = crate::export::requested_dimensions(p, o);
            (!done && !running && o.codec == "h264" && requested != (w, h)).then(|| {
                format!(
                    "H.264 长边上限为 4096 像素，已从 {} × {} 等比调整为 {w} × {h}。选择 HEVC 可保留所选分辨率。",
                    requested.0, requested.1
                )
            })
        });
        if let Some(warning) = notice {
            left = left.child(
                div()
                    .text_size(ui(12.))
                    .max_h(ui(98.))
                    .overflow_hidden()
                    .bg(rgb(c.well))
                    .mt(ui(16.))
                    .p(ui(12.))
                    .rounded(ui(10.))
                    .text_color(rgb(ink))
                    .child(warning),
            );
        }
        left.into_any_element()
    }
}

// The Swift progress mark uses the inner dog artwork without the white
// application tile. Decode once so short exports show it on their first frame.
fn delivery_mark() -> Arc<RenderImage> {
    use gdk_pixbuf::{InterpType, Pixbuf};
    let src = Pixbuf::from_read(std::io::Cursor::new(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../Resources/AppIconMaster.png"
    ))))
    .expect("bundled application icon");
    let tile = src
        .scale_simple(180, 180, InterpType::Bilinear)
        .expect("progress icon");
    let bytes = tile.read_pixel_bytes();
    let mut mask =
        cairo::ImageSurface::create(cairo::Format::A8, 96, 96).expect("progress icon mask");
    {
        let cr = cairo::Context::new(&mask).expect("progress icon path");
        cr.move_to(0., 15.);
        cr.curve_to(0., 4., 4., 0., 15., 0.);
        cr.line_to(43., 0.);
        cr.curve_to(75., 0., 96., 19., 96., 48.);
        cr.curve_to(96., 77., 75., 96., 43., 96.);
        cr.line_to(15., 96.);
        cr.curve_to(4., 96., 0., 92., 0., 81.);
        cr.close_path();
        let _ = cr.fill();
    }
    let alpha = mask.data().expect("progress icon pixels");
    let pixels = ::image::RgbaImage::from_fn(96, 96, |x, y| {
        let pos = (y as usize + 42) * tile.rowstride() as usize
            + (x as usize + 42) * tile.n_channels() as usize;
        ::image::Rgba([
            bytes[pos + 2],
            bytes[pos + 1],
            bytes[pos],
            alpha[(y * 96 + x) as usize],
        ])
    });
    Arc::new(RenderImage::new(vec![::image::Frame::new(pixels)]))
}

impl Workspace {
    fn export_status(&self, p: &Project, c: Palette, cx: &Context<Self>) -> AnyElement {
        static LOGO: LazyLock<Arc<RenderImage>> = LazyLock::new(delivery_mark);
        let s = &self.export;
        let done = s.finished.is_some();
        let fraction = s.fraction;
        let mut mark = row(0.)
            .relative()
            .justify_center()
            .size(ui(78.))
            .child(img(LOGO.clone()).size(ui(48.)));
        if done {
            mark = mark.child(
                row(0.)
                    .absolute()
                    .right(ui(5.))
                    .bottom(ui(7.))
                    .justify_center()
                    .size(ui(26.))
                    .rounded_full()
                    .bg(rgb(c.blue))
                    .border_2()
                    .border_color(rgb(c.panel))
                    .child(glyph("export-check", 14., 0xffffff)),
            );
        } else {
            let progress = canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let scale = f32::from(bounds.size.width) / 78.;
                    for (t, color) in [(1., c.line), (fraction, c.blue)] {
                        let mut path = PathBuilder::stroke(px(2. * scale));
                        for i in 0..=96 {
                            let a = std::f32::consts::TAU * (t as f32 * i as f32 / 96. - 0.25);
                            let v = bounds.origin
                                + point(
                                    px((39. + 38. * a.cos()) * scale),
                                    px((39. + 38. * a.sin()) * scale),
                                );
                            if i == 0 {
                                path.move_to(v);
                            } else {
                                path.line_to(v);
                            }
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(color));
                        }
                    }
                },
            )
            .absolute()
            .inset_0();
            mark = mark.child(progress);
        }
        let mut column = col(12.).w_full().h_full().justify_center().child(
            row(18.).child(mark).child(
                txt(format!("{:.0}%", fraction * 100.), 25., c.text)
                    .font_weight(FontWeight::SEMIBOLD),
            ),
        );
        let codec = if s.audio() {
            "AAC"
        } else if s.hevc {
            "HEVC"
        } else {
            "H.264"
        };
        if let Some(path) = &s.finished {
            let filename = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let dir = s
                .dir
                .file_name()
                .unwrap_or(s.dir.as_os_str())
                .to_string_lossy();
            let details = format!(
                "{} · {} ({}) · {}",
                dir,
                extension(&s.options).to_uppercase(),
                codec,
                bytes(s.size)
            );
            column = column
                .child(
                    col(4.)
                        .child(txt("导出完成", 17., c.text).font_weight(FontWeight::SEMIBOLD))
                        .child(txt(format!("用时 {}", elapsed(s.elapsed)), 12.5, c.muted)),
                )
                .child(
                    row(10.)
                        .w_full()
                        .px(ui(10.))
                        .h(ui(64.))
                        .rounded(ui(10.))
                        .border_1()
                        .border_color(rgb(c.line))
                        .child(
                            row(0.)
                                .size(ui(34.))
                                .justify_center()
                                .rounded(ui(6.))
                                .bg(rgb(c.well))
                                .child(glyph(
                                    if s.audio() {
                                        "export-audio"
                                    } else {
                                        "export-video"
                                    },
                                    14.,
                                    c.muted,
                                )),
                        )
                        .child(
                            col(0.)
                                .flex_1()
                                .overflow_hidden()
                                .child(txt(middle_ellipsis(&filename, 29), 13.5, c.text).truncate())
                                .child(txt(details, 11.5, c.muted).truncate()),
                        ),
                )
                .child(
                    row(8.)
                        .child(control(
                            "export-open-file",
                            "打开文件",
                            "export-reveal",
                            c,
                            false,
                            cx,
                            |s, _, cx| {
                                if let Some(path) = &s.export.finished {
                                    cx.open_with_system(path);
                                }
                            },
                        ))
                        .child(control(
                            "export-reveal-file",
                            "在文件夹中显示",
                            "export-folder",
                            c,
                            false,
                            cx,
                            |s, _, cx| {
                                if let Some(path) = &s.export.finished {
                                    cx.reveal_path(path);
                                }
                            },
                        )),
                )
                .child(
                    row(6.)
                        .id("export-support")
                        .h(ui(24.))
                        .cursor_pointer()
                        .child(glyph("export-donate", 13., c.muted))
                        .child(txt("喜欢 DogSC？请作者喝杯咖啡", 12.5, c.muted))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.export.support = true;
                            cx.notify();
                        })),
                );
        } else if let Some(job) = &s.job {
            let title = if job.stop.load(Ordering::Relaxed) {
                "正在取消…"
            } else if s.audio() {
                "正在导出声音"
            } else {
                "正在导出视频"
            };
            let info = |key: &str, value: String| {
                row(14.)
                    .child(txt(key.to_owned(), 13., c.muted).w(ui(54.)))
                    .child(txt(value, 13., c.text).truncate().flex_1())
            };
            let mut lines = col(4.).child(info(
                "已完成",
                format!(
                    "{} / {}",
                    stamp(fraction * p.duration()),
                    stamp(p.duration())
                ),
            ));
            if !s.audio() {
                let (w, h) = dimensions(p, &s.options);
                lines = lines.child(info(
                    "编码规格",
                    format!(
                        "{codec} · {w} × {h} · {} fps · {}",
                        s.options.fps,
                        QUALITY[quality(s.options.crf)].1
                    ),
                ));
            }
            let remain = if fraction > 0. && s.elapsed > 0.25 {
                elapsed(s.elapsed * (1. - fraction) / fraction)
            } else {
                "正在估算…".into()
            };
            let file = job
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            column = column
                .child(
                    col(4.)
                        .child(txt(title, 17., c.text).font_weight(FontWeight::SEMIBOLD))
                        .child(txt("可以继续编辑，导出在后台进行", 12.5, c.muted)),
                )
                .child(div().h(ui(1.)).w_full().bg(rgb(c.line)))
                .child(
                    lines
                        .child(info("剩余约", remain))
                        .child(info("文件", middle_ellipsis(&file, 28))),
                );
        }
        column.into_any_element()
    }

    fn export_footer(
        &self,
        p: &Project,
        c: Palette,
        stacked: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let s = &self.export;
        let mut line = row(10.)
            .w_full()
            .flex_none()
            .h(ui(SheetLayout::FOOTER))
            .border_t_1()
            .border_color(rgb(c.line))
            .pl(ui(22.))
            .pr(ui(16.));
        if let Some(i) = s
            .selected
            .filter(|_| s.job.is_none() && s.finished.is_none())
        {
            line = line.child(
                row(8.)
                    .bg(rgb(c.wash))
                    .rounded(ui(8.))
                    .h(ui(30.))
                    .when(!stacked, |tag| tag.w(ui(420.)))
                    .px(ui(10.))
                    .child(txt(
                        if stacked {
                            format!("第 {} 段", i + 1)
                        } else {
                            format!("选区    第 {} 段 · {}", i + 1, stamp(p.duration()))
                        },
                        12.5,
                        c.blue,
                    ))
                    .when(!stacked, |tag| {
                        tag.child(div().flex_1())
                            .child(txt("只导出选中的主片段", 12.5, c.blue))
                    }),
            );
        }
        line = line.child(div().flex_1());
        if s.finished.is_some() {
            line = line
                .child(
                    control(
                        "export-reset",
                        "重新设置",
                        "export-again",
                        c,
                        false,
                        cx,
                        |s, _, _| {
                            let state = &mut s.export;
                            state.scroll.set_offset(Default::default());
                            state.finished = None;
                            state.player = None;
                            state.current = 0.;
                            state.error.clear();
                            state.name =
                                suggest(&state.dir, &state.name, extension(&state.options));
                        },
                    )
                    .h(ui(36.))
                    .px(ui(16.)),
                )
                .child(
                    control(
                        "export-done",
                        "完成",
                        "export-check",
                        c,
                        true,
                        cx,
                        |s, _, _| s.export.dismiss(),
                    )
                    .h(ui(36.))
                    .px(ui(16.)),
                );
        } else if let Some(job) = &s.job {
            if job.stop.load(Ordering::Relaxed) {
                line = line.child(txt("正在取消…", 13., c.muted));
            } else {
                line = line.child(
                    control(
                        "export-cancel-job",
                        "停止导出",
                        "",
                        c,
                        false,
                        cx,
                        |s, _, _| {
                            if let Some(job) = &s.export.job {
                                job.stop.store(true, Ordering::Relaxed);
                            }
                        },
                    )
                    .h(ui(36.))
                    .px(ui(16.))
                    .bg(rgb(c.panel)),
                );
            }
            line = line.child(
                control(
                    "export-background",
                    "在后台继续",
                    "",
                    c,
                    false,
                    cx,
                    |s, _, _| {
                        s.export.dismiss();
                        s.status = "后台导出中 · 点击导出查看进度".into();
                    },
                )
                .h(ui(36.))
                .px(ui(16.)),
            );
        } else {
            line = line.child(
                control("export-cancel", "取消", "", c, false, cx, |s, _, _| {
                    s.export.dismiss()
                })
                .h(ui(36.))
                .px(ui(16.))
                .bg(rgb(c.panel)),
            );
            if s.destination().is_ok() {
                line = line.child(
                    control(
                        "export-submit",
                        "导出",
                        "export-submit",
                        c,
                        true,
                        cx,
                        |s, _, _| s.export.start(),
                    )
                    .h(ui(36.))
                    .px(ui(16.)),
                );
            } else {
                line = line.child(
                    row(6.)
                        .h(ui(36.))
                        .px(ui(16.))
                        .rounded(ui(8.))
                        .bg(rgb(c.blue))
                        .opacity(0.45)
                        .child(glyph("export-submit", 16., 0xffffff))
                        .child(txt("导出", 13., 0xffffff)),
                );
            }
        }
        line.into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/GpuiExportTests.rs"]
mod tests;
