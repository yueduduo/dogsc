//! Revision-local operation log. Both original positions and positions after
//! ripple edits are recorded so the same step can locate either side.
use super::*;
use crate::project::Zoom;

#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub detail: String,
    pub before: f64,
    pub after: f64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OperationLog {
    pub steps: Vec<Step>,
    pub rows: Vec<(&'static str, String)>,
    pub origin: f64,
}

impl OperationLog {
    pub fn first_output(&self) -> Option<f64> {
        self.steps.iter().map(|s| s.after).min_by(f64::total_cmp)
    }

    pub fn text(&self, before: f64, after: f64) -> String {
        let mut lines = vec![format!(
            "成片 {before:.3} → {after:.3} 秒 · {} 项操作",
            self.steps.len()
        )];
        lines.extend(self.steps.iter().map(|s| s.detail.clone()));
        lines.join("\n")
    }
}

/// Map a time through cuts expressed on the original output clock.
pub(super) fn output_time(t: f64, cuts: &[(f64, f64)]) -> f64 {
    let removed = cuts
        .iter()
        .map(|&(a, b)| (t.min(b) - a).max(0.))
        .sum::<f64>();
    (t - removed).max(0.)
}

fn input_time(t: f64, cuts: &[(f64, f64)]) -> f64 {
    let mut point = t;
    for &(a, b) in cuts {
        if point + 1e-8 < a {
            break;
        }
        point += b - a;
    }
    point
}

#[derive(Default)]
struct Review {
    log: OperationLog,
    cuts: Vec<(f64, f64)>,
    zoom_added: usize,
    zoom_removed: usize,
    zoom_changed: usize,
}

impl Review {
    fn step(&mut self, time: f64, detail: String) {
        self.log.steps.push(Step {
            before: input_time(time, &self.cuts),
            after: time,
            detail,
        });
    }

    fn record_cuts(&mut self, project: &Project, ranges: &[super::super::Range]) {
        // Ranges are validated atomically by apply_edit. Sort the log as well
        // as the underlying operation to preserve source-order navigation.
        self.cuts = ranges.iter().map(|r| (r.start, r.end)).collect();
        self.cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        for step in &mut self.log.steps {
            step.after = output_time(step.before, &self.cuts);
        }
        let speech = speech::candidates(project);
        let mut fillers = 0;
        let mut retakes = 0;
        for &(a, b) in &self.cuts {
            let reason = speech
                .iter()
                .find(|c| (c.start - a).abs() < 1e-6 && (c.end - b).abs() < 1e-6)
                .map(|c| {
                    if c.filler {
                        fillers += 1;
                    } else {
                        retakes += 1;
                    }
                    format!(" · {}", c.reason())
                })
                .unwrap_or_default();
            let excerpt = project
                .cues
                .iter()
                .find(|c| (c.start - a).abs() < 1e-6 && (c.end - b).abs() < 1e-6)
                .and_then(|c| c.text.lines().next())
                .map(|s| format!(" · {}", s.chars().take(32).collect::<String>()))
                .unwrap_or_default();
            self.log.steps.push(Step {
                before: a,
                after: output_time(a, &self.cuts),
                detail: format!("剪掉 {a:.2}–{b:.2} 秒{reason}{excerpt}"),
            });
        }
        let mut parts = Vec::new();
        if fillers > 0 {
            parts.push(format!("语气词 {fillers} 处"));
        }
        if retakes > 0 {
            parts.push(format!("重录 {retakes} 处"));
        }
        if !parts.is_empty() {
            self.log.rows.push(("口播", parts.join(" · ")));
        }
    }

    fn automatic(&mut self, before: &[Zoom], after: &[Zoom]) {
        // Compare the two already-retimed zoom tracks, not their lengths.
        // Hand-placed zooms are preserved by the camera planner.
        let mut old = before.iter().filter(|z| z.automatic).peekable();
        let mut new = after.iter().filter(|z| z.automatic).peekable();
        while old.peek().is_some() || new.peek().is_some() {
            match (old.peek().copied(), new.peek().copied()) {
                (Some(a), Some(b)) if a == b => {
                    old.next();
                    new.next();
                }
                (Some(a), Some(b)) if a.start < b.end && b.start < a.end => {
                    self.zoom_changed += 1;
                    self.step(b.start, zoom_text("调整自动运镜", b));
                    old.next();
                    new.next();
                }
                (Some(a), b) if b.is_none_or(|b| a.end <= b.start) => {
                    self.zoom_removed += 1;
                    self.step(a.start, zoom_text("移除自动运镜", a));
                    old.next();
                }
                (_, Some(b)) => {
                    self.zoom_added += 1;
                    self.step(b.start, zoom_text("新增自动运镜", b));
                    new.next();
                }
                _ => break,
            }
        }
    }

    fn changed<T: PartialEq>(&mut self, name: &'static str, old: &[T], new: &[T], unit: &str) {
        if old == new {
            return;
        }
        let text = if old.len() == new.len() {
            let changed = old.iter().zip(new).filter(|(a, b)| a != b).count();
            format!("调整 {changed} {unit}")
        } else {
            format!("{} → {} {unit}", old.len(), new.len())
        };
        self.log.rows.push((name, text));
    }

    fn summary(&mut self, a: &Project, b: &Project) {
        if !self.cuts.is_empty() {
            self.log.rows.push((
                "主轨道",
                format!(
                    "删除 {} 段，缩短 {:.2} 秒",
                    self.cuts.len(),
                    a.duration() - b.duration()
                ),
            ));
        }
        // Only count direct camera operations separately when the final
        // number of clips agrees with them. Ripple may have removed or
        // divided pre-existing clips, including manually placed zooms.
        if a.zooms != b.zooms
            && self.zoom_added + self.zoom_changed + self.zoom_removed > 0
            && a.zooms.len() + self.zoom_added == b.zooms.len() + self.zoom_removed
        {
            for (name, count) in [
                ("新增运镜", self.zoom_added),
                ("调整运镜", self.zoom_changed),
                ("移除运镜", self.zoom_removed),
            ] {
                if count > 0 {
                    self.log.rows.push((name, format!("{count} 段")));
                }
            }
        } else {
            self.changed("缩放", &a.zooms, &b.zooms, "段");
        }
        if let Some(new) = b
            .markers
            .strip_prefix(a.markers.as_slice())
            .filter(|m| !m.is_empty())
        {
            self.log
                .rows
                .push(("新增标记", format!("{} 处", new.len())));
        } else {
            self.changed("标记", &a.markers, &b.markers, "处");
        }
        self.changed("字幕", &a.cues, &b.cues, "条");
        self.changed("高亮", &a.masks, &b.masks, "处");
        self.changed("动效贴纸", &a.stickers, &b.stickers, "段");
        self.changed("音频", &a.audio_clips, &b.audio_clips, "段");
        self.changed("视频叠加", &a.video_clips, &b.video_clips, "段");
        self.changed("3D 运镜", &a.screen_motions, &b.screen_motions, "段");
    }
}

fn zoom_text(action: &str, z: &Zoom) -> String {
    format!(
        "{action} {:.2}–{:.2} 秒 · {:.1}× · 焦点 {:.0}%, {:.0}%",
        z.start,
        z.end,
        z.scale,
        z.x * 100.,
        z.y * 100.
    )
}

pub(super) fn evaluate(source: &Project, at: f64, edits: Vec<Tool>) -> Result<Preview> {
    let before = source.duration();
    let mut draft = source.clone();
    let mut review = Review::default();
    review.log.origin = at;
    for (i, edit) in edits.into_iter().enumerate() {
        let mut previous_zooms = None;
        let mut previous_cues = None;
        match &edit {
            Tool::TimelineCut { ranges } => {
                if !review.cuts.is_empty() {
                    return Err("请将剪切区间合并到同一个 timeline_cut 操作".into());
                }
                if ranges.len() > 256 {
                    return Err("一次最多剪切 256 段".into());
                }
                review.record_cuts(&draft, ranges);
            }
            Tool::MarkerAdd { start, end, name } => {
                let label = name
                    .as_deref()
                    .and_then(|n| n.lines().next())
                    .filter(|s| !s.is_empty())
                    .map(|s| format!(" · {}", s.chars().take(32).collect::<String>()))
                    .unwrap_or_default();
                let text = match end {
                    Some(end) => format!("在 {start:.2}–{end:.2} 秒添加范围标记{label}"),
                    None => format!("在 {start:.2} 秒添加标记{label}"),
                };
                review.step(*start, text);
            }
            Tool::ZoomAuto {} => previous_zooms = Some(draft.zooms.clone()),
            Tool::ZoomAdd {
                start, end, scale, ..
            } => {
                review.zoom_added += 1;
                review.step(
                    *start,
                    format!(
                        "手动缩放 {start:.2}–{end:.2} 秒 · {}×",
                        scale.unwrap_or(1.6)
                    ),
                );
            }
            Tool::HighlightAdd {
                start, end, style, ..
            } => {
                let label = if style.as_deref() == Some("spotlight") {
                    "聚光"
                } else {
                    "柔化"
                };
                review.step(*start, format!("{label} {start:.2}–{end:.2} 秒"));
            }
            Tool::SubtitlesSet { .. } => previous_cues = Some(draft.cues.clone()),
            _ => return Err("计划只允许编辑操作".into()),
        }
        apply_edit(&mut draft, edit).map_err(|e| format!("第 {} 项 · {e}", i + 1))?;
        if let Some(old) = previous_zooms {
            review.automatic(&old, &draft.zooms);
        }
        if let Some(old) = previous_cues.filter(|c| *c != draft.cues) {
            let first = old
                .iter()
                .zip(&draft.cues)
                .take_while(|(a, b)| a == b)
                .count();
            let time = draft
                .cues
                .get(first)
                .or_else(|| old.get(first))
                .map_or(0., |c| c.start);
            review.step(
                time,
                format!("全部替换字幕 · {} → {} 条", old.len(), draft.cues.len()),
            );
        }
    }
    review.summary(source, &draft);
    if review.log.rows.is_empty() || review.log.steps.is_empty() {
        return Err("没有可应用的变化。自动运镜可能已生成，或与手动缩放重叠。".into());
    }
    let after = draft.duration();
    Ok(Preview {
        position: output_time(at, &review.cuts).clamp(0., after),
        changes: review.log.text(before, after),
        log: review.log,
        project: draft,
    })
}
