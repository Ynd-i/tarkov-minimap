//! Parse a downloaded drawing without scripting or file / network references.
//! Its triangles are for the picture, its indoor shapes for the zoom in buildings.
use super::mesh::{shapes, Mesh};
use crate::layout::{drawing_rect, Point, Projection, Rect, BUILDING_EDGE};
use roxmltree::{Document, Node};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use tiny_skia as sk;

/// The thickest wall between two rooms of one building, in metres.
const WALL: f32 = 1.0;
/// Places on an outline that tell which building it stands on.
const PROBES: usize = 16;

pub struct Drawing {
    xml: String,
    /// How many metres the drawing is wide, if the map tells.
    metres: Option<f64>,
    pub groups: Vec<(String, Option<String>)>,
    /// The floor of each shape of a building, with no name for the ground.
    rooms: HashMap<String, String>,
}

/// The floor a shape of a building belongs to, or none for other shapes.
fn building_floor<'a>(node: Node, upper: &HashSet<&'a str>) -> Option<&'a str> {
    if !matches!(
        node.tag_name().name(),
        "path" | "rect" | "polygon" | "circle" | "ellipse"
    ) {
        return None;
    }
    let mut building = false;
    let mut floor = "";
    for g in node.ancestors().skip(1).filter(|n| n.has_tag_name("g")) {
        building |= g
            .attribute("class")
            .unwrap_or("")
            .split_ascii_whitespace()
            .any(|s| matches!(s, "building" | "floor" | "structure"));
        if g.parent_element().is_some_and(|p| p.has_tag_name("svg")) {
            floor = ["id", "data-keep-with-group"]
                .iter()
                .find_map(|&a| upper.get(g.attribute(a)?))
                .copied()
                .unwrap_or_default();
        }
    }
    building.then_some(floor)
}

