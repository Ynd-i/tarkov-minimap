//! Game X/Z → map U/V → viewport pixels. A Point carries the two horizontal
//! axes in any of these spaces. Height is separate and never affects projection.
use super::{array, text};
use crate::content::{Building, Buildings};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub(super) fn game(p: &Value) -> Option<Self> {
        Some(Self::new(p["x"].as_f64()?, p["z"].as_f64()?))
    }

    pub(super) fn pair(p: &Value) -> Option<Self> {
        Some(Self::new(p[0].as_f64()?, p[1].as_f64()?))
    }

    pub fn offset(self, x: f64, y: f64) -> Self {
        Self::new(self.x + x, self.y + y)
    }

    pub fn distance(self, p: Self) -> f64 {
        (self.x - p.x).hypot(self.y - p.y)
    }

    pub fn angle_to(self, p: Self) -> f64 {
        (p.y - self.y).atan2(p.x - self.x)
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub const fn new(x0: f64, y0: f64, x1: f64, y1: f64) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub fn at(p: Point, w: f64, h: f64) -> Self {
        Self::new(p.x - w / 2., p.y - h / 2., p.x + w / 2., p.y + h / 2.)
    }

    pub fn width(self) -> f64 {
        self.x1 - self.x0
    }
    pub fn height(self) -> f64 {
        self.y1 - self.y0
    }
    pub fn center(self) -> Point {
        Point::new((self.x0 + self.x1) / 2., (self.y0 + self.y1) / 2.)
    }

    pub fn expand(self, d: f64) -> Self {
        Self::new(self.x0 - d, self.y0 - d, self.x1 + d, self.y1 + d)
    }

    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x0 && p.x <= self.x1 && p.y >= self.y0 && p.y <= self.y1
    }

    pub fn overlaps(self, b: Self) -> bool {
        self.x0 < b.x1 && self.x1 > b.x0 && self.y0 < b.y1 && self.y1 > b.y0
    }

    pub(super) fn enclosing(points: impl IntoIterator<Item = Point>) -> Option<Self> {
        let mut points = points.into_iter();
        let p = points.next()?;
        Some(points.fold(Self::at(p, 0., 0.), |b, p| {
            Self::new(b.x0.min(p.x), b.y0.min(p.y), b.x1.max(p.x), b.y1.max(p.y))
        }))
    }

    pub(super) fn corners(self) -> [Point; 4] {
        [
            Point::new(self.x0, self.y0),
            Point::new(self.x1, self.y0),
            Point::new(self.x0, self.y1),
            Point::new(self.x1, self.y1),
        ]
    }

    fn bounds(value: &Value) -> Option<Self> {
        Self::enclosing([Point::pair(&value[0])?, Point::pair(&value[1])?])
    }
}

