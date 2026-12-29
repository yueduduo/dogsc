//! The delivery sheet owns an immutable timeline snapshot. GTK stays on
//! the UI thread, and only the existing FFmpeg job receives project data.
use super::*;
use crate::icons::icon;
use std::{cell::Cell, time::Instant};

#[path = "EditorExportSettings.rs"]
pub(crate) mod settings;
use settings::*;
#[path = "ExportedFilePreview.rs"]
pub(crate) mod preview;
use preview::Player;

const SHEET: &str = "dogsc-export";
const WIDTH: i32 = 394;

fn text(value: &str, class: &str) -> gtk::Label {
    let v = label(value);
    v.set_ellipsize(pango::EllipsizeMode::None);
    v.style_context().add_class(class);
    v
}

fn action(title: &str, glyph: &str, size: i32, class: &str) -> gtk::Button {
    let b = gtk::Button::new();
    b.style_context().add_class(class);
    b.set_focus_on_click(false);
    let row = gtk::Box::new(Horizontal, 6);
    row.set_halign(gtk::Align::Center);
    if !glyph.is_empty() {
        row.add(&icon(glyph, size));
    }
    if !title.is_empty() {
        row.add(&gtk::Label::new(Some(title)));
    }
    b.add(&row);
    b
}

fn clear(container: &gtk::Box) {
    for child in container.children() {
        container.remove(&child);
    }
}

fn column(title: &str, note: Option<&gtk::Label>, child: &impl IsA<gtk::Widget>) -> gtk::Box {
    let group = gtk::Box::new(Vertical, 6);
    let line = gtk::Box::new(Horizontal, 4);
    line.add(&text(title, "caption"));
    if let Some(note) = note {
        line.pack_end(note, false, false, 0);
    }
    group.add(&line);
    group.add(child);
    group
}

fn set_image(button: &gtk::Button, kind: &str) {
    button.set_image(Some(&icon(kind, 13)));
    button.set_always_show_image(true);
}

struct Choices {
    row: gtk::Box,
    entries: Vec<(u32, gtk::RadioButton)>,
}

impl Choices {
    fn new(active: u32, labels: &[(u32, &str)]) -> Self {
        let mut entries: Vec<(u32, gtk::RadioButton)> = vec![];
        let row = gtk::Box::new(Horizontal, 0);
        row.set_homogeneous(true);
        row.style_context().add_class("segments");
        for &(id, name) in labels {
            let b = match entries.first() {
                Some((_, base)) => gtk::RadioButton::from_widget(base),
                None => gtk::RadioButton::builder().build(),
            };
            b.set_mode(false);
            b.set_focus_on_click(false);
            b.set_label(name);
            if id == active {
                b.set_active(true);
            }
            row.add(&b);
            entries.push((id, b));
        }
        Self { row, entries }
    }
    fn value(&self) -> u32 {
        self.entries
            .iter()
            .find(|(_, b)| b.is_active())
            .map(|(v, _)| *v)
            .unwrap_or_default()
    }
    fn watch(&self, panel: &Rc<Panel>) {
        for (_, b) in &self.entries {
            let weak = Rc::downgrade(panel);
            b.connect_toggled(move |b| {
                if b.is_active() {
                    if let Some(p) = weak.upgrade() {
                        p.refresh();
                    }
                }
            });
        }
    }
}

struct Controls {
    video: gtk::RadioButton,
    audio: gtk::RadioButton,
    resolution: Choices,
    fps: Choices,
    codec: Choices,
    quality: Choices,
    quality_hint: gtk::Label,
    fps_hint: gtk::Label,
    codec_hint: gtk::Label,
    size: gtk::Label,
    audio_size: gtk::Label,
    video_options: gtk::Box,
    audio_note: gtk::Label,
    dir: RefCell<PathBuf>,
    folder: gtk::Label,
    file: gtk::Entry,
    suffix: gtk::Label,
    start: gtk::Button,
    body: gtk::Box,
    change: gtk::Button,
    reveal: gtk::Button,
    edit: gtk::Button,
}

