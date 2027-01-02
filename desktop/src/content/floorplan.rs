//! Put the floor plan cut from the local export into the published drawing, or
//! on an empty one where there is none. Land, roads, water, danger zones and
//! stairs stay. Buildings, floors, walls, fences, rocks and trees are replaced
//! by the shapes that also hold the marker.
use crate::layout::{drawing_rect, Point, Projection};
use crate::profile::atomic_write;
use crate::tracking::{
    floorplan, floorplan_source, preset_of, Floor, Plan, Ways, FLOORPLAN_VERSION,
};
use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::{fs, io};

const REPLACED: &[&str] = &[
    "building",
    "structure",
    "floor",
    "wall",
    "fence",
    "rock",
    "trees",
];

/// The published look of a pylon without its class, which would make it a
/// building that the map view zooms in to.
const PYLON: &str = r##"fill="#1a2632""##;

fn has_class(node: Node, names: &[&str]) -> bool {
    let class = node.attribute("class").unwrap_or("");
    class.split_ascii_whitespace().any(|c| names.contains(&c))
}

/// Pylons carry the power lines, which stay.
fn is_pylon(node: Node) -> bool {
    has_class(node, REPLACED) && node.attribute("id").unwrap_or("").starts_with("Powerline")
}

fn replaced(node: Node) -> bool {
    has_class(node, REPLACED) && !is_pylon(node)
}

/// What nothing but walls may hide: the ways between the floors and the line
/// around the playable area.
fn on_top(node: Node) -> bool {
    let id = node.attribute("id").unwrap_or("");
    has_class(node, &["stairs", "map_border"]) || id.starts_with("Ramps")
}

fn paths(style: &str, paths: &[String]) -> String {
    let mut out = String::new();
    if !paths.is_empty() {
        write!(out, "<g {style}>").unwrap();
        for d in paths {
            write!(out, r#"<path d="{d}"/>"#).unwrap();
        }
        out.push_str("</g>");
    }
    out
}

/// Plans are in centimetres of the game's X and Z.
fn transform(def: &Value, view: &str) -> Option<String> {
    let mut view = view.split([' ', ',']).map(|v| v.parse::<f64>().ok());
    let mut number = || view.next()?;
    let [left, top, width, height] = [number()?, number()?, number()?, number()?];
    let area = drawing_rect(def)?;
    let projection = Projection::new(def);
    let at = |x: f64, z: f64| {
        let p = projection.project(x, z);
        Point::new(
            left + (p.x - area.x0) / area.width() * width,
            top + (p.y - area.y0) / area.height() * height,
        )
    };
    let (zero, x, z) = (at(0., 0.), at(0.01, 0.), at(0., 0.01));
    Some(format!(
        "matrix({} {} {} {} {} {})",
        x.x - zero.x,
        x.y - zero.y,
        z.x - zero.x,
        z.y - zero.y,
        zero.x,
        zero.y
    ))
}

/// The published drawings are a little off in place and size. The file has the
/// bounds that fit the game's own walls best, for one version of a drawing.
pub(super) fn correct(def: &mut Value, svg: &str) {
    static FITS: LazyLock<Value> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../data/drawing-fit.json"))
            .expect("bundled drawing corrections")
    });
    let Some(fit) = def["key"].as_str().and_then(|key| FITS.get(key)) else {
        return;
    };
    let published = if def["svgBounds"].is_null() {
        &def["bounds"]
    } else {
        &def["svgBounds"]
    };
    let known = Document::parse(svg)
        .is_ok_and(|doc| doc.root_element().attribute("viewBox") == fit["viewBox"].as_str());
    if known && *published == fit["published"] {
        def["svgBounds"] = fit["svgBounds"].clone();
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    source: String,
    /// The part of the map definition that decides the floors and the land.
    levels: String,
    plan: Plan,
}

fn file(cache: &Path, key: &str) -> PathBuf {
    cache.join("plans").join(format!("{key}.json"))
}

/// The ways one can walk are for searching, so they have a file of their own.
fn ways_file(cache: &Path, key: &str) -> PathBuf {
    file(cache, key).with_extension("ways")
}

