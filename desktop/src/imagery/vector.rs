//! Parse a downloaded drawing without scripting or file / network references.
//! Keep the spatial index for indoor zoom separate from the chosen floor's pixels.
use super::Pixels;
use crate::layout::{Point, Rect};
use resvg::{tiny_skia as sk, usvg};
use roxmltree::{Document, Node};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

mod tile;

pub(super) const TILE_SIZE: u32 = 256;

pub struct Drawing {
    xml: String,
    pub groups: Vec<(String, Option<String>)>,
    ranges: Vec<Range<usize>>,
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
        let mut rooms = HashMap::new();
        let mut groups = Vec::new();
        let mut ranges = Vec::new();
        let mut xml = String::with_capacity(svg.len());
        let mut start = 0;
        for child in root.children().filter(Node::is_element) {
            let r = child.range();
            xml.push_str(&svg[start..r.start]);
            let begin = xml.len();
            start = r.start;
            for n in child.descendants() {
                let Some(floor) = building_floor(n, &upper) else {
                    continue;
                };
                if let Some(id) = n.attribute("id") {
                    rooms.insert(id.to_owned(), floor.to_owned());
                } else {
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
            }
            xml.push_str(&svg[start..r.end]);
            start = r.end;
            if let Some(id) = child.attribute("id").filter(|_| child.has_tag_name("g")) {
                groups.push((
                    id.to_owned(),
                    child.attribute("data-keep-with-group").map(str::to_owned),
                ));
                ranges.push(begin..xml.len());
            }
        }
        xml.push_str(&svg[start..]);
        Some(Self {
            xml,
            groups,
            ranges,
            rooms,
        })
    }

