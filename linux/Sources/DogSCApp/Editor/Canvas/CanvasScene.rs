//! Shared canvas geometry and screen decoration for the editor and exporter.
//! Source-relative pixel values scale with the canvas, including in a preview.
use crate::project::{Project, Result, Source, Zoom};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub type Rect = (f64, f64, f64, f64);
pub use crate::export::optics::paint_optics;
pub use crate::export::screen_motion::{
    paint_screen, project, unproject, validate_motions, ScreenMotion,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Scene {
    pub aspect: String,
    /// Normalized original-source x, y, width and height.
    pub crop: [f64; 4],
    pub content_scale: f64,
    pub content_x: f64,
    pub content_y: f64,
    pub corner_radius: f64,
    pub shadow: f64,
    pub border: f64,
    pub border_color: String,
    pub background_image: Option<PathBuf>,
    pub frame: String,
    pub frame_title: String,
    pub frame_address: String,
    pub frame_scale: f64,
    pub pattern: String,
    pub pattern_color: String,
    pub pattern_opacity: f64,
    pub pattern_scale: f64,
    /// Position within the free space left around the camera image.
    pub camera_x: f64,
    pub camera_y: f64,
    pub camera_width: f64,
    pub camera_shape: String,
    pub camera_mirrored: bool,
    pub camera_fullscreen: bool,
    pub camera_content_x: f64,
    pub camera_content_y: f64,
    pub camera_content_scale: f64,
    pub camera_roundness: f64,
    pub camera_border: f64,
    pub camera_shadow: f64,
    pub diagonal_focus: bool,
    pub depth: f64,
    pub focus_angle: f64,
    pub vignette_enabled: bool,
    pub vignette_strength: f64,
    pub texture: String,
    pub texture_strength: f64,
    pub scanline_strength: f64,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            aspect: "original".into(),
            crop: [0., 0., 1., 1.],
            content_scale: 1.,
            content_x: 0.5,
            content_y: 0.5,
            corner_radius: 0.,
            shadow: 0.,
            border: 0.,
            border_color: "#FFFFFF".into(),
            background_image: None,
            frame: "none".into(),
            frame_title: String::new(),
            frame_address: String::new(),
            frame_scale: 1.,
            pattern: "none".into(),
            pattern_color: "#FFFFFF".into(),
            pattern_opacity: 0.25,
            pattern_scale: 1.,
            camera_x: 0.96,
            camera_y: 0.05,
            camera_width: 0.22,
            camera_shape: "original".into(),
            camera_mirrored: false,
            camera_fullscreen: false,
            camera_content_x: 0.5,
            camera_content_y: 0.5,
            camera_content_scale: 1.,
            camera_roundness: 0.,
            camera_border: 0.,
            camera_shadow: 0.,
            diagonal_focus: false,
            depth: 0.55,
            focus_angle: -18.,
            vignette_enabled: false,
            vignette_strength: 0.3,
            texture: "none".into(),
            texture_strength: 0.55,
            scanline_strength: 0.5,
        }
    }
}

/// RecorderCore authors measurements against the 1080-point short edge.
/// Convert once when creating a desktop recording. Existing documents and
/// undecorated command-line recordings retain their stored pixel geometry.
pub fn apply_mac_defaults(p: &mut Project) {
    let Some(source) = p.sources.first() else {
        return;
    };
    let short = f64::from(source.width.min(source.height));
    let unit = short / 1080.;
    p.padding = (100. * unit).round().min(1000.) as u32;
    p.background = "#0F0F0F".into();
    p.scene = Scene {
        corner_radius: (24. * unit).min(500.),
        shadow: 0.28,
        pattern: "grid".into(),
        pattern_color: "#3D3D3D".into(),
        pattern_opacity: 1.,
        camera_shape: "square".into(),
        camera_x: 0.96,
        camera_y: 0.47,
        camera_width: (0.29 * (short + 2. * f64::from(p.padding))
            / (f64::from(source.width) + 2. * f64::from(p.padding)).max(1.))
        .clamp(0.01, 1.),
        camera_border: 3.,
        camera_shadow: 0.25,
        camera_roundness: 0.5,
        camera_mirrored: true,
        ..Default::default()
    };
}

pub(crate) fn valid_crop([x, y, w, h]: [f64; 4]) -> bool {
    x >= 0. && y >= 0. && w >= 0.02 && h >= 0.02 && x + w <= 1. + 1e-8 && y + h <= 1. + 1e-8
}