pub fn has_ways(cache: &Path, key: &str) -> bool {
    ways_file(cache, key).is_file()
}

/// A line with the version and the definition that they fit, then the ways.
fn save_ways(cache: &Path, def: &Value, ways: &Ways) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(&(FLOORPLAN_VERSION, levels(def)))?;
    bytes.push(b'\n');
    ways.write(&mut bytes)?;
    atomic_write(&ways_file(cache, def["key"].as_str().unwrap_or("")), &bytes)
}

/// Save the ways of a map that a test has drawn.
#[cfg(test)]
pub fn save_drawn(cache: &Path, def: &Value, rows: &[&str], cell: f64) {
    save_ways(cache, def, &Ways::drawn(rows, cell)).unwrap();
}

pub(super) fn load_ways(cache: &Path, def: &Value) -> Option<Ways> {
    let bytes = fs::read(ways_file(cache, def["key"].as_str()?)).ok()?;
    let end = bytes.iter().position(|&b| b == b'\n')?;
    let (version, fits): (u32, String) = serde_json::from_slice(&bytes[..end]).ok()?;
    if version != FLOORPLAN_VERSION || fits != levels(def) {
        return None;
    }
    let ways = Ways::read(&bytes[end + 1..]).ok()?;
    (!ways.is_empty()).then_some(ways)
}

fn levels(def: &Value) -> String {
    let layers = def["layers"].as_array().into_iter().flatten();
    let extents: Vec<_> = layers.map(|l| &l["extents"]).collect();
    let published = def["svgPath"].as_str().is_some_and(|path| !path.is_empty());
    let (bounds, range) = (&def["bounds"], &def["heightRange"]);
    json!([bounds, range, extents, published, def["buildings"]]).to_string()
}

fn saved(cache: &Path, def: &Value) -> Option<Saved> {
    let bytes = fs::read(file(cache, def["key"].as_str()?)).ok()?;
    let saved: Saved = serde_json::from_slice(&bytes).ok()?;
    (saved.version == FLOORPLAN_VERSION && saved.levels == levels(def)).then_some(saved)
}

/// Draw the plan of a map again if the export, the floors or the program have
/// changed. Returns whether there is a new one.
pub fn update_plan(root: &Path, cache: &Path, def: &Value) -> io::Result<bool> {
    let key = def["key"].as_str().unwrap_or("");
    let preset = preset_of(key);
    let source = floorplan_source(root, preset)?;
    if has_ways(cache, key) && saved(cache, def).is_some_and(|saved| saved.source == source) {
        return Ok(false);
    }
    let saved = Saved {
        version: FLOORPLAN_VERSION,
        source,
        levels: levels(def),
        plan: floorplan(root, preset, def)?,
    };
    let file = file(cache, key);
    fs::create_dir_all(file.parent().unwrap())?;
    if let Some(ways) = &saved.plan.ways {
        save_ways(cache, def, ways)?;
    }
    atomic_write(&file, &serde_json::to_vec(&saved)?)?;
    Ok(true)
}

/// The drawing with the saved plan of this map in it, if there is one.
pub(super) fn with_plan(cache: &Path, def: &mut Value, svg: &str) -> Option<String> {
    let plan = saved(cache, def)?.plan;
    if plan.floors.is_empty() {
        return None;
    }
    let mut next = def.clone();
    let svg = compose(svg, &mut next, &plan.floors)?;
    next["storeys"] = plan.storeys.into();
    *def = next;
    Some(svg)
}

/// The saved plan of a map that has no published drawing, on an empty one. One
/// unit is a metre.
pub(super) fn plan_alone(cache: &Path, def: &mut Value) -> Option<String> {
    let area = drawing_rect(def)?;
    let scale = Projection::new(def).units_per_meter();
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {} {}"></svg>"#,
        area.width() / scale,
        area.height() / scale
    );
    let mut next = def.clone();
    // Without a name for the ground, it would show all floors at once.
    next["svgLayer"] = "mm-ground".into();
    next["hasSvg"] = true.into();
    let svg = with_plan(cache, &mut next, &svg)?;
    *def = next;
    Some(svg)
}

