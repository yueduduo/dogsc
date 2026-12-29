//! Exact vector port of DogSC macOS CursorIllustrations.swift and CursorAssetLibrary.swift.
//! All artwork shares the 112×112 top-left coordinate system (24×24 for touch dot).
use cairo::{Context, Format, ImageSurface, LineCap, LineJoin, Operator};
use std::{
    collections::HashMap,
    f64::consts::{PI, TAU},
    sync::{Mutex, OnceLock},
};

pub const DEFAULT_CLICK_COLOR: u32 = 0xED_A6_47;
const ROUNDED_NAVY: u32 = 0x0B_14_24;
const ROUNDED_RIM_WIDTH: f64 = 3.5;
const ROUNDED_CLICK_COLOR: u32 = 0x15_60_CF;
const INK_NAVY: u32 = 0x14_24_44;
const WHITE: u32 = 0xFF_FF_FF;
const SCALE_REFERENCE_HEIGHT: f64 = 94.0;
const GRID: f64 = 112.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Theme {
    Orbit,
    Glove,
    Puppy,
    Rabbit,
    Lantern,
    Fir,
    Pencil,
    Arcade,
}

impl Theme {
    pub const ALL: [Self; 8] = [
        Self::Orbit,
        Self::Glove,
        Self::Puppy,
        Self::Rabbit,
        Self::Lantern,
        Self::Fir,
        Self::Pencil,
        Self::Arcade,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Orbit => "orbit",
            Self::Glove => "glove",
            Self::Puppy => "puppy",
            Self::Rabbit => "rabbit",
            Self::Lantern => "lantern",
            Self::Fir => "fir",
            Self::Pencil => "pencil",
            Self::Arcade => "arcade",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Orbit => "dogsc.ink.orbit",
            Self::Glove => "dogsc.ink.glove",
            Self::Puppy => "dogsc.ink.puppy",
            Self::Rabbit => "dogsc.ink.rabbit",
            Self::Lantern => "dogsc.ink.lantern",
            Self::Fir => "dogsc.ink.fir",
            Self::Pencil => "dogsc.ink.pencil",
            Self::Arcade => "dogsc.ink.arcade",
        }
    }

    pub const fn spec(self) -> (&'static str, f64, f64, u32) {
        match self {
            Self::Orbit => ("纸飞机", 17.0, 17.0, 0x32_73_FF),
            Self::Glove => ("手套", 33.0, 14.0, 0x43_68_EB),
            Self::Puppy => ("小狗", 22.0, 15.0, 0x28_7D_F4),
            Self::Rabbit => ("棉兔", 27.0, 14.0, 0xF0_64_8D),
            Self::Lantern => ("迎春", 23.0, 16.0, 0xF0_3D_36),
            Self::Fir => ("圣诞", 47.0, 14.0, 0x18_A6_7A),
            Self::Pencil => ("铅笔", 15.0, 15.0, 0xF1_95_20),
            Self::Arcade => ("像素", 20.0, 14.0, 0x85_54_F7),
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    PointingHand,
    IBeam,
    OpenHand,
    ClosedHand,
    Crosshair,
    NotAllowed,
}

impl Role {
    pub const ALL: [Self; 6] = [
        Self::PointingHand,
        Self::IBeam,
        Self::OpenHand,
        Self::ClosedHand,
        Self::Crosshair,
        Self::NotAllowed,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::PointingHand => "system.pointing-hand",
            Self::IBeam => "system.ibeam",
            Self::OpenHand => "system.open-hand",
            Self::ClosedHand => "system.closed-hand",
            Self::Crosshair => "system.crosshair",
            Self::NotAllowed => "system.not-allowed",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.id() == id)
    }
}

/// The 10 selectable theme entries matching Mac `CursorAssetLibrary.availableAssets`
/// (in exact 5×2 grid order).
pub const SELECTABLE_THEMES: [(&str, &str); 10] = [
    ("system.automatic", "系统"),
    ("dogsc.rounded-arrow", "圆润箭头"),
    ("dogsc.ink.orbit", "纸飞机"),
    ("dogsc.ink.glove", "手套"),
    ("dogsc.ink.puppy", "小狗"),
    ("dogsc.ink.rabbit", "棉兔"),
    ("dogsc.ink.lantern", "迎春"),
    ("dogsc.ink.fir", "圣诞"),
    ("dogsc.ink.pencil", "铅笔"),
    ("dogsc.ink.arcade", "像素"),
];

pub fn is_rounded_arrow(id: &str) -> bool {
    matches!(id, "dogsc.rounded-arrow" | "dogsc.rounded-arrow.white")
}

pub fn is_illustrated(id: &str) -> bool {
    is_rounded_arrow(id) || id.starts_with("dogsc.ink.")
}

pub fn is_selectable_theme(id: &str) -> bool {
    id == "system.automatic" || is_rounded_arrow(id) || Theme::from_id(id).is_some()
}

pub fn display_name(id: &str) -> &'static str {
    match id {
        "system.automatic" => "系统",
        "system.arrow" => "系统箭头",
        "system.pointing-hand" => "指向手势",
        "system.crosshair" => "十字准星",
        "system.ibeam" => "I 型光标",
        "system.open-hand" => "张开手",
        "system.closed-hand" => "握拳手",
        "system.not-allowed" => "禁止",
        "system.touch-dot" => "触控圆点",
        "dogsc.rounded-arrow" => "圆润箭头",
        "dogsc.rounded-arrow.white" => "圆润箭头 · 白",
        "system.hidden" => "始终隐藏",
        other => Theme::from_id(other).map_or("系统", |t| t.spec().0),
    }
}