impl Project {
    pub(crate) fn segment_scene(&self, segment: &crate::project::Segment) -> Scene {
        let mut scene = self.scene.clone();
        if let Some(crop) = segment
            .crop
            .or_else(|| self.sources.get(segment.source).and_then(|s| s.crop))
        {
            scene.crop = crop;
        }
        scene
    }
}
impl Scene {
    pub fn validate(&self, root: &Path) -> Result<()> {
        if self.aspect != "original" && self.ratio().is_none() {
            return Err("画布比例应为宽:高，范围 1:10 至 10:1".into());
        }
        if !(0.0..=1.).contains(&self.depth)
            || !(-90.0..=90.).contains(&self.focus_angle)
            || !(0.0..=1.).contains(&self.vignette_strength)
            || !(0.0..=1.).contains(&self.texture_strength)
            || !(0.0..=1.).contains(&self.scanline_strength)
            || !matches!(
                self.texture.as_str(),
                "none" | "crt" | "vhs" | "fisheye" | "film" | "macro" | "prism"
            )
        {
            return Err("请检查景深、暗角与镜头质感".into());
        }
        if !(valid_crop(self.crop)
            && (0.1..=4.).contains(&self.content_scale)
            && (0.0..=1.).contains(&self.content_x)
            && (0.0..=1.).contains(&self.content_y))
        {
            return Err("请检查主画面裁切、位置和缩放".into());
        }
        let color = |s: &str| {
            s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|c| c.is_ascii_hexdigit())
        };
        if !(0.0..=500.).contains(&self.corner_radius)
            || !(0.0..=60.).contains(&self.border)
            || !(0.0..=1.).contains(&self.shadow)
            || !color(&self.border_color)
        {
            return Err("请检查圆角、边框颜色、边框宽度与阴影".into());
        }
        if !matches!(
            self.frame.as_str(),
            "none"
                | "windowLight"
                | "windowDark"
                | "browserLight"
                | "browserDark"
                | "devicePhone"
                | "deviceTablet"
                | "devicePhonePortrait"
                | "devicePhoneLandscape"
                | "deviceTabletPortrait"
                | "deviceTabletLandscape"
        ) || !(0.5..=2.).contains(&self.frame_scale)
            || self.frame_title.contains('\0')
            || self.frame_address.contains('\0')
        {
            return Err("请检查屏幕外框、缩放、标题或网址".into());
        }
        if !matches!(
            self.pattern.as_str(),
            "none" | "gradient" | "grid" | "dots" | "mesh"
        ) || !color(&self.pattern_color)
            || !(0.0..=1.).contains(&self.pattern_opacity)
            || !(0.25..=4.).contains(&self.pattern_scale)
        {
            return Err("请检查背景图案、颜色、强度或缩放".into());
        }
        if !(0.0..=1.).contains(&self.camera_x)
            || !(0.0..=1.).contains(&self.camera_y)
            || !(0.01..=1.).contains(&self.camera_width)
            || !matches!(
                self.camera_shape.as_str(),
                "original" | "square" | "circle" | "vertical" | "horizontal"
            )
            || !(0.0..=1.).contains(&self.camera_content_x)
            || !(0.0..=1.).contains(&self.camera_content_y)
            || !(1.0..=4.).contains(&self.camera_content_scale)
            || !(0.0..=1.).contains(&self.camera_roundness)
            || !(0.0..=18.).contains(&self.camera_border)
            || !(0.0..=1.).contains(&self.camera_shadow)
        {
            return Err("请检查摄像头位置、尺寸、取景及外观".into());
        }
        if let Some(file) = &self.background_image {
            if !file
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            {
                return Err("背景图必须是工程内相对路径".into());
            }
            let root = root.canonicalize().map_err(|e| e.to_string())?;
            let path = root
                .join(file)
                .canonicalize()
                .map_err(|e| format!("工程背景图 · {e}"))?;
            if !path.starts_with(&root) || !path.is_file() {
                return Err("背景图必须在工程内".into());
            }
            let (fmt, w, h) = gdk_pixbuf::Pixbuf::file_info(&path).ok_or("无法读取工程背景图")?;
            if !matches!(fmt.name().as_deref(), Some("png" | "jpeg")) || w <= 0 || h <= 0 {
                return Err("请使用 PNG 或 JPEG 背景图".into());
            }
        }
        Ok(())
    }
    pub fn ratio(&self) -> Option<f64> {
        let (w, h) = self.aspect.split_once(':')?;
        let (w, h) = (w.parse::<f64>().ok()?, h.parse::<f64>().ok()?);
        (w > 0. && h > 0. && (0.1..=10.).contains(&(w / h))).then_some(w / h)
    }

    pub(crate) fn has_optics(&self) -> bool {
        (self.diagonal_focus && self.depth > 0.)
            || (self.vignette_enabled && self.vignette_strength > 0.)
            || (self.texture != "none" && self.texture_strength > 0.)
    }

    pub(crate) fn decorated(&self) -> bool {
        self.corner_radius > 0.
            || self.shadow > 0.
            || self.border > 0.
            || self.background_image.is_some()
            || self.frame != "none"
            || (self.pattern != "none" && self.pattern_opacity > 0.)
    }

    /// Round inside the selection to avoid leaking excluded edge pixels in
    /// 4:2:0 video. The full axis remains untouched for odd-sized RGB input.
    pub(crate) fn crop_pixels(&self, source: &Source) -> (u32, u32, u32, u32) {
        let [x, y, w, h] = self.crop;
        let axis = |size: u32, offset: f64, length: f64| {
            if offset == 0. && length == 1. {
                return (0, size);
            }
            let half = f64::from(size) * 0.5;
            let left = (offset * half - 1e-8).ceil() as u32 * 2;
            let right = ((offset + length).min(1.) * half + 1e-8).floor() as u32 * 2;
            (left, right.saturating_sub(left))
        };
        let (x, w) = axis(source.width, x, w);
        let (y, h) = axis(source.height, y, h);
        (x, y, w, h)
    }

    pub fn validate_source(&self, source: &Source) -> Result<()> {
        let (_, _, w, h) = self.crop_pixels(source);
        if w < 2 || h < 2 {
            return Err("裁切后的可见画面必须至少为 2×2 像素".into());
        }
        Ok(())
    }

    fn normalized_crop(&self, source: &Source) -> Rect {
        let (x, y, w, h) = self.crop_pixels(source);
        let (sw, sh) = (f64::from(source.width), f64::from(source.height));
        (
            f64::from(x) / sw,
            f64::from(y) / sh,
            f64::from(w) / sw,
            f64::from(h) / sh,
        )
    }

    pub(crate) fn crop_zooms(&self, source: &Source, zooms: &mut [Zoom]) {
        let (x, y, w, h) = self.normalized_crop(source);
        for z in zooms {
            z.x = ((z.x - x) / w).clamp(0., 1.);
            z.y = ((z.y - y) / h).clamp(0., 1.);
        }
    }
}

