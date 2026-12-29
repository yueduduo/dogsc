//! Grid and list use the same asset and insertion action.
use super::*;
use media::{Item, Kind};

fn preview(item: &Item, h: &Handle, width: i32, height: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_size_request(width, height);
    let item = item.clone();
    let handle = h.clone();
    let picture = if matches!(item.kind, Kind::Picture | Kind::Title | Kind::Motion)
        && (item.at.is_some() || item.kind == Kind::Picture)
    {
        Pixbuf::from_file_at_scale(&item.path, 2 * width, 2 * height, true).ok()
    } else {
        None
    };
    area.connect_draw(move |area, cr| {
        let w = area.allocated_width() as f64;
        let h = area.allocated_height() as f64;
        let _ = cr.save();
        rounded(cr, (0., 0., w, h), 6.);
        cr.clip();
        let fg = area.style_context().color(area.state_flags());
        let dark = fg.red() > 0.5;
        fill(
            cr,
            (0., 0., w, h),
            if dark { 0x363a43 } else { 0xe3e3e5 },
            0.,
        );
        let mut painted = false;
        if let Some(picture) = &picture {
            let (pw, ph) = (picture.width() as f64, picture.height() as f64);
            let scale = ((w - 6.) / pw).min((h - 6.) / ph);
            cr.translate((w - pw * scale) / 2., (h - ph * scale) / 2.);
            cr.scale(scale, scale);
            cr.set_source_pixbuf(picture, 0., 0.);
            let _ = cr.paint();
            painted = true;
        } else if matches!(item.kind, Kind::Recording | Kind::Video) && item.at.is_some() {
            apply(&handle, |e| {
                if let Some(frame) = e.thumbnails.request(&item.path, 0.) {
                    let sw = frame.width() as f64;
                    let sh = frame.height() as f64;
                    let s = (w / sw).max(h / sh);
                    blit(
                        cr,
                        frame,
                        ((w - sw * s) / 2., (h - sh * s) / 2., sw * s, sh * s),
                    );
                    painted = true;
                }
            });
        }
        if !painted {
            let symbol = match item.kind {
                Kind::Audio => "music",
                Kind::Motion => "ai",
                Kind::Title => "title",
                _ => "media",
            };
            cr.set_source_rgba(fg.red(), fg.green(), fg.blue(), 0.75);
            crate::icons::draw(cr, symbol, w / 2. - 7., h / 2. - 7., 14.);
        }
        let _ = cr.restore();
        if w > 45. {
            if let Some(duration) = item.duration {
                let secs = duration.floor() as u64;
                let stamp = format!("{:02}:{:02}", secs / 60, secs % 60);
                let layout = pangocairo::functions::create_layout(cr);
                let mut font = pango::FontDescription::from_string("Alibaba PuHuiTi 3.0 Bold");
                font.set_absolute_size(8. * pango::SCALE as f64);
                layout.set_font_description(Some(&font));
                layout.set_text(&stamp);
                cr.set_source_rgba(0.02, 0.04, 0.08, 0.75);
                rounded(cr, (2., 2., layout.pixel_size().0 as f64 + 6., 11.), 3.);
                let _ = cr.fill();
                rgb(cr, 0xffffff);
                cr.move_to(5., 2.);
                pangocairo::functions::show_layout(cr, &layout);
            }
        }
        Propagation::Stop
    });
    area
}

pub(super) fn card(h: &Handle, item: Item, width: i32, list: bool) -> gtk::Box {
    let outer = gtk::Box::new(if list { Horizontal } else { Vertical }, 2);
    outer.set_size_request(width, -1);
    let choose = item.clone();
    let image = button(h, "", move |e| {
        if let Some((tab, index, time)) = choose.at {
            e.seek((time + 0.001).min(e.project.duration()), false);
            e.tab(tab, (tab != Tab::Clip).then_some(index));
        } else {
            e.insert_media(&choose)
        }
    });
    image.set_tooltip_text(Some(&item.name));
    image.style_context().add_class("asset-preview");
    let (w, hgt) = if list {
        (40, 25)
    } else {
        (width, width * 5 / 8)
    };
    if let Some(child) = image.child() {
        image.remove(&child);
    }
    image.add(&preview(&item, h, w, hgt));
    outer.add(&image);
    let row = gtk::Box::new(Horizontal, 1);
    let title = label(&item.name);
    title.set_ellipsize(pango::EllipsizeMode::Middle);
    title.style_context().add_class("asset-name");
    title.set_max_width_chars(1);
    title.set_tooltip_text(Some(&item.name));
    row.pack_start(&title, true, true, 0);
    let add = shelf::icon_button(h, "plus", "添加到时间线", move |e| {
        e.insert_media(&item)
    });
    row.add(&add);
    outer.pack_start(&row, true, true, 0);
    outer
}