impl Drawing {
    pub fn parse(svg: &str, def: &Value) -> Option<Self> {
        let doc = Document::parse(svg).ok()?;
        let root = doc.root_element();
        if !root.has_tag_name("svg") {
            return None;
        }
        let upper = def["layers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| l["svgLayer"].as_str())
            .collect::<HashSet<_>>();
        let groups = root
            .children()
            .filter(|n| n.has_tag_name("g"))
            .filter_map(|g| {
                let keep = g.attribute("data-keep-with-group").map(str::to_owned);
                Some((g.attribute("id")?.to_owned(), keep))
            })
            .collect();
        let mut rooms = HashMap::new();
        let mut xml = String::with_capacity(svg.len());
        let mut start = 0;
        for n in root.descendants() {
            let Some(floor) = building_floor(n, &upper) else {
                continue;
            };
            if let Some(id) = n.attribute("id") {
                rooms.insert(id.to_owned(), floor.to_owned());
                continue;
            }
            // Give anonymous shapes an id so their computed CSS, geometry
            // and transforms can be read from usvg's resolved tree.
            let id = format!("mm-roof-{}", n.range().start);
            let offset =
                n.range().start + svg[n.range()].find([' ', '\n', '\r', '\t', '/', '>'])?;
            xml.push_str(&svg[start..offset]);
            xml.push_str(&format!(" id=\"{id}\""));
            rooms.insert(id, floor.to_owned());
            start = offset;
        }
        xml.push_str(&svg[start..]);
        let metres = drawing_rect(def).map(|r| r.width() / Projection::new(def).units_per_meter());
        Some(Self {
            xml,
            metres,
            groups,
            rooms,
        })
    }

    /// The resolved shapes of every floor.
    pub fn tree(&self) -> Result<usvg::Tree, usvg::Error> {
        let mut options = usvg::Options::default();
        options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        #[cfg(windows)]
        if self.xml.contains("<text") {
            if let Some(system) = std::env::var_os("SystemRoot") {
                let fonts = std::path::Path::new(&system).join("Fonts");
                let db = options.fontdb_mut();
                for name in [
                    "segoeui.ttf",
                    "segoeuib.ttf",
                    "arial.ttf",
                    "arialbd.ttf",
                    "consola.ttf",
                ] {
                    if let Ok(bytes) = std::fs::read(fonts.join(name)) {
                        db.load_font_data(bytes);
                    }
                }
                db.set_sans_serif_family("Segoe UI");
                db.set_serif_family("Segoe UI");
                db.set_monospace_family("Consolas");
                options.font_family = "Segoe UI".into();
            }
        }
        usvg::Tree::from_str(&self.xml, &options)
    }

    pub fn mesh(&self, tree: &usvg::Tree) -> Mesh {
        shapes::mesh(tree, &self.groups)
    }

    pub fn indoors(&self, tree: &usvg::Tree) -> Indoors {
        let mut hit = Indoors {
            size: tree.size(),
            shapes: Vec::new(),
        };
        hit.walk(tree.root(), &self.rooms);
        if let Some(metres) = self.metres.filter(|m| *m > 0.) {
            hit.join(hit.size.width() / metres as f32);
        }
        hit
    }
}

struct Shape {
    floor: String,
    path: sk::Path,
    winding: sk::FillRule,
    /// One path can hold several buildings, each with its yards as holes.
    outlines: Vec<Outline>,
}

struct Outline {
    points: Vec<sk::Point>,
    bounds: sk::Rect,
    /// The bounds of the building it belongs to, often its own.
    building: sk::Rect,
}

fn outlines(path: &sk::Path) -> Vec<Outline> {
    let mut lines: Vec<Vec<sk::Point>> = vec![];
    for segment in path.segments() {
        if let sk::PathSegment::MoveTo(_) = segment {
            lines.push(vec![]);
        }
        let Some(line) = lines.last_mut() else {
            continue;
        };
        match segment {
            sk::PathSegment::MoveTo(p) | sk::PathSegment::LineTo(p) => line.push(p),
            // The control points are close enough for a view.
            sk::PathSegment::QuadTo(a, p) => line.extend([a, p]),
            sk::PathSegment::CubicTo(a, b, p) => line.extend([a, b, p]),
            sk::PathSegment::Close => {}
        }
    }
    let outline = |points: Vec<_>| {
        let bounds = sk::Rect::from_points(&points)?;
        Some(Outline {
            points,
            bounds,
            building: bounds,
        })
    };
    lines.into_iter().filter_map(outline).collect()
}

fn area(r: &sk::Rect) -> f32 {
    r.width() * r.height()
}

impl Outline {
    fn encloses(&self, x: f32, y: f32) -> bool {
        let b = self.bounds;
        x >= b.left()
            && x <= b.right()
            && y >= b.top()
            && y <= b.bottom()
            && encloses(&self.points, x, y)
    }
}

impl Shape {
    /// The bounds of the building around a point in the filled part.
    fn around(&self, x: f32, y: f32) -> Option<sk::Rect> {
        let b = self.path.bounds();
        if x < b.left() || x > b.right() || y < b.top() || y > b.bottom() {
            return None;
        }
        let mut px = [0; 4];
        let mut target = sk::PixmapMut::from_bytes(&mut px, 1, 1).unwrap();
        let paint = sk::Paint {
            anti_alias: false,
            ..Default::default()
        };
        let tr = sk::Transform::from_translate(0.5 - x, 0.5 - y);
        target.fill_path(&self.path, &paint, self.winding, tr, None);
        if px[3] == 0 {
            return None;
        }
        self.outlines
            .iter()
            .filter(|o| o.encloses(x, y))
            .map(|o| o.building)
            .max_by(|a, b| area(a).total_cmp(&area(b)))
            .or(Some(b))
    }
}

fn encloses(outline: &[sk::Point], x: f32, y: f32) -> bool {
    let ends = outline.iter().cycle().skip(1);
    let crossed = outline
        .iter()
        .zip(ends)
        .filter(|(a, b)| (a.y > y) != (b.y > y) && x < (b.x - a.x) * (y - a.y) / (b.y - a.y) + a.x);
    crossed.count() % 2 == 1
}

pub(super) fn winding(fill: &usvg::Fill) -> sk::FillRule {
    match fill.rule() {
        usvg::FillRule::NonZero => sk::FillRule::Winding,
        usvg::FillRule::EvenOdd => sk::FillRule::EvenOdd,
    }
}

/// Sets of outlines, each known by one of its members.
struct Groups(Vec<usize>);

impl Groups {
    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a] = b;
    }
}

