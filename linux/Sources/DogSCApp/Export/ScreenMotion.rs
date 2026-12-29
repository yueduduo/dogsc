//! Timed 3D poses of a single screen plane. Picking uses the same projective
//! transform as composition, so a mask stays attached to its source pixels.
use crate::{
    project::{Project, Result},
    scene::{self, Rect},
};
use cairo::{Context, Format, ImageSurface};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScreenMotion {
    pub start: f64,
    pub end: f64,
    pub lead_in: f64,
    pub return_duration: f64,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotation_x: f64,
    pub rotation_y: f64,
    pub rotation_z: f64,
    pub perspective: f64,
    pub slow_push: bool,
}

impl Default for ScreenMotion {
    fn default() -> Self {
        Self {
            start: 0.,
            end: 1.,
            lead_in: 0.4,
            return_duration: 0.4,
            x: 0.5,
            y: 0.5,
            scale: 1.,
            rotation_x: 0.,
            rotation_y: 0.,
            rotation_z: 0.,
            perspective: 0.65,
            slow_push: false,
        }
    }
}

pub fn validate_motions(shots: &[ScreenMotion], duration: f64) -> Result<()> {
    let mut ordered: Vec<_> = shots.iter().collect();
    ordered.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut end = 0.;
    for shot in ordered {
        if !(shot.start >= 0.
            && shot.start + 1e-6 >= end
            && shot.start < shot.end
            && shot.end <= duration + 1e-6
            && shot.lead_in.is_finite()
            && shot.lead_in >= 0.
            && shot.return_duration.is_finite()
            && shot.return_duration >= 0.
            && (0.0..=1.).contains(&shot.x)
            && (0.0..=1.).contains(&shot.y)
            && (0.1..=4.).contains(&shot.scale)
            && shot.rotation_x.abs() <= 75.
            && shot.rotation_y.abs() <= 75.
            && shot.rotation_z.abs() <= 180.
            && (0.0..=1.).contains(&shot.perspective))
        {
            return Err("请检查屏幕 3D 运镜的时段、位置、角度或缩放。运镜片段不能重叠。".into());
        }
        end = shot.end;
    }
    Ok(())
}