impl Controls {
    fn new(p: &Project, selected: Option<usize>, opts: &ExportOptions) -> Self {
        let body = gtk::Box::new(Vertical, 12);
        let cards = gtk::Box::new(Horizontal, 8);
        cards.set_homogeneous(true);
        let video = gtk::RadioButton::builder().build();
        let audio = gtk::RadioButton::from_widget(&video);
        for (b, glyph, title, detail) in [
            (&video, "export-video", "视频", "画面和混音 · MP4"),
            (&audio, "export-audio", "仅声音", "剪辑后的混音 · M4A"),
        ] {
            b.set_mode(false);
            b.set_focus_on_click(false);
            b.style_context().add_class("format");
            let stack = gtk::Box::new(Vertical, 2);
            stack.set_valign(gtk::Align::Center);
            let line = gtk::Box::new(Horizontal, 6);
            line.add(&icon(glyph, 13));
            line.add(&text(title, "kind"));
            stack.add(&line);
            stack.add(&text(detail, "detail"));
            b.add(&stack);
            cards.add(b);
        }
        audio.set_active(opts.codec == "aac");
        body.add(&column("导出", None, &cards));
        let video_options = gtk::Box::new(Vertical, 12);
        let mut heights = HEIGHTS.to_vec();
        if opts.height == 720 {
            heights.insert(1, (720, "720p"));
        }
        let resolution = Choices::new(opts.height, &heights);
        video_options.add(&column("分辨率", None, &resolution.row));

        let selected_rate = rate(p, opts);
        let custom = selected_rate.to_string();
        let mut rates = vec![(30, "30"), (60, "60")];
        if !matches!(selected_rate, 30 | 60) {
            rates.push((selected_rate, &custom));
        }
        let fps = Choices::new(selected_rate, &rates);
        let codec = Choices::new(
            u32::from(opts.codec == "hevc"),
            &[(0, "H.264"), (1, "HEVC")],
        );
        let fps_hint = text("", "detail");
        let codec_hint = text("", "detail");
        let row = gtk::Box::new(Horizontal, 10);
        let left = column("帧率", Some(&fps_hint), &fps.row);
        left.set_size_request(122, -1);
        row.add(&left);
        row.pack_start(
            &column("编码", Some(&codec_hint), &codec.row),
            true,
            true,
            0,
        );
        video_options.add(&row);
        let mut levels = QUALITY.map(|(n, label, _)| (n, label));
        // Retain an exact CRF chosen in the advanced preference dialog.
        levels[quality(opts.crf)].0 = opts.crf;
        let quality = Choices::new(opts.crf, &levels);
        let quality_hint = text("", "detail");
        let size = text("", "estimate");
        size.set_tooltip_text(Some(
            "按分辨率、画质、帧率和编码估算。实际大小随内容和 CRF 变化。",
        ));
        let group = column("画质", Some(&size), &quality.row);
        group.add(&quality_hint);
        video_options.add(&group);
        body.add(&video_options);
        let audio_note = text("将时间线上启用的声音混合为一个 M4A 文件。", "caption");
        audio_note.set_line_wrap(true);
        audio_note.set_max_width_chars(25);
        body.add(&audio_note);

        let dir = [glib::UserDirectory::Desktop, glib::UserDirectory::Videos]
            .into_iter()
            .filter_map(glib::user_special_dir)
            .find(|d| d.is_dir())
            .unwrap_or_else(glib::home_dir);
        let name =
            selected.map_or_else(|| p.title.clone(), |i| format!("{}-片段{}", p.title, i + 1));
        let file = gtk::Entry::new();
        file.set_width_chars(4);
        file.set_text(&suggest(&dir, &name, extension(opts)));
        file.set_tooltip_text(Some("文件名"));
        let suffix = text("", "suffix");
        let edit = action("", "export-file", 13, "round");
        edit.set_tooltip_text(Some("更改文件名"));
        let filename = gtk::Box::new(Horizontal, 4);
        filename.style_context().add_class("filename");
        filename.pack_start(&file, true, true, 0);
        filename.add(&suffix);
        filename.add(&edit);

        let location = gtk::Box::new(Horizontal, 6);
        let change = gtk::Button::new();
        change.style_context().add_class("folder");
        let folder = label("");
        folder.set_ellipsize(pango::EllipsizeMode::Middle);
        let folder_line = gtk::Box::new(Horizontal, 8);
        folder_line.add(&icon("export-folder", 13));
        folder_line.pack_start(&folder, true, true, 0);
        folder_line.add(&text("更改", "detail"));
        change.add(&folder_line);
        location.pack_start(&change, true, true, 0);
        let reveal = action("", "export-reveal", 13, "round");
        reveal.set_tooltip_text(Some("打开保存文件夹"));
        location.add(&reveal);
        let audio_size = text("", "estimate");
        let destination = column("文件", Some(&audio_size), &filename);
        destination.add(&location);
        body.add(&destination);
        let start = action("导出", "export-submit", 16, "primary");
        Self {
            video,
            audio,
            resolution,
            fps,
            codec,
            quality,
            quality_hint,
            codec_hint,
            fps_hint,
            size,
            audio_size,
            video_options,
            audio_note,
            dir: RefCell::new(dir),
            folder,
            file,
            suffix,
            start,
            body,
            change,
            reveal,
            edit,
        }
    }

    fn read(&self) -> ExportOptions {
        ExportOptions {
            codec: if self.audio.is_active() {
                "aac"
            } else if self.codec.value() == 1 {
                "hevc"
            } else {
                "h264"
            }
            .into(),
            height: self.resolution.value(),
            fps: self.fps.value(),
            crf: self.quality.value(),
        }
    }

