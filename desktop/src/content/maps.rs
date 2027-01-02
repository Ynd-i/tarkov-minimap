//! Map definitions describe drawings. Several API maps can share one drawing
//! while retaining different exits, bosses and player starts.

use super::{array, bosses, entries, exits, fields, floorplan, num, storeys, text, DataStore, Xz};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt::Write;

const GRID: &str = "end-of-the-line";

pub(super) fn definitions(groups: &Value) -> Option<Vec<Value>> {
    let mut defs = vec![];
    for group in array(groups) {
        for m in array(&group["maps"]) {
            if m["projection"] != "interactive"
                || array(&m["transform"]).len() < 4
                || array(&m["bounds"]).len() < 2
                || (text(&m["svgPath"]).is_empty() && text(&m["tilePath"]).is_empty())
            {
                continue;
            }
            let mut def = m.clone();
            def["group"] = group["normalizedName"].clone();
            if text(&def["key"]).is_empty() {
                def["key"] = def["group"].clone();
            }
            if !text(&def["key"]).is_empty() {
                def["buildings"] = storeys::measured(&def);
                defs.push(def);
            }
        }
    }
    if defs.is_empty() {
        return None;
    }
    if !defs
        .iter()
        .any(|d| d["key"] == GRID || array(&d["altMaps"]).iter().any(|a| a == GRID))
    {
        // Each starts just below its largest storey, so that the height of the
        // feet fits as well as that of the camera.
        let floors = [
            ("Catwalks", -15.0, -3.0),
            ("2nd Floor", -3.0, 5.2),
            ("3rd Floor", 5.2, 9.2),
            ("4th Floor", 9.2, 13.3),
            ("5th Floor", 13.3, 17.2),
            ("6th Floor", 17.2, 23.3),
            ("7th Floor", 23.3, 10000.0),
        ];
        let layers =
            floors.map(|(name, low, high)| json!({"name":name,"extents":[{"height":[low, high]}]}));
        defs.push(
            json!({"key":GRID,"group":GRID,"bounds":[[-225,-150],[125,230]],
            "coordinateRotation":180,"transform":[0.64,80,0.64,96],
            "svgLayer":"mm-ground","layers":layers}),
        );
    }
    Some(defs)
}

pub(super) fn bundled_definitions() -> Vec<Value> {
    let groups = serde_json::from_str(include_str!("../../../data/maps.fallback.json"))
        .expect("bundled map definitions");
    definitions(&groups).expect("bundled interactive maps")
}

pub(super) fn is_grid(def: &Value) -> bool {
    def["key"] == GRID && def["svgPath"].is_null() && def["tilePath"].is_null()
}

