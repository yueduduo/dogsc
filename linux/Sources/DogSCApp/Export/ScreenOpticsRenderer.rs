//! CPU implementation of the screen-only lens effects. Both paths work on
//! opaque BGRx pixels, after masking/cropping/zoom and before the canvas, PiP
//! and captions. The normal path doesn't allocate buffers or spawn encoders.
use super::Graph;
use crate::{
    project::{Project, Result, Segment},
    scene::{Rect, Scene},
};
use cairo::{Context, Format, ImageSurface};
use std::{
    fs,
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::atomic::Ordering,
};

pub fn paint_optics(
    cr: &Context,
    p: &Project,
    (x, y, w, h): Rect,
    time: f64,
    draw: impl FnOnce(&Context),
) {
    if !p.scene.has_optics() || w <= 0. || h <= 0. {
        draw(cr);
        return;
    }
    // Bound the live raster when the user zooms far past the preview edge.
    let fit = (960. / w.max(h)).min(1.);
    let (pw, ph) = (
        (w * fit).round().max(1.) as i32,
        (h * fit).round().max(1.) as i32,
    );
    let Ok(mut surface) = ImageSurface::create(Format::Rgb24, pw, ph) else {
        draw(cr);
        return;
    };
    let Ok(offscreen) = Context::new(&surface) else {
        draw(cr);
        return;
    };
    offscreen.scale(f64::from(pw) / w, f64::from(ph) / h);
    offscreen.translate(-x, -y);
    draw(&offscreen);
    drop(offscreen);
    if let Ok(mut pixels) = surface.data() {
        process(&p.scene, &mut pixels, pw as usize, ph as usize, time);
    }
    let _ = cr.save();
    cr.translate(x, y);
    cr.scale(w / f64::from(pw), h / f64::from(ph));
    let _ = cr.set_source_surface(&surface, 0., 0.);
    cr.source().set_extend(cairo::Extend::Pad);
    let _ = cr.paint();
    let _ = cr.restore();
}

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Graph<'_> {
    /// Keep the intermediate lossless, scoped to this batch and on the same
    /// integer frame clock. Subsequent composition reuses the normal graph.
    pub(super) fn optical_screen(
        &mut self,
        i: usize,
        segment: &Segment,
        first: u64,
        frames: u64,
        (w, h): (u32, u32),
        screen: Option<Rect>,
    ) -> Result<String> {
        let mut plane = if let Some(rect) = screen {
            let canvas = (0., 0., f64::from(self.width), f64::from(self.height));
            let edge = self.width.max(self.height) as i32;
            let wallpaper = self
                .project
                .scene
                .background_image
                .as_ref()
                .map(|file| {
                    gdk_pixbuf::Pixbuf::from_file_at_scale(
                        self.project.root.join(file),
                        edge,
                        edge,
                        true,
                    )
                    .map_err(|e| format!("读取背景图 · {e}"))
                })
                .transpose()?;
            let plane = super::screen_motion::Plane::new(
                self.project,
                canvas,
                rect,
                1.,
                wallpaper.as_ref(),
            )?;
            let source = ImageSurface::create(Format::Rgb24, w as i32, h as i32)
                .map_err(|e| e.to_string())?;
            Some((plane, source, rect))
        } else {
            None
        };
        let (ow, oh) = if plane.is_some() {
            (self.width, self.height)
        } else {
            (w, h)
        };
        let mut decoder = Graph::new(
            self.project,
            (self.width, self.height),
            self.canvas_size,
            self.fps,
            self.work,
            self.layers,
            self.cancel,
        );
        let chain = decoder.screen_chain(i, segment, first, frames, (w, h))?;
        decoder.entries.push(format!("{chain},format=bgr0[lens]"));
        fs::write(self.work.join("lens.filters"), decoder.entries.join(";\n"))
            .map_err(|e| e.to_string())?;
        let path = self.layers.join(format!("lens-{i}.mkv"));
        let mut read = Running(
            decoder
                .ffmpeg
                .current_dir(self.work)
                .args([
                    "-filter_complex_script",
                    "lens.filters",
                    "-map",
                    "[lens]",
                    "-vsync",
                    "0",
                    "-threads",
                    "1",
                    "-f",
                    "rawvideo",
                    "pipe:1",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?,
        );
        let mut write = Running(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-n",
                    "-f",
                    "rawvideo",
                    "-pixel_format",
                    "bgr0",
                    "-video_size",
                    &format!("{ow}x{oh}"),
                    "-framerate",
                    &self.fps.to_string(),
                    "-i",
                    "pipe:0",
                    "-an",
                    "-threads",
                    "2",
                    "-c:v",
                    "ffv1",
                    "-pix_fmt",
                    "bgr0",
                ])
                .arg(&path)
                .stdin(Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?,
        );
        let mut input = read.0.stdout.take().ok_or("无法读取镜头画面")?;
        let mut output = write.0.stdin.take().ok_or("无法写入镜头画面")?;
        let mut pixels = vec![0; w as usize * h as usize * 4];
        for n in 0..frames {
            if self.cancel.load(Ordering::Relaxed) {
                let _ = read.0.kill();
                return Err("已取消导出。".into());
            }
            input
                .read_exact(&mut pixels)
                .map_err(|e| format!("读取镜头帧 {n} · {e}"))?;
            let time = (first + n) as f64 / f64::from(self.fps);
            if self.project.scene.has_optics() {
                process(
                    &self.project.scene,
                    &mut pixels,
                    w as usize,
                    h as usize,
                    time,
                );
            }
            if let Some((renderer, source, rect)) = &mut plane {
                source
                    .data()
                    .map_err(|e| e.to_string())?
                    .copy_from_slice(&pixels);
                let surface = renderer.render(self.project, time, |cr| {
                    let _ = cr.set_source_surface(&*source, rect.0, rect.1);
                    cr.source().set_extend(cairo::Extend::Pad);
                    let _ = cr.paint();
                })?;
                let mut result = Ok(());
                surface
                    .with_data(|data| result = output.write_all(data))
                    .map_err(|e| e.to_string())?;
                result.map_err(|e| format!("写入 3D 帧 {n} · {e}"))?;
            } else {
                output
                    .write_all(&pixels)
                    .map_err(|e| format!("写入镜头帧 {n} · {e}"))?;
            }
            if let Some(report) = self.optical_progress {
                if n.is_multiple_of(u64::from((self.fps / 10).max(1))) || n + 1 == frames {
                    report((first + n + 1) as f64 / f64::from(self.fps));
                }
            }
        }
        drop(input);
        drop(output);
        for stage in [&mut read, &mut write] {
            if !stage.0.wait().map_err(|e| e.to_string())?.success() {
                return Err("镜头效果处理失败".into());
            }
        }
        self.ffmpeg
            .args(["-threads", "2", "-protocol_whitelist", "file", "-i"])
            .arg(path.strip_prefix(self.work).map_err(|e| e.to_string())?);
        let k = self.input_count;
        self.input_count += 1;
        Ok(format!(
            "[{k}:v:0]settb=1/{},setpts=N,setsar=1,format=yuv420p",
            self.fps
        ))
    }
}