    pub fn render_tree(&self, opacity: &[f32]) -> Result<usvg::Tree, usvg::Error> {
        let mut chosen = String::with_capacity(self.xml.len());
        let mut prev = 0;
        for (i, r) in self.ranges.iter().enumerate() {
            chosen.push_str(&self.xml[prev..r.start]);
            let alpha = opacity.get(i).copied().unwrap_or(1.);
            if alpha >= 1. {
                chosen.push_str(&self.xml[r.clone()]);
            } else if alpha > 0. {
                chosen.push_str(&format!("<g opacity=\"{alpha}\">"));
                chosen.push_str(&self.xml[r.clone()]);
                chosen.push_str("</g>");
            }
            prev = r.end;
        }
        chosen.push_str(&self.xml[prev..]);
        let mut options = usvg::Options::default();
        options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        #[cfg(windows)]
        if chosen.contains("<text") {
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
        usvg::Tree::from_str(&chosen, &options)
    }

    pub fn indoors(&self, tree: &usvg::Tree) -> Indoors {
        let mut hit = Indoors {
            size: tree.size(),
            shapes: Vec::new(),
        };
        hit.walk(tree.root(), &self.rooms);
        hit
    }
}

struct Shape {
    floor: String,
    path: sk::Path,
    winding: sk::FillRule,
}

impl Shape {
    /// The bounds of the outline around a point in the filled part.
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
        // One path can hold several buildings, each with its yards as holes.
        let mut outlines: Vec<Vec<sk::Point>> = vec![];
        for segment in self.path.segments() {
            if let sk::PathSegment::MoveTo(_) = segment {
                outlines.push(vec![]);
            }
            let Some(outline) = outlines.last_mut() else {
                continue;
            };
            match segment {
                sk::PathSegment::MoveTo(p) | sk::PathSegment::LineTo(p) => outline.push(p),
                // The control points are close enough for a view.
                sk::PathSegment::QuadTo(a, p) => outline.extend([a, p]),
                sk::PathSegment::CubicTo(a, b, p) => outline.extend([a, b, p]),
                sk::PathSegment::Close => {}
            }
        }
        outlines
            .iter()
            .filter(|outline| encloses(outline, x, y))
            .filter_map(|outline| sk::Rect::from_points(outline))
            .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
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

fn winding(fill: &usvg::Fill) -> sk::FillRule {
    match fill.rule() {
        usvg::FillRule::NonZero => sk::FillRule::Winding,
        usvg::FillRule::EvenOdd => sk::FillRule::EvenOdd,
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
                        path,
                        winding: winding(fill),
                    });
                }
                _ => {}
            }
        }
    }

    /// The outline around a point on a floor, or on the ground below it. All
    /// coordinates are parts of svgBounds. Test the original vector fills at the
    /// player, independent of resolution or cached zoom levels.
    pub fn around(&self, p: Point, floor: &str) -> Option<Rect> {
        let (w, h) = (self.size.width(), self.size.height());
        let (x, y) = (w * p.x as f32, h * p.y as f32);
        let on = |floor: &str| {
            let shapes = self.shapes.iter().filter(|s| s.floor == floor);
            shapes
                .filter_map(|s| s.around(x, y))
                .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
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

/// Rasterize only the requested rectangle. All tile origins are relative to
/// the same drawing, including during zoom animations and rotated panning.
pub fn raster(
    tree: &usvg::Tree,
    size: [u32; 2],
    full: [f64; 2],
    origin: [f64; 2],
) -> Option<Pixels> {
    let [width, height] = size;
    if width > 4096 || height > 4096 {
        return None;
    }
    let mut buf = sk::Pixmap::new(width, height)?;
    let transform = sk::Transform::from_row(
        full[0] as f32 / tree.size().width(),
        0.,
        0.,
        full[1] as f32 / tree.size().height(),
        -origin[0] as f32,
        -origin[1] as f32,
    );
    // Leave overview rendering, text, gradients and general SVG effects
    // with resvg. A failed tile attempt may have painted earlier siblings.
    if width > TILE_SIZE
        || height > TILE_SIZE
        || tile::render(tree.root(), transform, &mut buf).is_none()
    {
        buf.fill(sk::Color::TRANSPARENT);
        resvg::render(tree, transform, &mut buf.as_mut());
    }
    let mut bgra = buf.take();
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Pixels {
        width,
        height,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn compare_crop(tree: &usvg::Tree, full: [f64; 2], origin: [f64; 2], fast: bool) {
        let size = [48, 37];
        let ts = sk::Transform::from_row(
            full[0] as f32 / tree.size().width(),
            0.,
            0.,
            full[1] as f32 / tree.size().height(),
            -origin[0] as f32,
            -origin[1] as f32,
        );
        let mut reference = sk::Pixmap::new(size[0], size[1]).unwrap();
        let mut probe = reference.clone();
        assert_eq!(tile::render(tree.root(), ts, &mut probe).is_some(), fast);
        resvg::render(tree, ts, &mut reference.as_mut());
        let actual = raster(tree, size, full, origin).unwrap();
        for (i, p) in reference.pixels().iter().enumerate() {
            assert_eq!(
                &actual.bgra[i * 4..i * 4 + 4],
                &[p.blue(), p.green(), p.red(), p.alpha()],
                "crop {origin:?}, pixel {i}"
            );
        }
    }

    #[test]
    fn adjacent_fractional_crops_match_full_svg_with_shadows_and_strokes() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 200">
        <rect width="300" height="200" fill="#aa2277" fill-opacity=".26"/>
        <path fill="none" stroke="#fefefe" stroke-width="8" stroke-dasharray="4,2" d="M5 10L230 180M0 94H250"/>
        <g transform="translate(2.42 -1.375) rotate(7)" opacity=".74" style="filter:drop-shadow(0 0 2px #000)">
          <path fill="#0077ef" fill-rule="evenodd" d="M0 0L260 190H10Z M80 52h40v40H80Z"/>
          <circle cx="97" cy="85" r="13.2" fill="#6fde66"/>
        </g></svg>"##;
        let tree = Drawing::parse(svg, &Value::Null)
            .unwrap()
            .render_tree(&[])
            .unwrap();
        assert_eq!(tree.filters().len(), 1);
        for x in [72.5, 120.5] {
            for y in [65.75, 102.75] {
                compare_crop(&tree, [411., 236.], [x, y], true);
            }
        }
        // A small blur has unbounded support and stays with resvg.
        compare_crop(&tree, [210., 145.], [42., 26.], false);
    }

    #[test]
    fn dimmed_floors_with_shadows_match_full_svg() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 200">
        <g id="ground"><rect width="300" height="200" fill="#dd3355" fill-opacity=".4"/>
          <g transform="rotate(7)" style="filter:drop-shadow(0 0 2px #000)">
            <path fill="#0077ef" d="M20 5L260 150H30Z"/></g></g>
        <g id="upper"><path fill="none" stroke="#fefefe" stroke-width="3" d="M5 10L230 180"/></g>
        </svg>"##;
        let tree = Drawing::parse(svg, &Value::Null)
            .unwrap()
            .render_tree(&[0.45, 1.])
            .unwrap();
        for origin in [[-20.5, -12.25], [72.5, 65.75], [240., 130.5]] {
            compare_crop(&tree, [411., 274.], origin, true);
        }
    }

    #[test]
    fn fallback_clears_partly_drawn_tiles_before_compositing_a_floor() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 50">
        <linearGradient id="fade"><stop stop-color="#fff"/><stop offset="1"/></linearGradient>
        <rect width="80" height="50" fill="#dd3355" fill-opacity=".4"/>
        <g id="upper" transform="translate(17 3) rotate(22)">
          <rect width="25" height="20" fill="#889911"/>
          <circle cx="14" cy="15" r="11" fill="url(#fade)"/>
        </g></svg>"##;
        let tree = Drawing::parse(svg, &Value::Null)
            .unwrap()
            .render_tree(&[0.45])
            .unwrap();
        compare_crop(&tree, [84., 52.], [-5., -3.5], false);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn transformed_text_uses_original_glyph_positions() {
        #[cfg(target_os = "macos")]
        let font = std::path::PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf");
        #[cfg(windows)]
        let font = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("Fonts/arial.ttf");
        let mut options = usvg::Options::default();
        options
            .fontdb_mut()
            .load_font_data(std::fs::read(font).unwrap());
        let tree = usvg::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
            <g transform="translate(6.75 3) rotate(-12)">
              <text id="label" font-family="Arial" font-size="16" x="6" y="25">Gate</text>
            </g></svg>"#,
            &options,
        )
        .unwrap();
        assert!(matches!(
            tree.node_by_id("label"),
            Some(usvg::Node::Text(_))
        ));
        compare_crop(&tree, [125., 72.], [13.375, 3.5], false);
    }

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
        let hit = d.indoors(&d.render_tree(&[]).unwrap());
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
        let hit = d.indoors(&d.render_tree(&[]).unwrap());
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

    #[test]
    fn compositing_respects_floor_opacity_and_crops() {
        let d = Drawing::parse(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 5">
            <g id="a"><rect width="5" height="5" fill="#ff0000"/></g>
            <g id="b"><rect x="5" width="5" height="5" fill="#0000ff"/></g>
            </svg>"##,
            &Value::Null,
        )
        .unwrap();
        let t = d.render_tree(&[0.5, 0.]).unwrap();
        let p = raster(&t, [8, 4], [100., 50.], [46., 20.]).unwrap();
        assert_eq!(p.bgra[0], 0);
        assert!(p.bgra[2].abs_diff(128) <= 1);
        assert_eq!(p.bgra[3], p.bgra[2]);
        assert_eq!(p.bgra[19], 0);
        assert!(raster(&t, [99999, 1], [1., 1.], [0., 0.]).is_none());
    }
}
