//! A short, replayable walkthrough with the actual Linux device state.
use dogsc::capture;
use gtk::{prelude::*, Orientation, ResponseType as Response};

pub fn show(parent: &gtk::Window) {
    let tour = gtk::Dialog::with_buttons(
        Some("欢迎使用 DogSC"),
        Some(parent),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        &[
            ("跳过", Response::Cancel),
            ("上一步", Response::Other(1)),
            ("下一步", Response::Apply),
        ],
    );
    tour.set_widget_name("dogsc-tour");
    let css = gtk::CssProvider::new();
    if let Some(screen) = gdk::Screen::default() {
        if css
            .load_from_data(include_bytes!("../DesignSystem/FirstUseTheme.css"))
            .is_ok()
        {
            gtk::StyleContext::add_provider_for_screen(
                &screen,
                &css,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    }
    tour.set_resizable(false);
    tour.set_default_size(490, 304);
    let area = tour.content_area();
    area.set_orientation(Orientation::Vertical);
    area.set_spacing(16);
    area.set_border_width(24);
    let status = gtk::Label::new(None);
    status.style_context().add_class("caption");
    let icons = gtk::Stack::new();
    icons.set_transition_type(gtk::StackTransitionType::Crossfade);
    icons.set_transition_duration(185);
    icons.style_context().add_class("tour-icon");
    if let Ok(logo) = gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/Resources/AppIconMaster.png"
    )))) {
        let logo = logo.scale_simple(64, 64, gdk_pixbuf::InterpType::Bilinear);
        icons.add_named(&gtk::Image::from_pixbuf(logo.as_ref()), "display");
    }
    for name in ["record", "scissors", "export"] {
        icons.add_named(&dogsc::icons::icon(name, 46), name);
    }
    let title = gtk::Label::new(None);
    let body = gtk::Label::new(None);
    title.style_context().add_class("tour-heading");
    body.style_context().add_class("tour-body");
    body.set_line_wrap(true);
    body.set_max_width_chars(45);
    body.set_justify(gtk::Justification::Center);
    for label in [&status, &body] {
        label.style_context().add_class("dim-label");
    }
    area.add(&status);
    area.add(&icons);
    area.add(&title);
    area.add(&body);
    tour.show_all();
    let display = match capture::desktop() {
        Ok((_, _, w, h)) => format!("已连接 Xorg 桌面  {w} × {h}"),
        Err(e) => e,
    };
    let intro=format!("{display}\n\n选择屏幕、窗口或区域，按 Ctrl+R 录制。需要人声、系统声音或摄像头时，分别点亮对应的设备按钮。");
    let pages=[
        ("display","选择录制范围",intro.as_str()),
        ("record","录错了也不用停","按 Ctrl+Alt+M 留下标记，重新讲一遍。点击会生成自动运镜，可以在录制设置中关闭。按 Ctrl+Alt+S 停止录制。"),
        ("scissors","剪掉重复的部分","用空格播放，方向键逐帧检查。移动播放头，在口误开始和结束处各按一次 S，选中中间一段按 D 删除。Ctrl+Z 可以撤销。"),
        ("export","保留工程，导出成片","按 Ctrl+E 导出成片。工程目录保留原始录制和剪辑记录。分享前请检查画面和音轨，发送导出的视频即可。")
    ];
    let mut page: usize = 0;
    loop {
        let (name, heading, text) = pages[page];
        status.set_text(&format!("DogSC     {} / {}", page + 1, pages.len()));
        icons.set_visible_child_name(name);
        title.set_text(heading);
        body.set_text(text);
        tour.set_response_sensitive(Response::Other(1), page > 0);
        let last = page == pages.len() - 1;
        if let Some(b) = tour
            .widget_for_response(Response::Apply)
            .and_then(|w| w.downcast::<gtk::Button>().ok())
        {
            b.set_label(if last { "开始使用" } else { "下一步" });
            b.style_context().add_class("suggested-action");
        }
        match tour.run() {
            Response::Apply if !last => page += 1,
            Response::Other(1) => page = page.saturating_sub(1),
            _ => break,
        }
    }
    tour.close();
}

pub fn first_launch(parent: &gtk::Window) {
    let folder = glib::user_config_dir().join("dogsc");
    let marker = folder.join("intro-v1");
    if marker.exists() {
        return;
    }
    show(parent);
    if std::fs::create_dir_all(&folder).is_ok() {
        let _ = std::fs::File::create_new(marker);
    }
}
