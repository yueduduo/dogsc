use super::*;
use crate::scene::geometry;
use std::{env, process::Command, time::Instant};

#[test]
fn normalized_zoom_and_canvas() {
    let source = Source {
        width: 320,
        height: 180,
        duration: 3.,
        ..Source::default()
    };
    let mut p = Project::new(PathBuf::new(), source);
    p.padding = 10;
    p.zooms.push(Zoom {
        start: 0.,
        end: 1.,
        x: 1.,
        y: 0.,
        scale: 2.,
        automatic: false,
    });
    assert_eq!(zoom_at(&p, 0.), (0., 0., 1.));
    assert_eq!(zoom_at(&p, 0.15).2, 1.5);
    assert_eq!(zoom_at(&p, 0.5), (0.5, 0., 2.));
    assert_eq!(zoom_at(&p, 1.), (0., 0., 1.));
    let (canvas, image) = geometry(&p, &p.sources[0], 680., 500.);
    assert_eq!(canvas, (0., 58.75, 680., 382.5));
    assert!((image.2 / image.3 - 16. / 9.).abs() < 1e-8);
    assert_eq!(image.1, 80.);
    assert_eq!(image.3, 340.);
    p.padding = 0;
    let (unpadded, full) = geometry(&p, &p.sources[0], 680., 500.);
    assert_eq!(canvas, unpadded);
    assert_eq!(canvas, full);
}

#[test]
fn sticker_opacity_combines_with_png_alpha() {
    let pixbuf = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, true, 8, 32, 16).unwrap();
    pixbuf.fill(0xff000080);
    let surface = ImageSurface::create(Format::Rgb24, 100, 100).unwrap();
    let sticker = Sticker {
        html: None,
        title: None,
        motion: Default::default(),
        start: 0.,
        end: 1.,
        x: 0.25,
        y: 0.25,
        width: 0.5,
        height: 0.5,
        opacity: 0.5,
        image: PathBuf::new(),
    };
    paint_sticker(
        &Context::new(&surface).unwrap(),
        &pixbuf,
        &sticker,
        (10., 10., 80., 80.),
    );
    surface
        .with_data(|data| {
            let red = |x: usize, y: usize| {
                let i = y * surface.stride() as usize + x * 4;
                (u32::from_ne_bytes(data[i..i + 4].try_into().unwrap()) >> 16) & 255
            };
            assert_eq!(red(10, 10), 0);
            assert!((63..=65).contains(&red(50, 50)));
        })
        .unwrap();
}

