//! Device independent paint list. The background and all primitives use the
//! same viewport origin. Colors are straight-alpha ARGB and lengths are DIPs.
pub(super) use super::theme::{EDGE, GLASS, MUTED, TEXT};
use super::{Camera, Hud, Point, Rect};
use serde::Serialize;

pub type Color = u32;
pub(super) const QUEST: Color = 0xffffd23f;
pub(super) const TRACKED: Color = 0xfffff3b8;
pub(super) const PMC: Color = 0xff5fe08a;
pub(super) const SCAV: Color = 0xfff0a35e;
pub(super) const SHARED: Color = 0xff6fbcff;
pub(super) const TRANSIT: Color = 0xffc9a6ff;
pub(super) const BAD: Color = 0xffff7b6b;
pub(super) const SPAWN: Color = 0xffff5d73;
pub(super) const BOSS: Color = 0xffd58cff;
pub(super) const PACK: Color = 0xffff9d2e;
pub(super) const ME: Color = 0xff1fc3f5;
pub(super) const WHITE: Color = 0xffffffff;
pub(super) const STALE: Color = 0xffd3dddb;
pub(super) const CHROME: Color = 0xff101b1e;

/// Scale only screen-space symbols. World-space margins and trails still
/// follow the projection, and names and route numbers stay legible.
#[derive(Clone, Copy)]
pub(super) struct MarkerScale {
    pub icon: f64,
    pub label: f64,
}

impl MarkerScale {
    pub fn new(camera: &Camera) -> Self {
        let short = camera.width.min(camera.height);
        let small = ((320. - short) / 100.).clamp(0., 1.);
        let far = ((4. - camera.ppm()) / 2.).clamp(0., 1.);
        let icon = 1. - 0.4 * small * far;
        Self {
            icon,
            label: icon.max(0.9),
        }
    }

    pub fn symbol(self, glyph: &str) -> f64 {
        if glyph.is_empty() {
            self.icon
        } else {
            self.icon.max(0.75)
        }
    }

    pub fn edge_radius(self) -> f64 {
        (9. * self.icon).max(6.)
    }

    pub fn edge_pad(self) -> f64 {
        self.edge_radius() + 6.
    }
}

