//! Parse a downloaded drawing without scripting or file / network references.
//! Keep the spatial index for indoor zoom separate from the chosen floor's pixels.
use super::Pixels;
use resvg::{tiny_skia as sk, usvg};
use roxmltree::{Document, Node};
use serde_json::Value;
use std::collections::HashSet;
use std::ops::Range;

pub struct Drawing {
    xml: String,
    pub groups: Vec<(String, Option<String>)>,
    ranges: Vec<Range<usize>>,
    roofs: HashSet<String>,
}

fn ground_shape(node: Node, upper: &HashSet<&str>) -> bool {
    if !matches!(
        node.tag_name().name(),
        "path" | "rect" | "polygon" | "circle" | "ellipse"
    ) {
        return false;
    }
    let mut building = false;
    for g in node.ancestors().skip(1).filter(|n| n.has_tag_name("g")) {
        building |= g
            .attribute("class")
            .unwrap_or("")
            .split_ascii_whitespace()
            .any(|s| matches!(s, "building" | "floor" | "structure"));
        if g.parent_element().is_some_and(|p| p.has_tag_name("svg"))
            && ["id", "data-keep-with-group"]
                .iter()
                .any(|&a| g.attribute(a).is_some_and(|v| upper.contains(v)))
        {
            return false;
        }
    }
    building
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
        let mut roofs = HashSet::new();
        let mut groups = Vec::new();
        let mut ranges = Vec::new();
        let mut xml = String::with_capacity(svg.len());
        let mut start = 0;
        for child in root.children().filter(Node::is_element) {
            let r = child.range();
            xml.push_str(&svg[start..r.start]);
            let begin = xml.len();
            start = r.start;
            for n in child.descendants().filter(|n| ground_shape(*n, &upper)) {
                if let Some(id) = n.attribute("id") {
                    roofs.insert(id.to_owned());
                } else {
                    // Give anonymous shapes an id so their computed CSS, geometry
                    // and transforms can be read from usvg's resolved tree.
                    let id = format!("mm-roof-{}", n.range().start);
                    let offset =
                        n.range().start + svg[n.range()].find([' ', '\n', '\r', '\t', '/', '>'])?;
                    xml.push_str(&svg[start..offset]);
                    xml.push_str(&format!(" id=\"{id}\""));
                    roofs.insert(id);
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
            roofs,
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
            paths: Vec::new(),
        };
        hit.walk(tree.root(), &self.roofs);
        hit
    }
}

struct Shape {
    path: sk::Path,
    winding: sk::FillRule,
}

pub struct Indoors {
    size: sk::Size,
    paths: Vec<Shape>,
}

impl Indoors {
    fn walk(&mut self, group: &usvg::Group, ids: &HashSet<String>) {
        for node in group.children() {
            match node {
                usvg::Node::Group(g) => self.walk(g, ids),
                usvg::Node::Path(p) if p.is_visible() && ids.contains(p.id()) => {
                    let Some(fill) = p.fill().filter(|f| f.opacity().get() > 0.) else {
                        continue;
                    };
                    let Some(path) = p.data().clone().transform(p.abs_transform()) else {
                        continue;
                    };
                    let winding = match fill.rule() {
                        usvg::FillRule::NonZero => sk::FillRule::Winding,
                        usvg::FillRule::EvenOdd => sk::FillRule::EvenOdd,
                    };
                    self.paths.push(Shape { path, winding });
                }
                _ => {}
            }
        }
    }

    /// Normalized coordinates within svgBounds. Test the original vector
    /// fills at the player, independent of resolution or cached zoom levels.
    pub fn contains(&self, u: f64, v: f64) -> bool {
        let x = self.size.width() * u as f32;
        let y = self.size.height() * v as f32;
        for shape in &self.paths {
            let b = shape.path.bounds();
            if x < b.left() || x > b.right() || y < b.top() || y > b.bottom() {
                continue;
            }
            let mut px = [0; 4];
            let mut target = sk::PixmapMut::from_bytes(&mut px, 1, 1).unwrap();
            let paint = sk::Paint {
                anti_alias: false,
                ..Default::default()
            };
            let tr = sk::Transform::from_translate(0.5 - x, 0.5 - y);
            target.fill_path(&shape.path, &paint, shape.winding, tr, None);
            if px[3] != 0 {
                return true;
            }
        }
        false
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
    resvg::render(tree, transform, &mut buf.as_mut());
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
        assert!(hit.contains(0.1, 0.1));
        assert!(hit.contains(0.3, 0.9));
        assert!(!hit.contains(0.2, 0.2));
        assert!(!hit.contains(0.7, 0.2));
        assert!(!hit.contains(0.9, 0.8));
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
