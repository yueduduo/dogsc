//! Optional offline captions using a user-installed whisper.cpp CLI and model.
use crate::{
    export::{export, ExportOptions},
    project::{Cue, Project, Result},
};
use std::{
    fs::{File, Permissions},
    io::{Read, Seek, SeekFrom},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

const CANCELLED: &str = "已取消字幕识别。";

fn run(cmd: &mut Command, dir: &Path, cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    // Do not pipe logs into a buffer that could fill up during a long job.
    let log = dir.join("tool.log");
    let mut child = cmd
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(&log).map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| format!("无法启动 {} · {e}", cmd.get_program().to_string_lossy()))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(CANCELLED.into());
        }
        match child.try_wait() {
            Ok(None) => thread::sleep(Duration::from_millis(70)),
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let mut tail = Vec::new();
                if let Ok(mut file) = File::open(log) {
                    let size = file.metadata().map(|m| m.len()).unwrap_or_default();
                    let _ = file.seek(SeekFrom::Start(size.saturating_sub(1200)));
                    let _ = file.read_to_end(&mut tail);
                }
                return Err(format!(
                    "{} 失败 ({status}) · {}",
                    cmd.get_program().to_string_lossy(),
                    String::from_utf8_lossy(&tail).trim()
                ));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    }
}

/// Replaces cues only after a complete local transcription. The caller owns
/// project persistence, just like an explicit SRT import.
pub fn recognize(
    project: &mut Project,
    model: &Path,
    language: &str,
    cancel: &AtomicBool,
) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    let cli = glib::find_program_in_path("whisper-cli")
        .ok_or("未在 PATH 找到 whisper.cpp 的 whisper-cli，请先安装本地识别工具。")?;
    recognize_with(project, model, language, cancel, Command::new(cli))
}

fn recognize_with(
    project: &mut Project,
    model: &Path,
    language: &str,
    cancel: &AtomicBool,
    mut cli: Command,
) -> Result<()> {
    if !model.is_file() {
        return Err(format!("找不到本地 whisper.cpp 模型 · {}", model.display()));
    }
    let model = model.canonicalize().map_err(|e| e.to_string())?;
    let language = language.trim();
    if language.is_empty() {
        return Err("请使用 auto 或语言代码（例如 zh、en）。".into());
    }
    let (workspace, evidence) = render_narration(project, cancel)?;
    let dir = workspace.path();
    run(
        cli.arg("-m").arg(model).args([
            "-l",
            language,
            "-f",
            "speech.wav",
            "-osrt",
            "-of",
            "captions",
        ]),
        dir,
        cancel,
    )?;
    let srt = dir.join("captions.srt");
    if !srt.is_file() {
        return Err("whisper-cli 没有生成 SRT 字幕。".into());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    let mut observed = project.clone();
    observed.import_srt(&srt)?;
    // Some builds return a successful process exit and a non-empty SRT
    // containing only [BLANK_AUDIO]. Keep the user's existing cues intact.
    observed.cues.retain(|cue| spoken(cue, &evidence));
    if observed.cues.is_empty() {
        return Err("未识别到可用的口播字幕，原内容不变。".into());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    project.cues = observed.cues;
    Ok(())
}

#[path = "SpeechAcousticEvidence.rs"]
mod acoustics;
#[path = "SubtitleText.rs"]
mod subtitle_text;
use acoustics::Evidence;

fn spoken(cue: &Cue, evidence: &Evidence) -> bool {
    let label = cue.text.trim().to_ascii_lowercase();
    label.chars().any(char::is_alphanumeric)
        && !evidence.fully_quiet(cue)
        && !matches!(
            label.as_str(),
            "[blank_audio]"
                | "[silence]"
                | "(silence)"
                | "[music]"
                | "(music)"
                | "[no_speech]"
                | "[no speech]"
                | "[inaudible]"
                | "[applause]"
                | "(applause)"
        )
}

fn narration(source: &Project) -> Project {
    let mut p = source.clone();
    p.interaction = Default::default();
    p.audio_clips.retain(|a| a.kind == "voiceover");
    for s in &mut p.segments {
        if source.sources[s.source].mic.is_some() && s.audio.levels(source).1 > 0. {
            s.audio.is_system_muted = Some(true);
        }
    }
    p
}

fn render_narration(
    project: &Project,
    cancel: &AtomicBool,
) -> Result<(tempfile::TempDir, Evidence)> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    let workspace = tempfile::Builder::new()
        .prefix("dogsc-captions-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir()
        .map_err(|e| e.to_string())?;
    let dir = workspace.path();
    // Preserve the actual cut order, retiming, silent sections and mix gains.
    let audio = ExportOptions {
        codec: "aac".into(),
        ..Default::default()
    };
    export(
        &narration(project),
        &dir.join("timeline.m4a"),
        &audio,
        |_| {},
        cancel,
    )?;
    run(
        Command::new("ffmpeg").args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-i",
            "timeline.m4a",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-c:a",
            "pcm_s16le",
            "speech.wav",
        ]),
        dir,
        cancel,
    )?;

    let evidence = Evidence::measure(&dir.join("speech.wav"), cancel)?;
    Ok((workspace, evidence))
}

pub(crate) enum Action {
    Recognize(PathBuf),
    Import(PathBuf),
    Tidy,
    Align,
    Split,
}

impl Action {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Recognize(_) => "本地语音转写",
            Self::Import(_) => "导入 SRT",
            Self::Tidy => "整理字幕",
            Self::Align => "对齐语音",
            Self::Split => "自动分行",
        }
    }
}

pub(crate) struct Proposal {
    pub title: &'static str,
    pub raw: Vec<Cue>,
    pub cues: Vec<Cue>,
    pub replace: bool,
    pub splits: usize,
}

