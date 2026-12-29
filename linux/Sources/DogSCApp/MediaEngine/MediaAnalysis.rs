use super::*;
pub fn probe(path: &Path) -> Result<Source> {
    let video = path
        .canonicalize()
        .map_err(|e| format!("{} · {e}", path.display()))?;
    if !video.is_file() {
        return Err("请选择视频文件".into());
    }
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(&video)
        .output()
        .map_err(|e| format!("ffprobe · {e}"))?;
    let invalid = || format!("无法读取有效视频 · {}", video.display());
    if !out.status.success() {
        return Err(invalid());
    }
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| invalid())?;
    let streams = data["streams"].as_array().ok_or_else(invalid)?;
    let v = streams
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
        .ok_or_else(invalid)?;
    let duration = [&v["duration"], &data["format"]["duration"]]
        .into_iter()
        .filter_map(|s| s.as_str()?.parse::<f64>().ok())
        .find(|v| v.is_finite() && *v > 0.)
        .ok_or_else(invalid)?;
    let fps = ["avg_frame_rate", "r_frame_rate"]
        .into_iter()
        .filter_map(|key| {
            let (n, d) = v[key].as_str()?.split_once('/')?;
            Some(n.parse::<f64>().ok()? / d.parse::<f64>().ok()?)
        })
        .find(|v| v.is_finite() && *v > 0.)
        .ok_or_else(invalid)?;
    let dim = |key: &str| {
        v[key]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(invalid)
    };
    let (mut width, mut height) = (dim("width")?, dim("height")?);
    let rotation = v["side_data_list"]
        .as_array()
        .and_then(|a| a.iter().find_map(|s| s["rotation"].as_i64()))
        .or_else(|| v["tags"]["rotate"].as_str()?.parse().ok())
        .unwrap_or_default();
    if rotation % 180 != 0 {
        std::mem::swap(&mut width, &mut height);
    }
    Ok(Source {
        encoding: crate::capture::CaptureEncoding::from_probe(v, &data["format"]),
        video,
        duration,
        width,
        height,
        fps,
        has_audio: streams.iter().any(|s| s["codec_type"] == "audio"),
        kind: "整块屏幕".into(),
        ..Default::default()
    })
}
pub fn probe_audio(path: &Path) -> Result<f64> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    if !path.is_file() {
        return Err("请选择本地音频文件".into());
    }
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=index,duration:format=duration",
            "-of",
            "json",
        ])
        .arg(&path)
        .output()
        .map_err(|e| e.to_string())?;
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let audio = &data["streams"][0];
    if !out.status.success() || audio.is_null() {
        return Err("未找到可用的音频流".into());
    }
    let duration = [&audio["duration"], &data["format"]["duration"]]
        .into_iter()
        .filter_map(|n| n.as_str()?.parse::<f64>().ok())
        .find(|v| v.is_finite() && *v > 0.)
        .ok_or("无法确定音频时长")?;
    Ok(duration)
}
