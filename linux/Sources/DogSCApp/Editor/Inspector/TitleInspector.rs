//! A single confirmation updates artwork and animation, leaving the previous
//! bitmap untouched so that one undo restores the complete title.
use super::*;
use crate::title::{Curve, Face, Preset, StickerMotion, TitleCard};

pub(super) const FACES: &[(Face, &str)] = &[
    (Face::Bold, "醒目"),
    (Face::Spaced, "疏排"),
    (Face::Chapter, "章节"),
    (Face::Serif, "衬线"),
];

pub(super) const PRESETS: &[(Preset, &str)] = &[
    (Preset::None, "无"),
    (Preset::Fade, "淡化"),
    (Preset::Pop, "弹出"),
    (Preset::SlideLeft, "左侧"),
    (Preset::SlideRight, "右侧"),
    (Preset::SlideUp, "上方"),
    (Preset::SlideDown, "下方"),
    (Preset::SlideTopLeft, "左上"),
    (Preset::SlideTopRight, "右上"),
    (Preset::SlideBottomLeft, "左下"),
    (Preset::SlideBottomRight, "右下"),
];

pub(super) const CURVES: &[(Curve, &str)] = &[
    (Curve::Swift, "迅捷"),
    (Curve::Gentle, "轻柔"),
    (Curve::Smooth, "平滑"),
];

fn choice<T: PartialEq>(
    panel: &gtk::Box,
    title: &str,
    entries: &[(T, &str)],
    current: T,
) -> gtk::ComboBoxText {
    let menu = gtk::ComboBoxText::new();
    for (_, text) in entries {
        menu.append_text(text);
    }
    let index = entries
        .iter()
        .position(|(key, _)| *key == current)
        .unwrap_or(0);
    menu.set_active(Some(index as u32));
    field(panel, title, &menu);
    menu
}

fn current<T: Copy>(menu: &gtk::ComboBoxText, entries: &[(T, &str)]) -> T {
    entries[menu.active().unwrap_or_default() as usize].0
}

#[derive(Clone)]
struct TitleControls {
    text: gtk::Entry,
    face: gtk::ComboBoxText,
    ink: gtk::ColorButton,
}

impl TitleControls {
    fn build(panel: &gtk::Box, card: &TitleCard) -> Self {
        let preview = gtk::DrawingArea::new();
        preview.set_size_request(364, 92);
        panel.add(&preview);
        let text = gtk::Entry::new();
        text.set_text(&card.text);
        text.set_max_length(96);
        text.set_placeholder_text(Some("输入标题"));
        text.set_activates_default(true);
        panel.add(&text);
        let face = choice(panel, "字形", FACES, card.face);
        let ink = gtk::ColorButton::new();
        if let Ok(rgb) = gdk::RGBA::parse(&card.ink) {
            ink.set_rgba(&rgb);
        }
        field(panel, "文字颜色", &ink);
        let controls = Self { text, face, ink };
        let w = preview.downgrade();
        controls.text.connect_changed(move |_| {
            if let Some(w) = w.upgrade() {
                w.queue_draw()
            }
        });
        let w = preview.downgrade();
        controls.face.connect_changed(move |_| {
            if let Some(w) = w.upgrade() {
                w.queue_draw()
            }
        });
        let w = preview.downgrade();
        controls.ink.connect_color_set(move |_| {
            if let Some(w) = w.upgrade() {
                w.queue_draw()
            }
        });
        let input = controls.clone();
        preview.connect_draw(move |widget, cr| {
            let w = f64::from(widget.allocated_width());
            let h = f64::from(widget.allocated_height());
            cr.set_source_rgb(0.14, 0.16, 0.21);
            let _ = cr.paint();
            if let Ok(image) = input.read().surface() {
                let (iw, ih) = (f64::from(image.width()), f64::from(image.height()));
                let scale = ((w - 16.) / iw).min((h - 10.) / ih);
                let size = (iw * scale, ih * scale);
                blit(
                    cr,
                    &image,
                    ((w - size.0) / 2., (h - size.1) / 2., size.0, size.1),
                );
            }
            Propagation::Stop
        });
        controls
    }

    fn read(&self) -> TitleCard {
        let rgb = self.ink.rgba();
        let byte = |v: f64| (v * 255.).round() as u8;
        TitleCard {
            text: self.text.text().to_string(),
            face: current(&self.face, FACES),
            ink: format!(
                "#{:02X}{:02X}{:02X}",
                byte(rgb.red()),
                byte(rgb.green()),
                byte(rgb.blue())
            ),
        }
    }
}

impl Editor {
    pub(super) fn add_title(&mut self) {
        self.title_dialog(None);
    }

    pub(super) fn title_fields(&self, index: usize) {
        let caption = if self.project.stickers[index].title.is_some() {
            "编辑标题与动画"
        } else {
            "编辑贴图动画"
        };
        self.inspector
            .add(&button(&self.handle, caption, move |editor| {
                editor.title_dialog(Some(index))
            }));
    }

    fn title_dialog(&mut self, selected: Option<usize>) {
        self.title_with_initial(selected, None, None);
    }