/// A square as wide as a wall, on one floor.
type Cell<'a> = (&'a str, [i32; 2]);

/// Walk along every outline and join it with those that pass within a wall.
fn join_walls(all: &[(&str, &mut Outline)], wall: f32, groups: &mut Groups) {
    let cell = |p: sk::Point| [p.x, p.y].map(|v| (v / wall).floor() as i32);
    let mut passed: HashMap<Cell, Vec<(usize, sk::Point)>> = HashMap::new();
    for (i, (floor, o)) in all.iter().enumerate() {
        let ends = o.points.iter().cycle().skip(1);
        for (&a, &b) in o.points.iter().zip(ends) {
            let steps = (a.distance(b) / wall * 2.).ceil().max(1.);
            for n in 0..steps as usize {
                let part = n as f32 / steps;
                let p = sk::Point::from_xy(a.x + (b.x - a.x) * part, a.y + (b.y - a.y) * part);
                let [x, y] = cell(p);
                for near in (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| [x, y])) {
                    for &(j, q) in passed.get(&(*floor, near)).into_iter().flatten() {
                        if p.distance(q) <= wall {
                            groups.join(i, j);
                        }
                    }
                }
                passed.entry((*floor, [x, y])).or_default().push((i, p));
            }
        }
    }
}

/// Join the outlines of an upper or lower floor that share a building on the ground.
fn join_storeys(all: &[(&str, &mut Outline)], groups: &mut Groups) {
    let mut first: HashMap<(&str, usize), usize> = HashMap::new();
    for (i, (floor, o)) in all.iter().enumerate().filter(|(_, (f, _))| !f.is_empty()) {
        let mut under: HashMap<usize, usize> = HashMap::new();
        for n in 0..PROBES {
            let p = o.points[n * o.points.len() / PROBES];
            let ground = all.iter().enumerate();
            let house = ground
                .filter(|(_, (f, g))| f.is_empty() && g.encloses(p.x, p.y))
                .max_by(|(_, (_, a)), (_, (_, b))| area(&a.bounds).total_cmp(&area(&b.bounds)));
            if let Some((g, _)) = house {
                *under.entry(groups.find(g)).or_default() += 1;
            }
        }
        // Most of it has to stand there. A tunnel can pass below many houses.
        if let Some((&house, _)) = under.iter().find(|(_, &n)| n * 2 > PROBES) {
            groups.join(i, *first.entry((floor, house)).or_insert(i));
        }
    }
}

pub struct Indoors {
    size: sk::Size,
    shapes: Vec<Shape>,
}

impl Indoors {
    fn walk(&mut self, group: &usvg::Group, rooms: &HashMap<String, String>) {
        for node in group.children() {
            match node {
                usvg::Node::Group(g) => self.walk(g, rooms),
                usvg::Node::Path(p) if p.is_visible() => {
                    let Some(floor) = rooms.get(p.id()) else {
                        continue;
                    };
                    let Some(fill) = p.fill().filter(|f| f.opacity().get() > 0.) else {
                        continue;
                    };
                    let Some(path) = p.data().clone().transform(p.abs_transform()) else {
                        continue;
                    };
                    self.shapes.push(Shape {
                        floor: floor.clone(),
                        outlines: outlines(&path),
                        path,
                        winding: winding(fill),
                    });
                }
                _ => {}
            }
        }
    }