/// The combined drawing. Layers that had no group of their own are given one
/// in the definition.
pub fn compose(svg: &str, def: &mut Value, floors: &[Floor]) -> Option<String> {
    let doc = Document::parse(svg).ok()?;
    let root = doc.root_element();
    let transform = transform(def, root.attribute("viewBox")?)?;
    let area = |color: &str, shapes: &[String]| {
        let style = format!(r#"fill="{color}" transform="{transform}""#);
        paths(&style, shapes)
    };
    let line = |color: &str, width: u32, shapes: &[String]| {
        let style = format!(
            r#"fill="none" stroke="{color}" stroke-width="{width}" transform="{transform}""#
        );
        paths(&style, shapes)
    };
    let base = def["svgLayer"].as_str().unwrap_or("").to_owned();
    let mut cuts: Vec<(Range<usize>, String)> = vec![];
    let mut end = String::new();
    for floor in floors {
        let mut name = base.clone();
        let mut own = false;
        if let Some(i) = floor.layer {
            let layer = def["layers"].get_mut(i)?;
            own = layer["svgLayer"].as_str().is_none_or(str::is_empty);
            if own {
                layer["svgLayer"] = format!("mm-floor-{i}").into();
            }
            name = layer["svgLayer"].as_str()?.to_owned();
        }
        let groups: Vec<_> = root
            .children()
            .filter(|n| n.has_tag_name("g"))
            .filter(|n| {
                ["id", "data-keep-with-group"]
                    .iter()
                    .any(|&a| n.attribute(a).is_some_and(|v| !v.is_empty() && v == name))
            })
            .collect();
        let old: Vec<_> = groups.iter().flat_map(Node::children).collect();
        let last = old.iter().rposition(|n| has_class(*n, &["land"]));
        // The lawns of a town leave out the paths between them, which a forest
        // would hide.
        let lawns = last.is_some_and(|i| old[..i].iter().any(|n| has_class(*n, &["cement"])));
        let trees = if lawns { &[] } else { &floor.trees[..] };
        // Roads and danger zones stay visible in a forest and between rocks. Water
        // hides the rocks below it. The sea of Lighthouse comes before the land and
        // does not, so the plan leaves out the rocks in it.
        let mut wild = area("#144043", trees) + &area("#dcd5b6", &floor.rocks);
        if let Some(i) = last {
            let at = old[i].range().end;
            cuts.push((at..at, std::mem::take(&mut wild)));
        }
        // The published rocks stay where there is no land, beyond the border.
        if let Some(land) = old.iter().find(|n| has_class(**n, &["land"])) {
            let mut rocks = String::new();
            for rock in old.iter().filter(|n| n.parent() == land.parent()) {
                if has_class(*rock, &["rock"]) {
                    rocks.push_str(&svg[rock.range()]);
                }
            }
            cuts.push((land.range().start..land.range().start, rocks));
        }
        // The ground of Factory is a floor. It has no land.
        let bare = last.is_none() && floor.layer.is_none();
        let mut top = String::new();
        for group in &groups {
            let whole = replaced(*group);
            for child in group.children().filter(Node::is_element) {
                if on_top(child) {
                    let place = group.attribute("transform").unwrap_or("");
                    let shape = &svg[child.range()];
                    write!(top, r#"<g transform="{place}">{shape}</g>"#).unwrap();
                } else if bare && has_class(child, &["floor"]) {
                    continue;
                } else if !whole && !replaced(child) {
                    if let Some(class) = child.attribute_node("class").filter(|_| is_pylon(child)) {
                        cuts.push((class.range(), PYLON.into()));
                    }
                    continue;
                }
                cuts.push((child.range(), String::new()));
            }
        }
        let id = if !name.is_empty() && (own || groups.is_empty()) {
            format!(r#"id="{name}""#)
        } else {
            format!(
                r#"id="mm-plan-{}" data-keep-with-group="{name}""#,
                floor.layer.map_or(0, |i| i + 1)
            )
        };
        // The map view zooms in below shapes of the class "building".
        let plan = format!(
            r#"<g {id}>{}{wild}<g class="building">{}{}</g>{}{}{top}{}{}</g>"#,
            area("#1f5054", &floor.land),
            area("#8b959d", &floor.indoors),
            area("#34424e", &floor.solid),
            line("#0e161d", 40, &floor.things),
            area("#4d5c68", &floor.things),
            line("#0e161d", 18, &floor.low),
            line("#0e161d", 35, &floor.walls),
        );
        match groups.last() {
            Some(last) => cuts.push((last.range().end..last.range().end, plan)),
            None => end.push_str(&plan),
        }
    }
    let close = svg.rfind("</svg")?;
    cuts.push((close..close, end));
    cuts.sort_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(svg.len());
    let mut from = 0;
    for (range, text) in cuts {
        out.push_str(svg.get(from..range.start)?);
        out.push_str(&text);
        from = range.end;
    }
    out.push_str(&svg[from..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{array, maps::bundled_definitions, DataStore};
    use crate::imagery::vector::Drawing;
    use crate::tracking::bundle_for;
    use tiny_skia::{Pixmap, Transform};

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
        <g id="Ground"><path id="land" d="M0 0h100v100h-100z"/>
        <g id="old" class="building"><path d="M10 10h20v20h-20z"/></g>
        <g id="Powerline" class="structure"><path d="M40 0h10v10h-10z"/></g></g>
        <g id="First" data-keep-with-group="Ground" transform="translate(1 2)">
        <g id="steps" class="stairs"><path d="M52 42h2v2h-2z"/></g>
        <g id="walls" class="wall"><path d="M10 10h20"/></g></g>
        <g id="Up"><g id="attic" class="floor shadow"><path d="M1 1h2v2z"/></g></g>
        </svg>"##;

    fn def() -> Value {
        json!({"key":"yard","transform":[1,50,1,50],"bounds":[[-50,-50],[50,50]],
            "svgLayer":"Ground","layers":[{"svgLayer":"Up"},{"name":"Roof"}]})
    }

    fn room(layer: Option<usize>) -> Floor {
        Floor {
            layer,
            indoors: vec!["M0 0l1000 0 0 1000 -1000 0z".into()],
            walls: vec!["M0 0l1000 0".into()],
            ..Floor::default()
        }
    }

    fn save(cache: &Path, def: &Value, floors: Vec<Floor>) {
        let saved = Saved {
            version: FLOORPLAN_VERSION,
            source: String::new(),
            levels: levels(def),
            plan: Plan {
                floors,
                storeys: vec![],
                ways: None,
            },
        };
        let file = file(cache, def["key"].as_str().unwrap());
        fs::write(file, serde_json::to_vec(&saved).unwrap()).unwrap();
    }

    #[test]
    fn a_plan_replaces_buildings_and_keeps_the_rest_in_order() {
        let mut def = def();
        let floors = [room(None), room(Some(0)), room(Some(1))];
        let svg = compose(SVG, &mut def, &floors).unwrap();
        assert_eq!(def["layers"][0]["svgLayer"], "Up");
        assert_eq!(def["layers"][1]["svgLayer"], "mm-floor-1");
        let doc = Document::parse(&svg).unwrap();
        let find = |id: &str| doc.descendants().find(|n| n.attribute("id") == Some(id));
        for id in ["land", "Powerline"] {
            assert!(find(id).is_some(), "{id}");
        }
        for id in ["old", "walls", "attic"] {
            assert!(find(id).is_none(), "{id}");
        }
        let steps = find("steps").unwrap();
        let place = steps.parent_element().unwrap();
        assert_eq!(place.attribute("transform"), Some("translate(1 2)"));
        let plan = place.parent_element().unwrap();
        assert_eq!(plan.attribute("data-keep-with-group"), Some("Ground"));
        let order: Vec<_> = plan.children().map(|n| n == place).collect();
        assert_eq!(order, [false, true, false]);

        let drawing = Drawing::parse(&svg, &def).unwrap();
        let inside = drawing.indoors(&drawing.tree().unwrap());
        let at = |x, y| inside.around(Point::new(x, y), "");
        let room = at(0.55, 0.45).expect("game X 5, Z 5");
        assert!((room.width() - 0.1).abs() < 1e-6 && (room.x0 - 0.5).abs() < 1e-6);
        assert!(at(0.45, 0.45).is_none());
        assert!(at(0.2, 0.2).is_none(), "the old building");
        assert!(at(0.45, 0.05).is_none(), "a pylon");
        let names: Vec<_> = drawing.groups.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(
            names,
            [
                "Ground",
                "First",
                "mm-plan-0",
                "Up",
                "mm-plan-1",
                "mm-floor-1"
            ]
        );
    }

    #[test]
    fn rooms_and_closed_houses_are_buildings_but_nothing_else_is() {
        let square = |x: i32| vec![format!("M{x} 0l900 0 0 900 -900 0z")];
        let plan = Floor {
            indoors: square(0),
            solid: square(1000),
            land: square(2000),
            trees: square(3000),
            things: square(-1000),
            rocks: square(-2000),
            walls: square(-3000),
            low: square(-4000),
            layer: None,
        };
        let svg = r#"<svg viewBox="0 0 100 100"></svg>"#;
        let svg = compose(svg, &mut def(), &[plan]).unwrap();
        let drawing = Drawing::parse(&svg, &def()).unwrap();
        let inside = drawing.indoors(&drawing.tree().unwrap());
        let found: Vec<_> = (-4..4)
            .filter(|&n| {
                let x = 0.55 + 0.1 * f64::from(n);
                inside.around(Point::new(x, 0.45), "").is_some()
            })
            .collect();
        assert_eq!(found, [0, 1]);
    }

    #[test]
    fn forests_and_rocks_lie_on_the_land_below_water_and_roads() {
        let floor = Floor {
            trees: vec!["M0 0l900 0 0 900z".into()],
            rocks: vec!["M0 0l800 0 0 800z".into()],
            ..room(None)
        };
        let svg = r##"<svg viewBox="0 0 100 100"><g id="Ground">
            <path id="hills" class="land" d="M0 0h9v9z"/><path id="wood" class="trees" d="M0 0h9v9z"/>
            <path id="lake" class="water" d="M0 0h9v9z"/><path id="cliff" class="rock" d="M0 0h9v9z"/>
            <path id="stone" class="rock" d="M0 0h9v9z"/><path id="road" class="cement" d="M0 0h9v9z"/>
            </g></svg>"##;
        let order = |svg: &str, id: &str| -> Vec<String> {
            let doc = Document::parse(svg).unwrap();
            let group = doc.descendants().find(|n| n.attribute("id") == Some(id));
            let children = group.unwrap().children().filter(Node::is_element);
            let name = |n: Node| match n.attribute("id") {
                Some(id) => id.to_owned(),
                None => n.descendants().filter_map(|n| n.attribute("d")).collect(),
            };
            children.map(name).collect()
        };
        let out = compose(svg, &mut def(), &[floor.clone()]).unwrap();
        let (trees, rocks) = (floor.trees[0].as_str(), floor.rocks[0].as_str());
        assert_eq!(
            order(&out, "Ground"),
            ["cliff", "stone", "hills", trees, rocks, "lake", "road"]
        );
        for class in ["land", "water", "cement"] {
            assert!(out.contains(&format!(r#"class="{class}""#)), "{class}");
        }
        // The paths of a town are what its lawns leave open.
        let lawns = r#"<path id="paths" class="cement" d="M0 0h9v9z"/><path id="hills""#;
        let town = svg.replace(r#"<path id="hills""#, lawns);
        let out = compose(&town, &mut def(), &[floor.clone()]).unwrap();
        assert_eq!(
            order(&out, "Ground"),
            ["paths", "cliff", "stone", "hills", rocks, "lake", "road"]
        );
        // Without such places they go below the buildings.
        let out = compose(SVG, &mut def(), &[floor.clone()]).unwrap();
        let below = &order(&out, "mm-plan-0")[..3];
        assert_eq!(below, [trees, rocks, floor.indoors[0].as_str()]);
    }

    #[test]
    fn things_that_overlap_are_filled_and_courtyards_are_not() {
        let two = "M1000 1000l1000 0 0 1000 -1000 0zM1500 1000l1000 0 0 1000 -1000 0z";
        let on_stairs = "M200 200l500 0 0 500 -500 0z";
        let yard = "M-4000 -4000l3000 0 0 3000 -3000 0zM-3000 -3000l0 1000 1000 0 0 -1000z";
        let floor = Floor {
            things: vec![two.into(), on_stairs.into()],
            indoors: vec![yard.into()],
            ..Floor::default()
        };
        let mut def = def();
        let svg = compose(SVG, &mut def, &[floor]).unwrap();
        let drawing = Drawing::parse(&svg, &def).unwrap();
        let mut image = Pixmap::new(100, 100).unwrap();
        let tree = drawing.tree().unwrap();
        resvg::render(&tree, Transform::identity(), &mut image.as_mut());
        // A pixel is a metre.
        let color = |x: i32, z: i32| {
            let at = 4 * ((50 - z) * 100 + 50 + x) as usize;
            [0, 1, 2].map(|n| image.data()[at + n])
        };
        for x in [12, 18, 22] {
            assert_eq!(color(x, 15), [0x4d, 0x5c, 0x68], "{x}");
        }
        assert_eq!(color(-35, -35), [0x8b, 0x95, 0x9d]);
        assert_ne!(color(-25, -25), [0x8b, 0x95, 0x9d]);
        assert_eq!(color(4, 5), [0; 3], "nothing hides the stairs");
    }

    #[test]
    fn the_border_and_ramps_lie_on_the_rooms() {
        let svg = r#"<svg viewBox="0 0 100 100"><g id="Ground">
            <path id="edge" class="map_border" d="M0 0h9v9z"/><g id="Ramps-1"/>
            <path id="rampUp" class="cement" d="M0 0h9v9z"/></g></svg>"#;
        let plan = room(None);
        let out = compose(svg, &mut def(), &[plan.clone()]).unwrap();
        let at = |what: &str| out.find(what).unwrap();
        let rooms = at(&plan.indoors[0]);
        let walls = out.rfind(&plan.walls[0]).unwrap();
        assert!(at("rampUp") < rooms);
        for id in ["edge", "Ramps-1"] {
            assert!((rooms..walls).contains(&at(id)), "{id}");
            assert_eq!(out.matches(id).count(), 1);
        }
    }

    #[test]
    fn a_ground_without_land_keeps_its_floor() {
        let drawing = |land: &str| {
            format!(
                r#"<svg viewBox="0 0 100 100"><g id="Ground">{land}
                <path id="yard" class="floor" d="M0 0h9v9z"/></g>
                <g id="Up"><path id="attic" class="floor" d="M0 0h9v9z"/></g></svg>"#
            )
        };
        let kept = |land: &str| {
            let plan = [room(None), room(Some(0))];
            let out = compose(&drawing(land), &mut def(), &plan).unwrap();
            ["yard", "attic"].map(|id| out.contains(id))
        };
        assert_eq!(kept(""), [true, false]);
        assert_eq!(kept(r#"<path class="land" d="M0 0h9v9z"/>"#), [false; 2]);
    }

    #[test]
    fn a_map_without_a_published_drawing_shows_its_plan() {
        let cache = std::env::temp_dir().join(format!("mm-plan-alone-{}", std::process::id()));
        fs::create_dir_all(cache.join("plans")).unwrap();
        let mut store = DataStore::load(&cache, "en");
        let def = store.def("the-lab").unwrap().clone();
        let plain = store.map_bundle("the-lab", "regular", "");
        assert_eq!(
            (&plain["svg"], &plain["def"]["hasSvg"]),
            (&Value::Null, &json!(false))
        );

        let corner = |i: usize, j: usize| def["bounds"][i][j].as_f64().unwrap();
        let [x, z] = [0, 1].map(|j| (corner(0, j) + corner(1, j)) * 50.0);
        // Centimetres around the middle of the map.
        let square = |r: f64| {
            let (left, back, side) = (x - r, z - r, 2.0 * r);
            vec![format!("M{left} {back}h{side}v{side}h-{side}z")]
        };
        let ground = Floor {
            land: square(4000.0),
            indoors: square(1000.0),
            ..Floor::default()
        };
        let upper = Floor {
            layer: Some(0),
            indoors: square(500.0),
            ..Floor::default()
        };
        let mut published = def.clone();
        published["svgPath"] = "https://example.com/the-lab.svg".into();
        save(&cache, &published, vec![upper.clone()]);
        let bundle = store.map_bundle("the-lab", "regular", "");
        assert_eq!(bundle, plain, "a plan for a published drawing has no land");

        save(&cache, &def, vec![ground, upper]);
        let bundle = store.map_bundle("the-lab", "regular", "");
        assert_eq!(bundle["def"]["hasSvg"], true);
        assert_eq!(bundle["def"]["tilePath"], plain["def"]["tilePath"]);
        let drawing = Drawing::parse(bundle["svg"].as_str().unwrap(), &bundle["def"]).unwrap();
        let names: Vec<_> = drawing.groups.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(names, ["mm-ground", "mm-floor-0"]);
        let rooms = drawing.indoors(&drawing.tree().unwrap());
        let at = |x, floor| rooms.around(Point::new(x, 0.5), floor);
        assert!(at(0.5, "").is_some() && at(0.4, "").is_none());
        assert!(at(0.5, "mm-floor-0").unwrap().width() < at(0.5, "").unwrap().width());

        store.floor_plans = false;
        assert_eq!(store.map_bundle("the-lab", "regular", ""), plain);
        fs::remove_dir_all(cache).unwrap();
    }

    #[test]
    fn the_grid_has_floors_only_with_a_plan() {
        let cache = std::env::temp_dir().join(format!("mm-plan-grid-{}", std::process::id()));
        fs::create_dir_all(cache.join("plans")).unwrap();
        let store = DataStore::load(&cache, "en");
        let def = store.def("end-of-the-line").unwrap();
        let plain = store.map_bundle("end-of-the-line", "regular", "");
        assert_eq!(plain["def"]["layers"], json!([]));
        save(&cache, def, vec![room(None), room(Some(0))]);
        let bundle = store.map_bundle("end-of-the-line", "regular", "");
        assert_eq!(bundle["def"]["layers"][0]["name"], def["layers"][0]["name"]);
        let svg = bundle["svg"].as_str().unwrap();
        assert!(svg.contains("25 m grid"));
        let drawing = Drawing::parse(svg, &bundle["def"]).unwrap();
        let names: Vec<_> = drawing.groups.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(names, ["mm-ground", "mm-floor-0"]);
        fs::remove_dir_all(cache).unwrap();
    }

    #[test]
    fn a_drawing_without_named_floors_takes_a_plan() {
        let mut def = json!({"transform":[1,50,1,50],"bounds":[[-50,-50],[50,50]]});
        let svg = r#"<svg viewBox="0 0 100 100"><g fill="red"/></svg>"#;
        let svg = compose(svg, &mut def, &[room(None)]).unwrap();
        assert!(svg.starts_with(r#"<svg viewBox="0 0 100 100"><g fill="red"/><g id="mm-plan-0""#));
        assert!(svg.ends_with("</g></svg>"));
        assert!(compose("<svg/>", &mut def, &[room(None)]).is_none());
    }

    #[test]
    fn every_map_has_walls_in_the_game() {
        let defs = bundled_definitions();
        assert_eq!(defs.len(), 14);
        for def in defs {
            let key = def["key"].as_str().unwrap();
            assert!(bundle_for(preset_of(key)).is_some(), "{key}");
        }
    }

    #[test]
    fn corrections_apply_only_to_the_drawing_they_were_measured_on() {
        let mut count = 0;
        for def in bundled_definitions() {
            let fits: Value =
                serde_json::from_str(include_str!("../../../data/drawing-fit.json")).unwrap();
            let Some(fit) = fits.get(def["key"].as_str().unwrap()) else {
                continue;
            };
            count += 1;
            let view = fit["viewBox"].as_str().unwrap();
            let svg = format!(r#"<svg viewBox="{view}"/>"#);
            let mut next = def.clone();
            correct(&mut next, &svg);
            assert_eq!(next["svgBounds"], fit["svgBounds"], "{}", def["key"]);
            let (old, new) = (drawing_rect(&def).unwrap(), drawing_rect(&next).unwrap());
            for (a, b) in [
                (old.x0, new.x0),
                (old.y0, new.y0),
                (old.x1, new.x1),
                (old.y1, new.y1),
            ] {
                let scale = def["transform"][0].as_f64().unwrap();
                assert!((a - b).abs() / scale < 5.0, "{}", def["key"]);
            }
            let mut next = def.clone();
            correct(&mut next, r#"<svg viewBox="0 0 1 1"/>"#);
            assert_eq!(next, def);
            let mut moved = def.clone();
            moved["svgBounds"] = json!([[0, 0], [1, 1]]);
            let mut next = moved.clone();
            correct(&mut next, &svg);
            assert_eq!(next, moved);
        }
        assert_eq!(count, 10);
    }

    #[test]
    fn saved_plans_are_used_only_while_they_fit_the_map() {
        let cache = std::env::temp_dir().join(format!("mm-plans-{}", std::process::id()));
        fs::create_dir_all(cache.join("svg")).unwrap();
        fs::create_dir_all(cache.join("plans")).unwrap();
        let mut store = DataStore::load(&cache, "en");
        let mut def = store.def("customs").unwrap().clone();
        let path = def["svgPath"].as_str().unwrap();
        let drawing = cache.join("svg").join(path.rsplit('/').next().unwrap());
        fs::write(&drawing, SVG).unwrap();
        let plain = store.map_bundle("customs", "regular", "");
        assert_eq!(plain["svg"], SVG);

        save(&cache, &def, vec![room(None)]);
        let bundle = store.map_bundle("customs", "regular", "");
        assert!(bundle["svg"]
            .as_str()
            .unwrap()
            .contains(&room(None).walls[0]));
        fs::remove_file(&drawing).unwrap();
        let bundle = store.map_bundle("customs", "regular", "");
        assert!(bundle["svg"].is_null(), "wait for the published drawing");
        fs::write(&drawing, SVG).unwrap();
        store.floor_plans = false;
        assert_eq!(store.map_bundle("customs", "regular", ""), plain);
        store.floor_plans = true;
        let plan = file(&cache, "customs");
        let version = |n: u32| format!(r#"{{"version":{n},"#);
        let text = fs::read_to_string(&plan).unwrap();
        let old = text.replace(&version(FLOORPLAN_VERSION), &version(1));
        assert_ne!(old, text);
        fs::write(&plan, old).unwrap();
        assert_eq!(store.map_bundle("customs", "regular", ""), plain);
        def["heightRange"] = json!([0, 1]);
        save(&cache, &def, vec![room(None)]);
        assert_eq!(store.map_bundle("customs", "regular", ""), plain);
        fs::write(plan, "{").unwrap();
        assert_eq!(store.map_bundle("customs", "regular", ""), plain);
        fs::remove_dir_all(cache).unwrap();
    }

    #[test]
    fn a_saved_plan_follows_the_measured_buildings() {
        let mut def = def();
        let published = levels(&def);
        def["buildings"] = json!([{"area":[[0,0],[9,0],[9,9]],"floors":[[-1,0.7],[0,3.9]]}]);
        let measured = levels(&def);
        assert_ne!(measured, published);
        def["buildings"][0]["floors"][1][1] = json!(3.8);
        assert_ne!(levels(&def), measured);

        // The plan is saved with the full definition and used with the bundle's.
        let store = DataStore::load(std::env::temp_dir().join("mm-no-cache"), "en");
        let def = store.def("streets-of-tarkov").unwrap();
        assert!(!array(&def["buildings"]).is_empty());
        let bundle = store.map_bundle("streets-of-tarkov", "regular", "");
        assert_eq!(levels(&bundle["def"]), levels(def));
    }
}
