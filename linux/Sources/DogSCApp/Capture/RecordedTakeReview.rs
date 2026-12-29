//! RecordedTakeReview.swift uses the unedited take as its poster and player.
//! Share the editor's decoders and source clock across pause/resume boundaries.
use super::*;
use dogsc::editor::playback::{Preview, Role};

fn clock(time: f64) -> String {
    let t = time.floor() as u64;
    format!("{:02}:{:02}", t / 60, t % 60)
}

pub(super) struct TakeReview {
    project: Rc<Project>,
    player: RefCell<Preview>,
    pub position: Cell<f64>,
    pub ready: Cell<bool>,
    pub play: gtk::Button,
    pub view: gtk::Box,
    image: gtk::DrawingArea,
    meta: gtk::Label,
    elapsed: gtk::Label,
    seek: gtk::Scale,
    timeline: gtk::Box,
    message: gtk::Label,
}

impl TakeReview {
    pub fn new(project: Rc<Project>) -> Rc<Self> {
        let view = gtk::Box::new(Vertical, 0);
        let image = gtk::DrawingArea::new();
        image.set_size_request(338, 190);
        image.style_context().add_class("poster");
        image.set_tooltip_text(Some("录制画面预览 · 点击播放或暂停"));
        image.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
        view.add(&image);
        let row = gtk::Box::new(Horizontal, 10);
        row.set_size_request(-1, 40);
        row.set_margin_start(2);
        row.set_margin_end(2);
        let play = tool("recorder-play", 15, "播放 · 空格", 30, 30);
        play.style_context().add_class("review-play");
        row.add(&play);
        let s = &project.sources[project.segments[0].source];
        let duration = project.duration();
        let meta = gtk::Label::new(Some(&format!(
            "{} · {} × {}",
            clock(duration),
            s.width,
            s.height
        )));
        row.add(&meta);
        let timeline = gtk::Box::new(Horizontal, 8);
        let elapsed = gtk::Label::new(Some("00:00"));
        timeline.add(&elapsed);
        let seek = gtk::Scale::with_range(Horizontal, 0., duration.max(0.001), 0.01);
        seek.set_draw_value(false);
        timeline.pack_start(&seek, true, true, 0);
        timeline.add(&gtk::Label::new(Some(&clock(duration))));
        timeline.show_all();
        timeline.set_no_show_all(true);
        timeline.hide();
        row.pack_start(&timeline, true, true, 0);
        row.style_context().add_class("muted");
        view.add(&row);
        let message = gtk::Label::new(None);
        message.set_line_wrap(true);
        message.set_max_width_chars(30);
        message.set_no_show_all(true);
        view.add(&message);
        let review = Rc::new(Self {
            project,
            player: RefCell::new(Preview::default()),
            position: Cell::new(0.),
            ready: Cell::new(false),
            play,
            view,
            image,
            meta,
            elapsed,
            seek,
            timeline,
            message,
        });
        review
            .play
            .connect_clicked(clone!(@weak review=>move|_|review.toggle()));
        review.image.connect_button_press_event(
            clone!(@weak review=>@default-return Propagation::Proceed,move|_,e|{
                if e.button()==1{review.toggle();return Propagation::Stop}
                Propagation::Proceed
            }),
        );
        review.image.connect_draw(
            clone!(@weak review=>@default-return Propagation::Proceed,move|_,cr|{
                review.paint(cr);
                Propagation::Stop
            }),
        );
        review.seek.connect_change_value(
            clone!(@weak review=>@default-return Propagation::Proceed,move|_,_,value|{
                let playing=review.player.borrow().playing;
                review.go(value,playing);
                Propagation::Stop
            }),
        );
        review.go(0., false);
        let weak = Rc::downgrade(&review);
        glib::timeout_add_local(Duration::from_millis(33), move || {
            let Some(review) = weak.upgrade() else {
                return ControlFlow::Break;
            };
            if review.view.is_mapped() {
                review.tick();
            }
            ControlFlow::Continue
        });
        review
    }
    pub fn unload(&self) {
        *self.player.borrow_mut() = Preview::default();
        self.ready.set(false);
    }
    pub fn toggle(&self) {
        let play = !self.player.borrow().playing;
        let t = self.position.get();
        self.meta.hide();
        self.timeline.show();
        self.go(
            if t >= self.project.duration() - 0.001 {
                0.
            } else {
                t
            },
            play,
        );
    }
    pub fn go(&self, t: f64, play: bool) {
        let t = t.clamp(0., self.project.duration());
        self.ready.set(false);
        self.show(t);
        self.message.hide();
        let result = self
            .player
            .borrow_mut()
            .seek(&self.project, t, play, 1., 1.);
        if let Err(e) = result {
            self.failure(&e);
            return;
        }
        set_icon(
            &self.play,
            if play {
                "recorder-pause"
            } else {
                "recorder-play"
            },
            15,
        );
        self.play.set_tooltip_text(Some(if play {
            "暂停 · 空格"
        } else {
            "播放 · 空格"
        }));
    }
    fn failure(&self, e: &str) {
        self.unload();
        set_icon(&self.play, "recorder-play", 15);
        self.message.set_text(e);
        self.message.show();
    }
    fn show(&self, t: f64) {
        self.position.set(t);
        self.elapsed.set_text(&clock(t));
        self.seek.set_value(t);
        self.image.queue_draw();
    }
    fn tick(&self) {
        let state = self.player.borrow_mut().poll();
        let (updated, eos) = match state {
            Ok(value) => value,
            Err(e) => {
                self.failure(&e);
                return;
            }
        };
        if updated {
            self.image.queue_draw();
        }
        let stamp = self.player.borrow().position();
        let (i, _) = self.project.locate(self.position.get());
        let seg = &self.project.segments[i];
        let base: f64 = self.project.segments[..i].iter().map(|s| s.length()).sum();
        if eos || stamp.is_some_and(|t| t >= seg.start + seg.duration - 1e-9) {
            let next = i + 1 < self.project.segments.len();
            self.go(
                if next {
                    base + seg.length() + 1e-8
                } else {
                    self.project.duration()
                },
                next,
            );
        } else if let Some(t) = stamp {
            self.show(base + ((t - seg.start) / seg.speed).clamp(0., seg.length()));
        }
    }
    fn paint(&self, cr: &cairo::Context) {
        let (w, h) = (
            self.image.allocated_width() as f64,
            self.image.allocated_height() as f64,
        );
        gtk::render_background(&self.image.style_context(), cr, 0., 0., w, h);
        let player = self.player.borrow();
        let Some(frame) = player.frame(Role::Main) else {
            return;
        };
        self.ready.set(true);
        let (i, t) = self.project.locate(self.position.get());
        let src = &self.project.sources[self.project.segments[i].source];
        let (iw, ih) = (f64::from(frame.width()), f64::from(frame.height()));
        let scale = (w / iw).min(h / ih);
        let (x, y) = ((w - iw * scale) * 0.5, (h - ih * scale) * 0.5);
        let rect = (x, y, iw * scale, ih * scale);
        let _ = cr.save();
        for (cx, cy, quarter) in [
            (w - 10., 10., -1.),
            (w - 10., h - 10., 0.),
            (10., h - 10., 1.),
            (10., 10., 2.),
        ] {
            let a = std::f64::consts::FRAC_PI_2;
            cr.arc(cx, cy, 10., quarter * a, (quarter + 1.) * a);
        }
        cr.close_path();
        cr.clip();
        let _ = cr.save();
        cr.translate(x, y);
        cr.scale(scale, scale);
        let _ = cr.set_source_surface(&frame, 0., 0.);
        let _ = cr.paint();
        let _ = cr.restore();
        dogsc::cursor::paint(cr, src, t, &self.project.cursor, &self.project.motion, rect);
        if let Some(camera) = player.frame(Role::Camera) {
            let dest = dogsc::scene::camera_rect(
                &self.project,
                rect,
                camera.width() as f64,
                camera.height() as f64,
            );
            dogsc::scene::paint_camera(cr, &self.project, rect, dest, &camera);
        }
        let _ = cr.restore();
    }
}