pub fn resolve_asset_id(style_id: &str, recorded_id: Option<&str>) -> String {
    if style_id == "system.automatic" {
        return recorded_id.unwrap_or("system.arrow").to_owned();
    }
    if is_illustrated(style_id) {
        if let Some(role) = recorded_id.and_then(Role::from_id) {
            return format!("dogsc.role.{style_id}.{}", role.id());
        }
    }
    style_id.to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AssetMetrics {
    pub hotspot: [f64; 2],
    pub intrinsic_size: [f64; 2],
    pub click_color: u32,
    pub scale_reference_height: f64,
    /// Normalized opaque ink bounding box `[x0, y0, x1, y1]` (alpha > 128).
    pub visible_bounds: [f64; 4],
}

#[derive(Clone)]
pub struct PreviewArt {
    pub bytes: Vec<u8>,
    pub size: u32,
    pub metrics: AssetMetrics,
}

enum AssetKind {
    SystemArrow,
    SystemRole(Role),
    TouchDot,
    RoundedArrow {
        white: bool,
    },
    Illustrated(Theme),
    ContextualRole {
        theme: Option<Theme>,
        white_arrow: bool,
        role: Role,
    },
}

fn parse_kind(id: &str) -> AssetKind {
    if let Some(rest) = id.strip_prefix("dogsc.role.") {
        for role in Role::ALL {
            let suffix = format!(".{}", role.id());
            if let Some(theme_id) = rest.strip_suffix(&suffix) {
                if theme_id == "dogsc.rounded-arrow" {
                    return AssetKind::ContextualRole {
                        theme: None,
                        white_arrow: false,
                        role,
                    };
                }
                if theme_id == "dogsc.rounded-arrow.white" {
                    return AssetKind::ContextualRole {
                        theme: None,
                        white_arrow: true,
                        role,
                    };
                }
                if let Some(theme) = Theme::from_id(theme_id) {
                    return AssetKind::ContextualRole {
                        theme: Some(theme),
                        white_arrow: false,
                        role,
                    };
                }
            }
        }
    }
    match id {
        "dogsc.rounded-arrow" => AssetKind::RoundedArrow { white: false },
        "dogsc.rounded-arrow.white" => AssetKind::RoundedArrow { white: true },
        "system.touch-dot" => AssetKind::TouchDot,
        other => {
            if let Some(theme) = Theme::from_id(other) {
                AssetKind::Illustrated(theme)
            } else if let Some(role) = Role::from_id(other) {
                AssetKind::SystemRole(role)
            } else {
                AssetKind::SystemArrow
            }
        }
    }
}

fn set_rgb(cr: &Context, rgb: u32) {
    cr.set_source_rgb(
        f64::from((rgb >> 16) & 255) / 255.0,
        f64::from((rgb >> 8) & 255) / 255.0,
        f64::from(rgb & 255) / 255.0,
    );
}

#[derive(Clone, Copy)]
struct PathPen<'a> {
    cr: &'a Context,
    x: f64,
    y: f64,
}

impl<'a> PathPen<'a> {
    fn new(cr: &'a Context) -> Self {
        cr.new_path();
        Self { cr, x: 0.0, y: 0.0 }
    }
    fn move_to(&mut self, x: f64, y: f64) {
        self.cr.move_to(x, y);
        self.x = x;
        self.y = y;
    }
    fn line_to(&mut self, x: f64, y: f64) {
        self.cr.line_to(x, y);
        self.x = x;
        self.y = y;
    }
    fn quad_to(&mut self, cx: f64, cy: f64, x: f64, y: f64) {
        let c1x = self.x + (2.0 / 3.0) * (cx - self.x);
        let c1y = self.y + (2.0 / 3.0) * (cy - self.y);
        let c2x = x + (2.0 / 3.0) * (cx - x);
        let c2y = y + (2.0 / 3.0) * (cy - y);
        self.cr.curve_to(c1x, c1y, c2x, c2y, x, y);
        self.x = x;
        self.y = y;
    }
    fn close(&self) {
        self.cr.close_path();
    }
    fn ellipse(&self, x: f64, y: f64, w: f64, h: f64) {
        let _ = self.cr.save();
        self.cr.translate(x + w / 2.0, y + h / 2.0);
        self.cr.scale(w / 2.0, h / 2.0);
        self.cr.new_sub_path();
        self.cr.arc(0.0, 0.0, 1.0, 0.0, TAU);
        self.cr.close_path();
        let _ = self.cr.restore();
    }
}

enum Node {
    Line(f64, f64),
    Quad(f64, f64, f64, f64),
}

fn shape(cr: &Context, fill: Option<u32>, stroke: Option<u32>, width: f64, nodes: &[Node]) {
    let mut pen = PathPen::new(cr);
    for (i, n) in nodes.iter().enumerate() {
        match *n {
            Node::Line(x, y) if i == 0 => pen.move_to(x, y),
            Node::Line(x, y) => pen.line_to(x, y),
            Node::Quad(cx, cy, x, y) => pen.quad_to(cx, cy, x, y),
        }
    }
    if let Some(fill_rgb) = fill {
        pen.close();
        set_rgb(cr, fill_rgb);
        if let Some(stroke_rgb) = stroke {
            let _ = cr.fill_preserve();
            set_rgb(cr, stroke_rgb);
            cr.set_line_width(width);
            let _ = cr.stroke();
        } else {
            let _ = cr.fill();
        }
    } else if let Some(stroke_rgb) = stroke {
        set_rgb(cr, stroke_rgb);
        cr.set_line_width(width);
        let _ = cr.stroke();
    }
}

fn oval(cr: &Context, x: f64, y: f64, rx: f64, ry: f64, fill: u32, edge: Option<u32>) {
    let _ = cr.save();
    cr.translate(x, y);
    cr.scale(rx, ry);
    cr.new_path();
    cr.arc(0.0, 0.0, 1.0, 0.0, TAU);
    let _ = cr.restore();
    set_rgb(cr, fill);
    if let Some(edge_rgb) = edge {
        let _ = cr.fill_preserve();
        set_rgb(cr, edge_rgb);
        cr.set_line_width(4.0);
        let _ = cr.stroke();
    } else {
        let _ = cr.fill();
    }
}

fn rounded_pointer_path(cr: &Context) {
    let mut p = PathPen::new(cr);
    p.move_to(-5.0, 3.0);
    p.quad_to(0.0, -4.0, 5.0, 3.0);
    p.line_to(29.0, 56.0);
    p.quad_to(35.0, 70.0, 22.0, 66.0);
    p.line_to(6.0, 58.0);
    p.quad_to(0.0, 55.0, -6.0, 58.0);
    p.line_to(-22.0, 66.0);
    p.quad_to(-35.0, 70.0, -29.0, 56.0);
    p.close();
}