/// Where the drawing lies on the map, before rotation and zoom.
pub fn drawing_rect(def: &Value) -> Option<Rect> {
    let bounds = Rect::bounds(&def["svgBounds"]).or_else(|| Rect::bounds(&def["bounds"]))?;
    Some(Projection::new(def).rect_of(bounds))
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Projection {
    sx: f64,
    mx: f64,
    sy: f64,
    my: f64,
    sin: f64,
    cos: f64,
}

impl Projection {
    pub fn new(def: &Value) -> Self {
        let tf = &def["transform"];
        let scale = |i: usize| {
            tf[i]
                .as_f64()
                .filter(|n| n.abs() > f64::EPSILON)
                .unwrap_or(1.)
        };
        let rot = def["coordinateRotation"]
            .as_f64()
            .unwrap_or_default()
            .to_radians();
        let (sin, cos) = rot.sin_cos();
        Self {
            sx: scale(0),
            mx: tf[1].as_f64().unwrap_or_default(),
            sy: scale(2),
            my: tf[3].as_f64().unwrap_or_default(),
            sin,
            cos,
        }
    }

    pub fn units_per_meter(self) -> f64 {
        self.sx.abs()
    }

    pub fn project(self, x: f64, z: f64) -> Point {
        let u = (x * self.cos - z * self.sin) * self.sx + self.mx;
        let v = (x * self.sin + z * self.cos) * -self.sy + self.my;
        Point::new(u, v)
    }

    pub fn unproject(self, p: Point) -> Point {
        let x = (p.x - self.mx) / self.sx;
        let z = (p.y - self.my) / -self.sy;
        Point::new(x * self.cos + z * self.sin, -x * self.sin + z * self.cos)
    }

    pub fn rect_of(self, bounds: Rect) -> Rect {
        Rect::enclosing(bounds.corners().map(|p| self.project(p.x, p.y))).unwrap()
    }

    pub fn heading(self, pos: Point, [x, y, z, w]: [f64; 4]) -> Option<f64> {
        let fx = 2. * (w * y + x * z);
        let fz = 1. - 2. * (x * x + y * y);
        let len = fx.hypot(fz);
        (len >= 1e-6).then(|| self.direction(pos, fx / len, fz / len))
    }

    pub(super) fn direction(self, pos: Point, fx: f64, fz: f64) -> f64 {
        let a = self.project(pos.x, pos.y);
        a.angle_to(self.project(pos.x + fx * 10., pos.y + fz * 10.))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Place {
    pub pos: Point,
    pub height: Option<f64>,
    pub top: f64,
    pub bottom: f64,
}

impl Place {
    pub fn read(value: &Value) -> Option<Self> {
        let pos = Point::game(value)?;
        let height = value["y"].as_f64();
        Some(Self::new(
            pos,
            height,
            value["top"].as_f64(),
            value["bottom"].as_f64(),
        ))
    }
    pub fn new(pos: Point, height: Option<f64>, top: Option<f64>, bottom: Option<f64>) -> Self {
        // The API also uses zero for an unspecified top or bottom.
        let level = |v: Option<f64>| v.filter(|n| *n != 0.).or(height).unwrap_or_default();
        Self {
            pos,
            height,
            top: level(top),
            bottom: level(bottom),
        }
    }
}

#[derive(Debug, PartialEq)]
enum Coverage {
    Full,
    Partial,
}

#[derive(Debug)]
struct Extent {
    low: f64,
    high: f64,
    bounds: Option<Vec<Rect>>,
}

impl Extent {
    fn new(height: &Value, bounds: Option<Vec<Rect>>) -> Self {
        Self {
            low: height[0].as_f64().unwrap_or(f64::NEG_INFINITY),
            high: height[1].as_f64().unwrap_or(f64::INFINITY),
            bounds,
        }
    }

    fn covers(&self, place: Place) -> Option<Coverage> {
        if place.top < self.low || place.bottom >= self.high {
            return None;
        }
        if let Some(bounds) = &self.bounds {
            if !bounds.iter().any(|b| b.contains(place.pos)) {
                return None;
            }
        }
        Some(if place.bottom >= self.low && place.top <= self.high {
            Coverage::Full
        } else {
            Coverage::Partial
        })
    }
}

#[derive(Debug)]
struct Floor {
    name: String,
    svg_group: String,
    tile_path: String,
    extents: Option<Vec<Extent>>,
    bounded: bool,
}

impl Floor {
    fn read(value: &Value) -> Self {
        let extents = value["extents"].as_array().map(|extents| {
            extents
                .iter()
                .map(|ex| {
                    let bounds = ex["bounds"]
                        .as_array()
                        .map(|b| b.iter().filter_map(Rect::bounds).collect());
                    Extent::new(&ex["height"], bounds)
                })
                .collect::<Vec<_>>()
        });
        let bounded = extents
            .as_ref()
            .is_some_and(|v| v.iter().any(|ex| ex.bounds.is_some()));
        Self {
            name: text(&value["name"]).to_owned(),
            svg_group: text(&value["svgLayer"]).to_owned(),
            tile_path: text(&value["tilePath"]).to_owned(),
            extents,
            bounded,
        }
    }

    fn coverage(&self, place: Place) -> Option<Coverage> {
        match &self.extents {
            None => Some(Coverage::Full),
            Some(extents) => extents.iter().find_map(|ex| ex.covers(place)),
        }
    }
}

/// Opacity of each supplied top-level SVG group in document order, and raster layers.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Layers {
    pub groups: Vec<f32>,
    pub base_tiles: Option<String>,
    pub floor_tiles: Option<String>,
    pub dim_base: bool,
}

#[derive(Debug)]
pub(super) struct Map {
    pub projection: Projection,
    pub map_rect: Rect,
    pub svg_rect: Rect,
    pub grid: bool,
    pub has_svg: bool,
    /// Not a plan on an empty drawing.
    published: bool,
    base: Floor,
    floors: Vec<Floor>,
    buildings: Buildings,
    /// The storeys that the published ranges miss, if the drawing is a plan of
    /// the walls.
    storeys: Option<Buildings>,
}

impl Map {
    pub fn read(bundle: &Value) -> Option<Self> {
        let def = &bundle["def"];
        let projection = Projection::new(def);
        let bounds = Rect::bounds(&def["bounds"])?;
        let map_rect = projection.rect_of(bounds);
        if map_rect.width() <= 0. || map_rect.height() <= 0. {
            return None;
        }
        let svg_rect = drawing_rect(def)?;
        let mut base = Floor::read(def);
        base.name = def["layerLabel"]
            .as_str()
            .filter(|v| !v.is_empty())
            .unwrap_or("Ground")
            .to_owned();
        base.extents = Some(vec![Extent::new(&def["heightRange"], Some(vec![bounds]))]);
        let floors = array(&def["layers"]).iter().map(Floor::read).collect();
        Some(Self {
            projection,
            map_rect,
            svg_rect,
            grid: def["grid"] == true,
            has_svg: def["hasSvg"] == true || !text(&bundle["svg"]).is_empty(),
            published: def["hasSvg"] == true && def["svgLayer"] != "mm-ground",
            base,
            floors,
            buildings: Buildings::read(&def["buildings"]),
            storeys: def["storeys"]
                .is_array()
                .then(|| Buildings::read(&def["storeys"])),
        })
    }

    pub fn use_svg(&self, tile_style: bool) -> bool {
        self.has_svg && (!tile_style || self.base.tile_path.is_empty())
    }

    pub fn has_floors(&self) -> bool {
        !self.floors.is_empty()
    }

    pub fn floor_name(&self, idx: i32) -> &str {
        if idx < 0 {
            return &self.base.name;
        }
        self.floors.get(idx as usize).map_or("", |f| &f.name)
    }

    /// The building around a place of known height, if its floors were measured.
    /// From its lowest floor up they replace the published ranges.
    fn building(&self, p: Place) -> Option<&Building> {
        let building = self.buildings.at(p.pos.x, p.pos.y);
        building.filter(|_| p.height.is_some())
    }

    /// The same, or an area with storeys that the published ranges miss.
    fn storeys_at(&self, p: Place) -> Option<&Building> {
        p.height?;
        let missed = || self.storeys.as_ref()?.at(p.pos.x, p.pos.y);
        self.building(p).or_else(missed)
    }

    /// Whether the drawing is a plan of the walls. It shows every room.
    pub fn planned(&self) -> bool {
        self.storeys.is_some()
    }

    pub fn floor_for(&self, p: Place) -> i32 {
        let own = self.storeys_at(p).zip(p.height);
        if let Some(floor) = own.and_then(|(building, y)| building.floor(y)) {
            return floor;
        }
        self.floors
            .iter()
            .position(|f| f.extents.is_some() && f.coverage(p).is_some())
            .map_or(-1, |i| i as i32)
    }

    /// The bounds on the map of the building someone is in.
    pub fn indoors(&self, p: Place) -> Option<Rect> {
        let y = p.height?;
        let building = self.building(p);
        // The drawing tells whether someone on the base floor is inside. Without
        // one, the view would zoom in and out between the decks of a ship.
        match building.and_then(|b| b.floor(y)) {
            Some(floor) if floor < 0 || self.published => {
                let building = building.filter(|_| floor >= 0)?;
                return Some(self.projection.rect_of(building.bounds()));
            }
            _ => {}
        }
        let extents = self.floors.iter().flat_map(|f| f.extents.iter().flatten());
        extents
            .filter(|ex| ex.covers(p).is_some())
            .flat_map(|ex| ex.bounds.iter().flatten())
            .filter(|b| b.contains(p.pos))
            .map(|b| self.projection.rect_of(*b))
            // Parts of a building can overlap. The largest one has the most rooms.
            .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
    }

    /// The group in the drawing of the floor someone is on.
    pub fn drawn_floor(&self, p: Place) -> &str {
        self.floors
            .get(self.floor_for(p) as usize)
            .map_or("", |f| &f.svg_group)
    }

    pub fn visible(&self, floor: i32, mut p: Place) -> bool {
        if let Some(building) = self.storeys_at(p).filter(|b| p.top >= b.lowest()) {
            if building.touches(floor, p.bottom, p.top) {
                return true;
            }
            if p.bottom >= building.lowest() {
                return false;
            }
            // Only the part below the building is left to the published ranges.
            p.top = building.lowest() - 0.01;
        }
        self.visible_as_published(floor, p)
    }

    /// The published labels have heights that fit the published ranges, even
    /// in a building with other floors.
    pub fn visible_as_published(&self, floor: i32, p: Place) -> bool {
        if self.floors.is_empty() {
            return true;
        }
        if self
            .floors
            .iter()
            .enumerate()
            .any(|(i, f)| i as i32 != floor && f.bounded && f.coverage(p) == Some(Coverage::Full))
        {
            return false;
        }
        self.floors
            .get(floor as usize)
            .unwrap_or(&self.base)
            .coverage(p)
            .is_some()
    }

    pub fn layers(&self, idx: i32, use_svg: bool, groups: &[(&str, Option<&str>)]) -> Layers {
        let floor = self.floors.get(idx as usize);
        let mut out = Layers::default();
        let mut svg_floor = None;
        if use_svg {
            let base = self.base.svg_group.as_str();
            let matches =
                |(id, keep): &(&str, Option<&str>), name: &str| *id == name || *keep == Some(name);
            let all_base = base.is_empty() || !groups.iter().any(|g| matches(g, base));
            svg_floor = floor
                .map(|f| f.svg_group.as_str())
                .filter(|name| !name.is_empty() && groups.iter().any(|(id, _)| id == name));
            out.groups = groups
                .iter()
                .map(|g| {
                    if svg_floor.is_some_and(|name| matches(g, name)) {
                        1.
                    } else if !all_base && !matches(g, base) {
                        0.
                    } else if floor.is_some() {
                        0.45
                    } else {
                        1.
                    }
                })
                .collect();
        } else if !self.base.tile_path.is_empty() {
            out.base_tiles = Some(self.base.tile_path.clone());
        }
        if let Some(f) = floor.filter(|f| svg_floor.is_none() && !f.tile_path.is_empty()) {
            out.floor_tiles = Some(f.tile_path.clone());
            out.dim_base = !use_svg;
        }
        out
    }
}
