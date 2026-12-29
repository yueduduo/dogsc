//! Live camera setup and a local-only teleprompter. No script is saved to disk.
#[path = "CameraBeauty.rs"]
mod effects;
pub use effects::Beauty;
use effects::PreviewFilter;
use glib::ControlFlow;
use gstreamer::{self as gst, prelude::*};
use gstreamer_app::AppSink;
use gtk::{prelude::*, Orientation::Horizontal, ResponseType as Response};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Draft {
    text: String,
    preview_mirror: bool,
    record_mirror: bool,
    beauty: Beauty,
    previous: Beauty,
    font_size: f64,
    speed: f64,
}

thread_local! {
    static DRAFT: RefCell<Draft> = RefCell::new(Draft::default());
}

pub fn mirror_enabled() -> bool {
    DRAFT.with(|draft| draft.borrow().record_mirror)
}

pub fn beauty() -> Beauty {
    DRAFT.with(|draft| draft.borrow().beauty)
}

pub fn toggle_mirror() {
    DRAFT.with(|draft| {
        let mut draft = draft.borrow_mut();
        draft.record_mirror = !draft.record_mirror;
        draft.preview_mirror = draft.record_mirror;
    });
}

pub fn toggle_beauty() {
    DRAFT.with(|draft| {
        let mut draft = draft.borrow_mut();
        draft.beauty = if draft.beauty.enabled() {
            Beauty::default()
        } else if draft.previous.enabled() {
            draft.previous
        } else {
            Beauty::PRESET
        };
    });
}

pub fn preview(parent: &gtk::Window, device: &str) -> Result<bool, String> {
    preview_device(parent, device, true)
}

pub fn picture_in_picture(parent: &gtk::Window, device: &str) -> Result<bool, String> {
    preview_device(parent, device, false)
}

fn preview_device(parent: &gtk::Window, device: &str, show_script: bool) -> Result<bool, String> {
    gst::init().map_err(|e| e.to_string())?;
    setup(parent, Camera::device(device)?, show_script)
}

impl Camera {
    fn device(device: &str) -> Result<Self, String> {
        let camera = Camera::new("v4l2src")?;
        camera
            .0
            .by_name("camera")
            .ok_or("找不到摄像头组件")?
            .set_property("device", device);

        Ok(camera)
    }
}

pub(crate) struct CameraFrames {
    _pipeline: Camera,
    sink: AppSink,
    bus: gst::Bus,
    last: Instant,
    filter: Option<PreviewFilter>,
}
impl CameraFrames {
    pub(crate) fn open(device: &str) -> Result<Self, String> {
        Self::start(Camera::device(device)?)
    }
    #[cfg(test)]
    pub(crate) fn synthetic() -> Result<Self, String> {
        Self::start(Camera::new("videotestsrc is-live=true")?)
    }
    fn start(camera: Camera) -> Result<Self, String> {
        let sink = camera
            .0
            .by_name("preview")
            .and_then(|e| e.downcast::<AppSink>().ok())
            .ok_or("找不到预览组件 appsink")?;
        let bus = camera.0.bus().ok_or("无法创建相机预览")?;
        camera
            .0
            .set_state(gst::State::Playing)
            .map_err(|_| "无法打开摄像头，请检查设备权限或关闭占用摄像头的应用。")?;
        Ok(Self {
            _pipeline: camera,
            sink,
            bus,
            last: Instant::now(),
            filter: None,
        })
    }
    pub(crate) fn poll(&mut self, settings: Beauty) -> Result<Option<Vec<u8>>, String> {
        if let Some(m) = self
            .bus
            .pop_filtered(&[gst::MessageType::Error, gst::MessageType::Eos])
        {
            return Err(match m.view() {
                gst::MessageView::Error(e) => e.error().to_string(),
                _ => "摄像头已断开".into(),
            });
        }
        if self.last.elapsed() > Duration::from_secs(8) {
            return Err("等待摄像头画面超时".into());
        }
        let Some(sample) = self.sink.try_pull_sample(gst::ClockTime::ZERO) else {
            return Ok(None);
        };
        let Some(frame) = sample.buffer().and_then(|b| b.map_readable().ok()) else {
            return Ok(None);
        };
        // Negotiated RGB rows are exactly 480 * 3 bytes, aligned to 4.
        let raw = frame.as_slice().to_vec();
        let pixels = if settings.enabled() {
            if self.filter.as_ref().is_none_or(|f| f.settings != settings) {
                self.filter = Some(PreviewFilter::new(settings)?)
            }
            self.filter.as_ref().unwrap().apply(raw)?
        } else {
            self.filter = None;
            Some(raw)
        };
        if pixels.is_some() {
            self.last = Instant::now();
        }
        Ok(pixels)
    }
}
pub(crate) fn apply_camera(mirror: bool, beauty: Beauty) {
    DRAFT.with(|draft| {
        let mut d = draft.borrow_mut();
        d.record_mirror = mirror;
        d.preview_mirror = mirror;
        d.beauty = beauty;
        if beauty.enabled() {
            d.previous = beauty;
        }
    });
}