// End of the Line's fallback projection maps one SVG unit to one metre.
pub(super) fn grid_svg() -> String {
    let (mut fine, mut lines, mut labels) = (String::new(), String::new(), String::new());
    for x in (5..350).step_by(5) {
        write!(fine, "M{x} 0V380").unwrap();
    }
    for z in (5..380).step_by(5) {
        write!(fine, "M0 {z}H350").unwrap();
    }
    for x in (25..350).step_by(25) {
        write!(lines, "M{x} 0V380").unwrap();
        if (125 - x) % 50 == 0 {
            write!(labels, r#"<text x="{x}" y="13">{}</text>"#, 125 - x).unwrap();
        }
    }
    for z in (25..380).step_by(25) {
        write!(lines, "M0 {z}H350").unwrap();
        if z % 50 == 0 {
            write!(labels, r#"<text x="15" y="{}">{}</text>"#, z + 3, z - 150).unwrap();
        }
    }
    format!(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 350 380">"##,
            r##"<rect width="350" height="380" fill="#141e25"/>"##,
            r##"<path d="{}" stroke="#27343c" stroke-width=".175"/>"##,
            r##"<path d="{}" stroke="#384c55" stroke-width=".6"/>"##,
            r##"<path d="M125 0V380M0 150H350" stroke="#56747e" stroke-width=".9"/>"##,
            r##"<g fill="#89a5af" font-family="Consolas, monospace" font-size="8" text-anchor="middle">"##,
            r##"{}<text x="8" y="13">X</text><text x="15" y="367">Z</text></g>"##,
            r##"<path d="M275 349v5h50v-5M300 351v3" fill="none" stroke="#aacabf" stroke-width="1"/>"##,
            r##"<g fill="#aacabf" font-family="Segoe UI, sans-serif" font-size="9">"##,
            r##"<text x="275" y="367">50 m</text><text x="325" y="39" text-anchor="end">25 m grid</text></g></svg>"##
        ),
        fine, lines, labels
    )
}

fn on_map_only(map: &mut Value, def: &Value) {
    let mut corners = array(&def["bounds"]).iter().filter_map(Xz::pair);
    let Some(first) = corners.next() else { return };
    let (mut lo, mut hi) = (first, first);
    for p in corners {
        lo.x = lo.x.min(p.x);
        lo.z = lo.z.min(p.z);
        hi.x = hi.x.max(p.x);
        hi.z = hi.z.max(p.z);
    }
    // Real exits can be just outside the image. Some feeds have also carried
    // other maps' exits hundreds of metres away.
    let slack = 60.0 + 0.05 * (hi.x - lo.x).max(hi.z - lo.z);
    for list in ["extracts", "transits"] {
        if let Some(items) = map[list].as_array_mut() {
            items.retain(|entry| {
                entry.is_object()
                    && Xz::point(entry).is_none_or(|p| {
                        (lo.x - slack..=hi.x + slack).contains(&p.x)
                            && (lo.z - slack..=hi.z + slack).contains(&p.z)
                    })
            });
        }
    }
}

fn fill_factions(map: &mut Value, maps: &Value) {
    if array(&map["extracts"])
        .iter()
        .all(|e| !text(&e["faction"]).is_empty())
    {
        return;
    }
    let key = |e: &Value| text(&e["key"]).trim().to_ascii_lowercase();
    let mut pool: HashMap<_, Vec<_>> = HashMap::new();
    for (_, other) in entries(maps).filter(|(_, m)| m["id"] != map["id"]) {
        for e in array(&other["extracts"]) {
            if let Some(faction) = e["faction"].as_str().filter(|s| !s.is_empty()) {
                pool.entry(key(e)).or_default().push(faction);
            }
        }
    }
    // Some names occur once for PMCs and once for Scavs. Use their original order.
    let mut used = HashMap::new();
    for exit in map["extracts"].as_array_mut().into_iter().flatten() {
        if !text(&exit["faction"]).is_empty() {
            continue;
        }
        let name = key(exit);
        let i = used.entry(name.clone()).or_insert(0usize);
        let faction = pool
            .get(&name)
            .and_then(|list| list.get(*i).or_else(|| list.last()));
        exit["faction"] = faction.copied().unwrap_or("pmc").into();
        *i += 1;
    }
}

pub(super) fn labels(def: &Value) -> Vec<Value> {
    array(&def["labels"])
        .iter()
        .filter_map(|l| {
            if text(&l["text"]).is_empty() || array(&l["position"]).len() < 2 {
                return None;
            }
            let mut label = fields(l, &["text", "top", "bottom"]);
            label["x"] = l["position"][0].clone();
            label["z"] = l["position"][1].clone();
            Some(label)
        })
        .collect()
}

fn drawing(def: &Value) -> Value {
    let layers: Vec<_> = array(&def["layers"])
        .iter()
        .map(|l| {
            json!({
                "name": l["name"], "svgLayer": l["svgLayer"],
                "tilePath": l["tilePath"], "extents": l["extents"]
            })
        })
        .collect();
    let default = |k: &str, fallback: u64| {
        if num(&def[k]) != 0.0 {
            def[k].clone()
        } else {
            fallback.into()
        }
    };
    json!({
        "key": def["key"], "grid": is_grid(def), "transform": def["transform"],
        "coordinateRotation": default("coordinateRotation", 0), "bounds": def["bounds"],
        "svgPath": def["svgPath"], "svgBounds": def["svgBounds"], "svgLayer": def["svgLayer"],
        "heightRange": def["heightRange"], "layerLabel": def["layerLabel"],
        "tilePath": def["tilePath"], "tileSize": default("tileSize", 256),
        "minZoom": default("minZoom", 0), "maxZoom": default("maxZoom", 5),
        "hasSvg": false, "layers": layers, "buildings": def["buildings"], "labels": labels(def)
    })
}

impl DataStore {
    pub fn def(&self, key: &str) -> Option<&Value> {
        self.map_defs.iter().find(|d| d["key"] == key)
    }

    pub(super) fn key_for_map(&self, map: &Value) -> Option<&str> {
        let name = map["normalizedName"].as_str()?;
        self.def(name)
            .or_else(|| {
                self.map_defs
                    .iter()
                    .find(|d| array(&d["altMaps"]).iter().any(|alt| alt == name))
            })
            .or_else(|| {
                self.map_defs
                    .iter()
                    .filter(|d| {
                        name.strip_prefix(text(&d["key"]))
                            .is_some_and(|s| s.starts_with('-'))
                    })
                    .max_by_key(|d| text(&d["key"]).len())
            })
            .and_then(|d| d["key"].as_str())
    }

    pub(super) fn variants(&self, mode: &str, key: &str) -> Vec<&Value> {
        let Some(ds) = self.dataset(mode) else {
            return vec![];
        };
        let mut list: Vec<_> = entries(&ds.maps)
            .map(|(_, m)| m)
            .filter(|m| self.key_for_map(m) == Some(key))
            .collect();
        list.sort_by_key(|m| m["normalizedName"] != key);
        list
    }

    fn resolved(&self, map: &Value) -> Option<Value> {
        let key = self.key_for_map(map)?;
        Some(json!({"key":key,"apiMapId":map["id"]}))
    }

    pub fn resolve_scene(&self, path: &str) -> Option<Value> {
        if path.is_empty() {
            return None;
        }
        let maps = &self.dataset("regular")?.maps;
        if let Some((_, hit)) =
            entries(maps).find(|(_, m)| text(&m["scenePath"]).eq_ignore_ascii_case(path))
        {
            return self.resolved(hit);
        }
        let clean = |s: &str| {
            s.chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase()
        };
        let lower = path.to_ascii_lowercase();
        let name = lower.strip_prefix("maps/").unwrap_or(&lower);
        let name = name.strip_suffix(".bundle").unwrap_or(name);
        let base = clean(name.strip_suffix("_preset").unwrap_or(name));
        let (_, hit) = entries(maps).find(|(_, m)| {
            ["nameId", "normalizedName"]
                .iter()
                .any(|&k| clean(text(&m[k])) == base)
        })?;
        self.resolved(hit)
    }

    pub fn resolve_name_id(&self, name_id: &str) -> Option<Value> {
        if name_id.is_empty() {
            return None;
        }
        let (_, hit) = entries(&self.dataset("regular")?.maps)
            .find(|(_, m)| text(&m["nameId"]).eq_ignore_ascii_case(name_id))?;
        self.resolved(hit)
    }

    pub fn map_name(&self, key: &str) -> String {
        if let Some(name) = self
            .variants("regular", key)
            .first()
            .and_then(|m| m["name"].as_str())
            .filter(|n| !n.is_empty() && !n.ends_with(" Name"))
        {
            return name.to_owned();
        }
        key.split('-')
            .map(|word| {
                let mut chars = word.chars();
                chars
                    .next()
                    .into_iter()
                    .flat_map(char::to_uppercase)
                    .chain(chars)
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn map_list(&self) -> Value {
        let mut maps: Vec<_> = self
            .map_defs
            .iter()
            .map(|d| {
                let key = text(&d["key"]);
                json!({"key":key,"name":self.map_name(key)})
            })
            .collect();
        maps.sort_by(|a, b| super::compare_name(text(&a["name"]), text(&b["name"])));
        Value::Array(maps)
    }

    pub fn map_variant(&self, key: &str, mode: &str, api_map_id: &str) -> Option<Value> {
        let ds = self.dataset(mode)?;
        let def = self.def(key)?;
        let mut first = None;
        let mut with_exits = None;
        for variant in self.variants(mode, key) {
            let mut map = variant.clone();
            on_map_only(&mut map, def);
            let exits = !array(&map["extracts"]).is_empty();
            if map["id"] == api_map_id && (exits || !array(&map["transits"]).is_empty()) {
                with_exits = Some(map);
                break;
            }
            if exits && with_exits.is_none() {
                with_exits = Some(map);
            } else if first.is_none() {
                first = Some(map);
            }
        }
        let mut map = with_exits.or(first)?;
        fill_factions(&mut map, &ds.maps);
        Some(map)
    }

    pub fn raid_rules(&self, key: &str, mode: &str, api_map_id: &str) -> Option<Value> {
        let map = self.map_variant(key, mode, api_map_id)?;
        let name_id = text(&map["nameId"]).to_ascii_lowercase();
        let rules = exits::rules_for(&name_id);
        let sided = entries(&rules["exits"]).any(|(_, r)| !array(&r["entry"]).is_empty());
        let sides: Vec<_> = entries(&rules["zones"])
            .filter(|_| sided)
            .map(|(zone, _)| zone)
            .collect();
        Some(json!({
            "rules": rules, "sides": sides, "nameId": name_id,
            "extracts": array(&map["extracts"]), "transits": array(&map["transits"]),
            "hazards": array(&map["hazards"]), "locks": array(&map["locks"]),
            "spawns": exits::map_spawns(&map["spawns"], rules)
        }))
    }

    /// A download may finish after the map or route preview has changed.
    /// Read the current definition's file only if this bundle still needs it.
    pub fn attach_drawing(&self, bundle: &mut Value, key: &str) -> bool {
        if bundle["key"] != key || bundle["svg"].is_string() {
            return false;
        }
        let Some(svg) = self.def(key).and_then(|def| self.cached_svg(def)) else {
            return false;
        };
        self.set_drawing(bundle, svg);
        true
    }

    fn set_drawing(&self, bundle: &mut Value, svg: String) {
        let def = &mut bundle["def"];
        def["hasSvg"] = true.into();
        floorplan::correct(def, &svg);
        let plan = if self.floor_plans {
            floorplan::with_plan(&self.cache_dir, def, &svg)
        } else {
            None
        };
        if plan.is_none() && def["grid"] == true {
            // Its floors are only in the plan.
            def["layers"] = json!([]);
        }
        bundle["svg"] = plan.unwrap_or(svg).into();
    }

    pub fn map_bundle(&self, key: &str, mode: &str, api_map_id: &str) -> Value {
        let Some(def) = self.def(key) else {
            return Value::Null;
        };
        let chosen = self.map_variant(key, mode, api_map_id).unwrap_or_default();
        let maps = self
            .dataset(mode)
            .map(|ds| &ds.maps)
            .unwrap_or(&Value::Null);
        let variant = &maps[api_map_id];
        // A variant without exits can borrow another variant's exits while
        // keeping its own bosses and starts.
        let source = if self.key_for_map(variant) == Some(key) {
            variant
        } else {
            &chosen
        };
        let name_id = text(&source["nameId"]);
        let rolls = source
            .get("bosses")
            .filter(|v| !v.is_null())
            .unwrap_or_else(|| bosses::fallback(mode, name_id));
        let spawns = exits::map_spawns(&source["spawns"], exits::rules_for(name_id));
        let transits: Vec<_> = array(&chosen["transits"])
            .iter()
            .map(|t| {
                let mut transit = t.clone();
                transit["targetName"] = text(&maps[text(&t["target"])]["name"]).into();
                transit
            })
            .collect();
        let mut bundle = json!({
            "key": key, "name": self.map_name(key),
            "bosses": bosses::places_for_rolls(rolls), "spawns": spawns,
            "def": drawing(def), "svg": null,
            "extracts": array(&chosen["extracts"]), "transits": transits
        });
        if let Some(svg) = self.cached_svg(def) {
            self.set_drawing(&mut bundle, svg);
        } else if self.floor_plans && text(&def["svgPath"]).is_empty() {
            bundle["svg"] = floorplan::plan_alone(&self.cache_dir, &mut bundle["def"]).into();
        }
        bundle
    }
}