type Pixel = [u8; 4];
type Color = [f32; 3];

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn mix(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| a[i] + t * (b[i] - a[i]))
}
fn rgb(p: Pixel) -> Color {
    [p[2] as f32, p[1] as f32, p[0] as f32]
}
fn noise(x: u32, y: u32, t: u32) -> f32 {
    let n = x.wrapping_mul(21317) ^ y.wrapping_mul(99371) ^ t.wrapping_mul(79423);
    let n = (n ^ (n >> 13)).wrapping_mul(0x27497b6d);
    ((n ^ (n >> 16)) & 65535) as f32 / 65535. - 0.5
}

// Linear-time separable blur. A moving window avoids radius-dependent work
// and never samples outside the already masked source image.
fn blur(pixels: &[Pixel], w: usize, h: usize, r: usize) -> Vec<Pixel> {
    let pass = |src: &[Pixel], dst: &mut [Pixel], len: usize, step: usize, base: usize| {
        let mut sum = [0_u32; 3];
        for (n, out) in (base..).step_by(step).take(len).enumerate() {
            let left = n.saturating_sub(r);
            let right = (n + r).min(len - 1);
            if n == 0 {
                for k in 0..=right {
                    for j in 0..3 {
                        sum[j] += u32::from(src[base + k * step][j]);
                    }
                }
            } else {
                for j in 0..3 {
                    if n > r {
                        sum[j] -= u32::from(src[base + (left - 1) * step][j]);
                    }
                    if n + r < len {
                        sum[j] += u32::from(src[base + right * step][j]);
                    }
                }
            }
            for j in 0..3 {
                dst[out][j] = (sum[j] / (right - left + 1) as u32) as u8;
            }
        }
    };
    let mut tmp = vec![[0; 4]; pixels.len()];
    let mut out = vec![[0; 4]; pixels.len()];
    for y in 0..h {
        pass(pixels, &mut tmp, w, 1, y * w);
    }
    for x in 0..w {
        pass(&tmp, &mut out, h, w, x);
    }
    out
}

