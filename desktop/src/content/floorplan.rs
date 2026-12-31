//! Put the floor plan cut from the local export into the published drawing.
//! Land, roads, water, danger zones and stairs stay. Buildings, floors, walls
//! and fences are replaced by the shapes that also hold the marker.
use super::array;
use crate::layout::{drawing_rect, Point, Projection};
use crate::profile::atomic_write;
use crate::tracking::{floorplan, floorplan_source, Floor, FLOORPLAN_VERSION};
use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::{fs, io};

const REPLACED: &[&str] = &["building", "structure", "floor", "wall", "fence"];

fn has_class(node: Node, names: &[&str]) -> bool {
    let class = node.attribute("class").unwrap_or("");
    class.split_ascii_whitespace().any(|c| names.contains(&c))
}

fn replaced(node: Node) -> bool {
    // Pylons carry the power lines, which stay.
    has_class(node, REPLACED) && !node.attribute("id").unwrap_or("").starts_with("Powerline")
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
    /// The part of the map definition that decides the floors.
    levels: String,
    floors: Vec<Floor>,
}

fn file(cache: &Path, key: &str) -> PathBuf {
    cache.join("plans").join(format!("{key}.json"))
}

fn levels(def: &Value) -> String {
    let layers = def["layers"].as_array().into_iter().flatten();
    let extents: Vec<_> = layers.map(|l| &l["extents"]).collect();
    let mut levels = json!([def["bounds"], def["heightRange"], extents]);
    // A map without measured buildings keeps the plan it already has.
    if !array(&def["buildings"]).is_empty() {
        let parts = levels.as_array_mut().unwrap();
        parts.push(def["buildings"].clone());
    }
    levels.to_string()
}

fn saved(cache: &Path, def: &Value) -> Option<Saved> {
    let bytes = fs::read(file(cache, def["key"].as_str()?)).ok()?;
    let plan: Saved = serde_json::from_slice(&bytes).ok()?;
    (plan.version == FLOORPLAN_VERSION && plan.levels == levels(def)).then_some(plan)
}

/// Draw the plan of a map again if the export, the floors or the program have
/// changed. Returns whether there is a new one.
pub fn update_plan(root: &Path, cache: &Path, def: &Value) -> io::Result<bool> {
    let key = def["key"].as_str().unwrap_or("");
    let preset = match key {
        "end-of-the-line" => "end-of-line",
        key => key,
    };
    let source = floorplan_source(root, preset)?;
    if saved(cache, def).is_some_and(|plan| plan.source == source) {
        return Ok(false);
    }
    let plan = Saved {
        version: FLOORPLAN_VERSION,
        source,
        levels: levels(def),
        floors: floorplan(root, preset, def)?,
    };
    let file = file(cache, key);
    fs::create_dir_all(file.parent().unwrap())?;
    atomic_write(&file, &serde_json::to_vec(&plan)?)?;
    Ok(true)
}

/// The drawing with the saved plan of this map in it, if there is one.
pub(super) fn with_plan(cache: &Path, def: &mut Value, svg: &str) -> Option<String> {
    let plan = saved(cache, def)?;
    if plan.floors.is_empty() {
        return None;
    }
    let mut next = def.clone();
    let svg = compose(svg, &mut next, &plan.floors)?;
    *def = next;
    Some(svg)
}