    fn destination(&self) -> Result<PathBuf> {
        destination(
            &self.dir.borrow(),
            &self.file.text(),
            extension(&self.read()),
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Options,
    Running,
    Done,
}

pub(super) struct Panel {
    pub(super) dialog: gtk::Dialog,
    editor: Handle,
    project: Rc<Project>,
    selected: Option<usize>,
    start_time: f64,
    mix: bool,
    phase: Cell<Phase>,
    controls: Controls,
    header: gtk::Label,
    right: gtk::Box,
    footer: gtk::Box,
    facts: gtk::Box,
    notice: gtk::Label,
    preview: gtk::DrawingArea,
    playbar: gtk::Box,
    play: gtk::Button,
    slider: gtk::Scale,
    time: gtk::Label,
    player: RefCell<Option<Player>>,
    path: RefCell<PathBuf>,
    job_start: Cell<Instant>,
    progress: Cell<f64>,
    ring: gtk::DrawingArea,
    percent: gtk::Label,
    completed: gtk::Label,
    remaining: gtk::Label,
    status: gtk::Label,
    stop: gtk::Button,
    cancel: RefCell<Arc<AtomicBool>>,
    close: gtk::Button,
}

fn existing(parent: &gtk::Window) -> Option<gtk::Dialog> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Dialog>().ok())
        .find(|dialog| {
            dialog.widget_name() == SHEET && dialog.transient_for().as_ref() == Some(parent)
        })
}

impl Panel {
    pub(super) fn present(editor: &mut Editor, single: bool) {
        let Some(window) = editor.window.upgrade() else {
            return;
        };
        editor.pause();
        editor.skim(None);
        if let Some(d) = existing(&window) {
            d.present();
            return;
        }
        if editor.job.is_some() {
            editor.note("请等待当前任务完成。");
            return;
        }
        Self::new(editor, &window, single);
    }

    fn new(editor: &Editor, window: &gtk::Window, single: bool) -> Rc<Self> {
        let selected = single.then(|| editor.index());
        let start_time = selected.map_or(0., |i| {
            editor.project.segments[..i]
                .iter()
                .map(|s| s.length())
                .sum()
        });
        let project = if single {
            Rc::new(editor.current_segment())
        } else {
            editor.project.clone()
        };
        let dialog = gtk::Dialog::new();
        dialog.set_transient_for(Some(window));
        dialog.set_destroy_with_parent(true);
        dialog.set_modal(true);
        dialog.set_title("导出");
        dialog.set_widget_name(SHEET);
        dialog.set_position(gtk::WindowPosition::CenterOnParent);
        dialog.set_resizable(false);
        dialog.set_decorated(false);
        dialog.set_border_width(0);
        if window.style_context().has_class("dark") {
            dialog.style_context().add_class("dark");
        }
        dialog.connect_size_allocate(|w, r| {
            let (width, height) = (r.width(), r.height());
            let mut lines = vec![];
            for y in 0..height {
                let dy = (16. - y.min(height - y - 1) as f64 - 0.5).max(0.);
                let x = (16. - (256. - dy * dy).sqrt()).round() as i32;
                if width > 2 * x {
                    lines.push(cairo::RectangleInt::new(x, y, width - 2 * x, 1));
                }
            }
            w.shape_combine_region(Some(&cairo::Region::create_rectangles(&lines)));
        });
        let root = dialog.content_area();
        root.set_spacing(0);
        root.set_border_width(0);
        let top = gtk::Box::new(Horizontal, 10);
        top.set_margin_start(22);
        top.set_margin_end(16);
        top.set_margin_top(16);
        let header = text("导出", "title");
        top.add(&header);
        let close = action("", "close", 16, "round");
        top.pack_end(&close, false, false, 0);
        root.add(&top);
        let body = gtk::Box::new(Horizontal, 22);
        body.set_margin_start(22);
        body.set_margin_end(22);
        body.set_margin_top(16);
        body.set_margin_bottom(16);
        let left = gtk::Box::new(Vertical, 0);
        left.set_size_request(WIDTH, 420);
        let preview = gtk::DrawingArea::new();
        preview.set_size_request(WIDTH, 222);
        preview.add_events(gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::LEAVE_NOTIFY_MASK);
        left.add(&preview);
        let playbar = gtk::Box::new(Horizontal, 8);
        playbar.set_margin_top(8);
        let play = gtk::Button::new();
        play.style_context().add_class("play");
        set_image(&play, "play");
        let slider = gtk::Scale::with_range(Horizontal, 0., project.duration(), 0.01);
        slider.set_draw_value(false);
        let time = text("0:00", "caption");
        playbar.add(&play);
        playbar.add(&time);
        playbar.pack_start(&slider, true, true, 0);
        playbar.add(&text(&stamp(project.duration()), "caption"));
        left.add(&playbar);
        let facts = gtk::Box::new(Horizontal, 14);
        facts.set_margin_top(12);
        facts.set_margin_start(2);
        left.add(&facts);
        let notice = label("");
        notice.set_lines(4);
        notice.set_line_wrap(true);
        notice.set_line_wrap_mode(pango::WrapMode::WordChar);
        notice.set_max_width_chars(28);
        notice.set_selectable(true);
        notice.style_context().add_class("notice");
        notice.set_margin_top(16);
        left.add(&notice);
        body.add(&left);
        let right = gtk::Box::new(Vertical, 0);
        right.set_size_request(300, 420);
        body.add(&right);
        root.add(&body);
        root.add(&gtk::Separator::new(Horizontal));
        let footer = gtk::Box::new(Horizontal, 10);
        footer.style_context().add_class("footer");
        footer.set_margin_start(22);
        footer.set_margin_end(16);
        footer.set_margin_top(13);
        footer.set_margin_bottom(16);
        root.add(&footer);
        let opts = editor.export_preferences.clone().unwrap_or_default();
        let controls = Controls::new(&project, selected, &opts);
        let panel = Rc::new(Self {
            dialog,
            editor: editor.handle.clone(),
            selected,
            start_time,
            mix: has_mix(&project),
            project,
            phase: Cell::new(Phase::Options),
            controls,
            header,
            right,
            footer,
            facts,
            notice,
            preview,
            playbar,
            play,
            slider,
            time,
            player: RefCell::new(None),
            path: RefCell::new(PathBuf::new()),
            job_start: Cell::new(Instant::now()),
            progress: Cell::new(0.),
            ring: gtk::DrawingArea::new(),
            percent: text("0%", "percent"),
            completed: text("", "value"),
            remaining: text("", "value"),
            status: text("", "title"),
            stop: action("停止导出", "", 0, "ghost"),
            cancel: RefCell::new(Arc::new(AtomicBool::new(false))),
            close: close.clone(),
        });
        panel.wire(&close);
        panel.options();
        panel
    }