/// Visible source coordinates for preview, focus clicks and mask drawing.
/// Do not transform stored click or mask positions when a crop changes.
pub fn source_view(p: &Project, source: &Source, at: f64) -> Rect {
    let scene = p.segment_scene(&p.segments[p.locate(at).0]);
    if scene.crop == [0., 0., 1., 1.] {
        let (x, y, k) = crate::motion::zoom_at(p, at);
        return (x, y, 1. / k, 1. / k);
    }
    let (x, y, w, h) = scene.normalized_crop(source);
    if w <= 0. || h <= 0. {
        return (x, y, 0., 0.);
    }
    let Some(i) = p.zooms.iter().position(|z| z.start <= at && at < z.end) else {
        return (x, y, w, h);
    };
    // Only the active shot and its neighbours affect the interpolation.
    let mut zooms = p.zooms[i.saturating_sub(1)..(i + 2).min(p.zooms.len())].to_vec();
    scene.crop_zooms(source, &mut zooms);
    let (u, v, k) = crate::motion::zoom_at_with(&zooms, at);
    (x + u * w, y + v * h, w / k, h / k)
}

/// Padding lives inside the cropped primary screen. The aspect must stay
/// stable when dragging the padding control or crossing a cut.
pub fn canvas_size(p: &Project) -> (f64, f64) {
    let source = &p.sources[0];
    let [_, _, w, h] = p.scene.crop;
    fit_canvas(
        p,
        (w * source.width as f64).max(2.),
        (h * source.height as f64).max(2.),
    )
}

/// Legacy CLI exports include padding in the output pixel dimensions.
pub(crate) fn cli_canvas_size(p: &Project) -> (f64, f64) {
    let source = &p.sources[0];
    let pad = 2. * f64::from(p.padding);
    let (_, _, w, h) = p.scene.crop_pixels(source);
    let (w, h) = (f64::from(w.max(2)) + pad, f64::from(h.max(2)) + pad);
    fit_canvas(p, w, h)
}
fn fit_canvas(p: &Project, w: f64, h: f64) -> (f64, f64) {
    match p.scene.ratio() {
        Some(r) => (w.min(h * r), h.min(w / r)),
        None => (w, h),
    }
}

fn canvas_scale(p: &Project, canvas: Rect) -> f64 {
    let (w, h) = canvas_size(p);
    (canvas.2 / w).min(canvas.3 / h)
}

/// RecorderCore's authored toolbar dimensions use a 1080-point short edge.
/// Device bezels follow the shorter edge of the *content*, in either orientation.
fn frame_insets(scene: &Scene, canvas: Rect, screen: Rect) -> (f64, f64) {
    let unit = canvas.2.min(canvas.3) / 1080.;
    let edge = screen.2.min(screen.3);
    match scene.frame.as_str() {
        "none" => (0., 0.),
        s if s.starts_with("device") => {
            let (bezel, limit) = if s.starts_with("devicePhone") {
                (0.036, 0.08)
            } else {
                (0.046, 0.09)
            };
            (
                0.,
                (edge * bezel * scene.frame_scale)
                    .max(2. * unit)
                    .min(edge * limit),
            )
        }
        style => {
            let toolbar = if style.starts_with("browser") {
                1.08
            } else {
                0.96
            };
            (
                (46. * unit * scene.frame_scale * toolbar)
                    .min(screen.3 * 0.25)
                    .min(screen.2 / 6.),
                0.,
            )
        }
    }
}

/// Return (canvas, uncropped screen) in the coordinate space of the viewport.
pub fn geometry(p: &Project, source: &Source, width: f64, height: f64) -> (Rect, Rect) {
    geometry_with_scene(p, source, &p.scene, width, height)
}

pub(crate) fn geometry_with_scene(
    p: &Project,
    source: &Source,
    scene: &Scene,
    width: f64,
    height: f64,
) -> (Rect, Rect) {
    geometry_in_canvas(p, source, scene, width, height, canvas_size(p))
}
pub(crate) fn geometry_in_canvas(
    p: &Project,
    source: &Source,
    scene: &Scene,
    width: f64,
    height: f64,
    (cw, ch): (f64, f64),
) -> (Rect, Rect) {
    let fit = (width / cw).min(height / ch);
    let centered = |w: f64, h: f64| ((width - w) * 0.5, (height - h) * 0.5, w, h);
    let canvas = centered(cw * fit, ch * fit);
    // An extreme fixed ratio can be narrower than the requested margin.
    let pad = (2. * f64::from(p.padding)).min((cw.min(ch) - 2.).max(0.));
    let (_, _, sw, sh) = scene.crop_pixels(source);
    let (mut w, h) = (f64::from(sw.max(2)), f64::from(sh.max(2)));
    if let Some(media) = &source.inserted {
        if let Some(aspect) = media.source_aspect_ratio() {
            w *= aspect * f64::from(source.height) / f64::from(source.width);
        }
        // Swift FrameScene presents unframed movies edge-to-edge using a
        // centred aspect-fill after the occurrence's crop. Photos use fit.
        if media.covers_canvas() {
            let scale = (canvas.2 / w).max(canvas.3 / h);
            return (canvas, centered(w * scale, h * scale));
        }
    }
    let fit_screen = |toolbar: f64, bezel: f64| {
        let scale = (((cw - pad) * fit - 2. * bezel) / w)
            .min(((ch - pad) * fit - toolbar - 2. * bezel) / h);
        let mut rect = centered(w * scale, h * scale);
        rect.1 += toolbar * 0.5;
        rect
    };
    let mut screen = fit_screen(0., 0.);
    if scene.frame != "none" {
        // Insets depend on the fitted content size. Each pass contracts by
        // at least 4x, including very thin screens and heavily padded canvases.
        for _ in 0..8 {
            let (toolbar, bezel) = frame_insets(scene, canvas, screen);
            let next = fit_screen(toolbar, bezel);
            if next == screen {
                break;
            }
            screen = next;
        }
    }
    let k = scene.content_scale;
    screen.0 = canvas.0 + canvas.2 * scene.content_x - screen.2 * k * 0.5;
    screen.1 = canvas.1 + canvas.3 * scene.content_y + (screen.1 - height * 0.5) * k;
    screen.2 *= k;
    screen.3 *= k;
    (canvas, screen)
}