pub(crate) fn prepare(mut p: Project, action: Action, cancel: &AtomicBool) -> Result<Proposal> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    let title = action.title();
    let replace = matches!(&action, Action::Import(_) | Action::Recognize(_));
    if !replace && p.cues.is_empty() {
        return Err("请先添加或导入字幕。".into());
    }
    match &action {
        Action::Import(path) => {
            if !path.is_file() {
                return Err("请选择本地 SRT 文件。".into());
            }
            p.import_srt(path)?;
        }
        Action::Recognize(path) => recognize(&mut p, path, "auto", cancel)?,
        _ => {}
    }
    let cues = match &action {
        Action::Align => {
            let (_, speech) = render_narration(&p, cancel)?;
            p.cues.iter().map(|c| speech.settled(c)).collect()
        }
        Action::Tidy => subtitle_text::normalized(&p.cues),
        _ => subtitle_text::lines(&p.cues),
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    if cues.is_empty() {
        return Err("没有可用字幕，已保留原内容。".into());
    }
    if !replace && cues == p.cues {
        return Err(match action {
            Action::Align => "未测到可校正的首尾静音，原字幕时间不变。",
            Action::Split => "没有可自动分行的长字幕。",
            _ => "字幕无需整理。",
        }
        .into());
    }
    let splits = cues.len().saturating_sub(p.cues.len());
    Ok(Proposal {
        title,
        raw: p.cues,
        cues,
        replace,
        splits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Source;
    use std::{env, fs};

    // Run this Rust test binary as the CLI stand-in. "--" lets the test
    // harness pass the original whisper-cli options through unchanged.
    fn stub() -> Command {
        let mut cmd = Command::new(format!("/proc/{}/exe", std::process::id()));
        cmd.args([
            "--exact",
            thread::current().name().unwrap(),
            "--nocapture",
            "--",
        ])
        .env("DOGSC_TEST_WHISPER", "1");
        cmd
    }

    fn whisper_stub() {
        let args: Vec<_> = env::args().skip_while(|s| s != "--").skip(1).collect();
        assert_eq!(args[0], "-m");
        assert!(Path::new(&args[1]).is_file());
        assert_eq!(
            args[2..],
            ["-l", "auto", "-f", "speech.wav", "-osrt", "-of", "captions"]
        );
        let info = Command::new("ffprobe")
            .args(["-v", "error", "-show_streams", "-of", "json", "speech.wav"])
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&info.stdout).unwrap();
        let stream = &json["streams"][0];
        assert_eq!(stream["sample_rate"], "16000");
        assert_eq!(stream["channels"], 1);
        assert_eq!(stream["codec_name"], "pcm_s16le");
        let len: f64 = stream["duration"].as_str().unwrap().parse().unwrap();
        assert!((len - 1.).abs() < 0.04);
        if env::var_os("DOGSC_TEST_WAIT").is_some() {
            fs::write(Path::new(&args[1]).with_extension("ready"), []).unwrap();
            thread::sleep(Duration::from_secs(10));
        }
        let response = env::var("DOGSC_TEST_RECOGNITION").unwrap_or_default();
        let line = if response == "blank" {
            "[BLANK_AUDIO]"
        } else {
            "离线测试"
        };
        fs::write(
            "captions.srt",
            format!("1\n00:00:00,120 --> 00:00:01,400\n{line}\n"),
        )
        .unwrap();
        if response == "error" {
            // A failed tool can leave a syntactically complete partial SRT.
            std::process::exit(7);
        }
    }

    #[test]
    fn transcribes_edited_audio_and_cancels_without_replacing_cues() {
        if env::var_os("DOGSC_TEST_WHISPER").is_some() {
            return whisper_stub();
        }
        let tmp = tempfile::tempdir().unwrap();
        let model = tmp.path().join("本地 模型.bin");
        fs::write(&model, b"placeholder").unwrap();
        let wav = tmp.path().join("tone.wav");
        assert!(Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=2"])
            .arg(&wav)
            .status()
            .unwrap()
            .success());
        let mut p = Project::new(
            tmp.path().to_owned(),
            Source {
                mic: Some(wav),
                width: 64,
                height: 64,
                fps: 30.,
                duration: 2.,
                ..Default::default()
            },
        );
        p.trim(0, 0.25, 1.75).unwrap();
        p.speed(0, 1.5).unwrap();
        let cancel = AtomicBool::new(false);
        recognize_with(&mut p, &model, "auto", &cancel, stub()).unwrap();
        assert_eq!(p.cues[0].text, "离线测试");
        assert_eq!(p.cues[0].end, 1.);
        p.cues[0].text = "保留字幕".into();
        for response in ["blank", "error"] {
            let mut cli = stub();
            cli.env("DOGSC_TEST_RECOGNITION", response);
            assert!(recognize_with(&mut p, &model, "auto", &cancel, cli).is_err());
            assert_eq!(p.cues[0].text, "保留字幕");
        }
        p.mic_volume = 0.;
        assert!(recognize_with(&mut p, &model, "auto", &cancel, stub()).is_err());
        assert_eq!(p.cues[0].text, "保留字幕");
        p.mic_volume = 1.;
        let mut cli = stub();
        cli.env("DOGSC_TEST_WAIT", "1");
        thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..200 {
                    if model.with_extension("ready").is_file() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(25));
                }
                cancel.store(true, Ordering::Relaxed);
            });
            let error = recognize_with(&mut p, &model, "auto", &cancel, cli).unwrap_err();
            assert_eq!(error, CANCELLED);
        });
        assert!(model.with_extension("ready").is_file());
        assert_eq!(p.cues[0].text, "保留字幕");
    }
}

#[cfg(test)]
#[path = "../../../Tests/DogSCAppTests/SubtitleSpeechTests.rs"]
mod speech_tests;