    fn on(self: &Rc<Self>, b: &gtk::Button, f: impl Fn(&Rc<Self>) + 'static) {
        let w = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(p) = w.upgrade() {
                f(&p)
            }
        });
    }

    fn wire(self: &Rc<Self>, close: &gtk::Button) {
        // A hidden, completed sheet survives until it is reopened or the
        // editor closes. All widget and timer closures below are weak.
        let owner = RefCell::new(Some(self.clone()));
        self.dialog.connect_destroy(move |_| {
            if let Some(p) = owner.take() {
                p.player.take();
                apply(&p.editor, |e| e.skim(None));
            }
        });
        let w = Rc::downgrade(self);
        self.dialog.connect_delete_event(move |_, _| {
            if let Some(p) = w.upgrade().filter(|p| p.phase.get() == Phase::Running) {
                p.background();
                return Propagation::Stop;
            }
            Propagation::Proceed
        });
        let w = Rc::downgrade(self);
        self.dialog.connect_key_press_event(move |_, ev| {
            use gdk::keys::constants as key;
            let Some(p) = w.upgrade() else {
                return Propagation::Proceed;
            };
            match ev.keyval() {
                key::Escape => p.dismiss(),
                key::Return | key::KP_Enter => match p.phase.get() {
                    Phase::Options => p.start(),
                    _ => p.dismiss(),
                },
                _ => return Propagation::Proceed,
            }
            Propagation::Stop
        });
        self.on(close, Self::dismiss);
        let c = &self.controls;
        self.on(&c.start, Self::start);
        self.on(&c.edit, |p| {
            p.controls.file.grab_focus();
            p.controls.file.select_region(0, -1);
        });
        self.on(&c.change, Self::choose);
        self.on(&c.reveal, |p| p.launch(&p.controls.dir.borrow()));
        self.on(&self.stop, |p| {
            p.cancel.borrow().store(true, Ordering::Relaxed);
            p.stop.set_sensitive(false);
            p.status.set_text("正在取消…");
        });
        for choice in [&c.resolution, &c.fps, &c.codec, &c.quality] {
            choice.watch(self);
        }
        for btn in [&c.video, &c.audio] {
            let w = Rc::downgrade(self);
            btn.connect_toggled(move |b| {
                if b.is_active() {
                    if let Some(p) = w.upgrade() {
                        p.refresh();
                    }
                }
            });
        }
        let w = Rc::downgrade(self);
        c.file.connect_changed(move |_| {
            if let Some(p) = w.upgrade() {
                p.refresh()
            }
        });
        let w = Rc::downgrade(self);
        self.preview.connect_draw(move |_, cr| {
            if let Some(p) = w.upgrade() {
                p.draw(cr);
            }
            Propagation::Stop
        });
        let w = Rc::downgrade(self);
        self.preview.connect_motion_notify_event(move |a, ev| {
            if let Some(p) = w.upgrade().filter(|p| p.phase.get() == Phase::Options) {
                let fraction = (ev.position().0 / a.allocated_width() as f64).clamp(0., 1.);
                apply(&p.editor, |e| {
                    e.skim(Some(p.start_time + fraction * p.project.duration()))
                });
                p.preview.queue_draw();
            }
            Propagation::Stop
        });
        let w = Rc::downgrade(self);
        self.preview.connect_leave_notify_event(move |_, _| {
            if let Some(p) = w.upgrade().filter(|p| p.phase.get() == Phase::Options) {
                apply(&p.editor, |e| e.skim(None));
                p.preview.queue_draw();
            }
            Propagation::Proceed
        });
        self.on(&self.play, |p| {
            let mut player = p.player.borrow_mut();
            if let Some(v) = player.as_mut() {
                if let Err(error) = v.play(!v.playing) {
                    p.warn(&error);
                }
                set_image(&p.play, if v.playing { "pause" } else { "play" });
            }
        });
        let w = Rc::downgrade(self);
        self.slider.connect_change_value(move |_, _, time| {
            if let Some(p) = w.upgrade() {
                if let Some(v) = p.player.borrow().as_ref() {
                    if let Err(error) = v.seek(time) {
                        p.warn(&error);
                    }
                }
            }
            Propagation::Proceed
        });
        let w = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(40), move || {
            let Some(p) = w.upgrade() else {
                return ControlFlow::Break;
            };
            if p.dialog.is_visible() {
                p.tick();
            }
            ControlFlow::Continue
        });
        self.ring.set_size_request(78, 78);
        let dog = Pixbuf::from_read(std::io::Cursor::new(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../Resources/AppIconMaster.png"
        ))))
        .ok()
        .and_then(|v| v.scale_simple(132, 132, gdk_pixbuf::InterpType::Bilinear));
        let w = Rc::downgrade(self);
        self.ring.connect_draw(move |_, cr| {
            if let Some(p) = w.upgrade() {
                if let Some(dog) = &dog {
                    let _ = cr.save();
                    cr.translate(6., 6.);
                    cr.scale(0.5, 0.5);
                    cr.set_source_pixbuf(dog, 0., 0.);
                    let _ = cr.paint();
                    let _ = cr.restore();
                }
                if p.phase.get() == Phase::Done {
                    cr.arc(60., 58., 12., 0., std::f64::consts::TAU);
                    rgb(cr, 0xffffff);
                    let _ = cr.fill();
                    cr.arc(60., 58., 10.5, 0., std::f64::consts::TAU);
                    rgb(cr, 0x196ecc);
                    let _ = cr.fill();
                    rgb(cr, 0xffffff);
                    crate::icons::draw(cr, "export-check", 53., 51., 14.);
                } else {
                    let begin = -std::f64::consts::FRAC_PI_2;
                    for (value, color) in [(1., 0xe2e5ea), (p.progress.get(), 0x196ecc)] {
                        rgb(cr, color);
                        cr.set_line_width(2.);
                        cr.arc(39., 39., 38., begin, begin + value * std::f64::consts::TAU);
                        let _ = cr.stroke();
                    }
                }
            }
            Propagation::Stop
        });
    }

    fn options(self: &Rc<Self>) {
        self.player.take();
        self.phase.set(Phase::Options);
        self.header.set_text(if self.selected.is_some() {
            "导出选区"
        } else {
            "导出"
        });
        self.update_close_hint("关闭 (Esc)");
        clear(&self.footer);
        self.detach_status();
        clear(&self.right);
        self.right.add(&self.controls.body);
        if let Some(i) = self.selected {
            let tag = text(
                &format!(
                    "选区    第 {} 段 · {}          只导出选中的主片段",
                    i + 1,
                    stamp(self.project.duration())
                ),
                "selection",
            );
            self.footer.add(&tag);
        }
        let cancel = action("取消", "", 0, "ghost");
        self.on(&cancel, Self::dismiss);
        self.footer.pack_end(&self.controls.start, false, false, 0);
        self.footer.pack_end(&cancel, false, false, 0);
        self.dialog.show_all();
        self.playbar.hide();
        self.refresh();
    }

    fn refresh(&self) {
        if self.phase.get() != Phase::Options {
            return;
        }
        let c = &self.controls;
        let o = c.read();
        let audio = o.codec == "aac";
        let hevc = o.codec == "hevc";
        let (width, height) = dimensions(&self.project, &o);
        let specs = [
            ("时长", stamp(self.project.duration())),
            ("分辨率", format!("{width} × {height}")),
            ("帧率", o.fps.to_string()),
            (
                "编码",
                if audio {
                    "AAC"
                } else if hevc {
                    "HEVC"
                } else {
                    "H.264"
                }
                .to_owned(),
            ),
            ("格式", extension(&o).to_ascii_uppercase()),
        ];
        clear(&self.facts);
        for (name, value) in specs {
            if audio && matches!(name, "分辨率" | "帧率") {
                continue;
            }
            let group = gtk::Box::new(Vertical, 0);
            group.add(&text(name, "caption"));
            group.add(&text(&value, "fact"));
            self.facts.add(&group);
        }
        self.facts.show_all();
        c.video_options.set_visible(!audio);
        c.audio_note.set_visible(audio);
        c.audio_size.set_visible(audio);
        c.fps_hint
            .set_text(if o.fps <= 30 { "更小" } else { "更流畅" });
        c.codec_hint
            .set_text(if hevc { "更省空间" } else { "兼容好" });
        c.quality_hint.set_text(QUALITY[quality(o.crf)].2);
        let value = estimate(&self.project, &o, self.mix);
        let mut size = format!("约 {}", bytes(value));
        if hevc {
            let mut alt = o.clone();
            alt.codec = "h264".into();
            let h264 = estimate(&self.project, &alt, self.mix);
            if h264 > value {
                size = format!(
                    "预计省约 {:.0}%    {size}",
                    100. - 100. * value as f64 / h264 as f64
                );
            }
        }
        c.size.set_text(&size);
        c.audio_size.set_text(&size);
        c.suffix.set_text(&format!(".{}", extension(&o)));
        let dir = c.dir.borrow();
        c.change.set_tooltip_text(Some(&dir.display().to_string()));
        c.folder.set_text(&folder(&dir));
        let reason = if audio && !self.mix {
            Some("当前剪辑没有可导出的声音。".to_owned())
        } else {
            c.destination().err()
        };
        c.start.set_sensitive(reason.is_none());
        if let Some(error) = reason {
            self.warn(&error);
        } else {
            self.notice.hide();
        }
        self.preview.queue_draw();
    }

    fn update_close_hint(&self, hint: &str) {
        self.close.set_tooltip_text(Some(hint));
    }

    fn warn(&self, message: &str) {
        self.notice.set_text(message);
        self.notice.set_tooltip_text(Some(message));
        self.notice.show();
    }

    fn launch(&self, path: &Path) {
        let uri = gio::File::for_path(path).uri();
        if let Err(e) = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE) {
            self.warn(&e.to_string());
        }
    }

    fn choose(self: &Rc<Self>) {
        let dialog = gtk::FileChooserDialog::with_buttons(
            Some("选择导出文件夹"),
            Some(&self.dialog),
            gtk::FileChooserAction::SelectFolder,
            &[("取消", Response::Cancel), ("选择", Response::Ok)],
        );
        dialog.set_current_folder(&*self.controls.dir.borrow());
        if dialog.run() == Response::Ok {
            if let Some(dir) = dialog.filename() {
                self.controls.dir.replace(dir);
                self.refresh();
            }
        }
        dialog.close();
    }

    fn start(self: &Rc<Self>) {
        if self.phase.get() != Phase::Options || !self.controls.start.is_sensitive() {
            return;
        }
        let path = match self.controls.destination() {
            Ok(path) => path,
            Err(error) => {
                self.warn(&error);
                return;
            }
        };
        let options = self.controls.read();
        apply(&self.editor, |e| {
            if e.job.is_some() {
                self.warn("请等待当前任务完成。");
                return;
            }
            e.skim(None);
            self.path.replace(path.clone());
            self.job_start.set(Instant::now());
            self.cancel.replace(Arc::new(AtomicBool::new(false)));
            e.export_preferences = Some(options.clone());
            self.running();
            e.start_delivery(
                path,
                Work::Render(options),
                self.project.as_ref().clone(),
                Some(self.clone()),
            );
        });
    }

    fn background(&self) {
        apply(&self.editor, |e| {
            e.skim(None);
            e.note("后台导出中 · 点击导出查看进度");
        });
        self.dialog.hide();
    }

    fn dismiss(self: &Rc<Self>) {
        if self.phase.get() == Phase::Running {
            self.background();
        } else {
            self.dialog.close();
        }
    }

    fn tick(&self) {
        match self.phase.get() {
            Phase::Options => {
                if self
                    .editor
                    .upgrade()
                    .and_then(|e| e.try_borrow().ok().map(|e| e.skim_time.is_some()))
                    .unwrap_or(false)
                {
                    self.preview.queue_draw();
                }
            }
            Phase::Running => {}
            Phase::Done => {
                let mut player = self.player.borrow_mut();
                if let Some(v) = player.as_mut() {
                    match v.poll() {
                        Ok(Some(time)) => {
                            self.time.set_text(&stamp(time));
                            self.slider.set_value(time);
                            if !v.playing {
                                set_image(&self.play, "play");
                            }
                            self.preview.queue_draw();
                        }
                        Ok(None) => {}
                        Err(error) => {
                            player.take();
                            self.playbar.set_sensitive(false);
                            self.warn(&error);
                        }
                    }
                }
            }
        }
    }

    fn draw(&self, cr: &Context) {
        let (w, h) = (WIDTH as f64, 222.);
        fill(cr, (0., 0., w, h), 0x1a1e24, 10.);
        rounded(cr, (0., 0., w, h), 10.);
        cr.clip();
        let mut value = self.progress.get();
        if self.phase.get() == Phase::Done {
            if let Some(image) = self.player.borrow().as_ref().and_then(Player::frame) {
                let (iw, ih) = (image.width() as f64, image.height() as f64);
                let scale = (w / iw).min(h / ih);
                blit(
                    cr,
                    &image,
                    (
                        (w - iw * scale) * 0.5,
                        (h - ih * scale) * 0.5,
                        iw * scale,
                        ih * scale,
                    ),
                );
            }
        } else {
            apply(&self.editor, |e| {
                let (x, y, cw, ch) = e.content().0;
                let scale = (w / cw).min(h / ch);
                if self.phase.get() == Phase::Options {
                    value = ((e.preview_time() - self.start_time) / self.project.duration())
                        .clamp(0., 1.);
                }
                let _ = cr.save();
                cr.translate((w - scale * cw) * 0.5, (h - scale * ch) * 0.5);
                cr.scale(scale, scale);
                cr.translate(-x, -y);
                e.draw_video(cr);
                let _ = cr.restore();
            });
        }
        let chip = |value: &str, x: f64, y: f64, size: f64| {
            let layout = pangocairo::functions::create_layout(cr);
            let mut font = pango::FontDescription::from_string("DejaVu Sans Mono");
            font.set_absolute_size(size * pango::SCALE as f64);
            layout.set_font_description(Some(&font));
            layout.set_text(value);
            let (cw, ch) = layout.pixel_size();
            rounded(cr, (x, y, cw as f64 + 12., ch as f64 + 2.), 5.);
            cr.set_source_rgba(0., 0., 0., 0.48);
            let _ = cr.fill();
            rgb(cr, 0xffffff);
            cr.move_to(x + 6., y + 1.);
            pangocairo::functions::show_layout(cr, &layout);
        };
        if self.controls.audio.is_active() {
            cr.set_source_rgba(0., 0., 0., 0.3);
            let _ = cr.paint();
            chip("AAC · M4A", w / 2. - 42., h / 2. - 9., 13.);
        }
        if self.phase.get() != Phase::Done {
            chip(&stamp(value * self.project.duration()), 10., 10., 11.5);
            for (span, alpha) in [(1., 0.45), (value, 1.)] {
                rounded(cr, (10., h - 13., (w - 20.) * span, 3.), 1.5);
                cr.set_source_rgba(1., 1., 1., alpha);
                let _ = cr.fill();
            }
        }
    }

    fn detach_status(&self) {
        for widget in [
            self.ring.upcast_ref::<gtk::Widget>(),
            self.percent.upcast_ref(),
            self.status.upcast_ref(),
            self.completed.upcast_ref(),
            self.remaining.upcast_ref(),
        ] {
            if let Some(parent) = widget
                .parent()
                .and_then(|v| v.downcast::<gtk::Container>().ok())
            {
                parent.remove(widget);
            }
        }
    }

    fn delivery(&self, phase: Phase) -> gtk::Box {
        self.phase.set(phase);
        self.header.set_text("导出");
        clear(&self.footer);
        self.detach_status();
        clear(&self.right);
        self.notice.hide();
        let stack = gtk::Box::new(Vertical, 12);
        stack.set_valign(gtk::Align::Center);
        let indicator = gtk::Box::new(Horizontal, 18);
        indicator.add(&self.ring);
        indicator.add(&self.percent);
        stack.add(&indicator);
        self.right.pack_start(&stack, true, true, 0);
        stack
    }

    fn running(self: &Rc<Self>) {
        self.update_close_hint("关闭，导出在后台继续 (Esc)");
        let stack = self.delivery(Phase::Running);
        let o = self.controls.read();
        let audio = o.codec == "aac";
        self.status.set_text(if audio {
            "正在导出声音"
        } else {
            "正在导出视频"
        });
        let title = gtk::Box::new(Vertical, 4);
        title.add(&self.status);
        title.add(&text("可以继续编辑，导出在后台进行", "caption"));
        stack.add(&title);
        stack.add(&gtk::Separator::new(Horizontal));
        let stats = gtk::Box::new(Vertical, 4);
        let row = |key: &str, value: &gtk::Label| {
            let line = gtk::Box::new(Horizontal, 14);
            let heading = text(key, "caption");
            heading.set_size_request(54, -1);
            line.add(&heading);
            line.pack_start(value, true, true, 0);
            stats.add(&line);
        };
        row("已完成", &self.completed);
        if !audio {
            let (w, h) = dimensions(&self.project, &o);
            let codec = if o.codec == "h264" { "H.264" } else { "HEVC" };
            let summary = label(&format!(
                "{} · {w} × {h} · {} fps · {}",
                codec,
                o.fps,
                QUALITY[quality(o.crf)].1
            ));
            summary.set_tooltip_text(Some(&summary.text()));
            row("编码规格", &summary);
        }
        row("剩余约", &self.remaining);
        let filename = label(&self.basename());
        filename.set_ellipsize(pango::EllipsizeMode::Middle);
        row("文件", &filename);
        stack.add(&stats);
        let background = action("在后台继续", "", 0, "normal");
        self.on(&background, Self::dismiss);
        self.stop.set_sensitive(true);
        self.footer.pack_end(&background, false, false, 0);
        self.footer.pack_end(&self.stop, false, false, 0);
        self.footer.show_all();
        self.right.show_all();
        self.progress(0.);
    }

    pub(super) fn cancellation(&self) -> Arc<AtomicBool> {
        self.cancel.borrow().clone()
    }

    pub(super) fn progress(&self, v: f64) {
        let fraction = v.clamp(0., 0.99);
        self.progress.set(fraction);
        self.percent.set_text(&format!("{:.0}%", fraction * 100.));
        let duration = self.project.duration();
        self.completed.set_text(&format!(
            "{} / {}",
            stamp(duration * fraction),
            stamp(duration)
        ));
        let t = self.job_start.get().elapsed().as_secs_f64();
        self.remaining.set_text(&if fraction > 0. && t >= 0.25 {
            elapsed((1. - fraction) * t / fraction)
        } else {
            "正在估算…".to_owned()
        });
        self.ring.queue_draw();
        self.preview.queue_draw();
    }

    fn basename(&self) -> String {
        self.path
            .borrow()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    pub(super) fn finish(self: &Rc<Self>, error: Option<&str>) {
        let visible = self.dialog.is_visible();
        if let Some(message) = error {
            self.options();
            self.warn(message);
            if !visible {
                self.dialog.hide();
            }
            return;
        }
        self.update_close_hint("关闭 (Esc)");
        let stack = self.delivery(Phase::Done);
        self.percent.set_text("100%");
        self.progress.set(1.);
        self.ring.queue_draw();
        self.status.set_text("导出完成");
        let title = gtk::Box::new(Vertical, 4);
        title.add(&self.status);
        title.add(&text(
            &format!(
                "用时 {}",
                elapsed(self.job_start.get().elapsed().as_secs_f64())
            ),
            "caption",
        ));
        stack.add(&title);
        let path = self.path.borrow();
        let details = gtk::Box::new(Horizontal, 10);
        let o = self.controls.read();
        let audio = o.codec == "aac";
        let kind = icon(
            if audio {
                "export-audio"
            } else {
                "export-video"
            },
            15,
        );
        kind.set_margin(8);
        details.add(&kind);
        let info = gtk::Box::new(Vertical, 0);
        let filename = label(&self.basename());
        filename.style_context().add_class("fact");
        filename.set_ellipsize(pango::EllipsizeMode::Middle);
        filename.set_tooltip_text(Some(&path.display().to_string()));
        let format = match o.codec.as_str() {
            "aac" => "M4A (AAC)",
            "hevc" => "MP4 (HEVC)",
            _ => "MP4 (H.264)",
        };
        let bytes = path.metadata().map(|v| bytes(v.len())).unwrap_or_default();
        let detail = label(&format!(
            "{} · {format} · {bytes}",
            folder(&self.controls.dir.borrow())
        ));
        detail.style_context().add_class("detail");
        info.add(&filename);
        info.add(&detail);
        details.pack_start(&info, true, true, 0);
        stack.add(&details);
        let links = gtk::Box::new(Horizontal, 8);
        let open = action("打开文件", "export-reveal", 13, "normal");
        let reveal = action("在文件夹中显示", "export-folder", 13, "normal");
        self.on(&open, |p| p.launch(&p.path.borrow()));
        self.on(&reveal, |p| p.launch(&p.controls.dir.borrow()));
        links.add(&open);
        links.add(&reveal);
        stack.add(&links);
        let coffee = action("喜欢 DogSC？请作者喝杯咖啡", "export-donate", 13, "coffee");
        coffee.set_halign(gtk::Align::Start);
        self.on(&coffee, Self::support);
        stack.add(&coffee);
        let reset = action("重新设置", "export-again", 14, "normal");
        let done = action("完成", "export-check", 15, "primary");
        self.on(&reset, |p| {
            let c = &p.controls;
            let name = suggest(&c.dir.borrow(), &c.file.text(), extension(&c.read()));
            c.file.set_text(&name);
            p.options();
        });
        self.on(&done, Self::dismiss);
        self.footer.pack_end(&done, false, false, 0);
        self.footer.pack_end(&reset, false, false, 0);
        self.footer.show_all();
        self.right.show_all();
        self.playbar.show_all();
        self.playbar.set_sensitive(true);
        self.time.set_text("0:00");
        self.slider.set_value(0.);
        set_image(&self.play, "play");
        match Player::open(&path) {
            Ok(player) => {
                self.player.replace(Some(player));
            }
            Err(error) => {
                self.playbar.set_sensitive(false);
                self.warn(&error);
            }
        }
        self.preview.queue_draw();
    }

    fn support(self: &Rc<Self>) {
        let data = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../Resources/Support/AppreciationCode.jpg"
        ));
        let Ok(photo) = Pixbuf::from_read(std::io::Cursor::new(data)) else {
            return;
        };
        let h = 360 * photo.height() / photo.width();
        let Some(photo) = photo.scale_simple(360, h, gdk_pixbuf::InterpType::Bilinear) else {
            return;
        };
        let d = gtk::Dialog::with_buttons(
            Some("请作者喝杯咖啡"),
            Some(&self.dialog),
            gtk::DialogFlags::MODAL,
            &[("关闭", Response::Close)],
        );
        d.content_area().add(&gtk::Image::from_pixbuf(Some(&photo)));
        d.show_all();
        d.run();
        d.close();
    }
}

fn folder(dir: &Path) -> String {
    dir.file_name()
        .unwrap_or(dir.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/EditorExportViewsTests.rs"]
mod tests;
