//! Sparse PNGs carry two equal-size patches: the animated keycap and its
//! optional glass mask. Only the masked corner of the movie is blurred.
//! The absolute output frame number keeps animations continuous over cuts.
use super::*;
use crate::export::{Batch, Graph};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::atomic::Ordering,
};

// Keep only caption changes that intersect a hint. Measuring once per
// caption avoids doing font layout for every pose in a long typing run.
fn captions(
    graph: &Graph<'_>,
    canvas: Rect,
    first: u64,
    last: u64,
) -> Result<Vec<(u64, Option<Rect>)>> {
    let frame = |t: f64| (t * f64::from(graph.fps) - 1e-8).ceil() as u64;
    let mut cues: Vec<_> = graph
        .project
        .cues
        .iter()
        .filter(|c| frame(c.start) < last && frame(c.end) > first)
        .collect();
    if cues.is_empty() {
        return Ok(Vec::new());
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut stops: Vec<_> = cues
        .iter()
        .flat_map(|c| [first.max(frame(c.start)), last.min(frame(c.end))])
        .collect();
    stops.sort_unstable();
    stops.dedup();
    let (_, cr) = surface(1, 1)?;
    let mut result = Vec::new();
    let mut active = Vec::new();
    let mut next = 0;
    for n in stops {
        while next < cues.len() && frame(cues[next].start) <= n {
            active.push(cues[next]);
            next += 1;
        }
        active.retain(|c| frame(c.end) > n);
        let text = active
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        result.push((
            n,
            subtitle::bounds(&cr, &graph.project.subtitle, &text, canvas),
        ));
    }
    Ok(result)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Stamp {
    activity: Activity,
    pose: u8,
    opacity: u64,
    top: u64,
}

struct Sequence<'a, 'b> {
    graph: &'a Graph<'b>,
    first: u64,
    offsets: Vec<(usize, u64)>,
    index: usize,
    previous: Option<Stamp>,
    files: HashMap<Option<Stamp>, PathBuf>,
    patch: (i32, i32, i32, i32),
    glass: bool,
}
impl Sequence<'_, '_> {
    fn write(&mut self, n: u64, placement: Option<(&Placement, Frame)>, force: bool) -> Result<()> {
        let stamp = placement.map(|(p, f)| Stamp {
            activity: f.activity,
            pose: pose(f),
            opacity: p.opacity.to_bits(),
            top: p.rect.1.to_bits(),
        });
        if !force && self.index > 0 && self.previous == stamp {
            return Ok(());
        }
        if self.graph.cancel.load(Ordering::Relaxed) {
            return Err("已取消导出。".into());
        }
        let path = self.graph.layers.join(format!("keycap-{}.png", self.index));
        let offset = n - self.first - self.index as u64;
        if self.offsets.last().is_none_or(|&(_, prev)| prev != offset) {
            self.offsets.push((self.index, offset));
        }
        self.previous = stamp;
        self.index += 1;
        // Repeating a 30-pose loop requires neither another rasterization
        // nor another compressed copy. Some removable volumes lack links.
        if let Some(src) = self.files.get(&stamp) {
            if fs::hard_link(src, &path).is_ok() {
                return Ok(());
            }
        }
        let (x, y, w, h) = self.patch;
        let (image, cr) = surface(w, if self.glass { 2 * h } else { h })?;
        if let Some((pos, _)) = placement {
            cr.save().map_err(|e| e.to_string())?;
            cr.rectangle(0., 0., f64::from(w), f64::from(h));
            cr.clip();
            cr.translate(-f64::from(x), -f64::from(y));
            pos.paint(&cr)?;
            cr.restore().map_err(|e| e.to_string())?;
            if self.glass {
                cr.rectangle(0., f64::from(h), f64::from(w), f64::from(h));
                cr.clip();
                cr.translate(-f64::from(x), f64::from(h - y));
                rounded(&cr, pos.rect, pos.rect.3 * 0.5);
                cr.set_source_rgba(1., 1., 1., pos.glass);
                cr.fill().map_err(|e| e.to_string())?;
            }
        }
        let mut file = fs::File::create(&path).map_err(|e| e.to_string())?;
        image
            .write_to_png(&mut file)
            .map_err(|e| format!("生成按键提示图层 · {e}"))?;
        if self.files.len() < 512 {
            self.files.insert(stamp, path);
        }
        Ok(())
    }
}

pub(in crate::export) fn render(
    graph: &mut Graph<'_>,
    batch: &Batch<'_>,
    chain: &mut String,
) -> Result<()> {
    let p = graph.project;
    if !p.show_keyboard || p.keyboard_style.opacity <= 0. {
        return Ok(());
    }
    let fps = graph.fps;
    let rate = f64::from(fps);
    let first = (batch.start * rate).round() as u64;
    let last = (batch.end * rate).round() as u64;
    let frame = |time: f64| (time * rate - 1e-8).ceil() as u64;
    let windows: Vec<_> = p
        .keyboard_windows()
        .into_iter()
        .filter(|c| frame(c.start) < last && frame(c.end) > first)
        .collect();
    let Some(initial) = windows.first() else {
        return Ok(());
    };
    let style = p.keyboard_style.normalized();
    let canvas = (0., 0., f64::from(graph.width), f64::from(graph.height));
    let captions = captions(graph, canvas, first, last)?;
    let h = height(initial.frame(initial.start, style), canvas);
    let mut max_width = 0_f64;
    let mut measured = HashSet::new();
    for c in &windows {
        if measured.insert(c.activity) {
            max_width = max_width.max(plate(c.frame(c.start, style), canvas)?.width);
        }
    }
    let mut bottom = 0.05 * canvas.3;
    for (_, rect) in &captions {
        if let Some((_, y, _, ch)) = rect {
            if y - 0.3 * h < 0.05 * canvas.3 + h {
                bottom = bottom.max(y + ch + 0.3 * h);
            }
        }
    }
    let floor_even = |v: f64| ((v.max(0.) / 2.).floor() as i32) * 2;
    let x = floor_even(0.96 * canvas.2 - max_width - 0.54 * h - 2.);
    let y = floor_even(0.05 * canvas.3 - 0.54 * h - 2.);
    let w = graph.width as i32 - x;
    let patch_h = floor_even((bottom + 1.6 * h + 4.).min(canvas.3)) - y;
    let glass = style.background_opacity > 0. && style.background_opacity < 1.;
    let mut seq = Sequence {
        graph,
        first,
        offsets: vec![],
        index: 0,
        previous: None,
        files: HashMap::new(),
        patch: (x, y, w, patch_h),
        glass,
    };
    let mut tail = first;
    for c in &windows {
        let start = frame(c.start).max(first);
        let end = frame(c.end).min(last);
        if start >= end {
            continue;
        }
        if tail < start {
            seq.write(tail, None, false)?;
        }
        for n in start..end {
            if graph.cancel.load(Ordering::Relaxed) {
                return Err("已取消导出。".into());
            }
            let at = n as f64 / rate;
            let f = c.frame(at, style);
            if f.visibility <= 0. {
                seq.write(n, None, false)?;
                continue;
            }
            let cursor = captions.partition_point(|(start, _)| *start <= n);
            let caption = cursor.checked_sub(1).and_then(|i| captions[i].1);
            let placement = Placement::new(f, canvas, caption)?;
            seq.write(n, Some((&placement, f)), false)?;
        }
        tail = end;
    }
    if seq.index == 0 {
        return Ok(());
    }
    if tail < last {
        seq.write(tail, None, false)?;
    }
    // A sentinel gives fps a precise end timestamp even on a long static hold.
    if glass {
        seq.write(last, None, true)?;
    }
    let offsets = subtitle::lookup(&seq.offsets);
    drop(seq);
    let input = graph.input_count;
    graph.input_count += 1;
    graph
        .ffmpeg
        .args([
            "-threads",
            "1",
            "-protocol_whitelist",
            "file",
            "-f",
            "image2",
            "-framerate",
            &fps.to_string(),
            "-start_number",
            "0",
            "-i",
        ])
        .arg(
            graph
                .layers
                .strip_prefix(graph.work)
                .map_err(|e| e.to_string())?
                .join("keycap-%d.png"),
        );
    let pts = format!("[{input}:v:0]settb=1/{fps},setpts='N+{offsets}',setsar=1");
    if glass {
        let sigma = 0.18 * h;
        let count = last - first;
        graph.entries.push(format!(
            "{pts},fps={fps},trim=end_frame={count},format=rgba,split=2[kforeground][kmask]"
        ));
        graph
            .entries
            .push(format!("[kforeground]crop={w}:{patch_h}:0:0[kcard]"));
        graph.entries.push(format!(
            "[kmask]crop={w}:{patch_h}:0:{patch_h},alphaextract[kalpha]"
        ));
        graph
            .entries
            .push(format!("{chain},split=2[kbase][kbackground]"));
        graph.entries.push(format!(
            "[kbackground]crop={w}:{patch_h}:{x}:{y},gblur=sigma={sigma:.5}:steps=3[kblur]"
        ));
        graph
            .entries
            .push("[kblur][kalpha]alphamerge[kglass]".into());
        graph.entries.push(format!(
            "[kbase][kglass]overlay=x={x}:y={y}:eof_action=pass[kunder]"
        ));
    } else {
        graph.entries.push(format!("{pts}[kcard]"));
        graph.entries.push(format!("{chain}[kunder]"));
    }
    *chain = format!(
        "[kunder][kcard]overlay=x={x}:y={y}:repeatlast=1,trim=end_frame={}",
        last - first
    );
    Ok(())
}
