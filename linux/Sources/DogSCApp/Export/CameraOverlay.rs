//! Static masks and rounded camera borders, shared across timeline cuts.
use super::{even, Graph};
use crate::project::{probe, Result, Segment};
use crate::scene;
use cairo::{Context, Format, ImageSurface};
use std::{fs::File, path::Path};

impl Graph<'_> {
    fn camera_layer(
        &mut self,
        name: String,
        size: (u32, u32),
        draw: impl FnOnce(&Context),
    ) -> Result<usize> {
        if let Some(&layer) = self.camera_layers.get(&name) {
            return Ok(layer);
        }
        let path = self.work.join(&name);
        if !path.exists() {
            let surface = ImageSurface::create(Format::ARgb32, size.0 as i32, size.1 as i32)
                .map_err(|e| e.to_string())?;
            let cr = Context::new(&surface).map_err(|e| e.to_string())?;
            draw(&cr);
            cr.status().map_err(|e| e.to_string())?;
            let mut file = File::create(&path).map_err(|e| e.to_string())?;
            surface
                .write_to_png(&mut file)
                .map_err(|e| format!("写入摄像头蒙版 · {e}"))?;
        }
        let index = self.still(Path::new(&name));
        self.camera_layers.insert(name, index);
        Ok(index)
    }

    pub(super) fn camera(
        &mut self,
        i: usize,
        segment: &Segment,
        path: &Path,
        frames: u64,
        mut chain: String,
    ) -> Result<String> {
        let (iw, ih) = match self.cameras.get(path) {
            Some(size) => *size,
            None => {
                let info = probe(path)?;
                self.cameras
                    .insert(path.to_owned(), (info.width, info.height));
                (info.width, info.height)
            }
        };
        let s = &self.project.scene;
        let canvas = (0., 0., f64::from(self.width), f64::from(self.height));
        let rect = scene::camera_rect(self.project, canvas, f64::from(iw), f64::from(ih));
        let (w, h) = (even(rect.2).min(self.width), even(rect.3).min(self.height));
        let x = ((rect.0 * 0.5).round() as u32 * 2).min(self.width - w);
        let y = ((rect.1 * 0.5).round() as u32 * 2).min(self.height - h);
        let rect = (f64::from(x), f64::from(y), f64::from(w), f64::from(h));
        let crop = scene::camera_crop(s, rect, f64::from(iw), f64::from(ih));
        let (cw, ch) = (even(crop.2).min(iw), even(crop.3).min(ih));
        let cx = (crop.0.round() as u32).min(iw - cw);
        let cy = (crop.1.round() as u32).min(ih - ch);
        let (camera, _) = self.input(segment, path)?;
        let flip = if s.camera_mirrored { ",hflip" } else { "" };
        let fps = self.fps;
        let mut video=format!("[{camera}:v:0]setpts=(PTS-STARTPTS)/{:.8},fps={fps}:eof_action=pass,\
                crop=w={cw}:h={ch}:x={cx}:y={cy}:exact=1{flip},scale={w}:{h}:flags=lanczos,setsar=1,format=yuv420p",segment.speed);

        if !s.camera_fullscreen && (s.camera_border > 0. || s.camera_shadow > 0.) {
            let name = format!("camera-frame-{x}-{y}-{w}-{h}.png");
            let layer = self.camera_layer(name, (self.width, self.height), |cr| {
                scene::camera_backdrop(cr, s, canvas, rect);
            })?;
            self.entries.push(format!("{chain}[under{i}]"));
            chain = format!("[under{i}][{layer}:v:0]overlay=x=0:y=0:repeatlast=1");
        }
        if scene::camera_radius(s, rect) > 0. {
            let layer = self.camera_layer(format!("camera-mask-{w}-{h}.png"), (w, h), |cr| {
                cr.set_source_rgb(0., 0., 0.);
                let _ = cr.paint();
                scene::clip_camera(cr, s, (0., 0., rect.2, rect.3));
                cr.set_source_rgb(1., 1., 1.);
                let _ = cr.paint();
            })?;
            // Focal's alphamerge consumes one grayscale frame per input
            // frame. Bound the repeated mask to the current clip duration.
            self.entries.push(format!(
                "[{layer}:v:0]format=gray,loop=loop=-1:size=1:start=0,trim=end_frame={frames},\
                 settb=1/{fps},setpts=N[alpha{i}]"
            ));
            self.entries.push(format!("{video}[fill{i}]"));
            video = format!("[fill{i}][alpha{i}]alphamerge");
        }
        self.entries.push(format!("{chain}[main{i}]"));
        self.entries.push(format!("{video}[cam{i}]"));
        Ok(format!(
            "[main{i}][cam{i}]overlay=x={x}:y={y}:eof_action=pass"
        ))
    }
}
