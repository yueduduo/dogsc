//! Offline suggestions are restricted to evidence on this project's clock.
//! Complete cues can be reviewed individually. Never infer silence from a gap
//! between captions or splice a partial word based on its character index.
use super::*;
use crate::project::Cue;

#[derive(Clone, Copy)]
pub(super) struct Candidate {
    pub start: f64,
    pub end: f64,
    pub filler: bool,
}

impl Candidate {
    pub fn reason(&self) -> &'static str {
        if self.filler {
            "独立语气词"
        } else {
            "重复录制"
        }
    }
}

fn normalize(text: &str) -> String {
    text.lines()
        .next()
        .unwrap_or_default()
        .trim_matches(|c: char| {
            c.is_whitespace() || c.is_ascii_punctuation() || "，。！？…、".contains(c)
        })
        .to_lowercase()
}

fn adjacent_recording(p: &Project, a: &Cue, b: &Cue) -> bool {
    let (first, _) = p.locate(a.start);
    let (last, _) = p.locate((b.end - 1e-6).max(b.start));
    p.segments.get(first..=last).is_some_and(|segments| {
        segments.windows(2).all(|pair| {
            pair[0].source == pair[1].source
                && (pair[0].start + pair[0].duration - pair[1].start).abs() < 1e-6
        })
    })
}

pub(super) fn candidates(p: &Project) -> Vec<Candidate> {
    let mut cues: Vec<_> = p.cues.iter().collect();
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut result = Vec::new();
    let mut previous_end: f64 = 0.;
    for (i, cue) in cues.iter().enumerate() {
        let overlap = cue.start < previous_end;
        previous_end = previous_end.max(cue.end);
        let next = cues.get(i + 1);
        if overlap || next.is_some_and(|n| n.start < cue.end) {
            continue;
        }
        let text = normalize(&cue.text);
        let filler = matches!(
            text.as_str(),
            "嗯" | "呃" | "额" | "嗯嗯" | "uh" | "um" | "umm" | "erm"
        );
        let repeated = text.chars().count() >= 3
            && next.is_some_and(|n| {
                n.start - cue.end <= 1.5
                    && normalize(&n.text) == text
                    && adjacent_recording(p, cue, n)
            });
        if filler || repeated {
            result.push(Candidate {
                start: cue.start,
                end: cue.end,
                filler,
            });
        }
    }
    result
}

pub(crate) fn retakes(p: &Project) -> Result<String> {
    local_plan(p, 0., "移除重复口误")
}

fn contains(text: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|pattern| text.contains(pattern))
}

fn mentions_speech(text: &str) -> bool {
    !text.starts_with('{')
        && contains(
            text,
            &[
                "智能剪",
                "口播剪",
                "重录",
                "重复",
                "口误",
                "语气词",
                "口头禅",
                "填充词",
            ],
        )
}

/// Conservatively honor exclusions such as "不要自动加运镜" without
/// accidentally extending a negation into the next comma-separated request.
fn excluded(text: &str, terms: &[&str]) -> bool {
    text.split(['，', ',', '。', '；', ';', '、', '\n'])
        .any(|part| {
            terms.iter().any(|term| {
                part.match_indices(term).any(|(i, _)| {
                    let prefix = &part[..i];
                    let start = prefix.char_indices().rev().nth(5).map_or(0, |(k, _)| k);
                    contains(&prefix[start..], &["不", "别", "保留", "禁止", "勿", "无"])
                })
            })
        })
}

fn forbids_cut(text: &str) -> bool {
    contains(
        text,
        &[
            "只标",
            "只做标记",
            "不动主轨",
            "只做运镜",
            "只要运镜",
            "只做缩放",
            "只调运镜",
        ],
    ) || excluded(
        text,
        &[
            "剪",
            "删",
            "移除",
            "去掉",
            "口误",
            "重复",
            "重录",
            "语气词",
            "口头禅",
        ],
    )
}

fn asks_to_mark(text: &str) -> bool {
    let terms = ["标记", "书签", "标在时间线", "标出来", "标出"];
    contains(text, &terms) && !excluded(text, &terms)
}

pub(crate) fn wants_speech(text: &str) -> bool {
    mentions_speech(text) && (!forbids_cut(text) || asks_to_mark(text))
}

