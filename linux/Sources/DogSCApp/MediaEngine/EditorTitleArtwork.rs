//! Editable titles share the original StickerClip wire format. Each text edit
//! writes new, immutable, transparent artwork for playback, export and undo.
use crate::project::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Face {
    #[default]
    Bold,
    Spaced,
    Chapter,
    Serif,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleCard {
    pub text: String,
    pub face: Face,
    pub ink: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Preset {
    #[default]
    None,
    Fade,
    Pop,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    SlideTopLeft,
    SlideTopRight,
    SlideBottomLeft,
    SlideBottomRight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Curve {
    Smooth,
    #[default]
    Swift,
    Gentle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StickerMotion {
    pub animation: Preset,
    pub exit_animation: Option<Preset>,
    pub animation_curve: Curve,
    pub enter_duration: f64,
    pub exit_duration: f64,
}

impl StickerMotion {
    pub fn write(&self, sticker: &mut Value) {
        sticker["animation"] = serde_json::json!(self.animation);
        sticker["exitAnimation"] = serde_json::json!(self.exit_animation);
        sticker["animationCurve"] = serde_json::json!(self.animation_curve);
        sticker["enterDuration"] = self.enter_duration.into();
        sticker["exitDuration"] = self.exit_duration.into();
    }

    pub fn validate(&self) -> Result<()> {
        if [self.enter_duration, self.exit_duration]
            .iter()
            .all(|d| d.is_finite() && *d >= 0.)
        {
            Ok(())
        } else {
            Err("请检查贴图动画时长".into())
        }
    }
}

impl TitleCard {
    pub fn normalized(mut self) -> Result<Self> {
        self.text = self
            .text
            .replace("\r\n", " ")
            .replace(['\r', '\n'], " ")
            .trim()
            .to_owned();
        if self.text.is_empty()
            || self.text.len() > 1024
            || self.text.chars().count() > 96
            || self.text.chars().any(char::is_control)
        {
            return Err("请输入 1 到 96 个字符作为标题。".into());
        }
        let rgb = self.ink.strip_prefix('#').unwrap_or(&self.ink);
        if rgb.len() != 6 || !rgb.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("标题颜色应为 #RRGGBB".into());
        }
        self.ink = format!("#{}", rgb.to_ascii_uppercase());
        Ok(self)
    }
}

pub fn decode(clip: &Value) -> Result<(Option<TitleCard>, StickerMotion)> {
    let title = serde_json::from_value::<Option<TitleCard>>(clip["titleCard"].clone())
        .map_err(|e| format!("标题格式无效 · {e}"))?
        .map(TitleCard::normalized)
        .transpose()?;
    let motion: StickerMotion =
        serde_json::from_value(clip.clone()).map_err(|e| format!("贴图动画无效 · {e}"))?;
    motion.validate()?;
    Ok((title, motion))
}

use crate::project::{MotionTextStyle, Project, Sticker};
use cairo::{Context, Format, ImageSurface};
use gtk::pango;
use std::{
    fs,
    path::{Path, PathBuf},
};

impl Preset {
    fn opposite(self) -> Self {
        use Preset::*;
        match self {
            SlideLeft => SlideRight,
            SlideRight => SlideLeft,
            SlideUp => SlideDown,
            SlideDown => SlideUp,
            SlideTopLeft => SlideBottomRight,
            SlideTopRight => SlideBottomLeft,
            SlideBottomLeft => SlideTopRight,
            SlideBottomRight => SlideTopLeft,
            _ => self,
        }
    }
}

impl StickerMotion {
    pub fn title(duration: f64) -> Self {
        Self {
            animation: Preset::Fade,
            enter_duration: 0.21f64.min(duration / 4.),
            exit_duration: 0.16f64.min(duration / 4.),
            ..Self::default()
        }
    }
    fn exit(self) -> Preset {
        self.exit_animation
            .unwrap_or_else(|| self.animation.opposite())
    }
}

pub fn animated(sticker: &Sticker) -> bool {
    let m = sticker.motion;
    (m.animation != Preset::None && m.enter_duration > 0.)
        || (m.exit() != Preset::None && m.exit_duration > 0.)
}

/// ElementMotion.swift and FrameScene.stickerAnimationTransform. Coordinates
/// stay relative to the project canvas, independent of preview/output size.
pub fn pose(sticker: &Sticker, time: f64) -> Sticker {
    let mut s = sticker.clone();
    if time < s.start || time >= s.end {
        s.opacity = 0.;
        return s;
    }
    let m = s.motion;
    let budget = m.enter_duration + m.exit_duration;
    let factor = if budget > s.end - s.start {
        (s.end - s.start) / budget
    } else {
        1.
    };
    let (enter, exit) = (m.enter_duration * factor, m.exit_duration * factor);
    let (preset, t) = if s.end - time < exit {
        (m.exit(), (s.end - time) / exit)
    } else if time - s.start < enter {
        (m.animation, (time - s.start) / enter)
    } else {
        return s;
    };
    if preset == Preset::None {
        return s;
    }
    let t = t.clamp(0., 1.);
    let progress = match m.animation_curve {
        Curve::Smooth => t.powi(3) * (t * (t * 6. - 15.) + 10.),
        Curve::Swift => 1. - (1. - t).powi(4),
        Curve::Gentle => 1. - (1. - t).powi(3),
    }
    .clamp(0., 1.);
    s.opacity *= progress;
    let remaining = 1. - progress;
    if preset == Preset::Pop {
        let scale = 0.72 + progress * 0.28;
        s.x += s.width * (1. - scale) / 2.;
        s.y += s.height * (1. - scale) / 2.;
        s.width *= scale;
        s.height *= scale;
    } else {
        use Preset::*;
        let extent = 0.85f64.max(s.width / 2. + 0.06);
        let slide = |left, size, direction| {
            let target = if direction < 0 { -extent } else { 1. + extent };
            if direction == 0 {
                left
            } else {
                left + (target - left - size / 2.) * remaining
            }
        };
        let horizontal = match preset {
            SlideLeft | SlideTopLeft | SlideBottomLeft => -1,
            SlideRight | SlideTopRight | SlideBottomRight => 1,
            _ => 0,
        };
        let vertical = match preset {
            SlideUp | SlideTopLeft | SlideTopRight => -1,
            SlideDown | SlideBottomLeft | SlideBottomRight => 1,
            _ => 0,
        };
        s.x = slide(s.x, s.width, horizontal);
        s.y = slide(s.y, s.height, vertical);
    }
    s
}

impl Face {
    fn style(self) -> (&'static str, &'static str, f64) {
        match self {
            Self::Bold => ("bold", "Sans Black", -0.025),
            Self::Spaced => ("spaced", "Sans Semi-Bold", 0.24),
            Self::Chapter => ("chapter", "Monospace Bold", 0.02),
            Self::Serif => ("serif", "Serif Bold", 0.08),
        }
    }
}

impl TitleCard {
    /// Use actual glyph ink bounds so CJK fallback metrics, combining accents
    /// and italic overhangs do not shift the apparent center.
    pub fn surface(&self) -> Result<ImageSurface> {
        self.styled_surface(&MotionTextStyle::default())
    }

    fn styled_surface(&self, style: &MotionTextStyle) -> Result<ImageSurface> {
        style.validate()?;
        const EM: f64 = 240.;
        let card = self.clone().normalized()?;
        let (_, name, tracking) = card.face.style();
        let measuring = ImageSurface::create(Format::ARgb32, 1, 1).map_err(|e| e.to_string())?;
        let cr = Context::new(&measuring).map_err(|e| e.to_string())?;
        let layout = pangocairo::functions::create_layout(&cr);
        let mut font = pango::FontDescription::from_string(name);
        if !style.family.is_empty() {
            font.set_family(&style.family);
        }
        if let Some(bold) = style.bold {
            font.set_weight(if bold {
                pango::Weight::Bold
            } else {
                pango::Weight::Normal
            });
        }
        font.set_absolute_size(EM * f64::from(pango::SCALE));
        layout.set_font_description(Some(&font));
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrInt::new_letter_spacing(
            (tracking * EM * f64::from(pango::SCALE)).round() as i32,
        ));
        layout.set_attributes(Some(&attrs));
        layout.set_text(&card.text);
        let (bounds, _) = layout.pixel_extents();
        let (w, h) = (f64::from(bounds.width()), f64::from(bounds.height()));
        if w <= 0. || h <= 0. {
            return Err("标题没有可显示的内容".into());
        }
        let width = (w + EM * 0.32).max(EM * 3.2);
        let height = (h + EM * 0.32).max(EM * 1.18);
        let scale = 1f64.min(2880. / width).min(1024. / height);
        let (width, height) = ((width * scale).ceil(), (height * scale).ceil());
        let image = ImageSurface::create(Format::ARgb32, width as i32, height as i32)
            .map_err(|e| e.to_string())?;
        let cr = Context::new(&image).map_err(|e| e.to_string())?;
        if let Some(color) = &style.fill {
            let rgb = u32::from_str_radix(&color[1..], 16).map_err(|e| e.to_string())?;
            let channel = |shift: u32| f64::from((rgb >> shift) & 255) / 255.;
            cr.set_source_rgb(channel(16), channel(8), channel(0));
            cr.paint().map_err(|e| e.to_string())?;
        }
        cr.translate(width / 2., height / 2.);
        cr.scale(scale, scale);
        cr.move_to(
            -f64::from(bounds.x()) - w / 2.,
            -f64::from(bounds.y()) - h / 2.,
        );
        let rgb = u32::from_str_radix(&card.ink[1..], 16).map_err(|e| e.to_string())?;
        let channel = |shift: u32| f64::from((rgb >> shift) & 255) / 255.;
        cr.set_source_rgb(channel(16), channel(8), channel(0));
        pangocairo::functions::show_layout(&cr, &layout);
        cr.status().map_err(|e| e.to_string())?;
        Ok(image)
    }

    fn write(&self, root: &Path, style: &MotionTextStyle) -> Result<(PathBuf, f64)> {
        style.validate()?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let dir = root.join("assets");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        if dir.canonicalize().map_err(|e| e.to_string())? != dir {
            return Err("标题图片必须保存在工程内".into());
        }
        // Keep ordinary title paths stable. Layout, visibility and duration
        // affect compositing only, so they never create new PNG assets.
        let signature = if style.family.is_empty() && style.bold.is_none() && style.fill.is_none() {
            format!("v1|{}|{}|{}", self.face.style().0, self.ink, self.text)
        } else {
            serde_json::to_string(&("motion-v1", self, &style.family, style.bold, &style.fill))
                .map_err(|e| e.to_string())?
        };
        let hash =
            glib::compute_checksum_for_data(glib::ChecksumType::Sha256, signature.as_bytes())
                .ok_or("无法生成标题图片名")?;
        let path = dir.join(format!("title-{hash}.png"));
        if path.exists() {
            if path.canonicalize().map_err(|e| e.to_string())? != path || !path.is_file() {
                return Err("无法使用已有的标题图片".into());
            }
            let (kind, w, h) = gdk_pixbuf::Pixbuf::file_info(&path).ok_or("标题图片损坏")?;
            if kind.name().as_deref() != Some("png")
                || !(1..=2880).contains(&w)
                || !(1..=1024).contains(&h)
            {
                return Err("标题图片格式或尺寸无效".into());
            }
            return Ok((path, f64::from(h) / f64::from(w)));
        }
        let image = self.styled_surface(style)?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        image.write_to_png(&mut file).map_err(|e| e.to_string())?;
        file.as_file().sync_all().map_err(|e| e.to_string())?;
        file.persist_noclobber(&path).map_err(|e| e.to_string())?;
        Ok((path, f64::from(image.height()) / f64::from(image.width())))
    }
}

impl Project {
    pub fn add_title(&mut self, card: TitleCard, at: f64) -> Result<usize> {
        let duration = self.duration();
        if !at.is_finite() || duration <= 0. {
            return Err("标题时间无效".into());
        }
        let start = at.clamp(0., (duration - 0.25).max(0.));
        let end = (start + 3.).min(duration);
        let card = card.normalized()?;
        let width = if card.face == Face::Chapter {
            0.34
        } else {
            0.43
        };
        let index = self.stickers.len();
        let mut s = Sticker {
            html: None,
            start,
            end,
            x: (1. - width) / 2.,
            y: 0.5,
            width,
            height: 0.,
            opacity: 1.,
            image: PathBuf::new(),
            title: None,
            motion: StickerMotion::title(end - start),
        };
        self.install_title(&mut s, card)?;
        self.stickers.push(s);
        Ok(index)
    }

    pub fn edit_title(&mut self, index: usize, card: TitleCard) -> Result<()> {
        let mut s = self.stickers.get(index).cloned().ok_or("没有选中标题")?;
        if s.title.is_none() {
            return Err("请选择可编辑的标题".into());
        }
        self.install_title(&mut s, card.normalized()?)?;
        self.stickers[index] = s;
        Ok(())
    }

    fn install_title(&self, s: &mut Sticker, card: TitleCard) -> Result<()> {
        let defaults = MotionTextStyle::default();
        let style = s.html.as_ref().map_or(&defaults, |html| &html.style);
        let (image, aspect) = card.write(&self.root, style)?;
        let (cw, ch) = crate::scene::canvas_size(self);
        let ratio = aspect * cw / ch;
        let (cx, cy) = (s.x + s.width / 2., s.y + s.height / 2.);
        s.width = s.width.min(1. / ratio);
        s.height = (s.width * ratio).min(1.);
        s.x = (cx - s.width / 2.).clamp(0., 1. - s.width);
        s.y = (cy - s.height / 2.).clamp(0., 1. - s.height);
        s.image = image;
        s.title = Some(card);
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/EditorTitleArtworkTests.rs"]
mod tests;
