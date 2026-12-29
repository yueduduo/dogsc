//! Swift stores inserts inline in sourceSequence.segments, never as
//! RecordingSource records. A split can reuse a source, yet keeps its own
//! crop. The marker clock is independent of the primary recording.
use super::*;
use std::{process::Command, sync::Arc};

fn relative(root: &Path, file: &Path) -> Result<Value> {
    let path = file
        .canonicalize()
        .map_err(|e| format!("无法打开主轨素材 · {e}"))?;
    let name = path
        .strip_prefix(root)
        .ok()
        .and_then(Path::to_str)
        .filter(|_| path.is_file())
        .ok_or("主轨只允许工程内的媒体文件")?;
    Ok(json!(name))
}

impl InsertedMedia {
    pub(super) fn encode(&self, root: &Path) -> Result<Value> {
        let mut data = self.record.clone();
        data["path"] = relative(root, &self.movie)?;
        if let Some(image) = &self.image {
            data["imagePath"] = relative(root, image)?;
        }
        data["markerOriginID"] = json!(self.origin);
        Ok(data)
    }
}

/// Keep the original picture and timing movie untouched. A private, silent
/// 2 fps movie gives the preview and exporter a seekable source. Neither the
/// proxy nor its path may appear in a saved or appended document.
fn still_source(
    input: &Path,
    image: bool,
    duration: f64,
) -> Result<(Source, Arc<tempfile::TempDir>)> {
    let (w, h) = if image {
        let (fmt, w, h) = gdk_pixbuf::Pixbuf::file_info(input).ok_or("无法读取主轨图片")?;
        if !matches!(fmt.name().as_deref(), Some("png" | "jpeg")) {
            return Err("主轨静态图片仅支持 PNG 和 JPEG，无法还原此图片或动画".into());
        }
        (w as u32, h as u32)
    } else {
        let src = probe(input)?;
        (src.width, src.height)
    };
    let frames = (duration * 2.).ceil();
    if w == 0
        || h == 0
        || w > 16384
        || h > 16384
        || u64::from(w) * u64::from(h) > 64_000_000
        || !frames.is_finite()
        || frames > 172_800.
    {
        return Err("主轨静态图片或定格时长超出可处理范围".into());
    }
    let temp = Arc::new(tempfile::tempdir().map_err(|e| e.to_string())?);
    let proxy = temp.path().join("still.mp4");
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args([
        "-v",
        "error",
        "-nostdin",
        "-protocol_whitelist",
        "file",
        "-threads",
        "2",
    ]);
    if image {
        ffmpeg.args(["-f", "image2", "-pattern_type", "none"]);
    }
    let out=ffmpeg.arg("-i").arg(input).args([
        "-map","0:v:0","-an","-vf",
        "trim=end_frame=1,setpts=PTS-STARTPTS,tpad=stop_mode=clone:stop=-1,setpts=N/(2*TB),pad=ceil(iw/2)*2:ceil(ih/2)*2",
        "-frames:v",&(frames as u64).to_string(),"-r","2","-c:v","libx264","-preset","veryfast",
        "-crf","0","-pix_fmt","yuv420p","-threads","2"
    ]).arg(&proxy).output().map_err(|e|e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "主轨图片转换失败 · {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let mut source = probe(&proxy)?;
    source.duration = duration;
    Ok((source, temp))
}

pub(super) fn decode(p: &mut Project, segment: &Value, end: f64) -> Result<usize> {
    let mut data = segment["media"].clone();
    if !data.is_object() || !data["name"].is_string() {
        return Err("主轨插入素材缺少名称或媒体记录".into());
    }
    for field in [
        "motionPath",
        "soundPath",
        "transferSound",
        "overlayOrigin",
        "cameraSlot",
    ] {
        if !data[field].is_null() {
            return Err(format!(
                "主轨素材包含暂不支持的 {field}，无法安全还原画面或声音"
            ));
        }
    }
    let duration = number(&data, "fileDuration")?;
    if duration <= 0. || !(end > 0. && end.is_finite()) {
        return Err("主轨插入素材时长无效".into());
    }
    if !data["sourceAspectRatio"].is_null()
        && !(0.01..=100.).contains(&number(&data, "sourceAspectRatio")?)
    {
        return Err("主轨插入素材比例无效".into());
    }
    let still = match &data["stillRole"] {
        Value::Null => false,
        Value::String(s) if matches!(s.as_str(), "freeze" | "overlayTail") => true,
        _ => return Err("未知的主轨定格类型".into()),
    };
    if !still && end > duration + 1e-6 {
        return Err("主轨插入片段超出媒体时长".into());
    }
    let framed = match &data["usesFrameStyle"] {
        Value::Null => false,
        Value::Bool(value) => *value,
        _ => return Err("主轨素材外框开关无效".into()),
    };
    let appearance =
        serde_json::from_value::<Option<ScreenCardAppearance>>(data["screenAppearance"].clone())
            .map_err(|e| format!("主轨素材装饰无效 · {e}"))?
            .map(ScreenCardAppearance::checked)
            .transpose()?;
    let id = if data["markerOriginID"].is_null() {
        &segment["id"]
    } else {
        &data["markerOriginID"]
    };
    let origin = if id.is_null() {
        uuid()
    } else {
        id.as_str()
            .filter(|s| !s.is_empty())
            .ok_or("主轨插入素材时钟 ID 无效")?
            .to_owned()
    };
    data["markerOriginID"] = json!(origin);
    if let Some(index) = p.sources.iter().position(|src| {
        src.duration + 1e-6 >= end
            && src.inserted.as_ref().is_some_and(|m| {
                m.record == data
                    && m.style
                        .as_ref()
                        .map(|style| &style.record)
                        .unwrap_or(&Value::Null)
                        == &segment["sceneStyle"]
            })
    }) {
        return Ok(index);
    }
    let style = SegmentSceneStyle::decode(&p.root, &segment["sceneStyle"])?;
    let path = |key: &str| inside(&p.root, data[key].as_str().ok_or("缺少主轨插入素材路径")?);
    let movie = path("path")?;
    let image = (!data["imagePath"].is_null())
        .then(|| path("imagePath"))
        .transpose()?;
    let (mut source, proxy) = if still || image.is_some() {
        let (src, folder) = still_source(
            image.as_deref().unwrap_or(&movie),
            image.is_some(),
            duration.max(end),
        )?;
        (src, Some(folder))
    } else {
        let mut src = probe(&movie)?;
        if end > src.duration + 1e-6 {
            return Err("主轨插入片段超出视频文件时长".into());
        }
        src.duration = src.duration.min(duration);
        (src, None)
    };
    source.crop = Some([0., 0., 1., 1.]);
    source.kind.clear();
    source.inserted = Some(InsertedMedia {
        movie,
        image,
        origin,
        record: data,
        framed,
        appearance,
        style,
        proxy,
    });
    p.sources.push(source);
    Ok(p.sources.len() - 1)
}