pub fn camera_rect(p: &Project, (x, y, w, h): Rect, cam_width: f64, cam_height: f64) -> Rect {
    if p.scene.camera_fullscreen {
        return (x, y, w, h);
    }
    let aspect = match p.scene.camera_shape.as_str() {
        "square" | "circle" => 1.,
        "horizontal" => 1.5,
        "vertical" => 0.72,
        _ => cam_width / cam_height,
    };
    let pw = (w * p.scene.camera_width).min(h * aspect);
    let ph = pw / aspect;
    let border = p.scene.camera_border * w.min(h) / 1080.;
    let dx = border.min((w - pw).max(0.) * 0.5);
    let dy = border.min((h - ph).max(0.) * 0.5);
    (
        x + dx + (w - pw - 2. * dx) * p.scene.camera_x,
        y + dy + (h - ph - 2. * dy) * p.scene.camera_y,
        pw,
        ph,
    )
}

/// CameraContentFill uses 1% overscan and defines focus on the presented
/// image. Mirroring therefore inverts horizontal focus before source cropping.
pub(crate) fn camera_crop(s: &Scene, rect: Rect, iw: f64, ih: f64) -> Rect {
    let scale = (rect.2 / iw).max(rect.3 / ih) * 1.01 * s.camera_content_scale;
    let (w, h) = (rect.2 / scale, rect.3 / scale);
    let u = if s.camera_mirrored {
        1. - s.camera_content_x
    } else {
        s.camera_content_x
    };
    ((iw - w) * u, (ih - h) * s.camera_content_y, w, h)
}

pub(crate) fn camera_radius(s: &Scene, rect: Rect) -> f64 {
    if s.camera_fullscreen {
        return 0.;
    }
    let fraction = if s.camera_shape == "circle" {
        1.
    } else {
        s.camera_roundness
    };
    fraction * rect.2.min(rect.3) * 0.5
}

pub(crate) fn camera_backdrop(cr: &cairo::Context, s: &Scene, canvas: Rect, rect: Rect) {
    if s.camera_fullscreen {
        return;
    }
    let (x, y, w, h) = rect;
    let unit = canvas.2.min(canvas.3) / 1080.;
    let border = s.camera_border * unit;
    let r = camera_radius(s, rect);
    let outline = |d: f64, dy: f64| {
        rounded(cr, (x - d, y + dy - d, w + 2. * d, h + 2. * d), r + d);
        let _ = cr.fill();
    };
    if s.camera_shadow > 0. {
        for i in (1..=16).rev() {
            let t = f64::from(i) / 16.;
            cr.set_source_rgba(0., 0., 0., s.camera_shadow * (1. - t * t) * 0.095);
            outline(border + 14. * unit * t, 8. * unit);
        }
    }
    if border > 0. {
        cr.set_source_rgb(1., 1., 1.);
        outline(border, 0.);
    }
}

pub(crate) fn clip_camera(cr: &cairo::Context, s: &Scene, rect: Rect) {
    rounded(cr, rect, camera_radius(s, rect));
    cr.clip();
}

pub fn paint_camera(
    cr: &cairo::Context,
    p: &Project,
    canvas: Rect,
    rect: Rect,
    pip: &cairo::ImageSurface,
) {
    let (x, y, w, h) = rect;
    if w <= 0. || h <= 0. {
        return;
    }
    let _ = cr.save();
    camera_backdrop(cr, &p.scene, canvas, rect);
    clip_camera(cr, &p.scene, rect);
    let (sx, sy, sw, sh) = camera_crop(
        &p.scene,
        rect,
        f64::from(pip.width()),
        f64::from(pip.height()),
    );
    cr.translate(x, y);
    if p.scene.camera_mirrored {
        cr.translate(w, 0.);
        cr.scale(-1., 1.);
    }
    cr.scale(w / sw, h / sh);
    let _ = cr.set_source_surface(pip, -sx, -sy);
    cr.source().set_extend(cairo::Extend::Pad);
    let _ = cr.paint();
    let _ = cr.restore();
}

pub(crate) fn rounded(cr: &cairo::Context, (x, y, w, h): Rect, radius: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    let r = radius.min(w.min(h) * 0.5);
    cr.new_sub_path();
    if r <= 0. {
        cr.rectangle(x, y, w, h);
        return;
    }
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.);
    cr.arc(x + w - r, y + h - r, r, 0., FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, PI + FRAC_PI_2);
    cr.close_path();
}

fn channels(hex: &str) -> (f64, f64, f64) {
    let rgb = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    let channel = |shift: u32| f64::from((rgb >> shift) & 255) / 255.;
    (channel(16), channel(8), channel(0))
}
fn set_color(cr: &cairo::Context, hex: &str) {
    let (r, g, b) = channels(hex);
    cr.set_source_rgb(r, g, b);
}