    /// A room that is shut off has an outline of its own, like a tiny house. Find
    /// the building it belongs to: the largest one that shows all of it, with only
    /// walls and rooms between them, or on the same building on the ground.
    fn join(&mut self, metre: f32) {
        let (wall, edge) = (WALL * metre, BUILDING_EDGE as f32 * metre);
        let mut all: Vec<(&str, &mut Outline)> = vec![];
        for shape in &mut self.shapes {
            let floor = shape.floor.as_str();
            all.extend(shape.outlines.iter_mut().map(|o| (floor, o)));
        }
        let mut groups = Groups((0..all.len()).collect());
        join_walls(&all, wall, &mut groups);
        join_storeys(&all, &mut groups);
        let mut parts: HashMap<usize, Vec<sk::Rect>> = HashMap::new();
        for (i, (_, o)) in all.iter().enumerate() {
            parts.entry(groups.find(i)).or_default().push(o.bounds);
        }
        for (i, (_, o)) in all.iter_mut().enumerate() {
            let r = o.bounds;
            let shown = parts[&groups.find(i)].iter().filter(|b| {
                r.left() >= b.left() - edge
                    && r.top() >= b.top() - edge
                    && r.right() <= b.right() + edge
                    && r.bottom() <= b.bottom() + edge
            });
            o.building = *shown.max_by(|a, b| area(a).total_cmp(&area(b))).unwrap();
        }
    }