pub(super) fn fade(color: Color, opacity: f64) -> Color {
    let a = ((color >> 24) as f64 * opacity.clamp(0., 1.)).round() as u32;
    (color & 0x00ff_ffff) | (a << 24)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Font {
    pub size: f64,
    pub weight: u16,
}

impl Font {
    pub const fn new(size: f64, weight: u16) -> Self {
        Self { size, weight }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Stroke {
    pub color: Color,
    pub width: f64,
    /// Painted and empty lengths in DIPs, independent of the stroke width.
    pub dash: Option<[f64; 2]>,
}

impl Stroke {
    pub const fn new(color: Color, width: f64) -> Self {
        Self {
            color,
            width,
            dash: None,
        }
    }

    /// Round ends and corners, for icons. Only a dash has them, so take one that
    /// never ends.
    pub const fn round(color: Color, width: f64) -> Self {
        Self::dashed(color, width, 1000., 0.)
    }

    pub const fn dashed(color: Color, width: f64, on: f64, off: f64) -> Self {
        Self {
            color,
            width,
            dash: Some([on, off]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Paint {
    Path {
        points: Vec<Point>,
        closed: bool,
        fill: Option<Color>,
        stroke: Option<Stroke>,
    },
    /// Drawn with the corners of a squircle.
    Rect {
        rect: Rect,
        radius: f64,
        fill: Option<Color>,
        stroke: Option<Stroke>,
    },
    Circle {
        center: Point,
        radius: f64,
        fill: Option<Color>,
        stroke: Option<Stroke>,
    },
    /// Single line, centered in both axes.
    Text {
        rect: Rect,
        text: String,
        font: Font,
        color: Color,
        halo: bool,
    },
    /// Clockwise radians from screen +X. The white radial gradient fades from
    /// alpha .62 to .22 at 55% of its radius, then to transparent at the rim.
    Cone {
        center: Point,
        angle: f64,
        half_angle: f64,
        radius: f64,
    },
}

/// How far a squircle's corner reaches along the sides, in radii of a circle that
/// cuts off as much of the corner.
const REACH: f64 = 1.84;

/// The radius with which the corners of a shape as high as this meet.
pub fn full_corner(height: f64) -> f64 {
    height / 2. / REACH
}

/// The outline of a rounded rectangle whose corners bend gently from the side
/// into the curve, as |x|⁴ + |y|⁴ = 1 does, instead of starting a circle at once.
/// None if it has sharp corners or is a pill or a circle, which stay as they are.
pub fn squircle(rect: Rect, radius: f64) -> Option<Vec<Point>> {
    // With four corners this still fits the cache of the renderer.
    const STEPS: u32 = 9;
    let short = rect.width().min(rect.height());
    if radius <= 0. || radius > 0.45 * short {
        return None;
    }
    let reach = (REACH * radius).min(short / 2.);
    let mut points = Vec::with_capacity(4 * (STEPS as usize + 1));
    for (x, y, dx, dy) in [
        (rect.x1, rect.y0, -1., 1.),
        (rect.x1, rect.y1, -1., -1.),
        (rect.x0, rect.y1, 1., -1.),
        (rect.x0, rect.y0, 1., 1.),
    ] {
        for i in 0..=STEPS {
            // Every second corner runs from its upright side to the level one.
            let i = if dx == dy { STEPS - i } else { i };
            let turn = f64::from(i) * std::f64::consts::FRAC_PI_2 / f64::from(STEPS);
            let (sin, cos) = turn.sin_cos();
            let inset = |v: f64| reach * (1. - v.max(0.).sqrt());
            points.push(Point::new(x + dx * inset(sin), y + dy * inset(cos)));
        }
    }
    Some(points)
}

impl Paint {
    pub fn line(points: Vec<Point>, stroke: Stroke) -> Self {
        Self::Path {
            points,
            closed: false,
            fill: None,
            stroke: Some(stroke),
        }
    }

    pub fn polygon(points: Vec<Point>, fill: Option<Color>, stroke: Option<Stroke>) -> Self {
        Self::Path {
            points,
            closed: true,
            fill,
            stroke,
        }
    }

    pub fn label(
        rect: Rect,
        text: impl Into<String>,
        font: Font,
        color: Color,
        halo: bool,
    ) -> Self {
        Self::Text {
            rect,
            text: text.into(),
            font,
            color,
            halo,
        }
    }

    pub fn block(rect: Rect, radius: f64, fill: Color) -> Self {
        Self::Rect {
            rect,
            radius,
            fill: Some(fill),
            stroke: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Action {
    /// The objective, and its place if a right-click ticks off only that.
    Pin(String, Option<String>),
    /// Tick off this objective, or one part of it at the given place.
    Done(String, Option<String>),
    Exit(String),
    Pack,
    Info,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hit {
    pub rect: Rect,
    pub action: Action,
    pub title: String,
    pub detail: String,
    pub tip: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Place,
    Quest,
    Extract,
    Transit,
    Spawn,
    Boss,
    Pack,
    Friend,
    Player,
    Start,
}

/// All map objects, including offscreen ones. Each rectangle is the space
/// occupied by that part of the marker, if drawn.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Marker {
    pub id: String,
    pub kind: Kind,
    pub center: Point,
    pub icon: Option<Rect>,
    pub label: Option<Rect>,
    pub edge: Option<Rect>,
    pub text: String,
    pub edge_text: String,
    pub off_floor: bool,
    pub tracked: bool,
    pub faded: bool,
}

impl Marker {
    pub(super) fn at(id: String, kind: Kind, center: Point, text: String) -> Self {
        Self {
            id,
            kind,
            center,
            text,
            icon: None,
            label: None,
            edge: None,
            edge_text: String::new(),
            off_floor: false,
            tracked: false,
            faded: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Frame {
    pub camera: Option<Camera>,
    pub paint: Vec<Paint>,
    /// What a marker says under the pointer, above the floating controls.
    pub tooltip: Vec<Paint>,
    pub hits: Vec<Hit>,
    pub markers: Vec<Marker>,
    pub hud: Hud,
    /// The objective alert surrounds the whole window, including open panels.
    pub alert: Option<Stroke>,
    /// True if another animation frame is needed before the next timer tick.
    pub animating: bool,
}

impl Frame {
    pub fn alert_border(&self, size: Point) -> Option<Paint> {
        let stroke = self.alert?;
        Some(Paint::Rect {
            rect: Rect::new(0., 0., size.x, size.y).expand(-stroke.width / 2.),
            radius: 0.,
            fill: None,
            stroke: Some(stroke),
        })
    }

    /// A marker under the controls can't be reached.
    pub fn hit(&self, p: Point) -> Option<&Hit> {
        if self.hud.controls.cover(p) {
            return None;
        }
        self.hits.iter().rev().find(|h| h.rect.contains(p))
    }
}

pub(super) type Measure<'a> = dyn FnMut(&str, Font) -> f64 + 'a;

pub(super) fn rotated(at: Point, angle: f64, scale: f64, points: &[(f64, f64)]) -> Vec<Point> {
    let (sin, cos) = angle.sin_cos();
    points
        .iter()
        .map(|(x, y)| at.offset((x * cos - y * sin) * scale, (x * sin + y * cos) * scale))
        .collect()
}

pub(super) fn arrow(center: Point, angle: f64, scale: f64) -> Vec<Point> {
    rotated(
        center,
        angle,
        scale,
        &[(8.5, 0.), (-6., -6.), (-2.5, 0.), (-6., 6.)],
    )
}
