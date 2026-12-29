//! Desktop and terminal entry points share the exact same recorder and renderer.
#[cfg(test)]
#[path = "../Capture/RegionSelection.rs"]
mod area;
#[path = "../DesignSystem/AppTypography.rs"]
mod fonts;
#[cfg(test)]
#[path = "../Capture/RecorderSetupSurface.rs"]
mod gui;
#[cfg(test)]
#[path = "../Onboarding/FirstUseTour.rs"]
mod onboarding;
use clap::{Parser, Subcommand};
use dogsc::{
    capture::{self, Capture, Rect},
    export::{export, ExportOptions},
    hotkeys::{Hotkey, Hotkeys},
    manifest,
    project::{probe, Project, Result},
    session::Session,
};
use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

#[derive(Parser)]
#[command(version, about = "DogSC · Ubuntu 录屏与剪辑")]
struct Cli {
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// 打开录制条、工程或视频文件
    Gui { path: Option<PathBuf> },
    /// 检查系统、编解码器和预览组件
    Doctor,
    /// 列出显示器、可见窗口和音视频设备
    List,
    /// 录制到新工程，按 Ctrl+C 或 Ctrl+Alt+S 停止
    Record {
        #[arg(long)]
        folder: Option<PathBuf>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, value_parser=parse_rect, value_name="X,Y,W,H", conflicts_with_all=["monitor","window","camera_only"])]
        region: Option<Rect>,
        #[arg(long, conflicts_with_all=["window","camera_only"])]
        monitor: Option<String>,
        #[arg(long, value_name = "0xID", conflicts_with = "camera_only")]
        window: Option<String>,
        #[arg(long, default_value_t = 30)]
        fps: u32,
        /// 主视频录制编码，ProRes 使用 422 Standard
        #[arg(long, value_enum, default_value = "h264")]
        codec: capture::CaptureCodec,
        /// 保持宽高比，限制长边和短边，不放大小画面
        #[arg(long, value_enum, default_value = "native")]
        resolution: capture::CaptureResolution,
        /// 降低单窗口 HEVC 录制的文件大小
        #[arg(long, requires = "window")]
        compact_window: bool,
        #[arg(long)]
        seconds: Option<f64>,
        #[arg(long)]
        no_cursor: bool,
        #[arg(long)]
        no_clicks: bool,
        /// Hide desktop files in a screen or area recording.
        #[arg(long, conflicts_with_all=["window","camera_only"])]
        hide_desktop: bool,
        /// Hide docks and panels in a screen or area recording.
        #[arg(long, conflicts_with_all=["window","camera_only"])]
        hide_dock: bool,
        #[arg(long, num_args=0..=1,default_missing_value="default")]
        mic: Option<String>,
        #[arg(long, num_args=0..=1,default_missing_value="default")]
        system: Option<String>,
        #[arg(long, value_name = "/dev/video0")]
        camera: Option<String>,
        #[arg(long, requires = "camera")]
        camera_only: bool,
        #[arg(long, requires = "camera")]
        mirror: bool,
        /// 摄像头磨皮强度 0 至 1
        #[arg(long, requires = "camera")]
        smoothing: Option<f64>,
        /// 摄像头提亮强度 0 至 1
        #[arg(long, requires = "camera")]
        whitening: Option<f64>,
    },
    /// 导入本地视频并建立独立工程
    Import {
        video: PathBuf,
        #[arg(long)]
        folder: Option<PathBuf>,
    },
    /// 为中断但媒体仍可读的录制重新生成工程清单
    Recover { project: PathBuf },
    /// 从工程导出成片，目标文件不能已存在
    Export {
        project: PathBuf,
        output: PathBuf,
        #[arg(long,default_value="h264", value_parser=["h264","hevc","aac"])]
        codec: String,
        #[arg(long, default_value_t = 0)]
        height: u32,
        #[arg(long, default_value_t = 0)]
        fps: u32,
        #[arg(long, default_value_t = 19)]
        crf: u32,
        #[arg(long)]
        srt: Option<PathBuf>,
        #[arg(long)]
        no_zoom: bool,
        #[arg(long)]
        no_camera: bool,
    },
    /// 用本地 whisper.cpp 生成字幕并保存到工程
    Transcribe {
        project: PathBuf,
        #[arg(long)]
        model: PathBuf,
        #[arg(long, default_value = "auto")]
        language: String,
        /// 明确允许替换已有字幕
        #[arg(long)]
        replace: bool,
    },
    /// 在标准输入输出上为指定工程启动本地 MCP 服务
    Mcp { project: PathBuf },
}