fn process(s: &Scene, bytes: &mut [u8], w: usize, h: usize, time: f64) {
    let pixels = bytes.as_chunks_mut::<4>().0;
    let unit = w.min(h) as f32;
    let (sin, cos) = (s.focus_angle as f32).to_radians().sin_cos();
    let depth = if s.diagonal_focus { s.depth as f32 } else { 0. };
    let defocus = (depth > 0.).then(|| {
        blur(
            pixels,
            w,
            h,
            (unit * 0.011 * depth).round().max(1.) as usize,
        )
    });
    let strength = s.texture_strength as f32;
    let texture = if strength > 0. {
        s.texture.as_str()
    } else {
        "none"
    };
    let spatial = matches!(texture, "fisheye" | "prism" | "vhs" | "macro" | "crt");
    let image = if spatial { pixels.to_vec() } else { vec![] };
    let sample = |x: f32, y: f32| {
        let u = x.clamp(0., (w - 1) as f32);
        let v = y.clamp(0., (h - 1) as f32);
        let (ix, iy) = (u as usize, v as usize);
        let row = |j: usize| {
            mix(
                rgb(image[j * w + ix]),
                rgb(image[j * w + (ix + 1).min(w - 1)]),
                u - ix as f32,
            )
        };
        mix(row(iy), row((iy + 1).min(h - 1)), v - iy as f32)
    };
    let t = time as f32;
    let tick = (time * 24.) as u32;
    let amount = strength;
    let draw = |rows: &mut [Pixel], offset: usize| {
        for (row, line) in rows.chunks_mut(w).enumerate() {
            let j = row + offset;
            let y = j as f32;
            let v = (2. * y + 1.) / h as f32 - 1.;
            let dy = (y + 0.5 - h as f32 * 0.5) / unit;
            let tape = if texture == "vhs" {
                let phase = (dy * 0.46 + t * 0.19 + 0.5).rem_euclid(1.) - 0.5;
                let tracking = (-phase * phase * 1600.).exp();
                let drift = (t * 2.7 + dy * 5.).sin() + 0.35 * (t * 4.4 - dy * 13.).sin();
                unit * amount * (0.00065 * drift + 0.0032 * tracking)
            } else {
                0.
            };
            let line_dim = if texture == "crt" {
                let pitch = (unit / 320.).max(2.);
                1. - amount
                    * s.scanline_strength as f32
                    * 0.48
                    * (0.5 + 0.5 * ((y / pitch + t * 0.7) * std::f32::consts::TAU).cos())
            } else {
                1.
            };
            for (i, pixel) in line.iter_mut().enumerate() {
                let base = rgb(*pixel);
                let x = i as f32;
                let dx = (x + 0.5 - w as f32 * 0.5) / unit;
                let u = (2. * x + 1.) / w as f32 - 1.;
                let radial = u * u + v * v;
                let mut color = match texture {
                    "film" => {
                        let l = base[0] * 0.2126 + base[1] * 0.7152 + base[2] * 0.0722;
                        let grain =
                            noise(i as u32, j as u32, tick) * (4.34 + 33.15 * (l / 255.).sqrt());
                        let stock = std::array::from_fn(|k| {
                            (l * 0.16 + base[k] * 0.84) * [1.02, 0.96, 0.84][k]
                                + [0.018, 0.022, 0.029][k] * (255. - l)
                                + grain
                        });
                        mix(base, stock, amount)
                    }
                    "fisheye" => {
                        let bulge = (1. - (dx * dx + dy * dy) / (0.72 * 0.72)).max(0.);
                        let scale = 0.58 * amount * bulge * bulge * unit;
                        sample(x - dx * scale, y - dy * scale)
                    }
                    "crt" => {
                        let k = (radial - 1.) * amount * 0.072 * unit;
                        let cell = sample(x + u * k, y + v * k);
                        std::array::from_fn(|k| {
                            cell[k]
                                * line_dim
                                * (1. - 0.075 * amount * radial)
                                * if i % 3 == k {
                                    1. + 0.15 * amount
                                } else {
                                    1. - 0.075 * amount
                                }
                        })
                    }
                    "vhs" => {
                        let target = x + tape;
                        let carrier = sample(target, y);
                        let lag = amount * unit * 0.0018;
                        let soft = mix(sample(target - lag, y), sample(target + lag, y), 0.4);
                        let chroma = mix(carrier, soft, 0.74 * amount);
                        let luma = |c: Color| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
                        let l = luma(carrier) * (1. - 0.17 * amount)
                            + amount * (5.61 + noise(i as u32, j as u32, (time * 18.) as u32) * 4.);
                        let c = luma(chroma);
                        std::array::from_fn(|k| {
                            (l + (chroma[k] - c) * (1. - 0.24 * amount))
                                * [1. - 0.035 * amount, 1., 1. + 0.028 * amount][k]
                        })
                    }
                    "macro" => {
                        let pitch = (unit / 155.).max(6.);
                        let fx = (x / pitch + 0.5).fract();
                        let fy = (y / pitch + 0.5).fract();
                        let center = sample(x + (0.5 - fx) * pitch, y + (0.5 - fy) * pitch);
                        let cell = mix(base, center, 0.44);
                        let vert = 2. * (fy - 0.5).abs();
                        let emitters = std::array::from_fn(|k| {
                            let sub = 6. * fx - (k * 2 + 1) as f32;
                            let light =
                                1. - smooth(0.57, 1.13, (sub * sub + 0.8 * vert.powi(6)).sqrt());
                            cell[k] * (0.50 + 1.12 * light) * (1. - 0.36 * smooth(0.75, 1., vert))
                        });
                        mix(
                            base,
                            emitters,
                            amount * smooth(0.13, 0.53, (dx * dx + dy * dy).sqrt()),
                        )
                    }
                    "prism" => {
                        let r = radial.sqrt();
                        let edge = amount
                            * smooth(0.55, 1.32, r)
                            * smooth(0.17, 0.44, (dx * dx + dy * dy).sqrt());
                        let shift = unit * edge / r.max(0.01);
                        let side = (0.894427 * u - 0.447214 * v) * 0.35;
                        std::array::from_fn(|k| {
                            let d = shift * [0.0088, 0.012, 0.0152][k];
                            sample(x - (u + side * 0.894427) * d, y - (v - side * 0.447214) * d)[k]
                        })
                    }
                    _ => base,
                };
                if let Some(soft) = &defocus {
                    let dist = (dy * cos - dx * sin).abs();
                    color = mix(
                        color,
                        rgb(soft[j * w + i]),
                        smooth(0.095, 0.36, dist) * depth,
                    );
                }
                if s.vignette_enabled {
                    let factor = 1. - 0.94 * s.vignette_strength as f32 * smooth(0.07, 1.9, radial);
                    color = color.map(|v| v * factor);
                }
                *pixel = [color[2] as u8, color[1] as u8, color[0] as u8, 255];
            }
        }
    };
    if w * h < 100_000 {
        draw(pixels, 0);
    } else {
        let rows = h.div_ceil(4);
        std::thread::scope(|scope| {
            for (n, part) in pixels.chunks_mut(w * rows).enumerate() {
                let draw = &draw;
                scope.spawn(move || draw(part, n * rows));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..100 {
            for x in 0..160 {
                out.extend_from_slice(&[
                    x,
                    (x % 128 + y) % 128,
                    if x % 4 < 2 { 236 } else { 16 },
                    255,
                ]);
            }
        }
        out
    }

    #[test]
    fn textures_are_seekable_and_only_time_based_looks_animate() {
        let base = screen();
        let mut scene = Scene::default();
        assert!(!scene.has_optics());
        for texture in ["crt", "film", "fisheye", "vhs", "macro", "prism"] {
            scene.texture = texture.into();
            assert!(scene.has_optics());
            let render = |at| {
                let mut output = base.clone();
                process(&scene, &mut output, 160, 100, at);
                output
            };
            let frame = render(0.8);
            assert!(frame != base, "{texture}");
            let next = render(0.9);
            assert_eq!(
                frame != next,
                matches!(texture, "crt" | "vhs" | "film"),
                "{texture}"
            );
            assert!(frame == render(0.8));
        }
    }

    #[test]
    fn depth_follows_the_authored_angle_and_vignette_preserves_the_centre() {
        let mut scene = Scene {
            diagonal_focus: true,
            depth: 1.,
            focus_angle: 0.,
            ..Default::default()
        };
        let base = screen();
        let mut pixels = base.clone();
        process(&scene, &mut pixels, 160, 100, 0.);
        let red = |x: usize, y: usize| (y * 160 + x) * 4 + 2;
        assert_eq!(pixels[red(8, 50)], base[red(8, 50)]);
        assert_ne!(pixels[red(8, 8)], base[red(8, 8)]);
        scene.focus_angle = 90.;
        let mut pixels = base.clone();
        process(&scene, &mut pixels, 160, 100, 0.);
        assert_eq!(pixels[red(80, 8)], base[red(80, 8)]);
        scene.diagonal_focus = false;
        scene.vignette_enabled = true;
        scene.vignette_strength = 1.;
        let mut pixels = base.clone();
        process(&scene, &mut pixels, 160, 100, 0.);
        assert_eq!(pixels[red(80, 50)], base[red(80, 50)]);
        assert!(pixels[red(0, 0)] < 32);
    }
}