fn draw_theme(cr: &Context, theme: Theme) {
    use Node::{Line as L, Quad as Q};
    let ink = theme.spec().3;
    cr.set_line_join(LineJoin::Round);
    cr.set_line_cap(LineCap::Round);
    match theme {
        Theme::Orbit => {
            shape(
                cr,
                Some(ink),
                Some(WHITE),
                7.0,
                &[
                    L(16.0, 20.0),
                    Q(13.0, 13.0, 21.0, 16.0),
                    L(94.0, 44.0),
                    Q(100.0, 48.0, 92.0, 51.0),
                    L(59.0, 59.0),
                    L(49.0, 91.0),
                    Q(45.0, 99.0, 41.0, 90.0),
                ],
            );
            shape(
                cr,
                Some(0x76_D7_FF),
                None,
                0.0,
                &[L(17.0, 17.0), L(92.0, 47.0), L(55.0, 53.0)],
            );
            shape(
                cr,
                Some(0x17_41_B1),
                None,
                0.0,
                &[L(55.0, 53.0), L(45.0, 92.0), L(59.0, 59.0), L(92.0, 48.0)],
            );
            shape(cr, None, Some(WHITE), 3.0, &[L(22.0, 21.0), L(55.0, 53.0)]);
        }
        Theme::Glove => {
            shape(
                cr,
                Some(WHITE),
                Some(INK_NAVY),
                4.5,
                &[
                    L(41.0, 82.0),
                    Q(16.0, 60.0, 22.0, 53.0),
                    Q(26.0, 47.0, 39.0, 55.0),
                    L(26.0, 25.0),
                    Q(22.0, 13.0, 33.0, 13.0),
                    Q(38.0, 13.0, 42.0, 23.0),
                    L(50.0, 41.0),
                    Q(53.0, 29.0, 65.0, 37.0),
                    Q(73.0, 30.0, 80.0, 42.0),
                    Q(89.0, 38.0, 93.0, 56.0),
                    Q(96.0, 71.0, 81.0, 85.0),
                    L(49.0, 89.0),
                ],
            );
            shape(
                cr,
                None,
                Some(INK_NAVY),
                3.5,
                &[L(50.0, 40.0), L(54.0, 49.0)],
            );
            shape(
                cr,
                None,
                Some(INK_NAVY),
                3.5,
                &[L(65.0, 37.0), L(68.0, 46.0)],
            );
            shape(
                cr,
                None,
                Some(INK_NAVY),
                3.5,
                &[L(80.0, 42.0), L(81.0, 47.0)],
            );
            shape(
                cr,
                Some(ink),
                Some(INK_NAVY),
                4.0,
                &[
                    L(44.0, 80.0),
                    L(82.0, 76.0),
                    Q(88.0, 76.0, 88.0, 88.0),
                    Q(88.0, 93.0, 80.0, 93.0),
                    L(46.0, 96.0),
                    Q(39.0, 96.0, 39.0, 86.0),
                    Q(39.0, 81.0, 44.0, 80.0),
                ],
            );
            oval(cr, 77.0, 85.0, 3.0, 3.0, WHITE, None);
        }
        Theme::Puppy => {
            shape(
                cr,
                Some(0x72_B4_FF),
                Some(INK_NAVY),
                4.0,
                &[L(45.0, 38.0), Q(75.0, 17.0, 74.0, 29.0), L(73.0, 54.0)],
            );
            shape(
                cr,
                Some(WHITE),
                Some(INK_NAVY),
                4.5,
                &[
                    L(23.0, 48.0),
                    Q(14.0, 10.0, 24.0, 15.0),
                    Q(46.0, 22.0, 52.0, 33.0),
                    Q(72.0, 33.0, 78.0, 51.0),
                    Q(98.0, 53.0, 94.0, 61.0),
                    Q(89.0, 78.0, 68.0, 78.0),
                    Q(59.0, 94.0, 35.0, 94.0),
                    Q(10.0, 90.0, 15.0, 80.0),
                    Q(24.0, 69.0, 23.0, 48.0),
                ],
            );
            shape(
                cr,
                Some(ink),
                None,
                0.0,
                &[
                    L(17.0, 82.0),
                    Q(46.0, 85.0, 68.0, 72.0),
                    Q(56.0, 95.0, 31.0, 91.0),
                    Q(20.0, 89.0, 17.0, 82.0),
                ],
            );
            shape(
                cr,
                Some(0xA1_D5_FF),
                None,
                0.0,
                &[L(27.0, 26.0), Q(38.0, 31.0, 41.0, 37.0), L(30.0, 43.0)],
            );
            oval(cr, 62.0, 51.0, 5.0, 5.0, INK_NAVY, None);
            oval(cr, 89.0, 59.0, 6.0, 5.0, INK_NAVY, None);
            oval(cr, 49.0, 61.0, 7.0, 4.0, 0xFF_C2_B4, None);
        }
        Theme::Rabbit => {
            shape(
                cr,
                Some(0xFF_FA_F2),
                Some(INK_NAVY),
                4.0,
                &[
                    L(32.0, 47.0),
                    Q(11.0, 15.0, 27.0, 14.0),
                    Q(39.0, 12.0, 49.0, 43.0),
                    Q(53.0, 5.0, 70.0, 17.0),
                    Q(79.0, 24.0, 67.0, 45.0),
                    Q(97.0, 53.0, 91.0, 76.0),
                    Q(86.0, 96.0, 54.0, 95.0),
                    Q(17.0, 97.0, 15.0, 74.0),
                    Q(12.0, 56.0, 32.0, 47.0),
                ],
            );
            shape(
                cr,
                None,
                Some(0xFF_AD_C3),
                6.0,
                &[L(28.0, 26.0), L(35.0, 38.0)],
            );
            shape(
                cr,
                None,
                Some(0xFF_AD_C3),
                6.0,
                &[L(64.0, 26.0), L(60.0, 38.0)],
            );
            for x in [37.0, 68.0] {
                oval(cr, x, 65.0, 4.4, 5.5, INK_NAVY, None);
            }
            for x in [27.0, 79.0] {
                oval(cr, x, 75.0, 7.0, 4.0, 0xFF_B3_BF, None);
            }
            oval(cr, 52.0, 69.0, 4.0, 3.0, ink, None);
            shape(
                cr,
                None,
                Some(INK_NAVY),
                3.0,
                &[
                    L(45.0, 75.0),
                    Q(48.0, 79.0, 52.0, 73.0),
                    Q(56.0, 79.0, 60.0, 75.0),
                ],
            );
        }
        Theme::Lantern => {
            let gold = 0xFF_CF_55;
            let _ = cr.save();
            cr.translate(23.0, 16.0);
            cr.rotate(-0.65);
            shape(cr, None, Some(WHITE), 10.0, &[L(0.0, 1.0), L(0.0, 87.0)]);
            shape(
                cr,
                None,
                Some(0xB8_16_25),
                6.0,
                &[L(0.0, 1.0), L(0.0, 87.0)],
            );
            shape(
                cr,
                Some(gold),
                Some(0xB3_28_27),
                3.0,
                &[L(-13.0, 11.0), L(13.0, 11.0), L(13.0, 71.0), L(-13.0, 71.0)],
            );
            oval(cr, 0.0, 41.0, 36.0, 27.0, 0xD6_1D_29, Some(WHITE));
            oval(cr, 0.0, 41.0, 25.0, 27.0, ink, Some(gold));
            oval(cr, 0.0, 41.0, 11.0, 26.0, ink, None);
            shape(
                cr,
                Some(gold),
                None,
                0.0,
                &[
                    L(0.0, 24.0),
                    L(5.0, 36.0),
                    L(17.0, 41.0),
                    L(5.0, 46.0),
                    L(0.0, 58.0),
                    L(-5.0, 46.0),
                    L(-17.0, 41.0),
                    L(-5.0, 36.0),
                ],
            );
            oval(cr, 0.0, 79.0, 6.0, 6.0, gold, None);
            oval(cr, 0.0, 1.0, 5.0, 5.0, 0xBC_1E_29, None);
            let _ = cr.restore();
        }
        Theme::Fir => {
            let _ = cr.save();
            cr.translate(47.0, 14.0);
            cr.rotate(-0.19);
            shape(
                cr,
                Some(0x08_68_54),
                Some(WHITE),
                5.0,
                &[
                    L(0.0, 2.0),
                    L(26.0, 34.0),
                    L(15.0, 34.0),
                    L(33.0, 55.0),
                    L(22.0, 55.0),
                    L(39.0, 74.0),
                    L(8.0, 74.0),
                    L(8.0, 83.0),
                    L(-8.0, 83.0),
                    L(-8.0, 74.0),
                    L(-39.0, 74.0),
                    L(-22.0, 55.0),
                    L(-33.0, 55.0),
                    L(-15.0, 34.0),
                    L(-26.0, 34.0),
                ],
            );
            shape(
                cr,
                Some(ink),
                None,
                0.0,
                &[
                    L(0.0, 4.0),
                    L(26.0, 34.0),
                    L(14.0, 34.0),
                    L(29.0, 52.0),
                    L(0.0, 57.0),
                    L(-28.0, 51.0),
                    L(-14.0, 34.0),
                    L(-26.0, 34.0),
                ],
            );
            shape(
                cr,
                Some(0x65_D6_A6),
                None,
                0.0,
                &[L(0.0, 3.0), L(24.0, 33.0), L(0.0, 37.0), L(-24.0, 33.0)],
            );
            shape(
                cr,
                Some(0xFF_D2_4C),
                Some(WHITE),
                2.0,
                &[
                    L(0.0, -5.0),
                    L(5.0, 4.0),
                    L(15.0, 6.0),
                    L(8.0, 13.0),
                    L(9.0, 23.0),
                    L(0.0, 18.0),
                    L(-9.0, 23.0),
                    L(-8.0, 13.0),
                    L(-15.0, 6.0),
                    L(-5.0, 4.0),
                ],
            );
            oval(cr, -11.0, 42.0, 5.0, 5.0, WHITE, None);
            oval(cr, 10.0, 54.0, 6.0, 6.0, 0xFF_55_4E, None);
            oval(cr, -14.0, 66.0, 5.0, 5.0, 0xFF_CF_55, None);
            let _ = cr.restore();
        }
        Theme::Pencil => {
            shape(
                cr,
                Some(0xFF_CE_4A),
                Some(INK_NAVY),
                4.0,
                &[
                    L(15.0, 15.0),
                    L(43.0, 22.0),
                    L(94.0, 73.0),
                    Q(94.0, 81.0, 80.0, 93.0),
                    Q(74.0, 96.0, 69.0, 91.0),
                    L(22.0, 43.0),
                ],
            );
            shape(
                cr,
                Some(0xFF_E5_B9),
                Some(INK_NAVY),
                3.0,
                &[L(15.0, 15.0), L(43.0, 22.0), L(22.0, 43.0)],
            );
            shape(
                cr,
                Some(INK_NAVY),
                None,
                0.0,
                &[L(14.0, 14.0), L(29.0, 17.0), L(18.0, 29.0)],
            );
            shape(
                cr,
                None,
                Some(0xFF_F4_AD),
                6.0,
                &[L(44.0, 32.0), L(75.0, 63.0)],
            );
            shape(
                cr,
                Some(0xFF_88_7B),
                Some(INK_NAVY),
                3.0,
                &[
                    L(56.0, 78.0),
                    L(78.0, 56.0),
                    L(93.0, 71.0),
                    Q(97.0, 76.0, 86.0, 87.0),
                    Q(76.0, 98.0, 70.0, 92.0),
                ],
            );
            shape(
                cr,
                Some(WHITE),
                Some(INK_NAVY),
                3.0,
                &[L(54.0, 76.0), L(76.0, 54.0), L(83.0, 61.0), L(61.0, 83.0)],
            );
        }
        Theme::Arcade => {
            cr.set_line_join(LineJoin::Miter);
            shape(
                cr,
                Some(0xD3_C7_FF),
                Some(INK_NAVY),
                5.0,
                &[
                    L(20.0, 14.0),
                    L(32.0, 14.0),
                    L(32.0, 24.0),
                    L(44.0, 24.0),
                    L(44.0, 34.0),
                    L(56.0, 34.0),
                    L(56.0, 44.0),
                    L(68.0, 44.0),
                    L(68.0, 54.0),
                    L(80.0, 54.0),
                    L(80.0, 64.0),
                    L(60.0, 64.0),
                    L(60.0, 76.0),
                    L(70.0, 76.0),
                    L(70.0, 94.0),
                    L(50.0, 94.0),
                    L(50.0, 83.0),
                    L(42.0, 83.0),
                    L(42.0, 69.0),
                    L(33.0, 69.0),
                    L(33.0, 80.0),
                    L(20.0, 80.0),
                ],
            );
            shape(
                cr,
                Some(ink),
                None,
                0.0,
                &[
                    L(25.0, 53.0),
                    L(74.0, 57.0),
                    L(74.0, 61.0),
                    L(57.0, 61.0),
                    L(57.0, 79.0),
                    L(67.0, 79.0),
                    L(67.0, 91.0),
                    L(53.0, 91.0),
                    L(53.0, 80.0),
                    L(45.0, 80.0),
                    L(45.0, 66.0),
                    L(30.0, 66.0),
                    L(30.0, 77.0),
                    L(25.0, 77.0),
                ],
            );
            shape(
                cr,
                Some(WHITE),
                None,
                0.0,
                &[
                    L(24.0, 18.0),
                    L(29.0, 18.0),
                    L(29.0, 28.0),
                    L(39.0, 28.0),
                    L(39.0, 34.0),
                    L(24.0, 34.0),
                ],
            );
        }
    }
}

