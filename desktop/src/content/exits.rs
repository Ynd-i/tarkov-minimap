//! Spawn-side evidence and static exit rules. Unknown exits stay visible.

mod visibility;
pub use visibility::*;

use super::{array, catalog::BundledMaps, entries, tenth, text, Xz};
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::LazyLock;

pub const SPAWN_S: f64 = 20.0;
pub const LEARN_M: f64 = 30.0;
const SLACK: f64 = 12.0;
const SPEED: f64 = 6.0;

pub fn rules_for(name_id: &str) -> &'static Value {
    static RULES: LazyLock<BundledMaps> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../data/exit-rules.json"))
            .expect("bundled exit rules")
    });
    RULES.get("regular", name_id)
}

pub fn exit_order() -> &'static Value {
    static ORDER: LazyLock<Value> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../data/exit-order.json"))
            .expect("bundled exit order")
    });
    &ORDER
}

fn distances(rules: &Value, pos: Xz) -> Vec<(&str, f64)> {
    let mut list: Vec<_> = entries(&rules["zones"])
        .map(|(zone, points)| {
            let d = array(points)
                .iter()
                .filter_map(Xz::pair)
                .map(|p| pos.distance(p))
                .fold(f64::INFINITY, f64::min);
            (zone.as_str(), d)
        })
        .collect();
    list.sort_by(|a, b| a.1.total_cmp(&b.1));
    list
}

pub fn spawn_side<'a>(rules: &'a Value, pos: &Value, seconds: f64) -> Option<&'a str> {
    let dist = distances(rules, Xz::point(pos)?);
    let reach = SLACK + SPEED * seconds;
    match dist.as_slice() {
        [(zone, _)] => Some(zone),
        [(zone, first), (_, second), ..]
            if seconds >= 0.0 && *first <= reach && *second > reach =>
        {
            Some(zone)
        }
        _ => None,
    }
}

pub fn spawn_guess(rules: &Value, pos: &Value, seconds: f64, learned: &Value) -> Option<Value> {
    let pos = Xz::point(pos)?;
    let dist = distances(rules, pos);
    let &(zone, first) = dist.first()?;
    if dist.len() == 1 {
        return Some(json!({"zone":zone,"how":"spawn"}));
    }
    if !(0.0..=SPAWN_S).contains(&seconds) {
        return None;
    }
    let travel = SPEED * seconds;
    let reach = SLACK + travel;
    let mut nearby = array(learned).iter().filter_map(|p| {
        let name = p["zone"].as_str()?;
        (rules["zones"].get(name).is_some() && pos.distance(Xz::point(p)?) <= LEARN_M.min(reach))
            .then_some(name)
    });
    if let Some(name) = nearby.next() {
        if nearby.all(|other| other == name) {
            return Some(json!({"zone":name,"how":"learned"}));
        }
    }
    let second = dist[1].1;
    if first <= SLACK + SPEED * seconds.min(5.0) && second > reach {
        return Some(json!({"zone":zone,"how":"spawn"}));
    }
    // Even allowing for travel since the start, the next side must be twice
    // as far and at least sixty metres further to infer a likely spawn.
    let (near, far) = (first + travel, second - travel);
    (far >= 2.0 * near && far - near >= 60.0).then(|| json!({"zone":zone,"how":"near"}))
}

fn rule<'a>(rules: &'a Value, key: &str) -> &'a Value {
    &rules["exits"][key.trim().to_ascii_lowercase()]
}

pub fn sides_without(rules: &Value, exit_key: &str) -> Vec<String> {
    let Some(allowed) = rule(rules, exit_key)["entry"].as_array() else {
        return vec![];
    };
    entries(&rules["zones"])
        .filter(|(zone, _)| !allowed.iter().any(|a| a == zone.as_str()))
        .map(|(zone, _)| zone.clone())
        .collect()
}

pub fn exit_usable(rules: &Value, exit_key: &str, side: &str) -> Option<bool> {
    let entry = rule(rules, exit_key);
    if side.is_empty() || entry.is_null() {
        return None;
    }
    Some(
        entry["entry"]
            .as_array()
            .is_none_or(|zones| zones.iter().any(|z| z == side)),
    )
}