fn ease(v: f64) -> f64 {
    let t = v.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn sample(p: &Project, at: f64) -> Option<ScreenMotion> {
    let shots = &p.screen_motions;
    let target = shots
        .iter()
        .filter(|m| m.start <= at)
        .max_by(|a, b| a.start.total_cmp(&b.start))?;
    if at >= target.end + target.return_duration {
        return None;
    }
    let base = ScreenMotion {
        x: p.scene.content_x,
        y: p.scene.content_y,
        scale: p.scene.content_scale,
        ..Default::default()
    };
    let (from, to, t) = if at >= target.end {
        (
            target,
            &base,
            ease((at - target.end) / target.return_duration),
        )
    } else {
        let d = target.end - target.start;
        let enter = if target.slow_push {
            d
        } else {
            target.lead_in.min(d)
        };
        let prev = shots
            .iter()
            .find(|m| (m.end - target.start).abs() < 1e-6)
            .unwrap_or(&base);
        (
            prev,
            target,
            if enter > 0. {
                ease((at - target.start) / enter)
            } else {
                1.
            },
        )
    };
    let mix = |a: f64, b: f64| a + (b - a) * t;
    let angle = |a: f64, b: f64| a + ((b - a + 180.).rem_euclid(360.) - 180.) * t;
    Some(ScreenMotion {
        x: mix(from.x, to.x),
        y: mix(from.y, to.y),
        scale: mix(from.scale, to.scale),
        rotation_x: mix(from.rotation_x, to.rotation_x),
        rotation_y: mix(from.rotation_y, to.rotation_y),
        rotation_z: angle(from.rotation_z, to.rotation_z),
        perspective: mix(from.perspective, to.perspective),
        ..Default::default()
    })
}

#[derive(Clone, Copy)]
struct Projection {
    ox: f64,
    oy: f64,
    tx: f64,
    ty: f64,
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Projection {
    fn new(p: &Project, at: f64, canvas: Rect, rect: Rect) -> Option<Self> {
        let pose = sample(p, at)?;
        let (sx, cx) = pose.rotation_x.to_radians().sin_cos();
        let (sy, cy) = pose.rotation_y.to_radians().sin_cos();
        let (sz, cz) = pose.rotation_z.to_radians().sin_cos();
        let scale = pose.scale / p.scene.content_scale;
        let depth = pose.perspective / rect.2.max(rect.3).max(1.);
        let (ox, oy) = (rect.0 + rect.2 * 0.5, rect.1 + rect.3 * 0.5);
        Some(Self {
            ox,
            oy,
            tx: ox + (pose.x - p.scene.content_x) * canvas.2,
            ty: oy + (pose.y - p.scene.content_y) * canvas.3,
            a: scale * cy * cz,
            b: scale * (sx * sy * cz - cx * sz),
            c: sy * depth,
            d: -sx * cy * depth,
            e: scale * cy * sz,
            f: scale * (sx * sy * sz + cx * cz),
        })
    }
    fn apply(self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = (x - self.ox, y - self.oy);
        let z = (1. + u * self.c + v * self.d).max(1e-8);
        (
            self.tx + (self.a * u + self.b * v) / z,
            self.ty + (self.e * u + self.f * v) / z,
        )
    }
    fn inverse(self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = (x - self.tx, y - self.ty);
        let det = self.a * self.f - self.b * self.e
            + u * (self.d * self.e - self.c * self.f)
            + v * (self.b * self.c - self.a * self.d);
        if det <= 1e-9 {
            return (-1e9, -1e9);
        }
        (
            self.ox + (u * self.f - v * self.b) / det,
            self.oy + (v * self.a - u * self.e) / det,
        )
    }
}

pub fn project(p: &Project, at: f64, canvas: Rect, screen: Rect, x: f64, y: f64) -> (f64, f64) {
    Projection::new(p, at, canvas, screen).map_or((x, y), |m| m.apply(x, y))
}

pub fn unproject(p: &Project, at: f64, canvas: Rect, screen: Rect, x: f64, y: f64) -> (f64, f64) {
    Projection::new(p, at, canvas, screen).map_or((x, y), |m| m.inverse(x, y))
}

pub fn paint_screen(
    cr: &Context,
    p: &Project,
    canvas: Rect,
    screen: Rect,
    image: Option<&gdk_pixbuf::Pixbuf>,
    at: f64,
    draw: impl FnOnce(&Context),
) {
    if sample(p, at).is_some() && canvas.2.min(canvas.3) > 0. {
        let scale = (960. / canvas.2.max(canvas.3)).min(1.);
        if let Ok(mut plane) = Plane::new(p, canvas, screen, scale, image) {
            if let Ok(rendered) = plane.render(p, at, |context| {
                scene::paint_optics(context, p, screen, at, draw)
            }) {
                let _ = cr.save();
                cr.translate(canvas.0, canvas.1);
                cr.scale(1. / scale, 1. / scale);
                let _ = cr.set_source_surface(rendered, 0., 0.);
                cr.source().set_extend(cairo::Extend::Pad);
                let _ = cr.paint();
                let _ = cr.restore();
            }
            return;
        }
    }
    scene::paint_background(cr, p, canvas, screen, image);
    let _ = cr.save();
    scene::clip_screen(cr, p, canvas, screen);
    scene::paint_optics(cr, p, screen, at, draw);
    let _ = cr.restore();
}

pub(super) fn intersects(p: &Project, start: f64, end: f64) -> bool {
    p.screen_motions
        .iter()
        .any(|m| m.start < end && m.end + m.return_duration > start)
}

/// Render wallpaper once, then project the decorated screen plane over it.
/// The foreground includes its surrounding chrome and a transparent apron,
/// so tilting a window cannot move the wallpaper, PiP or subtitle tracks.
pub(super) struct Plane {
    scale: f64,
    canvas: Rect,
    screen: Rect,
    left: f64,
    top: f64,
    wallpaper: ImageSurface,
    frame: ImageSurface,
    card: ImageSurface,
    output: ImageSurface,
}

impl Plane {
    pub(super) fn new(
        p: &Project,
        canvas: Rect,
        screen: Rect,
        scale: f64,
        image: Option<&gdk_pixbuf::Pixbuf>,
    ) -> Result<Self> {
        let (cx, cy, cw, ch) = canvas;
        let (x, y, w, h) = screen;
        let pad = scene::frame_margin(p, canvas, screen);
        let left = x - pad;
        let top = y - pad;
        let create = |w: f64, h: f64| {
            ImageSurface::create(
                Format::ARgb32,
                (w * scale).round().max(1.) as i32,
                (h * scale).round().max(1.) as i32,
            )
            .map_err(|e| e.to_string())
        };
        let wallpaper = create(cw, ch)?;
        let output = create(cw, ch)?;
        let frame = create(w + 2. * pad, h + 2. * pad)?;
        let card = create(w + 2. * pad, h + 2. * pad)?;
        {
            let cr = Context::new(&wallpaper).map_err(|e| e.to_string())?;
            cr.scale(scale, scale);
            cr.translate(-cx, -cy);
            scene::paint_wallpaper(&cr, p, canvas, image);
            cr.status().map_err(|e| e.to_string())?;
        }
        {
            let cr = Context::new(&frame).map_err(|e| e.to_string())?;
            cr.scale(scale, scale);
            cr.translate(-left, -top);
            scene::paint_frame(&cr, p, canvas, screen);
            cr.status().map_err(|e| e.to_string())?;
        }
        Ok(Self {
            scale,
            canvas,
            screen,
            left,
            top,
            wallpaper,
            frame,
            card,
            output,
        })
    }

    pub(super) fn render(
        &mut self,
        p: &Project,
        at: f64,
        draw: impl FnOnce(&Context),
    ) -> Result<&ImageSurface> {
        let transform = Projection::new(p, at, self.canvas, self.screen);
        {
            let cr = Context::new(&self.card).map_err(|e| e.to_string())?;
            cr.set_operator(cairo::Operator::Source);
            cr.set_source_surface(&self.frame, 0., 0.)
                .map_err(|e| e.to_string())?;
            cr.paint().map_err(|e| e.to_string())?;
            cr.set_operator(cairo::Operator::Over);
            cr.scale(self.scale, self.scale);
            cr.translate(-self.left, -self.top);
            scene::clip_screen(&cr, p, self.canvas, self.screen);
            draw(&cr);
            cr.status().map_err(|e| e.to_string())?;
        }
        let (cw, ch) = (self.output.width() as usize, self.output.height() as usize);
        let (w, h) = (self.card.width() as usize, self.card.height() as usize);
        let (cx, cy, _, _) = self.canvas;
        let (left, top, scale) = (self.left, self.top, self.scale);
        let src = self.card.data().map_err(|e| e.to_string())?;
        let pixels = src.as_chunks::<4>().0;
        let background = self.wallpaper.data().map_err(|e| e.to_string())?;
        let mut output = self.output.data().map_err(|e| e.to_string())?;
        output.copy_from_slice(&background);
        let render = |rows: &mut [u8], offset: usize| {
            for (j, line) in rows.chunks_mut(cw * 4).enumerate() {
                let y = cy + ((j + offset) as f64 + 0.5) / scale;
                for (i, dst) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let x = cx + (i as f64 + 0.5) / scale;
                    let (u, v) = transform.map_or((x, y), |m| m.inverse(x, y));
                    let (u, v) = ((u - left) * scale - 0.5, (v - top) * scale - 0.5);
                    if u < 0. || v < 0. || u >= w as f64 - 1. || v >= h as f64 - 1. {
                        continue;
                    }
                    let (ix, iy) = (u as usize, v as usize);
                    let (a, b) = (
                        ((u - ix as f64) * 256.) as u32,
                        ((v - iy as f64) * 256.) as u32,
                    );
                    let index = iy * w + ix;
                    let channel = |c: usize| {
                        let horiz = |k: usize| {
                            u32::from(pixels[k][c]) * (256 - a) + u32::from(pixels[k + 1][c]) * a
                        };
                        (horiz(index) * (256 - b) + horiz(index + w) * b + 32768) >> 16
                    };
                    let alpha = channel(3);
                    if alpha == 0 {
                        continue;
                    }
                    for (k, value) in dst[..3].iter_mut().enumerate() {
                        *value = (channel(k) + (u32::from(*value) * (255 - alpha) + 127) / 255)
                            .min(255) as u8;
                    }
                }
            }
        };
        let rows = ch.div_ceil(4);
        std::thread::scope(|scope| {
            for (n, part) in output.chunks_mut(cw * rows * 4).enumerate() {
                let render = &render;
                scope.spawn(move || render(part, n * rows));
            }
        });
        drop(output);
        Ok(&self.output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Source;
    fn project_with_move() -> Project {
        let mut p = Project::new(
            "demo".into(),
            Source {
                duration: 3.,
                width: 320,
                height: 180,
                ..Default::default()
            },
        );
        p.screen_motions = vec![ScreenMotion {
            start: 0.5,
            end: 1.5,
            lead_in: 0.25,
            return_duration: 0.5,
            x: 0.6,
            y: 0.45,
            scale: 1.2,
            rotation_x: 22.,
            rotation_y: -45.,
            rotation_z: 16.,
            perspective: 0.8,
            slow_push: true,
        }];
        p
    }
    #[test]
    fn slow_push_and_return_are_timed_and_invertible() {
        let p = project_with_move();
        validate_motions(&p.screen_motions, 3.).unwrap();
        assert!(!intersects(&p, 0., 0.5));
        assert!(!intersects(&p, 2., 2.5));
        assert_eq!(sample(&p, 0.5).unwrap().scale, 1.);
        assert!((sample(&p, 1.).unwrap().scale - 1.1).abs() < 1e-7);
        assert_eq!(sample(&p, 1.5).unwrap().scale, 1.2);
        assert!((sample(&p, 1.75).unwrap().scale - 1.1).abs() < 1e-7);
        assert!(sample(&p, 2.).is_none());
        let canvas = (0., 0., 320., 180.);
        let screen = (20., 10., 280., 160.);
        for at in [0.1, 0.75, 1.1, 1.5, 1.75, 2.2] {
            for (x, y) in [(20., 10.), (300., 170.), (160., 90.), (300., 10.)] {
                let (u, v) = project(&p, at, canvas, screen, x, y);
                let (a, b) = unproject(&p, at, canvas, screen, u, v);
                assert!((x - a).abs() < 1e-6 && (y - b).abs() < 1e-6);
            }
        }
        let mut bad = p.screen_motions.clone();
        bad.push(bad[0].clone());
        assert!(validate_motions(&bad, 3.).is_err());
    }
}