fn draw_role(cr: &Context, role: Role, theme: Option<Theme>, white_arrow: bool, accent: u32) {
    let dark = ROUNDED_NAVY;
    let rim_width = ROUNDED_RIM_WIDTH;
    let ink = if white_arrow {
        WHITE
    } else if theme.is_none() {
        dark
    } else {
        accent
    };
    let rim = if white_arrow { dark } else { WHITE };
    let dark_hand = theme.is_none() && !white_arrow;
    if theme == Some(Theme::Arcade) {
        cr.set_line_cap(LineCap::Square);
        cr.set_line_join(LineJoin::Miter);
    } else {
        cr.set_line_cap(LineCap::Round);
        cr.set_line_join(LineJoin::Round);
    }
    let accent_stroke = |build: &dyn Fn(&mut PathPen<'_>), width: f64| {
        let mut p = PathPen::new(cr);
        build(&mut p);
        set_rgb(cr, rim);
        cr.set_line_width(width + 2.0 * rim_width);
        let _ = cr.stroke_preserve();
        set_rgb(cr, ink);
        cr.set_line_width(width);
        let _ = cr.stroke();
    };
    match role {
        Role::IBeam => {
            accent_stroke(
                &|p| {
                    p.move_to(56.0, 25.0);
                    p.line_to(56.0, 87.0);
                    p.move_to(40.0, 19.0);
                    p.quad_to(52.0, 19.0, 56.0, 25.0);
                    p.quad_to(60.0, 19.0, 72.0, 19.0);
                    p.move_to(40.0, 93.0);
                    p.quad_to(52.0, 93.0, 56.0, 87.0);
                    p.quad_to(60.0, 93.0, 72.0, 93.0);
                },
                7.0,
            );
        }
        Role::Crosshair => {
            accent_stroke(
                &|p| {
                    p.move_to(56.0, 18.0);
                    p.line_to(56.0, 40.0);
                    p.move_to(56.0, 72.0);
                    p.line_to(56.0, 94.0);
                    p.move_to(18.0, 56.0);
                    p.line_to(40.0, 56.0);
                    p.move_to(72.0, 56.0);
                    p.line_to(94.0, 56.0);
                    p.ellipse(52.0, 52.0, 8.0, 8.0);
                },
                6.0,
            );
        }
        Role::NotAllowed => {
            accent_stroke(
                &|p| {
                    p.ellipse(24.0, 24.0, 64.0, 64.0);
                    p.move_to(34.0, 34.0);
                    p.line_to(78.0, 78.0);
                },
                9.0,
            );
        }
        Role::PointingHand | Role::OpenHand | Role::ClosedHand => {
            let pointing = role == Role::PointingHand;
            let open = role == Role::OpenHand;
            let cuff = if open || pointing { 82.0 } else { 78.0 };
            let edge = if dark_hand { WHITE } else { dark };
            let build_hand = |p: &mut PathPen<'_>| {
                p.move_to(41.0, cuff);
                p.quad_to(33.0, cuff - 6.0, 18.0, 59.0);
                p.quad_to(14.0, 53.0, 19.0, 49.0);
                p.quad_to(23.0, 46.0, 29.0, 51.0);
                p.line_to(35.0, 56.0);
                if pointing {
                    p.line_to(35.0, 22.0);
                    p.quad_to(35.0, 15.0, 42.0, 15.0);
                    p.quad_to(49.0, 15.0, 49.0, 22.0);
                    p.line_to(49.0, 39.0);
                    p.quad_to(57.0, 32.0, 64.0, 40.0);
                    p.quad_to(73.0, 35.0, 79.0, 45.0);
                    p.quad_to(92.0, 42.0, 92.0, 56.0);
                } else if open {
                    p.line_to(25.0, 30.0);
                    p.quad_to(22.0, 23.0, 29.0, 20.0);
                    p.quad_to(35.0, 18.0, 38.0, 25.0);
                    p.line_to(47.0, 46.0);
                    p.line_to(45.0, 20.0);
                    p.quad_to(45.0, 13.0, 52.0, 13.0);
                    p.quad_to(59.0, 13.0, 59.0, 20.0);
                    p.line_to(60.0, 44.0);
                    p.line_to(65.0, 24.0);
                    p.quad_to(67.0, 16.0, 74.0, 18.0);
                    p.quad_to(80.0, 20.0, 78.0, 28.0);
                    p.line_to(75.0, 50.0);
                    p.line_to(84.0, 37.0);
                    p.quad_to(88.0, 31.0, 94.0, 35.0);
                    p.quad_to(99.0, 38.0, 96.0, 46.0);
                    p.line_to(92.0, 58.0);
                } else {
                    p.line_to(34.0, 42.0);
                    p.quad_to(34.0, 29.0, 49.0, 34.0);
                    p.quad_to(57.0, 26.0, 64.0, 34.0);
                    p.quad_to(74.0, 30.0, 79.0, 39.0);
                    p.quad_to(92.0, 35.0, 92.0, 52.0);
                }
                p.quad_to(92.0, cuff - 12.0, 80.0, cuff);
                p.quad_to(82.0, cuff + 2.0, 82.0, cuff + 6.0);
                p.quad_to(82.0, cuff + 12.0, 76.0, cuff + 12.0);
                p.line_to(45.0, cuff + 12.0);
                p.quad_to(39.0, cuff + 12.0, 39.0, cuff + 6.0);
                p.quad_to(39.0, cuff + 2.0, 41.0, cuff);
                p.close();
            };
            let mut p = PathPen::new(cr);
            build_hand(&mut p);
            set_rgb(cr, edge);
            cr.set_line_width(2.0 * rim_width);
            let _ = cr.stroke_preserve();
            set_rgb(cr, if dark_hand { dark } else { WHITE });
            let _ = cr.fill();
            if theme.is_some() {
                let _ = cr.save();
                let mut clip_p = PathPen::new(cr);
                build_hand(&mut clip_p);
                cr.clip();
                set_rgb(cr, ink);
                cr.rectangle(39.0, cuff, 43.0, 12.0);
                let _ = cr.fill();
                let _ = cr.restore();
            }
            cr.new_path();
            cr.move_to(41.0, cuff);
            cr.line_to(80.0, cuff);
            if !open {
                for (x, y) in [
                    (49.0, if pointing { 39.0 } else { 34.0 }),
                    (64.0, if pointing { 40.0 } else { 34.0 }),
                    (79.0, if pointing { 45.0 } else { 39.0 }),
                ] {
                    cr.move_to(x, y);
                    cr.line_to(x + 0.5, y + if pointing { 9.0 } else { 13.0 });
                }
            }
            set_rgb(cr, edge);
            cr.set_line_width(rim_width);
            let _ = cr.stroke();
            if matches!(theme, Some(Theme::Puppy | Theme::Rabbit)) {
                set_rgb(cr, accent);
                for (x, y, r) in [
                    (61.0, 68.0, 6.0),
                    (53.0, 60.0, 3.0),
                    (61.0, 56.0, 3.0),
                    (69.0, 60.0, 3.0),
                ] {
                    cr.new_path();
                    cr.arc(x, y, r, 0.0, TAU);
                    let _ = cr.fill();
                }
            }
        }
    }
}