pub fn exit_chance(rules: &Value, exit_key: &str) -> Option<f64> {
    rule(rules, exit_key)["chance"].as_f64()
}

pub fn exit_needs(rules: &Value, exit: &Value) -> Option<String> {
    let key = text(&exit["key"]).trim().to_ascii_lowercase();
    let name = text(&exit["name"]).to_ascii_lowercase();
    let needs = text(&rules["exits"][&key]["needs"]);
    Some(
        if !needs.is_empty() {
            needs
        } else if key.contains("secret") {
            "secret"
        } else if name.contains("(flare)") || key.contains("sniper") || key.contains("flare") {
            "flare"
        } else if name.contains("coop")
            || name.contains("co-op")
            || key.contains("coop")
            || key.contains("scav_pmc")
        {
            "coop"
        } else if name.match_indices("v-ex").any(|(i, _)| {
            name.as_bytes()
                .get(i + 4)
                .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_')
        }) {
            "paid"
        } else {
            return None;
        }
        .to_owned(),
    )
}

pub fn is_scav_profile(id: &str, seen: impl IntoIterator<Item = impl AsRef<str>>) -> bool {
    if id.len() != 24 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let Some(base) = u128::from_str_radix(id, 16)
        .ok()
        .and_then(|n| n.checked_sub(1))
    else {
        return false;
    };
    let base = format!("{base:024x}");
    seen.into_iter()
        .any(|other| other.as_ref().eq_ignore_ascii_case(&base))
}

pub fn inside_outline(outline: &Value, x: f64, z: f64) -> bool {
    let points: Option<Vec<_>> = array(outline).iter().map(Xz::pair).collect();
    points.is_some_and(|area| inside(&area, Xz { x, z }))
}

pub(super) fn inside(area: &[Xz], p: Xz) -> bool {
    let [_, _, .., mut b] = *area else {
        return false;
    };
    let mut inside = false;
    for &a in area {
        if (a.z > p.z) != (b.z > p.z) && p.x < (b.x - a.x) * (p.z - a.z) / (b.z - a.z) + a.x {
            inside = !inside;
        }
        b = a;
    }
    inside
}

fn places(zones: IndexMap<&str, Vec<Xz>>, reach: f64) -> Vec<Value> {
    let mut out = vec![];
    for (zone, points) in zones {
        let mut groups: Vec<(Xz, f64)> = vec![];
        for p in points {
            if let Some((sum, n)) = groups.iter_mut().find(|(sum, n)| {
                p.distance(Xz {
                    x: sum.x / n,
                    z: sum.z / n,
                }) <= reach
            }) {
                sum.x += p.x;
                sum.z += p.z;
                *n += 1.0;
            } else {
                groups.push((p, 1.0));
            }
        }
        for (sum, n) in groups {
            out.push(json!({"x":tenth(sum.x/n),"z":tenth(sum.z/n),"zone":zone}));
        }
    }
    out
}

// Unpublished spawns fall back to the known rule set. Published spawns get
// a label only when the exact coordinates belong to a single known side.
pub(super) fn map_spawns(points: &Value, rules: &Value) -> Vec<Value> {
    let zones: IndexMap<_, Vec<_>> = entries(&rules["zones"])
        .map(|(zone, pts)| {
            (
                zone.as_str(),
                array(pts).iter().filter_map(Xz::pair).collect(),
            )
        })
        .collect();
    let Some(points) = points.as_array() else {
        return places(zones, 25.0);
    };
    // Both signs of zero describe the same location.
    let bits = |n: f64| if n == 0.0 { 0 } else { n.to_bits() };
    let key = |p: Xz| (bits(p.x), bits(p.z));
    let mut sides = HashMap::new();
    for (zone, pts) in zones {
        for p in pts {
            let prev = sides.entry(key(p)).or_insert(zone);
            if *prev != zone {
                *prev = "";
            }
        }
    }
    let mut grouped: IndexMap<_, Vec<_>> = IndexMap::new();
    for p in points.iter().filter_map(Xz::pair) {
        let zone = sides.get(&key(p)).copied().unwrap_or("");
        grouped.entry(zone).or_default().push(p);
    }
    places(grouped, 25.0)
}