fn parse_rect(s: &str) -> Result<Rect> {
    let values = s
        .split(',')
        .map(|v| v.trim().parse::<i32>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    match values.as_slice() {
        &[x, y, w, h] if x >= 0 && y >= 0 && w >= 2 && h >= 2 => Ok((x, y, w as u32, h as u32)),
        _ => Err("请提供有效的 X,Y,W,H".into()),
    }
}

fn folder() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Videos)
        .unwrap_or_else(|| glib::home_dir().join("Videos"))
        .join("DogSC/项目")
}

fn cameras() -> Vec<String> {
    (0..64)
        .map(|n| format!("/dev/video{n}"))
        .filter(|s| Path::new(s).exists())
        .collect()
}

fn import_video(video: &Path, folder: &Path) -> Result<Project> {
    let src = probe(video)?;
    let root = manifest::create_package(folder, video.file_stem().and_then(|s| s.to_str()))?;
    let video = Project::copy_video(&root, src)?;
    let p = Project::new(root, video);
    p.save()?;
    Ok(p)
}

fn cancel_flag() -> Result<Arc<AtomicBool>> {
    let flag = Arc::new(AtomicBool::new(false));
    for signal in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        signal_hook::flag::register(signal, flag.clone()).map_err(|e| e.to_string())?;
    }
    Ok(flag)
}

fn doctor() -> Result<()> {
    let mut missing = vec![];
    for (tool, option, keys) in [
        (
            "ffmpeg",
            "-encoders",
            &["libx264", "libx265", "aac", "alac"][..],
        ),
        ("ffmpeg", "-devices", &["x11grab", "pulse", "video4linux2"]),
        (
            "ffmpeg",
            "-filters",
            &[
                "zoompan",
                "subtitles",
                "overlay",
                "atempo",
                "drawbox",
                "crop",
                "gblur",
            ],
        ),
        ("ffprobe", "-version", &["ffprobe"]),
        ("setpriv", "--version", &["setpriv"]),
        ("xrandr", "--version", &["xrandr"]),
        ("pactl", "--version", &["pactl"]),
        ("timeout", "--version", &["timeout"]),
    ] {
        let output = Command::new(tool)
            .args([option])
            .env("LC_ALL", "C")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        for key in keys {
            if !output.contains(key) {
                missing.push(key.to_string());
            }
        }
    }
    gstreamer::init().map_err(|e| e.to_string())?;
    for name in [
        "playbin",
        "appsink",
        "qtdemux",
        "avdec_h264",
        "avdec_h265",
        "avdec_aac",
        "pulsesink",
    ] {
        if gstreamer::ElementFactory::find(name).is_none() {
            missing.push(name.into());
        }
    }
    println!(
        "DogSC {} · Rust · {}",
        env!("CARGO_PKG_VERSION"),
        gstreamer::version_string()
    );
    let encoders = capture::CaptureCodec::ALL.map(|codec| {
        let encoder = codec.encoder().unwrap_or("不可用");
        format!("{} ({encoder})", codec.label())
    });
    println!("录制编码   {}", encoders.join("  ·  "));
    match capture::desktop() {
        Ok((_, _, w, h)) => println!("X11 桌面   {w} × {h}"),
        Err(e) => {
            eprintln!("{e}");
            missing.push("Xorg".into());
        }
    }
    let (mic, monitor) = capture::audio_sources();
    println!(
        "可选输入   {} 麦克风  ·  {} 系统声音  ·  {} 视频设备",
        mic.len(),
        monitor.len(),
        cameras().len()
    );
    if !missing.is_empty() {
        return Err(format!("不可用的组件 · {}", missing.join(", ")));
    }
    println!("录制、预览与导出依赖检查通过");
    Ok(())
}