fn draw_system_arrow(cr: &Context) {
    // Classic macOS-proportion pointer on the 112×112 grid with tip at (24, 14).
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    let mut p = PathPen::new(cr);
    p.move_to(24.0, 14.0);
    p.line_to(24.0, 86.0);
    p.line_to(42.0, 70.0);
    p.line_to(56.0, 100.0);
    p.line_to(69.0, 94.0);
    p.line_to(55.0, 64.0);
    p.line_to(80.0, 64.0);
    p.close();
    set_rgb(cr, WHITE);
    cr.set_line_width(7.0);
    let _ = cr.stroke_preserve();
    set_rgb(cr, 0x0B_10_1A);
    let _ = cr.fill();
}

fn draw_system_role(cr: &Context, role: Role) {
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    match role {
        Role::IBeam => {
            let draw = || {
                cr.new_path();
                cr.move_to(56.0, 20.0);
                cr.line_to(56.0, 92.0);
                cr.move_to(42.0, 18.0);
                cr.line_to(70.0, 18.0);
                cr.move_to(42.0, 94.0);
                cr.line_to(70.0, 94.0);
            };
            draw();
            set_rgb(cr, WHITE);
            cr.set_line_width(11.0);
            let _ = cr.stroke();
            draw();
            set_rgb(cr, 0x0B_10_1A);
            cr.set_line_width(5.0);
            let _ = cr.stroke();
        }
        Role::Crosshair => {
            let draw = || {
                cr.new_path();
                cr.move_to(56.0, 16.0);
                cr.line_to(56.0, 96.0);
                cr.move_to(16.0, 56.0);
                cr.line_to(96.0, 56.0);
            };
            draw();
            set_rgb(cr, WHITE);
            cr.set_line_width(11.0);
            let _ = cr.stroke();
            draw();
            set_rgb(cr, 0x0B_10_1A);
            cr.set_line_width(5.0);
            let _ = cr.stroke();
        }
        Role::NotAllowed => {
            let draw = || {
                let mut p = PathPen::new(cr);
                p.ellipse(22.0, 22.0, 68.0, 68.0);
                p.move_to(32.0, 32.0);
                p.line_to(80.0, 80.0);
            };
            draw();
            set_rgb(cr, WHITE);
            cr.set_line_width(15.0);
            let _ = cr.stroke();
            draw();
            set_rgb(cr, 0xD9_2D_20);
            cr.set_line_width(9.0);
            let _ = cr.stroke();
        }
        Role::PointingHand | Role::OpenHand | Role::ClosedHand => {
            draw_role(cr, role, None, true, 0x0B_10_1A);
        }
    }
}