struct Camera(gst::Pipeline);

impl Camera {
    fn new(input: &'static str) -> Result<Self, String> {
        // Only static source descriptions are used here. Device paths are
        // assigned directly to the element and never parsed as pipeline code.
        let pipeline = gst::parse_launch(&format!(
            "{input} name=camera ! decodebin ! videoconvert ! videoscale ! video/x-raw,format=RGB,width=480,height=270,pixel-aspect-ratio=1/1 ! appsink name=preview max-buffers=1 drop=true sync=false wait-on-eos=false"
        )).map_err(|e| e.to_string())?;
        Ok(Self(pipeline.downcast().map_err(|_| "无法创建相机预览")?))
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // FFmpeg must be able to reopen this device immediately after setup.
        let _ = self.0.set_state(gst::State::Null);
    }
}

fn setup(parent: &gtk::Window, camera: Camera, show_script: bool) -> Result<bool, String> {
    let mut frames = CameraFrames::start(camera)?;

    let dialog = gtk::Dialog::with_buttons(
        Some("摄像头预览"),
        Some(parent),
        gtk::DialogFlags::MODAL,
        &[
            ("取消", Response::Cancel),
            (
                if show_script {
                    "继续录制"
                } else {
                    "应用出镜设置"
                },
                Response::Accept,
            ),
        ],
    );
    dialog.set_response_sensitive(Response::Accept, false);
    let body = dialog.content_area();
    body.set_margin(12);
    body.set_spacing(8);
    let image = gtk::Image::new();
    image.set_size_request(480, 270);
    body.add(&image);
    let switches = gtk::Box::new(Horizontal, 18);
    let mirror = gtk::CheckButton::with_label("镜像预览");
    let burn = gtk::CheckButton::with_label("镜像录制画面");
    switches.add(&mirror);
    switches.add(&burn);
    let enabled = gtk::CheckButton::with_label("美颜");
    enabled.set_tooltip_text(Some("对接近肤色的区域磨皮与提亮，结果直接录入摄像头画面。"));
    switches.add(&enabled);
    body.add(&switches);
    let beauty_controls = gtk::Box::new(Horizontal, 8);
    let adjust = |name: &str| {
        let slider = gtk::Scale::with_range(Horizontal, 0., 100., 1.);
        slider.set_digits(0);
        slider.set_value_pos(gtk::PositionType::Right);
        slider.set_size_request(150, -1);
        beauty_controls.add(&gtk::Label::new(Some(name)));
        beauty_controls.pack_start(&slider, true, true, 0);
        slider
    };
    let smooth = adjust("磨皮 (%)");
    let whiten = adjust("美白 (%)");
    body.add(&beauty_controls);
    let previous = DRAFT.with(|draft| draft.borrow().previous);
    let last = if previous.enabled() {
        previous
    } else {
        Beauty::PRESET
    };
    smooth.set_value(last.smoothing * 100.);
    whiten.set_value(last.whitening * 100.);
    enabled.set_active(beauty().enabled());
    beauty_controls.set_sensitive(enabled.is_active());
    enabled.connect_toggled(move |b| beauty_controls.set_sensitive(b.is_active()));
    let hint = gtk::Label::new(Some("提词稿（仅单独录摄像头时显示，留空关闭）"));
    hint.set_xalign(0.);
    if show_script {
        body.add(&hint);
    }
    let text = gtk::TextView::new();
    text.set_wrap_mode(gtk::WrapMode::WordChar);
    let buffer = text.buffer().expect("GtkTextView supplies a buffer");
    DRAFT.with(|draft| {
        let draft = draft.borrow();
        buffer.set_text(&draft.text);
        mirror.set_active(draft.preview_mirror);
        burn.set_active(draft.record_mirror);
    });
    let scroller = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroller.set_min_content_height(80);
    scroller.add(&text);
    if show_script {
        body.pack_start(&scroller, true, true, 0);
    }
    let selected = {
        let active = enabled.clone();
        let smooth = smooth.clone();
        let whiten = whiten.clone();
        move || {
            if active.is_active() {
                Beauty {
                    smoothing: smooth.value() / 100.,
                    whitening: whiten.value() / 100.,
                }
            } else {
                Beauty::default()
            }
        }
    };

    let failure = Rc::new(RefCell::new(None));
    let error = Rc::clone(&failure);
    let check = dialog.clone();
    let flip = mirror.clone();
    let timer = glib::timeout_add_local(Duration::from_millis(40), move || {
        match frames.poll(selected()) {
            Err(e) => {
                *error.borrow_mut() = Some(e);
                check.response(Response::Reject);
            }
            Ok(None) => (),
            Ok(Some(bytes)) => {
                let pixels = glib::Bytes::from_owned(bytes);
                let pixbuf = gdk_pixbuf::Pixbuf::from_bytes(
                    &pixels,
                    gdk_pixbuf::Colorspace::Rgb,
                    false,
                    8,
                    480,
                    270,
                    480 * 3,
                );
                if flip.is_active() {
                    image.set_from_pixbuf(pixbuf.flip(true).as_ref());
                } else {
                    image.set_from_pixbuf(Some(&pixbuf));
                }
                check.set_response_sensitive(Response::Accept, true);
            }
        }
        ControlFlow::Continue
    });
    dialog.show_all();
    let response = dialog.run();
    timer.remove();
    let (start, end) = buffer.bounds();
    DRAFT.with(|draft| {
        if response != Response::Accept {
            return;
        }
        let mut draft = draft.borrow_mut();
        if show_script {
            draft.text = buffer
                .text(&start, &end, false)
                .unwrap_or_default()
                .to_string();
        }
        draft.preview_mirror = mirror.is_active();
        draft.record_mirror = burn.is_active();
        draft.previous = Beauty {
            smoothing: smooth.value() / 100.,
            whitening: whiten.value() / 100.,
        };
        draft.beauty = if enabled.is_active() {
            draft.previous
        } else {
            Beauty::default()
        };
    });
    dialog.close();
    let error = failure.take();
    error.map_or(Ok(response == Response::Accept), Err)
}