/// The tile stays small even at poster-sized export resolutions. Cairo repeats
/// it over the canvas, with the centre fixed as pattern scale changes.
fn paint_pattern(cr: &cairo::Context, s: &Scene, (x, y, w, h): Rect) {
    if s.pattern == "none" || s.pattern_opacity <= 0. || w.min(h) <= 0. {
        return;
    }
    let _ = cr.save();
    cr.translate(x + w * 0.5, y + h * 0.5);
    let (r, g, b) = channels(&s.pattern_color);
    if s.pattern == "gradient" {
        let k = s.pattern_scale * 0.5;
        let gradient = cairo::LinearGradient::new(-k * w, -k * h, k * w, k * h);
        gradient.add_color_stop_rgba(0., r, g, b, 0.);
        gradient.add_color_stop_rgb(1., r, g, b);
        let _ = cr.set_source(&gradient);
    } else {
        let fraction = match s.pattern.as_str() {
            "mesh" => 0.05,
            "dots" => 0.032,
            _ => 0.0425,
        };
        let step = (w.min(h) * s.pattern_scale * fraction).max(9.);
        let mesh = s.pattern == "mesh";
        let size = (step.round() as i32).clamp(4, 512);
        let height = if mesh {
            (f64::from(size) * 3f64.sqrt()).round() as i32
        } else {
            size
        };
        let Ok(tile) = cairo::ImageSurface::create(cairo::Format::ARgb32, size, height) else {
            let _ = cr.restore();
            return;
        };
        let Ok(ink) = cairo::Context::new(&tile) else {
            let _ = cr.restore();
            return;
        };
        let (tw, th) = (f64::from(size), f64::from(height));
        ink.set_source_rgb(r, g, b);
        ink.set_line_width((tw * 0.008).max(0.75));
        if s.pattern == "dots" {
            ink.arc(
                tw / 2.,
                th / 2.,
                (tw * 0.048).max(0.72),
                0.,
                std::f64::consts::TAU,
            );
            let _ = ink.fill();
        } else if mesh {
            ink.move_to(tw * 0.5, 0.);
            ink.line_to(tw * 0.5, th);
            for offset in [-0.5, 0.5] {
                ink.move_to(tw * offset, 0.);
                ink.line_to(tw * (offset + 1.), th);
                ink.move_to(tw * offset, th);
                ink.line_to(tw * (offset + 1.), 0.);
            }
            let _ = ink.stroke();
        } else {
            ink.move_to(0., th * 0.5);
            ink.line_to(tw, th * 0.5);
            ink.move_to(tw * 0.5, 0.);
            ink.line_to(tw * 0.5, th);
            let _ = ink.stroke();
        }
        let pattern = cairo::SurfacePattern::create(tile);
        pattern.set_extend(cairo::Extend::Repeat);
        let scale = tw / step;
        pattern.set_matrix(cairo::Matrix::new(scale, 0., 0., scale, 0., 0.));
        let _ = cr.set_source(&pattern);
    }
    let _ = cr.paint_with_alpha(s.pattern_opacity);
    let _ = cr.restore();
}

struct Frame {
    outer: Rect,
    outer_radius: f64,
    inner_radius: f64,
    toolbar: f64,
    bezel: f64,
    island: Option<Rect>,
}

impl Frame {
    fn new(project: &Project, canvas: Rect, screen: Rect) -> Self {
        let scene = &project.scene;
        let (x, y, w, h) = screen;
        let edge = w.min(h);
        let phone = scene.frame.starts_with("devicePhone");
        let (toolbar, bezel) = frame_insets(scene, canvas, screen);
        let outer = (
            x - bezel,
            y - toolbar - bezel,
            w + bezel * 2.,
            h + toolbar + bezel * 2.,
        );
        let authored = scene.corner_radius * canvas_scale(project, canvas);
        let inner_radius = if bezel > 0. && authored == 0. {
            edge * if phone { 0.145 } else { 0.034 }
        } else {
            authored.min(edge * 0.5)
        };
        let outer_radius = if toolbar > 0. {
            22. * canvas.2.min(canvas.3) / 1080. * scene.frame_scale
        } else {
            inner_radius + bezel
        };
        let island = if phone && edge > 4. && w.max(h) / edge >= 1.75 {
            let (length, thickness, gap) = (edge * 0.32, edge * 0.095, edge * 0.028);
            Some(if w > h {
                (x + gap, y + (h - length) * 0.5, thickness, length)
            } else {
                (x + (w - length) * 0.5, y + gap, length, thickness)
            })
        } else {
            None
        };
        Self {
            outer,
            outer_radius,
            inner_radius,
            toolbar,
            bezel,
            island,
        }
    }

    fn paint(&self, cr: &cairo::Context, s: &Scene) {
        if s.frame == "none" {
            return;
        }
        let (x, y, w, h) = self.outer;
        let _ = cr.save();
        rounded(cr, self.outer, self.outer_radius);
        cr.clip();
        if self.bezel > 0. {
            let rim = cairo::LinearGradient::new(x, y, x + w, y + h);
            for (pos, value) in [
                (0., 0.24),
                (0.19, 0.79),
                (0.4, 0.24),
                (0.86, 0.69),
                (1., 0.15),
            ] {
                rim.add_color_stop_rgb(pos, value, value, value + 0.025);
            }
            let _ = cr.set_source(&rim);
            let _ = cr.paint();
            let b = self.bezel * 0.22;
            rounded(
                cr,
                (x + b, y + b, w - b * 2., h - b * 2.),
                (self.outer_radius - b).max(0.),
            );
            set_color(cr, "#101013");
            let _ = cr.fill();
            if let Some((ix, iy, iw, ih)) = self.island {
                let radius = iw.min(ih) * 0.5;
                rounded(cr, (ix, iy, iw, ih), radius);
                cr.set_source_rgb(0., 0., 0.);
                let _ = cr.fill();
                cr.arc(
                    ix + iw - radius,
                    iy + ih - radius,
                    radius * 0.4,
                    0.,
                    std::f64::consts::TAU,
                );
                set_color(cr, "#191D33");
                let _ = cr.fill();
                cr.arc(
                    ix + iw - 1.1 * radius,
                    iy + ih - 1.1 * radius,
                    radius * 0.13,
                    0.,
                    std::f64::consts::TAU,
                );
                set_color(cr, "#505475");
                let _ = cr.fill();
            }
        } else if self.toolbar > 0. {
            paint_toolbar(cr, s, (x, y, w, self.toolbar));
        }
        let _ = cr.restore();
    }
}