fn box_blur_1d(
    src: &[f32],
    dst: &mut [f32],
    len: usize,
    stride: usize,
    base: usize,
    radius: usize,
) {
    if radius == 0 || len == 0 {
        for i in 0..len {
            dst[base + i * stride] = src[base + i * stride];
        }
        return;
    }
    let norm = 1.0 / (2 * radius + 1) as f32;
    let mut sum = 0.0f32;
    for k in -(radius as isize)..=(radius as isize) {
        let idx = k.clamp(0, len as isize - 1) as usize;
        sum += src[base + idx * stride];
    }
    for i in 0..len {
        dst[base + i * stride] = sum * norm;
        let out_idx = (i as isize - radius as isize).max(0) as usize;
        let in_idx = (i + radius + 1).min(len - 1);
        sum += src[base + in_idx * stride] - src[base + out_idx * stride];
    }
}

fn box_blur_alpha(alpha: &mut [f32], w: usize, h: usize, sigma: f64) {
    if sigma < 0.35 || w == 0 || h == 0 {
        return;
    }
    let radius = (((12.0 * sigma * sigma / 3.0 + 1.0).sqrt() - 1.0) * 0.5)
        .round()
        .max(1.0) as usize;
    let mut tmp = vec![0.0f32; w * h];
    for _ in 0..3 {
        for y in 0..h {
            box_blur_1d(alpha, &mut tmp, w, 1, y * w, radius);
        }
        for x in 0..w {
            box_blur_1d(&tmp, alpha, h, w, x, radius);
        }
    }
}

