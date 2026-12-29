//! Import a declarative, single-title subset of DogSC HTML Motion. This is
//! a small data format, not a browser. Never execute the document or keep a
//! reference to it. Only a normalized native title enters the editor.
use super::{Editor, Response, Tab};
use crate::{
    project::Result,
    title::{Curve, Face, Preset, StickerMotion, TitleCard},
};
use gtk::prelude::*;
use regex::Regex;
use serde::Deserialize;
use std::{collections::BTreeMap, fs, io::Read, path::Path, sync::OnceLock};

const UNSUPPORTED: &str =
    "仅支持单个纯文本标题和 dogsc-params 数据。无法导入脚本、样式表或外部资源。";
const LIMIT: usize = 64 * 1024;

#[derive(Debug)]
pub(crate) struct Title {
    pub(crate) card: TitleCard,
    pub(crate) motion: StickerMotion,
    pub(crate) duration: f64,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Params {
    #[serde(alias = "标题", alias = "text")]
    title: Option<String>,
    #[serde(alias = "主色", alias = "ink")]
    color: Option<String>,
    #[serde(default, alias = "字形")]
    face: Face,
    animation: Option<Preset>,
    exit_animation: Option<Preset>,
    animation_curve: Option<Curve>,
    enter_duration: Option<f64>,
    exit_duration: Option<f64>,
}

type Attributes<'a> = BTreeMap<&'a str, &'a str>;

fn attributes(mut raw: &str) -> Result<Attributes<'_>> {
    static FIELD: OnceLock<Regex> = OnceLock::new();
    let field = FIELD.get_or_init(|| {
        Regex::new(r#"^([a-z][a-z0-9-]*)\s*=\s*(?:"([^"<>]*)"|'([^'<>]*)')"#).unwrap()
    });
    let mut fields = Attributes::new();
    while !raw.is_empty() {
        let m = field.captures(raw).ok_or(UNSUPPORTED)?;
        let name = m.get(1).unwrap().as_str();
        let value = m.get(2).or_else(|| m.get(3)).unwrap().as_str();
        if fields.insert(name, value).is_some() {
            return Err(UNSUPPORTED.into());
        }
        raw = &raw[m[0].len()..];
        if !raw.is_empty() && !raw.starts_with(char::is_whitespace) {
            return Err(UNSUPPORTED.into());
        }
        raw = raw.trim_start();
    }
    Ok(fields)
}

// Text and JSON elements have no descendants. In particular, a second
// script, a nested tag or an event-handler attribute cannot be ignored.
fn contents<'a>(rest: &mut &'a str, tag: &str) -> Result<&'a str> {
    let (body, tail) = rest.split_once(&format!("</{tag}>")).ok_or(UNSUPPORTED)?;
    if body.contains('<') {
        return Err(UNSUPPORTED.into());
    }
    *rest = tail.trim_start();
    Ok(body.trim())
}