fn run() -> Result<()> {
    let action = Cli::parse().action.unwrap_or(Action::Gui { path: None });
    match action {
        Action::Gui { path } => {
            fonts::register();
            dogsc::workspace::run(path)?;
        }
        Action::Doctor => doctor()?,
        Action::List => {
            for (name, (x, y, w, h)) in capture::monitors()?.into_iter().chain(capture::windows()?)
            {
                println!("{x},{y},{w},{h}\t{name}");
            }
            let (mics, monitors) = capture::audio_sources();
            for (kind, sources) in [("mic", mics), ("system", monitors), ("camera", cameras())] {
                for name in sources {
                    println!("{kind}\t{name}");
                }
            }
        }
        Action::Record {
            folder: dir,
            name,
            region,
            monitor,
            window,
            fps,
            codec,
            resolution,
            compact_window,
            seconds,
            no_cursor,
            no_clicks,
            hide_desktop,
            hide_dock,
            mic,
            system,
            camera,
            camera_only,
            mirror,
            smoothing,
            whitening,
        } => {
            if seconds.is_some_and(|s| !s.is_finite() || s <= 0.) {
                return Err("录制时长必须大于零".into());
            }
            if compact_window && codec != capture::CaptureCodec::Hevc {
                return Err("--compact-window 仅支持 HEVC 单窗口录制".into());
            }
            let mut selected_window = None;
            let (rect, kind) = if let Some(m) = monitor {
                (
                    Some(
                        capture::monitors()?
                            .into_iter()
                            .find(|(n, _)| n == &m)
                            .ok_or("未找到显示器")?
                            .1,
                    ),
                    "整块屏幕",
                )
            } else if let Some(id) = window {
                let id = if let Some(hex) = id.strip_prefix("0x").or_else(|| id.strip_prefix("0X"))
                {
                    u32::from_str_radix(hex, 16)
                } else {
                    id.parse::<u32>()
                }
                .map_err(|_| "无效的窗口 ID")?;
                let (_, r) = capture::windows()?
                    .into_iter()
                    .find(|(n, _)| capture::window_id(n) == Some(id))
                    .ok_or("未找到窗口")?;
                selected_window = Some(id);
                (Some(r), "单个窗口")
            } else if camera_only {
                (None, "仅摄像头")
            } else if region.is_some() {
                (region, "自选区域")
            } else {
                (None, "整块屏幕")
            };
            let cfg = Capture {
                rect,
                window: selected_window,
                fps,
                encoding: capture::CaptureEncoding {
                    codec,
                    resolution,
                    compact_window,
                },
                cursor: !no_cursor,
                clicks: !no_clicks,
                surface_filter: capture::CaptureSurfaceFilter {
                    hide_desktop,
                    hide_dock,
                    recorder: None,
                },
                mic,
                system,
                camera,
                camera_only,
                camera_mirror: mirror,
                beauty: dogsc::studio::Beauty {
                    smoothing: smoothing.unwrap_or(0.),
                    whitening: whitening.unwrap_or(0.),
                },
            };
            let stopped = cancel_flag()?;
            let (root, mut rec) =
                Session::create(cfg, &dir.unwrap_or_else(folder), name.as_deref(), kind)?;
            let mut keys = Hotkeys::new()
                .map_err(|e| eprintln!("快捷键不可用 · {e} · 可用 Ctrl+C 停止"))
                .ok();
            eprintln!("录制中 · {} · Ctrl+C 停止", root.display());
            while !stopped.load(Ordering::Relaxed)
                && rec.running()
                && seconds.is_none_or(|s| rec.elapsed() < s)
            {
                if let Some(keys) = &mut keys {
                    for key in keys.poll() {
                        match key {
                            Hotkey::Stop => stopped.store(true, Ordering::Relaxed),
                            Hotkey::Mark => rec.mark(),
                        }
                    }
                }
                thread::sleep(Duration::from_millis(25));
            }
            println!("{}", rec.stop()?.root.display());
        }
        Action::Import { video, folder: dir } => println!(
            "{}",
            import_video(&video, &dir.unwrap_or_else(folder))?
                .root
                .display()
        ),
        Action::Recover { project } => {
            println!("{}", dogsc::recovery::recover(&project)?.root.display())
        }
        Action::Export {
            project,
            output,
            codec,
            height,
            fps,
            crf,
            srt,
            no_zoom,
            no_camera,
        } => {
            let mut p = Project::load(&project)?;
            if let Some(path) = srt {
                p.import_srt(&path)?;
            }
            if no_zoom {
                p.zooms.clear();
            }
            if no_camera {
                p.show_camera = false;
            }
            let flag = cancel_flag()?;
            export(
                &p,
                &output,
                &ExportOptions {
                    codec,
                    height,
                    fps,
                    crf,
                },
                |v| eprint!("\r导出 {:.0}%", v * 100.),
                &flag,
            )?;
            eprintln!();
            println!("{}", output.display());
        }
        Action::Transcribe {
            project,
            model,
            language,
            replace,
        } => {
            let lock = std::fs::File::open(&project).map_err(|e| e.to_string())?;
            if !lock.metadata().map_err(|e| e.to_string())?.is_dir() {
                return Err("请选择工程目录".into());
            }
            lock.try_lock()
                .map_err(|_| "请先关闭占用工程的剪辑台或 MCP 会话")?;
            let mut p = Project::load(&project)?;
            if !replace && !p.cues.is_empty() {
                return Err("工程已有字幕。如需覆盖请指定 --replace".into());
            }
            let cancel = cancel_flag()?;
            dogsc::transcribe::recognize(&mut p, &model, &language, &cancel)?;
            p.save()?;
            println!("已写入 {} 条字幕", p.cues.len());
        }
        Action::Mcp { project } => dogsc::mcp::serve(&project)?,
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("DogSC · {error}");
            ExitCode::FAILURE
        }
    }
}