fn render_with_shadow(
    px: i32,
    logical_size: f64,
    offset_y: f64,
    blur: f64,
    shadow_alpha: f64,
    draw_fn: impl FnOnce(&Context),
) -> ImageSurface {
    let mut fg = ImageSurface::create(Format::ARgb32, px, px).expect("cursor fg surface");
    {
        let cr = Context::new(&fg).expect("cursor fg context");
        let scale = f64::from(px) / logical_size;
        cr.scale(scale, scale);
        draw_fn(&cr);
    }
    fg.flush();
    let w = px as usize;
    let h = px as usize;
    let stride = fg.stride() as usize;
    let fg_bytes = fg.data().expect("cursor fg data").to_vec();
    let scale = f64::from(px) / logical_size;
    let dy = (offset_y * scale).round() as isize;
    let mut alpha = vec![0.0f32; w * h];
    for y in 0..h {
        let src_y = y as isize - dy;
        if !(0..h as isize).contains(&src_y) {
            continue;
        }
        let row = &fg_bytes[src_y as usize * stride..];
        for x in 0..w {
            alpha[y * w + x] = f32::from(row[x * 4 + 3]) / 255.0;
        }
    }
    // Quartz CGContext blur approximates Gaussian sigma = blur * 0.5.
    box_blur_alpha(&mut alpha, w, h, blur * scale * 0.5);
    let mut out = ImageSurface::create(Format::ARgb32, px, px).expect("cursor shadow surface");
    {
        let out_stride = out.stride() as usize;
        let mut out_bytes = out.data().expect("cursor shadow data");
        let sa = shadow_alpha as f32;
        for y in 0..h {
            let row = &mut out_bytes[y * out_stride..];
            for x in 0..w {
                let a = (alpha[y * w + x] * sa * 255.0).round().clamp(0.0, 255.0) as u8;
                row[x * 4] = 0;
                row[x * 4 + 1] = 0;
                row[x * 4 + 2] = 0;
                row[x * 4 + 3] = a;
            }
        }
    }
    out.mark_dirty();
    {
        let cr = Context::new(&out).expect("cursor composite context");
        cr.set_operator(Operator::Over);
        let _ = cr.set_source_surface(&fg, 0.0, 0.0);
        let _ = cr.paint();
    }
    out.flush();
    out
}

fn raw_metrics(kind: &AssetKind) -> ([f64; 2], [f64; 2], u32, f64) {
    match kind {
        AssetKind::SystemArrow => (
            [24.0 / GRID, 14.0 / GRID],
            [GRID, GRID],
            DEFAULT_CLICK_COLOR,
            SCALE_REFERENCE_HEIGHT,
        ),
        AssetKind::SystemRole(role) => {
            let (hx, hy) = match role {
                Role::PointingHand => (42.0 / GRID, 15.0 / GRID),
                _ => (56.0 / GRID, 56.0 / GRID),
            };
            let click = if *role == Role::NotAllowed {
                0xFF6464
            } else {
                DEFAULT_CLICK_COLOR
            };
            ([hx, hy], [GRID, GRID], click, SCALE_REFERENCE_HEIGHT)
        }
        AssetKind::TouchDot => ([0.5, 0.5], [24.0, 24.0], DEFAULT_CLICK_COLOR, 24.0),
        AssetKind::RoundedArrow { .. } => (
            [24.0 / GRID, 16.0 / GRID],
            [GRID, GRID],
            ROUNDED_CLICK_COLOR,
            SCALE_REFERENCE_HEIGHT,
        ),
        AssetKind::Illustrated(theme) => {
            let (_, x, y, ink) = theme.spec();
            (
                [x / GRID, y / GRID],
                [GRID, GRID],
                ink,
                SCALE_REFERENCE_HEIGHT,
            )
        }
        AssetKind::ContextualRole { theme, role, .. } => {
            let (hx, hy) = if *role == Role::PointingHand {
                (42.0 / GRID, 15.0 / GRID)
            } else {
                (56.0 / GRID, 56.0 / GRID)
            };
            let click = theme.map_or(ROUNDED_CLICK_COLOR, |t| t.spec().3);
            ([hx, hy], [GRID, GRID], click, SCALE_REFERENCE_HEIGHT)
        }
    }
}

pub fn render_surface(asset_id: &str, px: i32) -> ImageSurface {
    let kind = parse_kind(asset_id);
    match kind {
        AssetKind::SystemArrow => render_with_shadow(px, GRID, 3.0, 6.0, 0.25, draw_system_arrow),
        AssetKind::SystemRole(role) => {
            render_with_shadow(px, GRID, 3.0, 6.0, 0.25, |cr| draw_system_role(cr, role))
        }
        AssetKind::TouchDot => {
            let surface = ImageSurface::create(Format::ARgb32, px, px).expect("touch dot");
            let shadow = render_with_shadow(px, 24.0, 0.7, 2.4, 0.38, |cr| {
                cr.set_source_rgba(0.72, 0.72, 0.72, 0.88);
                cr.new_path();
                cr.arc(12.0, 12.0, 9.5, 0.0, TAU);
                let _ = cr.fill();
            });
            {
                let cr = Context::new(&surface).expect("touch dot cr");
                let _ = cr.set_source_surface(&shadow, 0.0, 0.0);
                let _ = cr.paint();
                let s = f64::from(px) / 24.0;
                cr.scale(s, s);
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.72);
                cr.set_line_width(1.05);
                cr.new_path();
                cr.arc(12.0, 12.0, 9.5, 0.0, TAU);
                let _ = cr.stroke();
            }
            surface.flush();
            surface
        }
        AssetKind::RoundedArrow { white } => {
            let rim = if white { ROUNDED_NAVY } else { WHITE };
            let fill = if white { WHITE } else { ROUNDED_NAVY };
            let out = render_with_shadow(px, GRID, 5.0, 12.0, 0.27, |cr| {
                cr.translate(24.0, 16.0);
                cr.rotate(-34.0 * PI / 180.0);
                rounded_pointer_path(cr);
                cr.set_line_width(2.0 * ROUNDED_RIM_WIDTH);
                cr.set_line_join(LineJoin::Round);
                set_rgb(cr, rim);
                let _ = cr.fill_preserve();
                let _ = cr.stroke();
            });
            {
                let cr = Context::new(&out).expect("rounded interior cr");
                let s = f64::from(px) / GRID;
                cr.scale(s, s);
                cr.translate(24.0, 16.0);
                cr.rotate(-34.0 * PI / 180.0);
                rounded_pointer_path(&cr);
                set_rgb(&cr, fill);
                let _ = cr.fill();
            }
            out.flush();
            out
        }
        AssetKind::Illustrated(theme) => {
            render_with_shadow(px, GRID, 3.0, 5.0, 0.22, |cr| draw_theme(cr, theme))
        }
        AssetKind::ContextualRole {
            theme,
            white_arrow,
            role,
        } => {
            let accent = theme.map_or(ROUNDED_CLICK_COLOR, |t| t.spec().3);
            render_with_shadow(px, GRID, 5.0, 12.0, 0.27, |cr| {
                draw_role(cr, role, theme, white_arrow, accent)
            })
        }
    }
}

