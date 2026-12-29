//! Render the selected time range, including its audio and overlays, then
//! preview the temporary result without changing the document or clipboard.
use super::*;

pub(crate) enum Render {
    Fraction(f64),
    Ready(Result<(tempfile::TempDir, Box<Project>)>),
}

pub(crate) fn render(
    p: &Project,
    send: &mpsc::Sender<Render>,
    cancel: &AtomicBool,
) -> Result<(tempfile::TempDir, Box<Project>)> {
    let dir = tempfile::Builder::new()
        .prefix("dogsc-preview-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let path = dir.path().join("preview.mp4");
    let settings = ExportOptions {
        height: 720,
        fps: 30,
        crf: 21,
        ..Default::default()
    };
    export(
        p,
        &path,
        &settings,
        |f| {
            let _ = send.send(Render::Fraction(f));
        },
        cancel,
    )?;
    let project = Project::new(dir.path().into(), crate::project::probe(&path)?);
    Ok((dir, Box::new(project)))
}

impl Editor {
    pub(super) fn preview_segment(&mut self, segment: Project) {
        let window = self.window.upgrade();
        let dialog = gtk::Dialog::with_buttons(
            Some("片段预渲染"),
            window.as_ref(),
            gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
            &[("关闭", Response::Close)],
        );
        dialog.set_widget_name("dogsc-timeline-preview");
        if self.timeline_dark() {
            dialog.style_context().add_class("dark");
        }
        let area = gtk::DrawingArea::new();
        area.set_size_request(640, 360);
        let bar = gtk::ProgressBar::new();
        bar.set_text(Some("正在预渲染…"));
        bar.set_show_text(true);
        let picture = Rc::new(RefCell::new(None::<ImageSurface>));
        let image = picture.clone();
        area.connect_draw(move |area, cr| {
            rgb(cr, 0x15161a);
            let _ = cr.paint();
            if let Some(image) = image.borrow().as_ref() {
                let (w, h) = (
                    area.allocated_width() as f64,
                    area.allocated_height() as f64,
                );
                let (sw, sh) = (image.width() as f64, image.height() as f64);
                let scale = (w / sw).min(h / sh);
                blit(
                    cr,
                    image,
                    (
                        (w - sw * scale) * 0.5,
                        (h - sh * scale) * 0.5,
                        sw * scale,
                        sh * scale,
                    ),
                );
            }
            Propagation::Stop
        });
        dialog.content_area().pack_start(&area, true, true, 0);
        dialog.content_area().add(&bar);
        dialog.show_all();
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = cancelled.clone();
        let (send, recv) = mpsc::channel();
        thread::spawn(move || {
            let result = render(&segment, &send, &cancel);
            let _ = send.send(Render::Ready(result));
        });
        let mut result = None;
        let mut player = Preview::default();
        let mut failed = false;
        let timer = glib::timeout_add_local(Duration::from_millis(20), move || {
            if failed {
                return ControlFlow::Continue;
            }
            let mut tick = || -> Result<()> {
                while let Ok(update) = recv.try_recv() {
                    match update {
                        Render::Fraction(n) => bar.set_fraction(n),
                        Render::Ready(media) => {
                            let (folder, project) = media?;
                            player.seek(&project, 0., true, 1., 1.)?;
                            bar.set_text(Some("片段预览 · 循环播放"));
                            result = Some((folder, project));
                        }
                    }
                }
                if let Some((_, project)) = &result {
                    if player.poll()?.1 {
                        player.seek(project, 0., true, 1., 1.)?;
                    }
                    if let Some(frame) = player.frame(Role::Main) {
                        picture.replace(Some(frame));
                        area.queue_draw();
                    }
                    if let Some(at) = player.position() {
                        bar.set_fraction((at / project.duration()).clamp(0., 1.));
                    }
                }
                Ok(())
            };
            if let Err(error) = tick() {
                failed = true;
                bar.set_text(Some(&error));
            }
            ControlFlow::Continue
        });
        dialog.run();
        cancelled.store(true, Ordering::Relaxed);
        timer.remove();
        dialog.close();
    }
}