fn paint_toolbar(cr: &cairo::Context, s: &Scene, (x, y, w, h): Rect) {
    use gtk::pango;
    let dark = s.frame.ends_with("Dark");
    let browser = s.frame.starts_with("browser");
    let tone = |light: &str, deep: &str| set_color(cr, if dark { deep } else { light });
    tone("#EEEEF0", "#1E1E21");
    let _ = cr.paint();
    tone("#F7F7F8", "#2C2C30");
    cr.rectangle(x, y, w, h);
    let _ = cr.fill();
    tone("#DDDDE1", "#161618");
    cr.rectangle(x, y + h - (h * 0.022).max(0.6), w, (h * 0.022).max(0.6));
    let _ = cr.fill();
    let d = (h * 0.245).max(1.5).min(h * 0.32);
    for (i, (a, b)) in [
        ("#FF786D", "#ED4A45"),
        ("#FFCC54", "#F5A61A"),
        ("#5BDB66", "#21AD3D"),
    ]
    .iter()
    .enumerate()
    {
        let cx = x + h * 0.42 + d * (0.5 + i as f64 * 1.68);
        let gradient =
            cairo::LinearGradient::new(cx, y + h * 0.5 - d * 0.5, cx, y + h * 0.5 + d * 0.5);
        let (r, g, b0) = channels(a);
        gradient.add_color_stop_rgb(0., r, g, b0);
        let (r, g, b1) = channels(b);
        gradient.add_color_stop_rgb(1., r, g, b1);
        let _ = cr.set_source(&gradient);
        cr.arc(cx, y + h * 0.5, d * 0.5, 0., std::f64::consts::TAU);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(0., 0., 0., 0.16);
        cr.set_line_width((d * 0.075).max(0.35));
        let _ = cr.stroke();
    }
    let field_w = (w - 4. * h).min(w * 0.58);
    let field_x = x + (w - field_w) * 0.5;
    let text = if browser {
        tone("#E8E8EC", "#3B3B40");
        rounded(cr, (field_x, y + h * 0.19, field_w, h * 0.62), h * 0.15);
        let _ = cr.fill();
        tone("#6E6E76", "#A4A4AB");
        cr.set_line_width((h * 0.04).max(0.4));
        if w > h * 13. {
            for (offset, direction) in [(2.12, -1.), (2.68, 1.)] {
                let cx = x + h * offset;
                cr.move_to(cx, y + 0.36 * h);
                cr.line_to(cx + direction * 0.14 * h, y + 0.5 * h);
                cr.line_to(cx, y + 0.64 * h);
                let _ = cr.stroke();
            }
        }
        for i in 0..3 {
            cr.arc(
                x + w - (0.42 + f64::from(i) * 0.115) * h,
                y + h * 0.5,
                0.037 * h,
                0.,
                std::f64::consts::TAU,
            );
            let _ = cr.fill();
        }
        &s.frame_address
    } else {
        tone("#424249", "#E7E7EB");
        &s.frame_title
    };
    if text.is_empty() || h < 3. || field_w < h {
        return;
    }
    let layout = pangocairo::functions::create_layout(cr);
    let mut font = pango::FontDescription::from_string("Sans Medium");
    font.set_absolute_size(h * 0.33 * f64::from(pango::SCALE));
    layout.set_font_description(Some(&font));
    layout.set_text(text);
    layout.set_single_paragraph_mode(true);
    layout.set_alignment(pango::Alignment::Center);
    layout.set_ellipsize(pango::EllipsizeMode::End);
    layout.set_width(((field_w - h * 0.5) * f64::from(pango::SCALE)) as i32);
    cr.move_to(
        field_x + h * 0.25,
        y + (h - f64::from(layout.pixel_size().1)) * 0.5,
    );
    pangocairo::functions::show_layout(cr, &layout);
}

/// Draw the static scene exactly once per distinct layout at export. The editor
/// supplies a cached pixbuf so dragging a frame never decodes wallpaper again.
pub fn paint_background(
    cr: &cairo::Context,
    p: &Project,
    canvas: Rect,
    screen: Rect,
    image: Option<&gdk_pixbuf::Pixbuf>,
) {
    paint_wallpaper(cr, p, canvas, image);
    let _ = cr.save();
    cr.rectangle(canvas.0, canvas.1, canvas.2, canvas.3);
    cr.clip();
    paint_frame(cr, p, canvas, screen);
    let _ = cr.restore();
}

pub(crate) fn paint_wallpaper(
    cr: &cairo::Context,
    p: &Project,
    canvas: Rect,
    image: Option<&gdk_pixbuf::Pixbuf>,
) {
    use gdk::prelude::GdkContextExt;
    let (cx, cy, cw, ch) = canvas;
    let _ = cr.save();
    cr.rectangle(cx, cy, cw, ch);
    cr.clip();
    set_color(cr, &p.background);
    let _ = cr.paint();
    if let Some(image) = image {
        let (iw, ih) = (f64::from(image.width()), f64::from(image.height()));
        let scale = (cw / iw).max(ch / ih);
        if scale > 0. {
            let _ = cr.save();
            cr.translate(cx + (cw - iw * scale) * 0.5, cy + (ch - ih * scale) * 0.5);
            cr.scale(scale, scale);
            cr.set_source_pixbuf(image, 0., 0.);
            cr.source().set_extend(cairo::Extend::Pad);
            let _ = cr.paint();
            let _ = cr.restore();
        }
    }
    paint_pattern(cr, &p.scene, canvas);
    let _ = cr.restore();
}

