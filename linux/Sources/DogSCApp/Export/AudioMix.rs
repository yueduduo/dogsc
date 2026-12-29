//! The primary tracks follow source edits. Imported audio clips instead use
//! absolute output time and are mixed just once, after all batches are joined.
use crate::project::{Project, Result};
use std::process::Command;

pub(super) fn prepare(input: usize, lead: f64, volume: f64, mut speed: f64) -> String {
    let mut chain = format!(
        "[{input}:a:0]atrim=start={lead:.8},aresample=48000,\
         aformat=sample_fmts=fltp:channel_layouts=stereo,asetpts=N/SR/TB,volume={volume:.8},"
    );
    // Focal's atempo starts at 0.5 and drops samples above 2x.
    while speed > 2.0 {
        chain += "atempo=2,";
        speed /= 2.0;
    }
    while speed < 0.5 {
        chain += "atempo=0.5,";
        speed *= 2.0;
    }
    if speed != 1.0 {
        chain += &format!("atempo={speed:.8},");
    }
    chain
}

#[derive(Default)]
struct Lane {
    cursor: u64,
    clips: Vec<String>,
}

impl Lane {
    // Concatenating a silence source avoids adelay's full delay-line buffer
    // for clips starting many minutes into a recording.
    fn pad(&mut self, to: u64, filters: &mut String) {
        if self.cursor < to {
            let gap = to - self.cursor;
            let label = format!("[gap{}]", filters.len());
            *filters += &format!(
                ";\nanullsrc=r=48000:cl=stereo,aformat=sample_fmts=fltp,atrim=end_sample={gap}{label}"
            );
            self.clips.push(label);
            self.cursor = to;
        }
    }
}

pub(super) fn mix(
    project: &Project,
    effects: Option<&std::path::Path>,
    command: &mut Command,
    first_input: usize,
    filters: &mut String,
) -> Result<()> {
    let samples = |seconds: f64| (seconds * 48000.0).round() as u64;
    let total = samples(project.duration());
    let mut lanes: Vec<Lane> = vec![];
    let mut clips: Vec<_> = project
        .audio_clips
        .iter()
        .filter(|a| a.volume > 0.0)
        .collect();
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut input = first_input;
    for clip in clips {
        let start = samples(clip.start);
        let end = samples(clip.end).min(total);
        if end <= start {
            continue;
        }
        let index = lanes
            .iter()
            .position(|l| l.cursor <= start)
            .unwrap_or(lanes.len());
        if index == lanes.len() {
            lanes.push(Lane::default());
        }
        let lane = &mut lanes[index];
        lane.pad(start, filters);
        let path = clip
            .path
            .canonicalize()
            .map_err(|e| format!("音频素材 · {e}"))?;
        if !path.starts_with(&project.root) || !path.is_file() {
            return Err("音频素材必须在工程内".into());
        }
        let source_length = (clip.end - clip.start) * clip.speed;
        command
            .args([
                "-threads",
                "1",
                "-protocol_whitelist",
                "file",
                "-ss",
                &format!("{:.8}", clip.source_start),
                "-t",
                &format!("{source_length:.8}"),
                "-i",
            ])
            .arg(path);
        let n = end - start;
        let mut chain = prepare(input, 0.0, clip.volume, clip.speed);
        chain += &format!("apad=whole_len={n},atrim=end_sample={n},asetpts=N/SR/TB");
        let fade_in = samples(clip.fade_in);
        let fade_out = samples(clip.fade_out);
        if fade_in > 0 {
            chain += &format!(",afade=t=in:ss=0:ns={fade_in}");
        }
        if fade_out > 0 {
            let offset = n.saturating_sub(fade_out);
            chain += &format!(",afade=t=out:ss={offset}:ns={fade_out}");
        }
        let label = format!("[clip{input}]");
        *filters += &format!(";\n{chain}{label}");
        lane.clips.push(label);
        lane.cursor = end;
        input += 1;
    }
    let mut labels = String::from("[audio]");
    for (i, lane) in lanes.iter_mut().enumerate() {
        lane.pad(total, filters);
        let label = format!("[lane{i}]");
        *filters += &format!(
            ";\n{}concat=n={}:v=0:a=1,asetpts=N/SR/TB{label}",
            lane.clips.concat(),
            lane.clips.len()
        );
        labels += &label;
    }
    if let Some(path) = effects {
        // This input is our private, timeline-length WAV. User audio paths
        // above must always be resolved inside the project package.
        command
            .args(["-threads", "1", "-protocol_whitelist", "file", "-i"])
            .arg(path);
        let chain = prepare(input, 0., 1., 1.);
        *filters+=&format!(";\n{chain}apad=whole_len={total},atrim=end_sample={total},asetpts=N/SR/TB[interactions]");
        labels += "[interactions]";
    }
    let n = lanes.len() + 1 + usize::from(effects.is_some());
    *filters += &format!(";\n{labels}amix=inputs={n}:dropout_transition=0,volume={n}[mixed]");
    Ok(())
}