fn measure_visible_bounds(surface: &mut ImageSurface, min_alpha: u8) -> [f64; 4] {
    surface.flush();
    let w = surface.width() as usize;
    let h = surface.height() as usize;
    let stride = surface.stride() as usize;
    let Ok(data) = surface.data() else {
        return [0.0, 0.0, 1.0, 1.0];
    };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
    let mut found = false;
    for y in 0..h {
        let row = &data[y * stride..];
        for x in 0..w {
            if row[x * 4 + 3] > min_alpha {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !found {
        return [0.0, 0.0, 1.0, 1.0];
    }
    [
        min_x as f64 / w as f64,
        min_y as f64 / h as f64,
        (max_x + 1) as f64 / w as f64,
        (max_y + 1) as f64 / h as f64,
    ]
}

struct LocalAsset {
    surface: ImageSurface,
    metrics: AssetMetrics,
}

fn metrics_cache() -> &'static Mutex<HashMap<String, AssetMetrics>> {
    static CACHE: OnceLock<Mutex<HashMap<String, AssetMetrics>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn build_asset(key: &str) -> LocalAsset {
    let kind = parse_kind(key);
    let cache_px = match &kind {
        AssetKind::TouchDot => 96,
        AssetKind::ContextualRole { .. } => 256,
        _ => 384,
    };
    let mut surface = render_surface(key, cache_px);
    let visible_bounds = measure_visible_bounds(&mut surface, 128);
    let (hotspot, intrinsic_size, click_color, mut scale_reference_height) = raw_metrics(&kind);
    if matches!(kind, AssetKind::SystemArrow | AssetKind::SystemRole(_)) {
        let share = match kind {
            AssetKind::SystemRole(Role::ClosedHand) => 0.72,
            AssetKind::SystemRole(Role::NotAllowed) => 0.85,
            _ => 0.92,
        };
        let ink_h = (visible_bounds[3] - visible_bounds[1]).max(0.25);
        scale_reference_height = intrinsic_size[1] * ink_h / share;
    }
    let metrics = AssetMetrics {
        hotspot,
        intrinsic_size,
        click_color,
        scale_reference_height,
        visible_bounds,
    };
    if let Ok(mut guard) = metrics_cache().lock() {
        guard.insert(key.to_owned(), metrics);
    }
    LocalAsset { surface, metrics }
}

pub fn asset_metrics(asset_id: &str) -> AssetMetrics {
    let key = if asset_id == "system.automatic" {
        "system.arrow"
    } else {
        asset_id
    };
    if let Ok(guard) = metrics_cache().lock() {
        if let Some(m) = guard.get(key) {
            return *m;
        }
    }
    build_asset(key).metrics
}

pub fn paint_asset(cr: &Context, asset_id: &str, width: f64, height: f64, alpha: f64) {
    let key = if asset_id == "system.automatic" {
        "system.arrow"
    } else {
        asset_id
    };
    let target = width.max(height).ceil() as i32;
    let draw = |surface: &ImageSurface| {
        let px = f64::from(surface.width());
        let _ = cr.save();
        cr.scale(width / px, height / px);
        let _ = cr.set_source_surface(surface, 0.0, 0.0);
        cr.source().set_filter(cairo::Filter::Bilinear);
        if alpha >= 0.999 {
            let _ = cr.paint();
        } else {
            let _ = cr.paint_with_alpha(alpha.clamp(0.0, 1.0));
        }
        let _ = cr.restore();
    };
    if target > 420 {
        let large = render_surface(key, target.min(1088));
        draw(&large);
        return;
    }
    thread_local! {
        static LOCAL: std::cell::RefCell<HashMap<String, LocalAsset>> = std::cell::RefCell::new(HashMap::new());
    }
    LOCAL.with(|cell| {
        let mut map = cell.borrow_mut();
        let entry = map
            .entry(key.to_owned())
            .or_insert_with(|| build_asset(key));
        draw(&entry.surface);
    });
}

/// Convert premultiplied ARgb32 (native-endian BGRA) into straight-alpha BGRA for GPUI.
fn unpremultiply_bgra(bytes: &[u8], w: usize, h: usize, stride: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = &bytes[y * stride..];
        for x in 0..w {
            let [b, g, r, a] = [row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]];
            if a == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else if a == 255 {
                out.extend_from_slice(&[b, g, r, 255]);
            } else {
                let u =
                    |c: u8| ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8;
                out.extend_from_slice(&[u(b), u(g), u(r), a]);
            }
        }
    }
    out
}

pub fn preview_art(asset_id: &str, size: i32) -> Option<PreviewArt> {
    if size <= 0 || asset_id == "system.hidden" {
        return None;
    }
    let metrics = asset_metrics(asset_id);
    let mut surface = render_surface(asset_id, size);
    surface.flush();
    let stride = surface.stride() as usize;
    let w = size as usize;
    let bytes = {
        let data = surface.data().ok()?;
        unpremultiply_bgra(&data, w, w, stride)
    };
    Some(PreviewArt {
        bytes,
        size: size as u32,
        metrics,
    })
}

/// Convenience helper returning just the straight-alpha BGRA preview bytes.
pub fn preview_image(asset_id: &str, size: i32) -> Option<Vec<u8>> {
    preview_art(asset_id, size).map(|art| art.bytes)
}