pub(crate) fn paint_frame(cr: &cairo::Context, p: &Project, canvas: Rect, screen: Rect) {
    let (_, _, cw, ch) = canvas;
    let _ = cr.save();
    let frame = Frame::new(p, canvas, screen);
    let (x, y, w, h) = frame.outer;
    let scale = canvas_scale(p, canvas);
    let border = p.scene.border * scale;
    let radius = frame.outer_radius;
    let outline = |outset: f64, offset: f64| {
        rounded(
            cr,
            (
                x - outset,
                y - outset + offset,
                w + 2. * outset,
                h + 2. * outset,
            ),
            radius + outset,
        );
        let _ = cr.fill();
    };
    if p.scene.shadow > 0. {
        // Approximate a diffuse drop shadow with successively smaller rings.
        let blur = (cw.min(ch) * 0.05).min(60. * scale);
        // The opaque card covers its interior. Avoid blending 24 layers
        // through that area on every live preview frame.
        let _ = cr.save();
        let reach = border + 2. * blur + 2.;
        cr.rectangle(x - reach, y - reach, w + 2. * reach, h + 2. * reach);
        if w > 4. && h > 4. {
            rounded(cr, (x + 2., y + 2., w - 4., h - 4.), (radius - 2.).max(0.));
            cr.set_fill_rule(cairo::FillRule::EvenOdd);
        }
        cr.clip();
        for n in (1..=24).rev() {
            let t = f64::from(n) / 24.;
            cr.set_source_rgba(0., 0., 0., p.scene.shadow * 0.08 * (1. - t * t));
            outline(border + blur * t, blur * 0.32);
        }
        let _ = cr.restore();
    }
    if border > 0. {
        set_color(cr, &p.scene.border_color);
        outline(border, 0.);
    }
    frame.paint(cr, &p.scene);
    let _ = cr.restore();
}

/// Margin retained around a frame while it is projected in 3D. Use the
/// evaluated bezel and toolbar measurements instead of a canvas-sized pad.
pub(crate) fn frame_margin(p: &Project, canvas: Rect, screen: Rect) -> f64 {
    let (toolbar, bezel) = frame_insets(&p.scene, canvas, screen);
    let scale = canvas_scale(p, canvas);
    let blur = if p.scene.shadow > 0. {
        1.32 * (canvas.2.min(canvas.3) * 0.05).min(60. * scale)
    } else {
        0.
    };
    (toolbar + bezel + p.scene.border * scale + blur + 2.).ceil()
}