/// The combined drawing. Layers that had no group of their own are given one
/// in the definition.
pub fn compose(svg: &str, def: &mut Value, floors: &[Floor]) -> Option<String> {
    let doc = Document::parse(svg).ok()?;
    let root = doc.root_element();
    let transform = transform(def, root.attribute("viewBox")?)?;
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
        let mut stairs = String::new();
        for group in &groups {
            let whole = replaced(*group);
            for child in group.children().filter(Node::is_element) {
                if has_class(child, &["stairs"]) {
                    let place = group.attribute("transform").unwrap_or("");
                    let shape = &svg[child.range()];
                    write!(stairs, r#"<g transform="{place}">{shape}</g>"#).unwrap();
                } else if !whole && !replaced(child) {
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
            r#"<g {id}><g transform="{transform}">{}<g class="building">{}</g></g>{stairs}<g transform="{transform}">{}{}</g></g>"#,
            paths(r##"fill="#34424e" fill-rule="evenodd""##, &floor.solid),
            paths(r##"fill="#8b959d" fill-rule="evenodd""##, &floor.indoors),
            paths(
                r##"fill="none" stroke="#3d4a55" stroke-width="15""##,
                &floor.low
            ),
            paths(
                r##"fill="none" stroke="#0e161d" stroke-width="35""##,
                &floor.walls
            ),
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
    use crate::content::{maps::bundled_definitions, DataStore};
    use crate::imagery::vector::Drawing;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
        <g id="Ground"><path id="land" d="M0 0h100v100h-100z"/>
        <g id="old" class="building"><path d="M10 10h20v20h-20z"/></g>
        <g id="Powerline" class="structure"><path d="M0 0h1v1z"/></g></g>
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
        let inside = drawing.indoors(&drawing.render_tree(&[]).unwrap());
        let at = |x, y| inside.around(Point::new(x, y), "");
        let room = at(0.55, 0.45).expect("game X 5, Z 5");
        assert!((room.width() - 0.1).abs() < 1e-6 && (room.x0 - 0.5).abs() < 1e-6);
        assert!(at(0.45, 0.45).is_none());
        assert!(at(0.2, 0.2).is_none(), "the old building");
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
    fn a_drawing_without_named_floors_takes_a_plan() {
        let mut def = json!({"transform":[1,50,1,50],"bounds":[[-50,-50],[50,50]]});
        let svg = r#"<svg viewBox="0 0 100 100"><g fill="red"/></svg>"#;
        let svg = compose(svg, &mut def, &[room(None)]).unwrap();
        assert!(svg.starts_with(r#"<svg viewBox="0 0 100 100"><g fill="red"/><g id="mm-plan-0""#));
        assert!(svg.ends_with("</g></svg>"));
        assert!(compose("<svg/>", &mut def, &[room(None)]).is_none());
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
        let name = path.rsplit('/').next().unwrap();
        fs::write(cache.join("svg").join(name), SVG).unwrap();
        let plain = store.map_bundle("customs", "regular", "");
        assert_eq!(plain["svg"], SVG);

        let mut plan = Saved {
            version: FLOORPLAN_VERSION,
            source: String::new(),
            levels: levels(&def),
            floors: vec![room(None)],
        };
        let write = |plan: &Saved| {
            fs::write(file(&cache, "customs"), serde_json::to_vec(plan).unwrap()).unwrap();
        };
        write(&plan);
        let bundle = store.map_bundle("customs", "regular", "");
        assert!(bundle["svg"]
            .as_str()
            .unwrap()
            .contains(&room(None).walls[0]));
        store.floor_plans = false;
        assert_eq!(store.map_bundle("customs", "regular", ""), plain);
        store.floor_plans = true;
        def["heightRange"] = json!([0, 1]);
        plan.levels = levels(&def);
        write(&plan);
        assert_eq!(store.map_bundle("customs", "regular", ""), plain);
        fs::write(file(&cache, "customs"), "{").unwrap();
        assert_eq!(store.map_bundle("customs", "regular", ""), plain);
        fs::remove_dir_all(cache).unwrap();
    }

    #[test]
    fn a_saved_plan_follows_the_measured_buildings() {
        let mut def = def();
        // What versions without measured buildings have saved.
        let old = json!([def["bounds"], def["heightRange"], [null, null]]).to_string();
        assert_eq!(levels(&def), old);
        def["buildings"] = json!([]);
        assert_eq!(levels(&def), old);
        def["buildings"] = json!([{"area":[[0,0],[9,0],[9,9]],"floors":[[-1,0.7],[0,3.9]]}]);
        let measured = levels(&def);
        assert_ne!(measured, old);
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