    pub(super) fn import_title_dialog(
        &mut self,
        name: String,
        card: TitleCard,
        motion: StickerMotion,
        duration: f64,
    ) {
        if !duration.is_finite() || duration <= 0. || motion.validate().is_err() {
            self.note("标题时长或动画参数无效");
            return;
        }
        match card.normalized() {
            Ok(card) => {
                let original = crate::project::MotionTitle {
                    style: Default::default(),
                    name,
                    original: card.clone(),
                    duration,
                    width: 0.43,
                };
                self.title_with_initial(None, Some((card, motion, duration)), Some(original));
            }
            Err(error) => self.note(&error),
        }
    }

    fn title_with_initial(
        &mut self,
        selected: Option<usize>,
        imported: Option<(TitleCard, StickerMotion, f64)>,
        template: Option<crate::project::MotionTitle>,
    ) {
        if self.locked_tracks.contains(&Tab::Sticker) {
            self.note("贴图轨已锁定，请先解锁再编辑标题和动画。");
            return;
        }
        self.pause();
        let (initial, motion, at, end) = if let Some(i) = selected {
            let Some(s) = self.project.stickers.get(i) else {
                return;
            };
            (s.title.clone(), s.motion, s.start, s.end)
        } else if let Some((card, motion, duration)) = imported {
            let at = self.position.min((self.project.duration() - 0.25).max(0.));
            (
                Some(card),
                motion,
                at,
                (at + duration).min(self.project.duration()),
            )
        } else {
            let at = self.position.min((self.project.duration() - 0.25).max(0.));
            let end = (at + 3.).min(self.project.duration());
            let card = TitleCard {
                text: "输入标题".into(),
                face: Face::Bold,
                ink: "#FFFFFF".into(),
            };
            (Some(card), StickerMotion::title(end - at), at, end)
        };
        let name = match (&selected, &initial) {
            (None, _) => "添加标题",
            (Some(_), Some(_)) => "编辑标题与动画",
            _ => "编辑贴图动画",
        };
        let dialog = gtk::Dialog::with_buttons(
            Some(name),
            self.window.upgrade().as_ref(),
            gtk::DialogFlags::MODAL,
            &[("取消", Response::Cancel), ("应用", Response::Ok)],
        );
        dialog.set_default_response(Response::Ok);
        let panel = dialog.content_area();
        panel.set_margin(14);
        panel.set_spacing(6);
        let controls = initial
            .as_ref()
            .map(|card| TitleControls::build(&panel, card));
        let enter = choice(&panel, "入场", PRESETS, motion.animation);
        let enter_duration = spin(
            &panel,
            "入场时长（秒）",
            motion.enter_duration,
            0.,
            60.,
            0.05,
            3,
        );
        let exits: Vec<_> = std::iter::once((None, "自动匹配"))
            .chain(PRESETS.iter().map(|&(key, name)| (Some(key), name)))
            .collect();
        let exit = choice(&panel, "退场", &exits, motion.exit_animation);
        let exit_duration = spin(
            &panel,
            "退场时长（秒）",
            motion.exit_duration,
            0.,
            60.,
            0.05,
            3,
        );
        let curve = choice(&panel, "动画曲线", CURVES, motion.animation_curve);
        let hint = label("动画总时长超过片段长度时会按比例缩短。");
        panel.add(&hint);
        dialog.show_all();
        if let Some(c) = &controls {
            c.text.grab_focus();
            c.text.select_region(0, -1);
        }
        while dialog.run() == Response::Ok {
            let mut draft = self.project.as_ref().clone();
            let motion = StickerMotion {
                animation: current(&enter, PRESETS),
                exit_animation: current(&exit, &exits),
                enter_duration: enter_duration.value(),
                exit_duration: exit_duration.value(),
                animation_curve: current(&curve, CURVES),
            };
            let update = (|| -> Result<usize> {
                let index = match (selected, &controls) {
                    (Some(i), Some(c)) => {
                        let title = c.read().normalized()?;
                        if Some(&title) != initial.as_ref() {
                            draft.edit_title(i, title)?;
                        }
                        i
                    }
                    (Some(i), None) => i,
                    (None, Some(c)) => {
                        let i = draft.add_title(c.read(), at)?;
                        draft.stickers[i].end = end;
                        if let Some(mut info) = template.clone() {
                            info.width = draft.stickers[i].width;
                            draft.stickers[i].html = Some(info);
                        }
                        i
                    }
                    _ => return Err("缺少标题内容".into()),
                };
                draft.stickers[index].motion = motion;
                draft.validate()?;
                self.check_tracks(&draft)?;
                Ok(index)
            })();
            match update {
                Ok(index) => {
                    if draft.stickers != self.project.stickers {
                        let focus = at + ((end - at) / 2.).min(motion.enter_duration + 0.08);
                        self.commit(draft, focus);
                        self.tab(Tab::Sticker, Some(index));
                    }
                    break;
                }
                Err(error) => {
                    hint.set_text(&error);
                    hint.set_tooltip_text(Some(&error));
                }
            }
        }
        dialog.hide();
        dialog.close();
    }
}

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/TitleInspectorTests.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../../Tests/DogSCAppTests/InspectorFixture.rs"]
pub(super) mod fixture;