fn parse(html: &str) -> Result<Title> {
    if html.len() > LIMIT || html.contains('\0') {
        return Err("HTML 标题需为 64 KiB 以内的 UTF-8 文件".into());
    }
    let mut rest = html.trim_start_matches('\u{feff}').trim();
    if rest
        .get(..15)
        .is_some_and(|s| s.eq_ignore_ascii_case("<!doctype html>"))
    {
        rest = rest[15..].trim_start();
    }
    let mut parents = Vec::new();
    let mut duration = None;
    let mut params = None;
    let mut label = None;
    let mut color = None;
    let mut field = None;
    while !rest.is_empty() {
        let (raw, tail) = rest
            .strip_prefix('<')
            .and_then(|s| s.split_once('>'))
            .ok_or(UNSUPPORTED)?;
        rest = tail.trim_start();
        if let Some(name) = raw.strip_prefix('/') {
            if parents.pop() != Some(name) {
                return Err(UNSUPPORTED.into());
            }
            continue;
        }
        let (tag, source) = raw
            .trim_end_matches('/')
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((raw, ""));
        let mut attrs = attributes(source.trim())?;
        match tag {
            "html" | "head" | "body" if parents.len() < 3 && !parents.contains(&tag) => {
                if tag == "html" {
                    attrs.remove("lang");
                }
                parents.push(tag);
            }
            "meta" => {
                if let Some(encoding) = attrs.remove("charset") {
                    if !encoding.eq_ignore_ascii_case("utf-8") {
                        return Err(UNSUPPORTED.into());
                    }
                } else {
                    if attrs.remove("name") != Some("dogsc-duration") || duration.is_some() {
                        return Err(UNSUPPORTED.into());
                    }
                    let value = attrs
                        .remove("content")
                        .and_then(|n| n.parse::<f64>().ok())
                        .filter(|t| (0.05..=3600.).contains(t))
                        .ok_or("请将 dogsc-duration 设为 0.05 到 3600 秒")?;
                    duration = Some(value);
                }
            }
            "script"
                if params.is_none()
                    && attrs.remove("type") == Some("application/json")
                    && attrs.remove("id") == Some("dogsc-params") =>
            {
                params = Some(contents(&mut rest, tag)?);
            }
            "h1" | "p" | "span" | "div" if label.is_none() => {
                attrs.remove("id");
                attrs.remove("data-name");
                field = attrs.remove("data-param");
                if let Some(css) = attrs.remove("style") {
                    let ink = css
                        .trim()
                        .trim_end_matches(';')
                        .split_once(':')
                        .filter(|(property, _)| property.trim() == "color")
                        .map(|(_, value)| value.trim())
                        .ok_or(UNSUPPORTED)?;
                    if matches!(ink, "var(--主色)" | "var(--color)" | "var(--ink)") {
                        if params.is_none() {
                            return Err(UNSUPPORTED.into());
                        }
                    } else if ink.starts_with('#') {
                        color = Some(ink.to_owned());
                    } else {
                        return Err(UNSUPPORTED.into());
                    }
                }
                label = Some(contents(&mut rest, tag)?);
            }
            _ => return Err(UNSUPPORTED.into()),
        }
        if !attrs.is_empty() {
            return Err(UNSUPPORTED.into());
        }
    }
    if !parents.is_empty() {
        return Err(UNSUPPORTED.into());
    }
    let mut values: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(params.unwrap_or("{}")).map_err(|_| UNSUPPORTED)?;
    if let Some(name) = field {
        let value = values.remove(name).ok_or("data-param 未匹配到标题参数")?;
        if values.insert("title".into(), value).is_some() {
            return Err(UNSUPPORTED.into());
        }
    }
    let p: Params = serde_json::from_value(values.into()).map_err(|_| UNSUPPORTED)?;
    let text = p.title.unwrap_or_else(|| {
        label
            .unwrap_or_default()
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&amp;", "&")
    });
    if text.contains(['<', '>']) {
        return Err(UNSUPPORTED.into());
    }
    let card = TitleCard {
        text,
        face: p.face,
        ink: color.or(p.color).unwrap_or_else(|| "#FFFFFF".into()),
    }
    .normalized()?;
    let duration = duration.unwrap_or(3.);
    let base = StickerMotion::title(duration);
    let motion = StickerMotion {
        animation: p.animation.unwrap_or(base.animation),
        exit_animation: p.exit_animation,
        animation_curve: p.animation_curve.unwrap_or(base.animation_curve),
        enter_duration: p.enter_duration.unwrap_or(base.enter_duration),
        exit_duration: p.exit_duration.unwrap_or(base.exit_duration),
    };
    motion.validate()?;
    if motion.enter_duration > 60. || motion.exit_duration > 60. {
        return Err("标题动画时长不能超过 60 秒".into());
    }
    Ok(Title {
        card,
        motion,
        duration,
    })
}

pub(crate) fn read(path: &Path) -> Result<Title> {
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("dmhtml"))
        || !path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= LIMIT as u64)
    {
        return Err("请选择不超过 64 KiB 的 .html 或 .dmhtml 本地文件".into());
    }
    let mut raw = String::new();
    fs::File::open(path)
        .and_then(|f| f.take((LIMIT + 1) as u64).read_to_string(&mut raw))
        .map_err(|e| e.to_string())?;
    parse(&raw)
}

impl Editor {
    pub(super) fn import_html_motion(&mut self) {
        if self.locked_tracks.contains(&Tab::Sticker) {
            self.note("贴图轨已锁定，请先解锁再编辑标题和动画。");
            return;
        }
        self.pause();
        let dialog = gtk::FileChooserDialog::with_buttons(
            Some("导入 HTML 标题…"),
            self.window.upgrade().as_ref(),
            gtk::FileChooserAction::Open,
            &[("取消", Response::Cancel), ("预览标题", Response::Ok)],
        );
        dialog.set_local_only(true);
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("DogSC · .dmhtml / .html"));
        for pattern in ["*.dmhtml", "*.html", "*.DMHTML", "*.HTML"] {
            filter.add_pattern(pattern);
        }
        dialog.add_filter(filter);
        let hint = gtk::Label::new(Some(UNSUPPORTED));
        hint.set_line_wrap(true);
        hint.set_max_width_chars(62);
        hint.show();
        dialog.set_extra_widget(&hint);
        let path = (dialog.run() == Response::Ok)
            .then(|| dialog.filename())
            .flatten();
        dialog.close();
        let Some(path) = path else { return };
        self.import_html_path(&path);
    }

    pub(super) fn import_html_path(&mut self, path: &Path) {
        match read(path) {
            Ok(t) => self.import_title_dialog(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                t.card,
                t.motion,
                t.duration,
            ),
            Err(e) => self.note(&e),
        }
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/HTMLMotionTests.rs"]
mod tests;
