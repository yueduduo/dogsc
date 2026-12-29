//! Recorded takes have already been committed atomically. Closing the
//! review, Escape, save and another take all preserve the existing package.
use super::review::TakeReview;
use super::*;
use std::rc::Weak;
#[path = "RecordedPackage.rs"]
mod package;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Take,
    PendingTrash,
    Closed,
}

pub(super) struct Completion {
    owner: Weak<Bar>,
    pub window: gtk::Window,
    project: Rc<Project>,
    pub review: Rc<TakeReview>,
    pub edit: gtk::Button,
    pub save: gtk::Button,
    pub again: gtk::Button,
    pub trash: gtk::Button,
    pub undo: gtk::Button,
    original: Option<std::fs::File>,
    stage: Cell<Stage>,
    generation: Cell<u32>,
    stack: gtk::Stack,
    countdown: gtk::ProgressBar,
    bounds: gdk::Rectangle,
}

fn screen(owner: &gtk::Window) -> gdk::Rectangle {
    owner
        .window()
        .and_then(|w| w.display().monitor_at_window(&w))
        .or_else(|| gdk::Display::default()?.primary_monitor())
        .map(|m| m.workarea())
        .unwrap_or_else(|| gdk::Rectangle::new(0, 0, 1024, 768))
}
fn position(window: &gtk::Window, bounds: gdk::Rectangle) -> (i32, i32) {
    let (_, size) = window.preferred_size();
    let (x, y) = (
        bounds.x() + (bounds.width() - size.width - 28).max(0),
        bounds.y() + (bounds.height() - size.height - 28).max(0),
    );
    window.move_(x, y);
    window.resize(1, 1);
    (x, y)
}
fn action(icon: &str, name: &str, last: bool) -> gtk::Button {
    let button = surface::button(name, -1, 32);
    let row = gtk::Box::new(Horizontal, 6);
    let label = gtk::Label::new(Some(name));
    if !last {
        row.add(&dogsc::icons::icon(icon, 15));
    }
    row.add(&label);
    if last {
        row.add(&dogsc::icons::icon(icon, 12));
    }
    button.add(&row);
    button
}
fn strip(name: &str, detail: &str, button: &gtk::Button) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 8);
    row.set_size_request(264, 34);
    row.set_margin(12);
    let labels = gtk::Box::new(Vertical, 2);
    let title = gtk::Label::new(Some(name));
    title.set_xalign(0.);
    title.style_context().add_class("card-title");
    let subtitle = gtk::Label::new(Some(detail));
    subtitle.set_xalign(0.);
    subtitle.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    subtitle.set_max_width_chars(18);
    subtitle.style_context().add_class("muted");
    subtitle.style_context().add_class("key-hint");
    labels.add(&title);
    labels.add(&subtitle);
    row.pack_start(&labels, true, true, 0);
    row.add(button);
    row
}
impl Completion {
    pub fn show(bar: &Rc<Bar>, project: Project) {
        let bounds = screen(&bar.window);
        bar.window.hide();
        let project = Rc::new(project);
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_widget_name("recording-complete");
        window.set_title("DogSC · 录制完成");
        surface::floating(&window);
        card(&window);
        let stack = gtk::Stack::new();
        stack.set_homogeneous(false);
        window.add(&stack);
        let take = gtk::Box::new(Vertical, 0);
        take.set_margin(10);
        let head = gtk::Box::new(Horizontal, 6);
        head.set_size_request(-1, 27);
        head.set_margin_bottom(6);
        if let Ok(icon) = gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(include_bytes!(
            concat!(env!("CARGO_MANIFEST_DIR"), "/Resources/AppIconMaster.png")
        ))) {
            let logo = icon.scale_simple(17, 17, gdk_pixbuf::InterpType::Bilinear);
            head.add(&gtk::Image::from_pixbuf(logo.as_ref()));
        }
        let title = gtk::Label::new(Some("回看"));
        title.style_context().add_class("card-title");
        head.add(&title);
        let rule = gtk::Separator::new(Vertical);
        rule.set_size_request(1, 13);
        rule.set_valign(gtk::Align::Center);
        head.add(&rule);
        let name = gtk::Label::new(Some(&project.title));
        name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        name.set_max_width_chars(20);
        name.set_xalign(0.);
        name.set_tooltip_text(Some(&project.root.display().to_string()));
        name.style_context().add_class("muted");
        head.pack_start(&name, true, true, 0);
        let theme = tool(
            if surface::dark() { "moon" } else { "sun" },
            17,
            "切换回看外观",
            27,
            27,
        );
        theme.connect_clicked(clone!(@weak window=>move|btn|{
            let c=window.style_context();
            if c.has_class("night"){c.remove_class("night");set_icon(btn,"sun",17)}else{c.add_class("night");set_icon(btn,"moon",17)}
        }));
        head.add(&theme);
        let close = tool("close", 13, "保存并关闭 · Esc", 27, 27);
        head.add(&close);
        take.add(&head);
        let review = TakeReview::new(project.clone());
        take.add(&review.view);
        take.add(&gtk::Separator::new(Horizontal));
        let actions = gtk::Box::new(Horizontal, 4);
        actions.set_margin_top(8);
        let trash = tool("trash", 15, "移到回收站…", 32, 32);
        let again = action("redo", "再录一段", false);
        again.style_context().add_class("repeat");
        again.set_tooltip_text(Some("保留本次录制，再确认下一段的录制范围"));
        let save = gtk::Button::with_label("保存项目");
        save.style_context().add_class("soft");
        let edit = action("arrow-right", "进入剪辑台", true);
        edit.style_context().add_class("primary");
        actions.add(&trash);
        actions.add(&again);
        actions.pack_end(&edit, false, false, 0);
        actions.pack_end(&save, false, false, 0);
        take.add(&actions);
        stack.add_named(&take, "take");
        let undo = gtk::Button::with_label("撤销");
        undo.style_context().add_class("soft");
        let pending = gtk::Box::new(Vertical, 0);
        pending.add(&strip("即将移到回收站", &project.title, &undo));
        let countdown = gtk::ProgressBar::new();
        pending.add(&countdown);
        stack.add_named(&pending, "pending");
        let card = Rc::new(Self {
            owner: Rc::downgrade(bar),
            window,
            original: std::fs::File::open(&project.root).ok(),
            project,
            review,
            edit,
            save,
            again,
            trash,
            undo,
            stack,
            countdown,
            bounds,
            stage: Cell::new(Stage::Take),
            generation: Cell::new(0),
        });
        close.connect_clicked(clone!(@weak card=>move|_|card.keep()));
        card.save
            .connect_clicked(clone!(@weak card=>move|_|card.keep()));
        card.edit
            .connect_clicked(clone!(@weak card=>move|_|card.open()));
        card.again
            .connect_clicked(clone!(@weak card=>move|_|card.repeat()));
        card.trash
            .connect_clicked(clone!(@weak card=>move|_|card.confirm_trash()));
        card.undo
            .connect_clicked(clone!(@weak card=>move|_|card.undo()));
        card.window.connect_delete_event(
            clone!(@weak card=>@default-return Propagation::Proceed,move|_,_|{
                if card.stage.get()==Stage::Closed{return Propagation::Proceed}
                card.escape();Propagation::Stop
            }),
        );
        card.window.connect_key_press_event(
            clone!(@weak card=>@default-return Propagation::Proceed,move|_,e|{
                use gdk::keys::constants as key;
                let ctrl=e.state().contains(gdk::ModifierType::CONTROL_MASK);
                match e.keyval(){
                    key::Escape=>card.escape(),
                    key::w if ctrl=>card.escape(),
                    key::z if ctrl=>card.undo(),
                    key::Return|key::KP_Enter if card.stage.get()==Stage::Take=>card.open(),
                    key::space if card.stage.get()==Stage::Take=>card.review.toggle(),
                    _=>return Propagation::Proceed,
                }
                Propagation::Stop
            }),
        );
        card.stack.show_all();
        card.stack.set_visible_child_name("take");
        card.slide_in();
        *bar.completion.borrow_mut() = Some(card);
    }

    fn slide_in(self: &Rc<Self>) {
        let (x, y) = position(&self.window, self.bounds);
        if !gtk::Settings::default().is_some_and(|s| s.is_gtk_enable_animations()) {
            self.window.show_all();
            return;
        }
        let window = self.window.upcast_ref::<gtk::Widget>();
        window.set_opacity(0.);
        self.window.move_(x + 12, y);
        self.window.show_all();
        let start = Instant::now();
        let weak = Rc::downgrade(self);
        self.window.add_tick_callback(move |window, _| {
            let t = (start.elapsed().as_secs_f64() / 0.22).min(1.);
            if weak.upgrade().is_none_or(|c| c.stage.get() != Stage::Take) {
                window.upcast_ref::<gtk::Widget>().set_opacity(1.);
                return ControlFlow::Break;
            }
            let rest = (1. - t).powi(4);
            window.move_(x + (12. * rest).round() as i32, y);
            window.upcast_ref::<gtk::Widget>().set_opacity(1. - rest);
            if t >= 1. {
                ControlFlow::Break
            } else {
                ControlFlow::Continue
            }
        });
    }

    fn close(&self) -> Option<Rc<Bar>> {
        if self.stage.replace(Stage::Closed) == Stage::Closed {
            return None;
        }
        self.review.unload();
        self.window.hide();
        self.window.close();
        let bar = self.owner.upgrade()?;
        bar.completion.borrow_mut().take();
        Some(bar)
    }

    fn open(&self) {
        if let Some(bar) = self.close() {
            bar.edit_at((*self.project).clone(), self.review.position.get());
        }
    }

    fn keep(&self) {
        if let Some(bar) = self.close() {
            bar.remember(Some(self.project.root.clone()));
            bar.show("setup");
            let toast = gtk::Window::new(gtk::WindowType::Popup);
            surface::floating(&toast);
            card(&toast);
            toast.set_widget_name("recording-saved");
            toast.set_transient_for(Some(&bar.window));
            let open = gtk::Button::with_label("打开");
            open.style_context().add_class("soft");
            let root = self.project.root.clone();
            open.connect_clicked(clone!(@weak bar,@weak toast=>move|_|{
                toast.close();
                match Project::load(&root){Ok(p)=>bar.edit(p),Err(e)=>error(&bar.window,&e)}
            }));
            let labels = strip("已保存", &self.project.title, &open);
            labels.set_tooltip_text(Some(&self.project.root.display().to_string()));
            toast.add(&labels);
            labels.show_all();
            position(&toast, self.bounds);
            toast.show_all();
            let start = Instant::now();
            let weak = Rc::downgrade(&bar);
            glib::timeout_add_local(Duration::from_millis(40), move || {
                if !toast.is_visible() {
                    return ControlFlow::Break;
                }
                if start.elapsed().as_secs() >= 3
                    || !weak.upgrade().is_some_and(|bar| {
                        bar.window.is_visible()
                            && bar.stack.visible_child_name().as_deref() == Some("setup")
                    })
                {
                    toast.close();
                    return ControlFlow::Break;
                }
                ControlFlow::Continue
            });
        }
    }

    fn repeat(&self) {
        if let Some(bar) = self.close() {
            bar.remember(Some(self.project.root.clone()));
            bar.show("setup");
            if let Err(e) = bar.prepare() {
                error(&bar.window, &e);
            }
        }
    }

    fn escape(&self) {
        match self.stage.get() {
            Stage::Take => self.keep(),
            Stage::PendingTrash => self.undo(),
            Stage::Closed => (),
        }
    }
    fn undo(&self) {
        if self.stage.get() != Stage::PendingTrash {
            return;
        }
        self.stage.set(Stage::Take);
        self.stack.set_visible_child_name("take");
        position(&self.window, self.bounds);
        self.review.go(self.review.position.get(), false);
    }
    fn confirm_trash(self: &Rc<Self>) {
        if self.stage.get() != Stage::Take {
            return;
        }
        self.review.go(self.review.position.get(), false);
        let d = dialog(&self.window, "将本次录制移到回收站？", "移到回收站");
        let body = gtk::Label::new(Some(&format!(
            "{}\n确认后有 5 秒可以撤销。",
            self.project.title
        )));
        body.set_line_wrap(true);
        body.set_max_width_chars(28);
        d.content_area().add(&body);
        d.set_default_response(Response::Cancel);
        d.show_all();
        let confirmed = d.run() == Response::Ok;
        d.hide();
        d.close();
        if !confirmed || self.stage.get() != Stage::Take {
            return;
        }
        self.review.unload();
        self.stage.set(Stage::PendingTrash);
        let id = self.generation.get().wrapping_add(1);
        self.generation.set(id);
        self.stack.set_visible_child_name("pending");
        self.countdown.set_fraction(1.);
        position(&self.window, self.bounds);
        let start = Instant::now();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(50), move || {
            let Some(card) = weak
                .upgrade()
                .filter(|c| c.stage.get() == Stage::PendingTrash && c.generation.get() == id)
            else {
                return ControlFlow::Break;
            };
            let remaining = (1. - start.elapsed().as_secs_f64() / 5.).max(0.);
            card.countdown.set_fraction(remaining);
            if remaining > 0. {
                return ControlFlow::Continue;
            }
            match card.move_to_trash() {
                Ok(()) => {
                    if let Some(bar) = card.close() {
                        if bar.prefs.borrow().recent_project.as_ref() == Some(&card.project.root) {
                            bar.remember(None);
                        }
                        bar.show("setup");
                    }
                }
                Err(e) => {
                    card.undo();
                    error(&card.window, &e);
                }
            }
            ControlFlow::Break
        });
    }
    fn move_to_trash(&self) -> Result<()> {
        package::discard(&self.project.root, self.original.as_ref())
    }
}
