//! Swift main-track inserts use a file-local clock. A source stores the
//! original media record while the Segment keeps its own trim, rate and crop.
use super::{Project, Result, Segment};
use crate::scene::Scene;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{borrow::Cow, path::PathBuf, sync::Arc};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScreenCardAppearance {
    pub corner_radius: f64,
    pub border_width: f64,
    pub border_color: String,
    pub shadow_strength: f64,
    pub inset_opacity: f64,
    pub screen_frame: String,
    pub screen_frame_scale: f64,
    pub screen_frame_toolbar_scale: f64,
    pub screen_frame_outer_corner_radius: Option<f64>,
    pub screen_frame_content_corner_radius: Option<f64>,
    pub screen_frame_title: String,
    pub screen_frame_browser_address: String,
}
impl Default for ScreenCardAppearance {
    fn default() -> Self {
        Self {
            corner_radius: 24.,
            border_width: 0.,
            border_color: "#FFFFFF".into(),
            shadow_strength: 0.28,
            inset_opacity: 0.125,
            screen_frame: "none".into(),
            screen_frame_scale: 1.,
            screen_frame_toolbar_scale: 1.,
            screen_frame_outer_corner_radius: None,
            screen_frame_content_corner_radius: None,
            screen_frame_title: String::new(),
            screen_frame_browser_address: String::new(),
        }
    }
}
impl ScreenCardAppearance {
    pub(crate) fn checked(mut self) -> Result<Self> {
        self.border_color = format!(
            "#{}",
            self.border_color
                .trim()
                .strip_prefix('#')
                .unwrap_or(self.border_color.trim())
                .to_ascii_uppercase()
        );
        if !(0.0..=1.).contains(&self.inset_opacity)
            || !(0.65..=1.6).contains(&self.screen_frame_toolbar_scale)
            || [
                self.screen_frame_outer_corner_radius,
                self.screen_frame_content_corner_radius,
            ]
            .into_iter()
            .flatten()
            .any(|r| !(0.0..=160.).contains(&r))
        {
            return Err("主轨素材的屏幕装饰参数无效".into());
        }
        let mut scene = Scene::default();
        self.apply(&mut scene);
        scene.validate(std::path::Path::new("."))?;
        Ok(self)
    }
    pub(crate) fn apply(&self, scene: &mut Scene) {
        scene.corner_radius = self
            .screen_frame_content_corner_radius
            .unwrap_or(self.corner_radius);
        scene.border = self.border_width;
        scene.border_color.clone_from(&self.border_color);
        scene.shadow = self.shadow_strength;
        scene.frame.clone_from(&self.screen_frame);
        scene.frame_scale = self.screen_frame_scale;
        if self.screen_frame.starts_with("browser") || self.screen_frame.starts_with("window") {
            scene.frame_scale =
                (scene.frame_scale * self.screen_frame_toolbar_scale).clamp(0.5, 2.);
        }
        scene.frame_title.clone_from(&self.screen_frame_title);
        scene
            .frame_address
            .clone_from(&self.screen_frame_browser_address);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SegmentSceneStyle {
    pub record: Value,
    pub scene: Scene,
    pub background: String,
    pub padding: u32,
    pub card: ScreenCardAppearance,
}

#[derive(Clone, Debug)]
pub struct InsertedMedia {
    /// Preserve Swift-only metadata, including the original authored duration.
    pub(crate) record: Value,
    pub(crate) movie: PathBuf,
    pub(crate) image: Option<PathBuf>,
    pub(crate) origin: String,
    pub(crate) framed: bool,
    pub(crate) appearance: Option<ScreenCardAppearance>,
    pub(crate) style: Option<Arc<SegmentSceneStyle>>,
    /// Display proxies are never written into the Swift project. Undo and
    /// clipboard snapshots keep a proxy alive until its last user is gone.
    pub(crate) proxy: Option<Arc<tempfile::TempDir>>,
}
impl PartialEq for InsertedMedia {
    fn eq(&self, other: &Self) -> bool {
        self.record == other.record
            && self.style == other.style
            && self.movie == other.movie
            && self.image == other.image
            && self.origin == other.origin
    }
}
impl InsertedMedia {
    pub fn name(&self) -> &str {
        self.record["name"].as_str().unwrap_or_default()
    }
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn uses_frame_style(&self) -> bool {
        self.framed
    }
    pub fn screen_appearance(&self) -> Option<&ScreenCardAppearance> {
        self.style
            .as_ref()
            .map(|style| &style.card)
            .or(self.appearance.as_ref())
    }
    pub fn is_image(&self) -> bool {
        self.image.is_some()
    }
    pub fn source_aspect_ratio(&self) -> Option<f64> {
        self.record["sourceAspectRatio"].as_f64()
    }
    pub(crate) fn covers_canvas(&self) -> bool {
        !self.framed && self.image.is_none()
    }
    pub(crate) fn override_card(&self) -> Option<&ScreenCardAppearance> {
        if let Some(style) = &self.style {
            return Some(&style.card);
        }
        self.appearance.as_ref().filter(|c| {
            !self.framed
                || self.is_image()
                || !self.record["stillRole"].is_null()
                || **c != ScreenCardAppearance::default()
        })
    }
}

impl Project {
    /// Apply the card only for this occurrence, retaining the programme's
    /// output aspect and primary source crop (which determine canvas size).
    pub(crate) fn inserted_style(&self, segment: &Segment) -> Cow<'_, Self> {
        let Some(media) = self.sources[segment.source].inserted.as_ref() else {
            return Cow::Borrowed(self);
        };
        // An untouched framed video follows the programme's existing card.
        let card = media.override_card();
        if media.framed && card.is_none() {
            return Cow::Borrowed(self);
        }
        let mut project = self.clone();
        if let Some(style) = &media.style {
            let mut scene = style.scene.clone();
            // Aspect and source crop have their own authorities. Switching
            // cards must never resize the output or reveal excluded pixels.
            scene.aspect.clone_from(&self.scene.aspect);
            scene.crop = self.scene.crop;
            project.scene = scene;
            project.background.clone_from(&style.background);
            project.padding = style.padding;
        }
        if !media.framed {
            project.padding = 0;
            project.scene.content_scale = 1.;
            project.scene.content_x = 0.5;
            project.scene.content_y = 0.5;
        }
        if media.covers_canvas() {
            project.scene.corner_radius = 0.;
            project.scene.shadow = 0.;
            project.scene.border = 0.;
            project.scene.frame = "none".into();
        } else if let Some(card) = card {
            card.apply(&mut project.scene);
        }
        Cow::Owned(project)
    }

    /// A split retains the same marker clock. Editing only one occurrence's
    /// decoration detaches the shared source without duplicating its files.
    pub fn set_inserted_appearance(
        &mut self,
        index: usize,
        framed: bool,
        appearance: Option<ScreenCardAppearance>,
    ) -> Result<()> {
        let source = self.segments.get(index).ok_or("找不到主轨片段")?.source;
        let mut edited = self.sources.get(source).ok_or("找不到主轨素材")?.clone();
        let media = edited.inserted.as_mut().ok_or("当前片段不是主轨插入素材")?;
        let appearance = appearance.map(ScreenCardAppearance::checked).transpose()?;
        if media.framed == framed && media.screen_appearance() == appearance.as_ref() {
            return Ok(());
        }
        media.framed = framed;
        media.record["usesFrameStyle"] = Value::Bool(framed);
        if let (Some(local), Some(card)) = (&mut media.style, &appearance) {
            let local = Arc::make_mut(local);
            if local.card != *card {
                local.card = card.clone();
                card.apply(&mut local.scene);
                let fields = serde_json::to_value(card).map_err(|e| e.to_string())?;
                if let Value::Object(values) = fields {
                    for (key, value) in values {
                        let field = if key == "borderColor" {
                            "borderHex"
                        } else {
                            key.as_str()
                        };
                        local.record["canvas"][field] = value;
                    }
                }
            }
        } else if media.appearance != appearance || media.style.is_some() {
            media.style = None;
            let next = serde_json::to_value(&appearance).map_err(|e| e.to_string())?;
            // A future Swift release can add properties we do not edit.
            let previous = &mut media.record["screenAppearance"];
            if let (Some(old), Some(new)) = (previous.as_object_mut(), next.as_object()) {
                old.extend(new.clone());
            } else {
                *previous = next;
            }
            media.appearance = appearance;
        }
        if self.segments.iter().filter(|s| s.source == source).count() > 1 {
            self.segments[index].source = self.sources.len();
            self.sources.push(edited);
        } else {
            self.sources[source] = edited;
        }
        Ok(())
    }
}
