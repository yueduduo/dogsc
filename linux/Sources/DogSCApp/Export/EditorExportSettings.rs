//! Values shared by the export sheets and its estimate. The Linux encoder
//! uses CRF, so the Swift delivery bitrates are only a size estimate.
use super::*;

pub(crate) const HEIGHTS: [(u32, &str); 4] =
    [(0, "原始"), (1080, "1080p"), (1440, "1440p"), (2160, "4K")];
pub(crate) const QUALITY: [(u32, &str, &str); 3] = [
    (25, "体积优先", "文件更小，适合快速分享"),
    (19, "高质量", "兼顾画质和文件大小"),
    (14, "极致", "保留更多细节，文件更大"),
];

pub(crate) fn quality(crf: u32) -> usize {
    match crf {
        0..=16 => 2,
        17..=22 => 1,
        _ => 0,
    }
}

pub(crate) fn dimensions(p: &Project, opts: &ExportOptions) -> (u32, u32) {
    let (w, h) = crate::scene::canvas_size(p);
    let scale = if opts.height == 0 {
        1.
    } else {
        opts.height as f64 / h
    };
    let even = |v: f64| 2 * (v * 0.5).round().clamp(1., f64::from(u32::MAX / 2)) as u32;
    (even(w * scale), even(h * scale))
}

pub(crate) fn rate(p: &Project, opts: &ExportOptions) -> u32 {
    if opts.fps == 0 {
        p.sources[0].fps.round().clamp(1., 120.) as u32
    } else {
        opts.fps
    }
}

// Do not synthesize a sound-effect layer on the UI thread. The exporter
// performs the definitive check after building its actual event list.
pub(crate) fn has_mix(p: &Project) -> bool {
    let sound = &p.interaction;
    p.audio_clips.iter().any(|v| v.volume > 0.)
        || (sound.motion_sounds && sound.sound_mix.motion_volume > 0. && !p.zooms.is_empty())
        || p.segments.iter().any(|s| {
            let source = &p.sources[s.source];
            let (system, mic) = s.audio.levels(p);
            (system > 0. && (source.system.is_some() || source.has_audio))
                || (mic > 0. && source.mic.is_some())
                || (sound.click_sounds
                    && sound.sound_mix.click_volume > 0.
                    && source
                        .clicks
                        .iter()
                        .any(|v| (s.start..s.start + s.duration).contains(&v.0)))
        })
}

pub(crate) fn estimate(p: &Project, opts: &ExportOptions, mix: bool) -> u64 {
    let audio = if mix { 192_000. } else { 0. };
    let video = if opts.codec == "aac" {
        0.
    } else {
        let (w, h) = dimensions(p, opts);
        let pixels = f64::from(w) * f64::from(h);
        let fps = f64::from(rate(p, opts));
        let anchor = |w: f64, h: f64, a: f64, b: f64| {
            let mbps = if fps <= 30. {
                a * fps / 30.
            } else if fps >= 60. {
                b * fps / 60.
            } else {
                a + (b - a) * (fps - 30.) / 30.
            };
            (w * h, mbps * 1_000_000.)
        };
        let anchors = [
            anchor(1280., 720., 5., 7.5),
            anchor(1920., 1080., 8., 12.),
            anchor(2560., 1440., 16., 24.),
            anchor(3840., 2160., 40., 55.),
        ];
        let mut prev = (0., 0.);
        let mut bits = 0.;
        for point in anchors {
            if pixels <= point.0 {
                bits = prev.1 + (point.1 - prev.1) * (pixels - prev.0) / (point.0 - prev.0);
                break;
            }
            prev = point;
            bits = pixels * point.1 / point.0;
        }
        let codec = if opts.codec == "hevc" { 0.75 } else { 1. };
        (bits * [0.6, 1., 1.5][quality(opts.crf)] * codec).max(250_000.)
    };
    ((audio + video) * p.duration() / 8.) as u64
}

pub(crate) fn bytes(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2} GB", n as f64 / 1e9)
    } else if n >= 1_000_000 {
        format!("{:.1} MB", n as f64 / 1e6)
    } else {
        format!("{} KB", n.div_ceil(1000))
    }
}

pub(crate) fn stamp(time: f64) -> String {
    let t = time.max(0.);
    let tenths = if t > 0. && t < 60. {
        (t * 10.).round().max(1.) as u64
    } else {
        t as u64 * 10
    };
    let v = tenths / 10;
    if v >= 3600 {
        format!("{}:{:02}:{:02}", v / 3600, v / 60 % 60, v % 60)
    } else if tenths % 10 != 0 {
        format!("{}:{:02}.{}", v / 60, v % 60, tenths % 10)
    } else {
        format!("{}:{:02}", v / 60, v % 60)
    }
}

pub(crate) fn elapsed(time: f64) -> String {
    let v = time.round() as u64;
    if v >= 3600 {
        format!("{} 小时 {} 分", v / 3600, v / 60 % 60)
    } else if v >= 60 {
        format!("{} 分 {} 秒", v / 60, v % 60)
    } else {
        format!("{v} 秒")
    }
}

pub(crate) fn extension(o: &ExportOptions) -> &'static str {
    if o.codec == "aac" {
        "m4a"
    } else {
        "mp4"
    }
}

fn normalized(name: &str) -> Result<&str> {
    let mut s = name.trim();
    if [".mp4", ".m4a"]
        .iter()
        .any(|ext| s.to_ascii_lowercase().ends_with(ext))
    {
        s = s[..s.len() - 4].trim();
    }
    if s.is_empty() || matches!(s, "." | "..") {
        return Err("请输入有效的文件名。".into());
    }
    if s.chars()
        .any(|c| c.is_control() || matches!(c, '/' | ':' | '\\'))
    {
        return Err("文件名不能包含斜线、冒号或换行。".into());
    }
    if s.len() > 251 {
        return Err("文件名过长，请缩短后再试。".into());
    }
    Ok(s)
}

pub(crate) fn destination(dir: &Path, name: &str, ext: &str) -> Result<PathBuf> {
    let base = normalized(name)?;
    if !dir.is_dir() {
        return Err("请选择存在的保存文件夹。".into());
    }
    let path = dir.join(format!("{base}.{ext}"));
    match path.symlink_metadata() {
        Ok(_) => Err("文件已存在，请更改文件名或保存位置。".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(path),
        Err(e) => Err(e.to_string()),
    }
}

pub(crate) fn suggest(dir: &Path, name: &str, ext: &str) -> String {
    let base = normalized(name).unwrap_or("DogSC");
    let mut s = base.to_owned();
    for i in 2..1000 {
        if dir.join(format!("{s}.{ext}")).symlink_metadata().is_err() {
            break;
        }
        s = format!("{base} {i}");
    }
    s
}