/// Intersect the current clip with the rounded screen. Save/restore around
/// screen drawing so camera, stickers and subtitles can cover the whole canvas.
pub fn clip_screen(cr: &cairo::Context, p: &Project, canvas: Rect, screen: Rect) {
    let frame = Frame::new(p, canvas, screen);
    rounded(cr, screen, frame.inner_radius);
    if let Some(island) = frame.island {
        rounded(cr, island, island.2.min(island.3) * 0.5);
        cr.set_fill_rule(cairo::FillRule::EvenOdd);
    }
    cr.clip();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> Project {
        Project::new(
            PathBuf::new(),
            Source {
                width: 320,
                height: 180,
                ..Default::default()
            },
        )
    }

    #[test]
    fn desktop_appearance_uses_canonical_short_edge_units() {
        let mut p = demo();
        p.sources[0].width = 1920;
        p.sources[0].height = 1080;
        assert!(!p.scene.decorated() && !p.scene.has_optics());
        apply_mac_defaults(&mut p);
        assert_eq!(p.padding, 100);
        assert_eq!(p.scene.corner_radius, 24.);
        assert_eq!(p.scene.shadow, 0.28);
        assert!(p.scene.camera_mirrored);
        assert_eq!(p.scene.camera_shape, "square");
        assert_eq!(p.scene.pattern, "grid");
        assert_eq!(p.background, "#0F0F0F");
        assert_eq!(p.scene.pattern_color, "#3D3D3D");
        p.scene.validate(&p.root).unwrap();
        p.sources[0].height = 2160;
        p.sources[0].width = 3840;
        apply_mac_defaults(&mut p);
        assert_eq!(p.padding, 200);
        assert_eq!(p.scene.corner_radius, 48.);
    }

    #[test]
    fn native_canvas_and_camera_fit_all_aspects() {
        let mut p = demo();
        p.padding = 10;
        assert_eq!(canvas_size(&p), (320., 180.));
        assert_eq!(cli_canvas_size(&p), (340., 200.));
        let (native, inside) = geometry(&p, &p.sources[0], 640., 360.);
        assert_eq!(native, (0., 0., 640., 360.));
        assert_eq!(inside.1, 20.);
        assert_eq!(inside.3, 320.);
        let (canvas, screen) =
            geometry_in_canvas(&p, &p.sources[0], &p.scene, 680., 500., cli_canvas_size(&p));
        assert_eq!(canvas, (0., 50., 680., 400.));
        assert_eq!(screen, (20., 70., 640., 360.));
        p.scene.camera_x = 1.;
        p.scene.camera_y = 0.;
        p.scene.camera_width = 0.5;
        assert_eq!(
            camera_rect(&p, canvas, 1280., 720.),
            (340., 50., 340., 191.25)
        );
        assert_eq!(camera_rect(&p, canvas, 200., 400.), (480., 50., 200., 400.));
        for ratio in [
            "16:9", "9:16", "4:3", "3:4", "1:1", "2.39:1", "1:2.39", "7:5", "1:10", "10:1",
        ] {
            p.scene.aspect = ratio.into();
            p.scene.validate(Path::new("")).unwrap();
            let (w, h) = canvas_size(&p);
            assert!(w <= 340. && h <= 200.);
            assert!((w / h - p.scene.ratio().unwrap()).abs() < 1e-7);
            let ((x, y, cw, ch), (left, top, sw, sh)) = geometry(&p, &p.sources[0], 500., 400.);
            assert!(left >= x && top >= y && sw <= cw && sh <= ch);
            assert!((sw / sh - 16. / 9.).abs() < 1e-7);
        }
        for ratio in ["0:0", "1:0", "1:NaN", "12:1", "1:2:3", "-1:-1", ""] {
            p.scene.aspect = ratio.into();
            assert!(p.scene.validate(Path::new("")).is_err());
        }
    }

    #[test]
    fn camera_shapes_keep_layout_separate_from_content_focus() {
        let mut p = demo();
        p.scene.camera_width = 0.25;
        let canvas = (0., 0., 1920., 1080.);
        for (shape, ratio) in [
            ("original", 16. / 9.),
            ("square", 1.),
            ("circle", 1.),
            ("horizontal", 1.5),
            ("vertical", 0.72),
        ] {
            p.scene.camera_shape = shape.into();
            p.scene.camera_roundness = 0.3;
            let rect = camera_rect(&p, canvas, 1280., 720.);
            assert!((rect.2 / rect.3 - ratio).abs() < 1e-9);
            let expected = if shape == "circle" { 0.5 } else { 0.15 };
            assert!((camera_radius(&p.scene, rect) / rect.2.min(rect.3) - expected).abs() < 1e-9);
            p.scene.camera_content_scale = 2.;
            p.scene.camera_content_x = 0.;
            p.scene.camera_mirrored = false;
            let (left, _, width, _) = camera_crop(&p.scene, rect, 1280., 720.);
            assert!(left == 0. && width <= 640.);
            p.scene.camera_mirrored = true;
            assert_eq!(camera_rect(&p, canvas, 1280., 720.), rect);
            let (left, _, width, _) = camera_crop(&p.scene, rect, 1280., 720.);
            assert!((left + width - 1280.).abs() < 1e-9);
        }
        p.scene.camera_fullscreen = true;
        assert_eq!(camera_rect(&p, canvas, 1280., 720.), canvas);
        assert_eq!(camera_radius(&p.scene, canvas), 0.);
    }

    #[test]
    fn frame_geometry_and_camera_island_are_shared_by_preview_and_export() {
        let mut p = demo();
        p.padding = 20;
        p.scene.frame_title = "演示窗口".into();
        p.scene.frame_address = "https://example.test/项目".into();
        for frame in [
            "windowDark",
            "windowLight",
            "browserLight",
            "browserDark",
            "devicePhone",
            "deviceTablet",
        ] {
            p.scene.frame = frame.into();
            for (width, height) in [(320, 180), (180, 320)] {
                p.sources[0].width = width;
                p.sources[0].height = height;
                let (canvas, screen) = geometry(&p, &p.sources[0], 1080., 1080.);
                let f = Frame::new(&p, canvas, screen);
                let (x, y, w, h) = f.outer;
                assert!(x >= canvas.0 && y >= canvas.1 && w <= canvas.2 && h <= canvas.3);
                assert!((2. * x + w - 1080.).abs() < 0.01);
                assert!((2. * y + h - 1080.).abs() < 0.01);
                let surface =
                    cairo::ImageSurface::create(cairo::Format::ARgb32, 1080, 1080).unwrap();
                let cr = cairo::Context::new(&surface).unwrap();
                paint_background(&cr, &p, canvas, screen, None);
                clip_screen(&cr, &p, canvas, screen);
                assert!(cr.in_clip(540., 540.).unwrap());
                assert!(!cr.in_clip(x + 2., y + 2.).unwrap());
                if frame == "devicePhone" {
                    let (ix, iy, iw, ih) = f.island.unwrap();
                    assert!(!cr.in_clip(ix + iw * 0.5, iy + ih * 0.5).unwrap());
                } else {
                    assert!(f.island.is_none());
                }
            }
        }
    }

    #[test]
    fn patterns_respect_color_opacity_and_scale() {
        let mut p = demo();
        p.background = "#000000".into();
        p.scene.pattern_color = "#FF0000".into();
        p.scene.pattern_scale = 1.25;
        let canvas = (0., 0., 480., 240.);
        for pattern in ["grid", "dots", "mesh", "gradient"] {
            p.scene.pattern = pattern.into();
            for opacity in [0., 0.6] {
                p.scene.pattern_opacity = opacity;
                let mut surface =
                    cairo::ImageSurface::create(cairo::Format::ARgb32, 480, 240).unwrap();
                paint_background(
                    &cairo::Context::new(&surface).unwrap(),
                    &p,
                    canvas,
                    canvas,
                    None,
                );
                let data = surface.data().unwrap();
                let mut max_red = 0;
                for bytes in data.as_chunks::<4>().0 {
                    let argb = u32::from_ne_bytes(*bytes);
                    assert_eq!(argb & 0xFFFF, 0);
                    max_red = max_red.max((argb >> 16) & 255);
                }
                if opacity == 0. {
                    assert_eq!(max_red, 0);
                } else {
                    assert!((20..=154).contains(&max_red), "{pattern} {max_red}");
                }
            }
        }
    }

    #[test]
    fn background_image_stays_within_the_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("clip.dogsc");
        std::fs::create_dir(&root).unwrap();
        let image = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 20, 20).unwrap();
        image.fill(0x123456ff);
        let outside = tmp.path().join("outside.jpg");
        image.savev(&outside, "jpeg", &[]).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link.jpg")).unwrap();
        std::fs::copy(&outside, root.join("背景.jpg")).unwrap();
        std::fs::write(root.join("fake.jpg"), "text").unwrap();
        let mut scene = Scene {
            background_image: Some("背景.jpg".into()),
            ..Default::default()
        };
        scene.validate(&root).unwrap();
        for path in [
            root.join("背景.jpg"),
            "../outside.jpg".into(),
            "link.jpg".into(),
            "fake.jpg".into(),
        ] {
            scene.background_image = Some(path);
            assert!(scene.validate(&root).is_err());
        }
    }
}
