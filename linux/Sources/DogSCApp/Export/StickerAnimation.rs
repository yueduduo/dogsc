//! Rasterize only changed poses of animated titles and stickers.
//!
//! FFmpeg 4.2 has no frame-time variable for scale expressions. A sparse
//! transparent image sequence lets us share the editor's exact easing and
//! interpolation, with one still for a hold of any length.
use super::Graph;
use crate::project::{Result, Sticker};
use crate::title;
use cairo::{Context, Format, ImageSurface};
use gdk::prelude::GdkContextExt;
use std::{fs::File, ops::Range, path::Path, sync::atomic::Ordering};

#[derive(Clone, Copy, PartialEq)]
struct Placement {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    opacity: f64,
}

impl Placement {
    fn at(graph: &Graph<'_>, s: &Sticker, n: u64) -> Self {
        let pose = title::pose(s, n as f64 / graph.fps as f64);
        let (w, h) = (f64::from(graph.width), f64::from(graph.height));
        Self {
            x: pose.x * w,
            y: pose.y * h,
            w: pose.width * w,
            h: pose.height * h,
            opacity: pose.opacity,
        }
    }

    fn paint(&self, cr: &Context, source: &ImageSurface) -> Result<()> {
        if self.opacity <= 0. || self.w <= 0. || self.h <= 0. {
            return Ok(());
        }
        cr.translate(self.x, self.y);
        cr.scale(
            self.w / f64::from(source.width()),
            self.h / f64::from(source.height()),
        );
        cr.set_source_surface(source, 0., 0.)
            .map_err(|e| e.to_string())?;
        cr.paint_with_alpha(self.opacity).map_err(|e| e.to_string())
    }
}

fn decode(path: &Path, width: i32, height: i32) -> Result<ImageSurface> {
    let image = gdk_pixbuf::Pixbuf::from_file_at_scale(path, width, height, false)
        .map_err(|e| format!("读取贴图 · {e}"))?;
    let surface = ImageSurface::create(Format::ARgb32, image.width(), image.height())
        .map_err(|e| e.to_string())?;
    let cr = Context::new(&surface).map_err(|e| e.to_string())?;
    cr.set_source_pixbuf(&image, 0., 0.);
    cr.paint().map_err(|e| e.to_string())?;
    Ok(surface)
}

pub(super) fn rasterize(
    graph: &mut Graph<'_>,
    index: usize,
    s: &Sticker,
    path: &Path,
    first: u64,
    frames: Range<u64>,
) -> Result<Option<(i64, i64)>> {
    let mut poses = Vec::new();
    let (mut x, mut y) = (f64::from(graph.width), f64::from(graph.height));
    let (mut right, mut bottom) = (0_f64, 0_f64);
    let (mut iw, mut ih) = (0_f64, 0_f64);
    for n in frames {
        if graph.cancel.load(Ordering::Relaxed) {
            return Err("已取消导出。".into());
        }
        let pose = Placement::at(graph, s, n);
        if poses.last().is_some_and(|&(_, prev)| prev == pose) {
            continue;
        }
        poses.push((n - first, pose));
        if pose.opacity > 0. {
            x = x.min(pose.x);
            y = y.min(pose.y);
            right = right.max(pose.x + pose.w);
            bottom = bottom.max(pose.y + pose.h);
            iw = iw.max(pose.w);
            ih = ih.max(pose.h);
        }
    }
    // Align the patch to the output's chroma grid. Motion outside the canvas
    // is clipped by Cairo, so there is no full-canvas copy per sticker.
    let (x, y) = (
        (x * 0.5).floor().max(0.) * 2.,
        (y * 0.5).floor().max(0.) * 2.,
    );
    let w = (right - x).ceil().min(f64::from(graph.width) - x) as i32;
    let h = (bottom - y).ceil().min(f64::from(graph.height) - y) as i32;
    if w <= 0 || h <= 0 {
        return Ok(None);
    }
    let image = decode(path, iw.ceil().max(1.) as i32, ih.ceil().max(1.) as i32)?;
    let mut pts = String::from("N");
    let mut offset = 0;
    for (i, (frame, pose)) in poses.iter().enumerate() {
        if graph.cancel.load(Ordering::Relaxed) {
            return Err("已取消导出。".into());
        }
        let skip = frame - i as u64 - offset;
        if skip > 0 {
            pts += &format!("+{skip}*gte(N,{i})");
            offset += skip;
        }
        let patch = ImageSurface::create(Format::ARgb32, w, h).map_err(|e| e.to_string())?;
        let cr = Context::new(&patch).map_err(|e| e.to_string())?;
        cr.translate(-x, -y);
        pose.paint(&cr, &image)?;
        let name = graph.layers.join(format!("sprite-{index}-{i}.png"));
        let mut file = File::create(name).map_err(|e| e.to_string())?;
        patch
            .write_to_png(&mut file)
            .map_err(|e| format!("写入动效贴图 · {e}"))?;
    }
    let fps = graph.fps;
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
                .join(format!("sprite-{index}-%d.png")),
        );
    graph.entries.push(format!(
        "[{input}:v:0]settb=1/{fps},setpts='{pts}',setsar=1[sticker{index}]"
    ));
    Ok(Some((x as i64, y as i64)))
}