pub fn prompter() -> Option<gtk::Window> {
    let (text, saved_speed, saved_size) = DRAFT.with(|draft| {
        let draft = draft.borrow();
        (draft.text.trim().to_owned(), draft.speed, draft.font_size)
    });
    if text.is_empty() {
        return None;
    }
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title("DogSC · 提词器");
    window.set_default_size(480, 220);
    window.set_keep_above(true);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_margin(10);
    window.add(&body);
    let label = gtk::Label::new(None);
    label.set_line_wrap(true);
    label.set_line_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_xalign(0.);
    label.set_yalign(0.);
    let font = gtk::SpinButton::with_range(12., 64., 1.);
    font.set_value(if saved_size > 0. { saved_size } else { 24. });
    let escaped = glib::markup_escape_text(&text);
    let apply_size = move |label: &gtk::Label, size: i32| {
        label.set_markup(&format!(
            "<span size='{}'>{escaped}</span>",
            size * gtk::pango::SCALE
        ));
    };
    apply_size(&label, font.value_as_int());
    let script = label.clone();
    font.connect_value_changed(move |b| {
        apply_size(&script, b.value_as_int());
        DRAFT.with(|draft| draft.borrow_mut().font_size = b.value());
    });
    let scroller = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.add(&label);
    let scroll = scroller.vadjustment();
    body.pack_start(&scroller, true, true, 0);
    let controls = gtk::Box::new(Horizontal, 8);
    let pause = gtk::ToggleButton::with_label("暂停");
    pause.connect_toggled(|b| b.set_label(if b.is_active() { "继续" } else { "暂停" }));
    let reset = gtk::Button::with_label("回到开头");
    let adjustment = scroll.clone();
    reset.connect_clicked(move |_| adjustment.set_value(0.));
    let speed = gtk::Scale::with_range(Horizontal, 6., 96., 2.);
    speed.set_value(if saved_speed > 0. { saved_speed } else { 24. });
    speed.set_digits(0);
    speed.set_value_pos(gtk::PositionType::Right);
    speed.set_tooltip_text(Some("滚动速度，单位为像素/秒"));
    speed.connect_value_changed(|s| DRAFT.with(|draft| draft.borrow_mut().speed = s.value()));
    controls.add(&pause);
    controls.add(&reset);
    controls.add(&gtk::Label::new(Some("字号")));
    controls.add(&font);
    controls.add(&gtk::Label::new(Some("滚动速度")));
    controls.pack_start(&speed, true, true, 0);
    body.add(&controls);
    let weak = window.downgrade();
    let mut last = Instant::now();
    glib::timeout_add_local(Duration::from_millis(33), move || {
        if !weak.upgrade().is_some_and(|w| w.is_visible()) {
            return ControlFlow::Break;
        }
        let seconds = last.elapsed().as_secs_f64();
        last = Instant::now();
        if !pause.is_active() {
            scroll.set_value(scroll.value() + speed.value() * seconds);
        }
        ControlFlow::Continue
    });
    window.show_all();
    Some(window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Command};

    #[test]
    fn synthetic_preview() {
        if env::var_os("DOGSC_TEST_STUDIO").is_none() {
            let status = Command::new("xvfb-run")
                .arg("-a")
                .arg(format!("/proc/{}/exe", std::process::id()))
                .arg("--exact")
                .arg(std::thread::current().name().unwrap())
                .arg("--nocapture")
                .env("DOGSC_TEST_STUDIO", "1")
                .env("NO_AT_BRIDGE", "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        gtk::init().unwrap();
        gst::init().unwrap();
        assert!(prompter().is_none());
        DRAFT.with(|draft| {
            *draft.borrow_mut() = Draft {
                text: "测试 <words> & 提词器\n".repeat(20),
                preview_mirror: true,
                record_mirror: true,
                beauty: Beauty::PRESET,
                previous: Beauty::PRESET,
                ..Default::default()
            };
        });
        let parent = gtk::Window::new(gtk::WindowType::Toplevel);
        let camera = Camera::new("videotestsrc is-live=true").unwrap();
        let source = camera.0.by_name("camera").unwrap();
        glib::timeout_add_local(Duration::from_millis(30), || {
            let dialog = gtk::Window::list_toplevels()
                .into_iter()
                .find_map(|w| w.downcast::<gtk::Dialog>().ok())
                .unwrap();
            let button = dialog.widget_for_response(Response::Accept).unwrap();
            if button.is_sensitive() {
                dialog.response(Response::Accept);
                return ControlFlow::Break;
            }
            ControlFlow::Continue
        });
        assert!(setup(&parent, camera, true).unwrap());
        assert_eq!(source.current_state(), gst::State::Null);
        assert!(mirror_enabled());
        assert_eq!(beauty(), Beauty::PRESET);
        let prompter = prompter().unwrap();
        let loop_ = glib::MainLoop::new(None, false);
        let done = loop_.clone();
        glib::timeout_add_local_once(Duration::from_millis(220), move || done.quit());
        loop_.run();
        assert!(prompter.is_visible());
        let text = prompter
            .child()
            .unwrap()
            .downcast::<gtk::Box>()
            .unwrap()
            .children()
            .into_iter()
            .find_map(|w| w.downcast::<gtk::ScrolledWindow>().ok())
            .unwrap();
        assert!(
            text.vadjustment().value() > 0.,
            "teleprompter did not scroll"
        );
        let controls = prompter
            .child()
            .unwrap()
            .downcast::<gtk::Box>()
            .unwrap()
            .children()
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Box>().ok())
            .unwrap();
        let font = controls
            .children()
            .into_iter()
            .find_map(|w| w.downcast::<gtk::SpinButton>().ok())
            .unwrap();
        let speed = controls
            .children()
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Scale>().ok())
            .unwrap();
        font.set_value(32.);
        speed.set_value(54.);
        DRAFT
            .with(|draft| assert_eq!((draft.borrow().font_size, draft.borrow().speed), (32., 54.)));
        prompter.close();
        parent.close();
    }
}