fn wait_until(state: &Rc<RefCell<Editor>>, ready: impl Fn(&Editor) -> bool) {
    let now = Instant::now();
    loop {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
        let editor = state.borrow();
        if ready(&editor) {
            return;
        }
        assert!(
            now.elapsed() < Duration::from_secs(10),
            "{} at {}, {} streams",
            editor.status.text(),
            editor.position,
            editor.preview.streams.len()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn gtk_edit_and_playback() {
    if env::var_os("DOGSC_EDITOR_XVFB").is_none() {
        let output = Command::new("xvfb-run")
            .args(["-a", "-s", "-screen 0 1366x768x24 -nolisten tcp"])
            .arg(format!("/proc/{}/exe", std::process::id()))
            .arg("--exact")
            .arg(thread::current().name().unwrap())
            .arg("--nocapture")
            .env("DOGSC_EDITOR_XVFB", "1")
            .env("GDK_BACKEND", "x11")
            .status()
            .unwrap();
        assert!(output.success());
        return;
    }
    gtk::init().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("test.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=640x360:r=25:d=2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-threads",
            "2",
        ])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let audio = tmp.path().join("silent.m4a");
    assert!(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=mono",
            "-t",
            "2",
            "-c:a",
            "aac"
        ])
        .arg(&audio)
        .status()
        .unwrap()
        .success());
    let source = crate::project::probe(&path).unwrap();
    let mut p = Project::new(tmp.path().to_owned(), source);
    p.title = "剪辑台 · 录制测试".into();
    p.padding = 12;
    p.cues.push(Cue {
        start: 0.2,
        end: 1.5,
        text: "测试字幕\nTest caption".into(),
    });
    p.sources[0].camera = Some(path.clone());
    p.sources[0].mic = Some(audio.clone());
    p.sources[0].system = Some(audio);
    p.sources[0].clicks.push((0.4, 0.5, 0.4));
    for (format, alpha) in [("png", true), ("jpeg", false)] {
        let picture = tmp.path().join(format!("overlay.{format}"));
        let pixbuf = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, alpha, 8, 64, 32).unwrap();
        pixbuf.fill(0x11bfc080);
        pixbuf.savev(&picture, format, &[]).unwrap();
        p.add_sticker(&picture, 0.1, 1.6).unwrap();
    }
    p.stickers[0].opacity = 0.4;
    p.masks.push(Mask {
        start: 0.2,
        end: 1.35,
        x: 0.2,
        y: 0.2,
        width: 0.25,
        height: 0.5,
        spotlight: false,
    });
    p.masks.push(Mask {
        start: 0.2,
        end: 1.35,
        x: 0.1,
        y: 0.1,
        width: 0.8,
        height: 0.7,
        spotlight: true,
    });
    p.auto_zoom();
    let (window, state) = build(p);
    window.show_all();
    let ready = |e: &Editor| {
        e.preview.pending.is_none()
            && e.preview.streams.iter().all(|s| !s.waiting)
            && e.preview.frame(Role::Main).is_some()
            && e.preview.frame(Role::Camera).is_some()
    };
    wait_until(&state, ready);
    wait_until(&state, |e| e.thumbnails.count() >= 2);
    {
        let mut e = state.borrow_mut();
        e.seek(0.48, false);
        e.skim(Some(1.3));
        e.skim(Some(1.72));
        assert_eq!(e.preview_time(), 1.72);
        assert_eq!(e.position, 0.48);
        assert!(!e.dirty() && !e.preview.playing);
    }
    wait_until(&state, ready);
    {
        let mut e = state.borrow_mut();
        e.skim(None);
        assert_eq!(e.preview_time(), 0.48);
        e.skim(Some(1.5));
        e.split();
        assert_eq!(e.project.segments[0].duration, 0.48);
        assert_eq!(e.skim_time, None);
        e.undo();
        e.seek(0., false);
    }
    wait_until(&state, ready);
    assert!(window.allocated_width() <= 1366 && window.allocated_height() <= 768);
    {
        let mut e = state.borrow_mut();
        e.tab(Tab::Style, None);
        let camera = e.preview.frame(Role::Camera).unwrap();
        let canvas = e.content().0;
        let rect = camera_rect(
            &e.project,
            canvas,
            camera.width() as f64,
            camera.height() as f64,
        );
        e.start_camera_drag(rect.0 + 1., rect.1 + 1.);
        e.finish_camera_drag(canvas.0, canvas.1 + canvas.3);
        assert_eq!(e.project.scene.camera_x, 0.);
        assert!((e.project.scene.camera_y - 1.).abs() < 0.001);
        e.undo();
        assert!(!e.dirty());
        e.set_monitor(0.35);
        e.set_monitor(0.);
        assert_eq!(e.muted, 0.35);
        e.set_monitor(1.);
        e.zoom_timeline(2., 1.);
        assert_eq!(e.timeline_scroll.page_size(), 0.25);
        e.zoom_timeline(-2., 1.);
        let (x, y, w, h) = e.content().1;
        e.start_region(x + w * 0.25, y + h * 0.25);
        e.finish_region(x + w * 0.75, y + h * 0.75);
        for (actual, expected) in e.project.scene.crop.iter().zip([0.25, 0.25, 0.5, 0.5]) {
            assert!((actual - expected).abs() < 0.001);
        }
        e.tab(Tab::Mask, None);
        let (x, y, w, h) = e.content().1;
        e.start_region(x, y);
        e.finish_region(x + w / 2., y + h / 2.);
        let crop = e.source_view();
        let fields = e.region_spins.borrow();
        let spins = fields.as_ref().unwrap();
        for (spin, expected) in spins.iter().zip([crop.0, crop.1, crop.2 / 2., crop.3 / 2.]) {
            assert!((spin.value() - expected * 100.).abs() < 0.01);
        }
        drop(fields);
        e.undo();
        assert!(!e.dirty());
        e.tab(Tab::Clip, None);
        e.seek(0.7, false);
        e.toggle_lock(Tab::Subtitle);
        e.hide_track(Tab::Subtitle);
        e.trim(true);
        assert_eq!(e.project.duration(), 2.);
        assert!(e.status.text().contains("已锁定"));
        assert!(!e.dirty());
        e.toggle_lock(Tab::Subtitle);
        e.show_track(Tab::Subtitle);
        assert!(e.hidden_tracks.is_empty());
        e.toggle_lock(Tab::Clip);
        e.split();
        assert_eq!(e.project.segments.len(), 1);
        e.toggle_lock(Tab::Clip);
        e.freeze_at_playhead(0.24);
    }
    wait_until(&state, |e| e.job.is_none());
    {
        let mut e = state.borrow_mut();
        assert_eq!(e.project.segments.len(), 3, "{}", e.status.text());
        assert!((e.project.duration() - 2.24).abs() < 1e-5);
        e.undo();
        e.split();
        e.merge_cut();
        assert_eq!(e.project.segments.len(), 1);
        e.undo();
        e.mark();
        assert_eq!(e.project.segments.len(), 2);
        e.delete();
        assert_eq!(e.project.segments.len(), 1);
        e.undo();
        e.redo();
        e.undo();
        assert_eq!(e.project.segments.len(), 2);
        e.reorder(false);
        e.undo();
        e.seek(0.22, false);
        e.copy();
        e.paste();
        assert_eq!(e.project.segments.len(), 3);
        assert_eq!(e.current_segment().masks.len(), 2);
        assert_eq!(e.current_segment().stickers.len(), 2);
        assert_eq!(e.current_segment().cues.len(), 1);
        assert_eq!(e.current_segment().zooms.len(), 1);
        e.undo();
        e.jump_to_marker(true);
        assert!((e.position - 0.7).abs() < 0.0001);
        e.tab(Tab::Mask, None);
        let (x, y, w, h) = e.content().1;
        e.region_drag = Some((x, y, x, y));
        e.finish_region(x + w / 2., y + h / 2.);
        let expected = 50. / zoom_at(&e.project, e.position).2;
        assert!((e.region_spins.borrow().as_ref().unwrap()[2].value() - expected).abs() < 0.01);
        e.tab(Tab::Sticker, Some(0));
        let (x, y, w, h) = e.drag_bounds();
        e.start_region(x + w / 2., y + h / 2.);
        e.finish_region(x + w * 0.6, y + h / 2.);
        let left = e.region_spins.borrow().as_ref().unwrap()[0].value();
        assert!((left - e.project.stickers[0].x * 100. - 10.).abs() < 0.01);
        e.region_drag = Some((x, y, x, y));
        e.finish_region(x + w / 2., y + h / 2.);
        assert!((e.region_spins.borrow().as_ref().unwrap()[2].value() - 50.).abs() < 0.01);
        e.delete();
        assert_eq!(e.project.stickers.len(), 1);
        e.undo();
        assert_eq!(e.project.stickers.len(), 2);
        e.tab(Tab::Subtitle, Some(0));
        e.copy();
        e.seek(1.9, false);
        e.paste();
        assert_eq!(e.project.cues.len(), 2);
        assert_eq!(e.selected, Some(1));
        assert_eq!(e.project.cues[1].start, 1.9);
        assert_eq!(e.project.cues[1].end, 2.);
        assert_eq!(e.project.segments.len(), 2);
        e.undo();
        e.seek(0.7, false);
        e.tab(Tab::Subtitle, Some(0));
        e.delete();
        assert!(e.project.cues.is_empty());
        assert_eq!(e.project.segments.len(), 2);
        e.undo();
        assert_eq!(e.project.cues.len(), 1);
    }
    wait_until(&state, ready);
    wait_until(&state, |e| e.sticker_cache.values().flatten().count() == 2);
    {
        let mut e = state.borrow_mut();
        e.edit(0., |p| p.speed(0, 2.));
        e.toggle();
    }
    wait_until(&state, |e| e.position > 0.4);
    wait_until(&state, |e| !e.preview.playing);
    {
        let mut e = state.borrow_mut();
        assert!((e.position - 1.65).abs() < 0.001);
        e.tab(Tab::Clip, None);
        e.tab(Tab::Zoom, None);
        e.tab(Tab::Sound, None);
        e.tab(Tab::Style, None);
        assert!(e.save(), "{}", e.status.text());
        let selected = e.current_segment();
        e.start_job(
            tmp.path().join("rendered.mp4"),
            Work::Render(ExportOptions::default()),
            selected,
        );
    }
    wait_until(&state, |e| e.job.is_none());
    assert!(
        tmp.path().join("rendered.mp4").is_file(),
        "{}",
        state.borrow().status.text()
    );
    let export = crate::project::probe(&tmp.path().join("rendered.mp4")).unwrap();
    assert!((export.duration - 1.3).abs() < 0.05);
    let cancelled = tmp.path().join("cancelled.mp4");
    {
        let mut e = state.borrow_mut();
        let project = e.project.as_ref().clone();
        e.start_job(
            cancelled.clone(),
            Work::Render(ExportOptions::default()),
            project,
        );
        e.job.as_ref().unwrap().dialog.response(Response::Cancel);
    }
    wait_until(&state, |e| e.job.is_none());
    assert!(!cancelled.exists());
    {
        let mut e = state.borrow_mut();
        let project = e.project.as_ref().clone();
        e.start_job(path.clone(), Work::Append, project);
    }
    wait_until(&state, |e| e.job.is_none());
    {
        let mut e = state.borrow_mut();
        assert_eq!(e.project.segments.len(), 3);
        assert_eq!(e.project.sources.len(), 2);
        e.undo();
        assert!(!e.dirty());
    }
    let project = state.borrow().project.as_ref().clone();
    window.close();
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
    let locked = try_open(project.clone()).unwrap();
    locked.show_all();
    assert!(try_open(project.clone()).is_err());
    locked.close();
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
    let released = fs::File::open(&project.root).unwrap();
    released.try_lock().unwrap();
}

#[path = "AppearanceTests.rs"]
pub(crate) mod appearance;