fn click_survives(p: &Project, cuts: &[(f64, f64)]) -> bool {
    let mut offset = 0.;
    for segment in &p.segments {
        let events = &p.sources[segment.source].clicks;
        let from = events.partition_point(|(t, _, _)| *t < segment.start);
        for &(t, _, _) in &events[from..] {
            if t >= segment.start + segment.duration {
                break;
            }
            let time = offset + (t - segment.start) / segment.speed;
            if !cuts.iter().any(|&(a, b)| (a..b).contains(&time)) {
                return true;
            }
        }
        offset += segment.length();
    }
    false
}

fn marker_name(text: &str) -> &str {
    text.rsplit(['，', ',', '。', '；', ';'])
        .find_map(|part| {
            let name = part
                .split_once("标记")
                .or_else(|| part.split_once("书签"))?
                .1
                .trim_matches([' ', '“', '”', '「', '」', '：', ':', '"']);
            (!name.is_empty() && !name.starts_with('并')).then_some(name)
        })
        .unwrap_or("复核")
}

pub(crate) fn local_plan(p: &Project, at: f64, text: &str) -> Result<String> {
    let text = text.trim();
    if text.starts_with('{') {
        return Ok(text.into());
    }
    let smart = contains(text, &["智能剪", "口播剪"]);
    let speech = wants_speech(text);
    let zoom = contains(text, &["运镜", "缩放", "自动放大"]);
    let mark = asks_to_mark(text);
    let no_cut = forbids_cut(text);
    let no_zoom = contains(text, &["只剪口误", "只去口误", "只标"])
        || excluded(text, &["运镜", "缩放", "放大"]);
    let trim = contains(text, &["剪掉", "去掉", "删除", "裁掉"])
        && contains(
            text,
            &[
                "播放头之前",
                "光标之前",
                "当前位置之前",
                "此处之前",
                "这里之前",
            ],
        )
        && !no_cut;
    let mark_candidates = mark
        && speech
        && (no_cut
            || contains(
                text,
                &["标出", "口误处", "标记口误", "标记重复", "标在时间线"],
            ));
    let motion = (smart || zoom) && !no_zoom && !mark_candidates;
    let mut edits = vec![];
    let mut cuts = Vec::<(f64, f64)>::new();
    if trim && at > 1e-6 {
        cuts.push((0., at));
    }
    if speech && (!no_cut || mark_candidates) {
        for candidate in candidates(p) {
            if mark_candidates {
                if edits.len() >= 64 {
                    return Err("候选标记多于 64 处，请分段检查。".into());
                }
                edits.push(json!({"name":"marker_add","arguments":{"start":candidate.start,"name":candidate.reason()}}));
            } else if let Some(last) = cuts.last_mut().filter(|r| r.1 > candidate.start) {
                last.1 = last.1.max(candidate.end);
            } else {
                cuts.push((candidate.start, candidate.end));
            }
        }
    }
    if cuts.len() > 256 {
        return Err("待剪区间超过 256 段，请分段处理。".into());
    }
    if !cuts.is_empty() {
        let ranges: Vec<_> = cuts
            .iter()
            .map(|&(start, end)| json!({"start":start,"end":end}))
            .collect();
        edits.push(json!({"name":"timeline_cut","arguments":{"ranges":ranges}}));
    }
    // The remaining operations target the rebuilt output clock. Recomputing
    // after the cut avoids generating camera moves for discarded clicks.
    if motion
        && click_survives(p, &[])
        && (p.zooms.iter().any(|z| z.automatic) || click_survives(p, &cuts))
    {
        edits.push(json!({"name":"zoom_auto","arguments":{}}));
    }
    if mark && !mark_candidates {
        let start = super::operation_log::output_time(at, &cuts);
        edits.push(
            json!({"name":"marker_add","arguments":{"start":start,"name":marker_name(text)}}),
        );
    }
    if edits.is_empty() {
        let hint = if speech && p.cues.is_empty() {
            "缺少口播字幕。请导入 SRT，或选择 whisper.cpp 本地模型分析口播。"
        } else if speech && (!no_cut || mark_candidates) {
            "现有字幕中未找到独立语气词或相邻完整重复句。未删除停顿、半句或画面演示。"
        } else if motion {
            "当前片段没有录制点击，无法据此生成运镜。可在时间线上手动添加缩放。"
        } else if trim {
            "请先把播放头移到要保留的起点。"
        } else {
            "本机可按字幕移除重复口误、根据点击生成运镜、添加标记或剪掉播放头之前的内容。"
        };
        return Err(hint.into());
    }
    Ok(json!({"edits":edits}).to_string())
}
