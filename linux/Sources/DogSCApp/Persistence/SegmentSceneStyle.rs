//! One inserted clip may override the canvas and frame while the output
//! ratio and crop remain independent. Keep the authored style alongside
//! the native render settings so preset IDs and unknown metadata survive.
use super::*;
use std::sync::Arc;

impl SegmentSceneStyle {
    pub(super) fn decode(root: &Path, style: &Value) -> Result<Option<Arc<Self>>> {
        if style.is_null() {
            return Ok(None);
        }
        let canvas = &style["canvas"];
        if !style.is_object() || !canvas.is_object() {
            return Err("主轨独立场景缺少画布属性".into());
        }
        let mut card_data = canvas.clone();
        if let Some(color) = canvas.get("borderHex") {
            card_data["borderColor"] = color.clone();
        }
        let card = serde_json::from_value::<ScreenCardAppearance>(card_data)
            .map_err(|e| format!("主轨独立场景的屏幕样式无效 · {e}"))?
            .checked()?;
        let optional = |field: &str, default: f64| {
            if canvas[field].is_null() {
                Ok(default)
            } else {
                number(canvas, field)
            }
        };
        if optional("backgroundBlur", 0.)? != 0. {
            return Err("暂不支持主轨独立场景的背景模糊".into());
        }
        let padding = optional("padding", 100.)?;
        if !(0.0..=1000.).contains(&padding) {
            return Err("主轨独立场景的边距无效".into());
        }
        let mut effective = style.clone();
        effective["canvas"]["aspectRatio"] = json!("适应");
        let mut scene = decode_scene(&effective)?;
        scene.content_scale = optional("contentScale", 1.)?;
        if !canvas["contentPosition"].is_null() {
            scene.content_x = number(&canvas["contentPosition"], "x")?;
            scene.content_y = number(&canvas["contentPosition"], "y")?;
        }
        scene.pattern_opacity = optional("patternOpacity", 1.)?;
        scene.pattern_scale = optional("patternScale", 1.)?;
        let source = &canvas["backgroundSource"];
        let mut background = "#0F0F0F";
        scene.pattern_color = "#3D3D3D".into();
        match source["kind"].as_str() {
            None if source.is_null() => scene.pattern = "grid".into(),
            Some("projectImage") => (),
            Some("pattern") => match source["patternPreset"].as_str() {
                Some("工程白网格" | "建筑极简点") => {
                    background = "#F7F8FA";
                    scene.pattern_color = "#70757F".into();
                }
                Some("黑曜石网格" | "暗夜星阵" | "立体等角网") => (),
                _ => return Err("未知的主轨独立场景背景图案".into()),
            },
            _ => return Err("主轨独立场景目前支持工程内背景图片和静态图案".into()),
        }
        card.apply(&mut scene);
        scene.validate(root)?;
        Ok(Some(Arc::new(Self {
            record: style.clone(),
            scene,
            background: background.into(),
            padding: padding.round() as u32,
            card,
        })))
    }
}