    /// The building around a point on a floor, or on the ground below it. All
    /// coordinates are parts of svgBounds. Test the original vector fills at the
    /// player, independent of resolution or cached zoom levels.
    pub fn around(&self, p: Point, floor: &str) -> Option<Rect> {
        let (w, h) = (self.size.width(), self.size.height());
        let (x, y) = (w * p.x as f32, h * p.y as f32);
        let on = |floor: &str| {
            let shapes = self.shapes.iter().filter(|s| s.floor == floor);
            shapes
                .filter_map(|s| s.around(x, y))
                .max_by(|a, b| area(a).total_cmp(&area(b)))
        };
        let r = on(floor).or_else(|| on(""))?;
        let part = |v: f32, size: f32| f64::from(v / size);
        Some(Rect::new(
            part(r.left(), w),
            part(r.top(), h),
            part(r.right(), w),
            part(r.bottom(), h),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn roofs_exclude_holes_yards_and_other_floors() {
        let def = json!({"layers":[{"svgLayer":"first"}]});
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
        <style>.outline { fill:none;stroke:black }</style>
        <g id="street"><g class="floor" transform="translate(5 5)">
        <path fill-rule="evenodd" d="M0 0h40v40h-40z M10 10h10v10h-10z"/>
        <rect class="outline" x="50" y="0" width="30" height="30"/>
        </g><g class="building" id="hall"><circle id="roof" cx="30" cy="90" r="8" /></g></g>
        <g data-keep-with-group="first" class="structure" id="up"><rect width="100" height="100"/></g>
        </svg>"##;
        let d = Drawing::parse(svg, &def).unwrap();
        assert_eq!(d.groups[1].1.as_deref(), Some("first"));
        let hit = d.indoors(&d.tree().unwrap());
        let at = |x, y, floor| hit.around(Point::new(x, y), floor);
        assert!(at(0.1, 0.1, "").is_some());
        assert!(at(0.3, 0.9, "").is_some());
        assert!(at(0.2, 0.2, "").is_none());
        assert!(at(0.7, 0.2, "").is_none());
        assert!(at(0.9, 0.8, "").is_none());
        // Upstairs the floor counts, and the ground where it has no shape.
        assert_eq!(at(0.9, 0.8, "first"), Some(Rect::new(0., 0., 1., 1.)));
        assert_eq!(at(0.1, 0.1, "other"), at(0.1, 0.1, ""));
    }

    #[test]
    fn finds_the_outline_of_one_building_among_several_in_a_path() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
        <g id="ground" class="building"><path fill-rule="evenodd"
        d="M10 10h20v30h-20z M15 15h10v10h-10z M17 17h4v4h-4z M60 10h30v20h-30z"/></g></svg>"##;
        let d = Drawing::parse(svg, &Value::Null).unwrap();
        let hit = d.indoors(&d.tree().unwrap());
        let at = |x: f64, y: f64| {
            let r = hit.around(Point::new(x / 100., y / 50.), "")?;
            Some([r.x0 * 100., r.y0 * 50., r.x1 * 100., r.y1 * 50.].map(f64::round))
        };
        assert_eq!(at(12., 35.), Some([10., 10., 30., 40.]));
        assert_eq!(
            at(18., 18.),
            Some([10., 10., 30., 40.]),
            "a room in the yard"
        );
        assert_eq!(at(23., 23.), None);
        assert_eq!(at(70., 20.), Some([60., 10., 90., 30.]));
    }

    /// Rooms on a drawing of 100 by 100 m, where one unit is a metre.
    fn plan(ground: &str, up: &str) -> Indoors {
        let def = json!({"bounds":[[0,0],[100,100]],"svgLayer":"ground",
            "layers":[{"svgLayer":"up"}]});
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
            <g id="ground"><g class="building"><path d="{ground}"/></g></g>
            <g id="up"><g class="building"><path d="{up}"/></g></g></svg>"#
        );
        let d = Drawing::parse(&svg, &def).unwrap();
        d.indoors(&d.tree().unwrap())
    }

    fn around(hit: &Indoors, x: f64, y: f64, floor: &str) -> Option<[f64; 4]> {
        let r = hit.around(Point::new(x / 100., y / 100.), floor)?;
        Some([r.x0, r.y0, r.x1, r.y1].map(|v| (v * 1000.).round() / 10.))
    }

    #[test]
    fn a_room_behind_a_wall_belongs_to_the_building_that_shows_it() {
        // A hall with a corner cut out. In the corner are two rooms in a row behind
        // thin walls and a shed that stands alone. A house shares the east wall.
        let hall = "M10 10h40v20h-20v20h-20z";
        let rooms = "M30.4 30.4h6v6h-6zM36.8 30.8h6v6h-6zM45 45h4v4h-4zM50.3 10h20v20h-20z";
        let hit = plan(&format!("{hall}{rooms}"), "");
        let all = Some([10., 10., 50., 50.]);
        for (x, y, name) in [
            (20., 20., "hall"),
            (33., 33., "first room"),
            (40., 33., "second room"),
        ] {
            assert_eq!(around(&hit, x, y, ""), all, "{name}");
        }
        assert_eq!(around(&hit, 47., 47., ""), Some([45., 45., 49., 49.]));
        assert_eq!(around(&hit, 60., 20., ""), Some([50.3, 10., 70.3, 30.]));
        assert_eq!(around(&hit, 30.2, 33., ""), None, "in the wall");
    }

    #[test]
    fn a_room_upstairs_belongs_to_the_floor_above_the_same_building() {
        // The upper floor has the outer walls of the hall, but is smaller. One room stands
        // apart in its cut corner, another at the far end. The house next door has its own.
        let hit = plan(
            "M10 10h40v40h-40zM52 10h20v20h-20z",
            "M10 10h20v10h-10v10h-10zM24 24h4v4h-4zM44 44h4v4h-4zM54 12h6v6h-6z",
        );
        let floor = Some([10., 10., 30., 30.]);
        assert_eq!(around(&hit, 20., 15., "up"), floor);
        assert_eq!(around(&hit, 26., 26., "up"), floor);
        assert_eq!(around(&hit, 46., 46., "up"), Some([44., 44., 48., 48.]));
        assert_eq!(around(&hit, 56., 14., "up"), Some([54., 12., 60., 18.]));
        assert_eq!(around(&hit, 20., 15., ""), Some([10., 10., 50., 50.]));
    }
}
