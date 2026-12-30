//! Resolve API objective locations against every variant drawn by a map.

use super::{array, entries, fields, num, number, round, tenth, text, DataStore, Xz};
use indexmap::IndexSet;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

pub(super) fn plant_time(id: &str) -> Option<f64> {
    static TIMES: LazyLock<Value> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../data/plant-times.json"))
            .expect("bundled planting times")
    });
    TIMES["times"][id].as_f64().filter(|n| *n > 0.0)
}

struct ItemCluster {
    centre: Xz,
    y: f64,
    count: f64,
}

// A shelf or car can have several nearby spawn coordinates. Keep separate
// floors distinct even when their plan views overlap.
fn cluster_points(positions: &[&Value]) -> Vec<Value> {
    const REACH: f64 = 1.5;
    let mut groups: Vec<ItemCluster> = vec![];
    for pos in positions {
        let (Some(x), Some(y), Some(z)) = (pos[0].as_f64(), pos[1].as_f64(), pos[2].as_f64())
        else {
            continue;
        };
        let p = Xz { x, z };
        if let Some(c) = groups
            .iter_mut()
            .find(|c| c.centre.distance(p) <= REACH && (c.y - y).abs() <= REACH)
        {
            c.count += 1.0;
            c.centre.x += (x - c.centre.x) / c.count;
            c.centre.z += (z - c.centre.z) / c.count;
            c.y += (y - c.y) / c.count;
        } else {
            groups.push(ItemCluster {
                centre: p,
                y,
                count: 1.0,
            });
        }
    }
    groups
        .into_iter()
        .map(|g| json!({"x":tenth(g.centre.x),"y":tenth(g.y),"z":tenth(g.centre.z)}))
        .collect()
}

fn objective_for(obj: &Value, ids: &HashSet<&str>, manual_times: &Value) -> Option<Value> {
    let zones: Vec<_> = array(&obj["zones"])
        .iter()
        .filter(|z| ids.contains(text(&z["map"])))
        .collect();
    let locations: Vec<_> = array(&obj["locs"])
        .iter()
        .filter(|l| ids.contains(text(&l["map"])))
        .flat_map(|l| array(&l["pts"]))
        .collect();
    if zones.is_empty()
        && locations.is_empty()
        && !array(&obj["maps"]).iter().any(|id| ids.contains(text(id)))
    {
        return None;
    }
    let mut seen = HashSet::new();
    let points: Vec<_> = zones
        .iter()
        .map(|z| fields(z, &["x", "y", "z", "outline", "top", "bottom"]))
        .chain(cluster_points(&locations))
        .filter(|p| seen.insert(["x", "y", "z"].map(|axis| round(num(&p[axis])) as i64)))
        .collect();

    let mut out = fields(
        obj,
        &[
            "id", "type", "text", "optional", "count", "bring", "qid", "item", "exit", "exitKey",
        ],
    );
    let id = text(&obj["id"]);
    let timed = matches!(text(&obj["type"]), "mark" | "plantItem" | "plantQuestItem");
    let known = obj["plantTime"].as_f64().filter(|n| *n > 0.0).or_else(|| {
        if timed {
            plant_time(id)
        } else {
            None
        }
    });
    if timed {
        if let Some(seconds) = known.or_else(|| manual_times[id].as_f64()) {
            out["plantTime"] = number(seconds);
        }
    }
    out["editableTime"] = (timed && known.is_none() && !points.is_empty()).into();
    out["anyOf"] = (zones.is_empty() && !locations.is_empty()).into();
    out["points"] = Value::Array(points);
    Some(out)
}

impl DataStore {
    pub(super) fn tasks(&self, mode: &str) -> &[Value] {
        self.dataset(mode)
            .map(|d| array(&d["tasks"]))
            .unwrap_or_default()
    }

    pub fn quest_index(&self, mode: &str) -> Value {
        let Some(ds) = self.dataset(mode) else {
            return json!([]);
        };
        let by_id: HashMap<_, _> = entries(&ds["maps"])
            .filter_map(|(_, m)| Some((m["id"].as_str()?, self.key_for_map(m)?)))
            .collect();
        Value::Array(
            self.tasks(mode)
                .iter()
                .map(|t| {
                    let ids = std::iter::once(&t["map"]).chain(
                        array(&t["objectives"])
                            .iter()
                            .flat_map(|o| array(&o["maps"])),
                    );
                    let keys: IndexSet<_> = ids.filter_map(|id| by_id.get(text(id))).collect();
                    let mut quest = fields(
                        t,
                        &[
                            "id",
                            "name",
                            "trader",
                            "level",
                            "kappa",
                            "lightkeeper",
                            "faction",
                        ],
                    );
                    quest["maps"] = json!(keys.into_iter().collect::<Vec<_>>());
                    quest
                })
                .collect(),
        )
    }

    pub(super) fn map_quests(
        &self,
        mode: &str,
        key: &str,
        manual_times: &Value,
        active: Option<&IndexSet<String>>,
    ) -> Vec<Value> {
        let ids: HashSet<_> = self
            .variants(mode, key)
            .into_iter()
            .filter_map(|m| m["id"].as_str())
            .collect();
        if ids.is_empty() {
            return vec![];
        }
        self.tasks(mode)
            .iter()
            .filter(|t| active.is_none_or(|a| a.contains(text(&t["id"]))))
            .filter_map(|t| {
                let objectives: Vec<_> = array(&t["objectives"])
                    .iter()
                    .filter_map(|o| objective_for(o, &ids, manual_times))
                    .collect();
                if objectives.is_empty() {
                    return None;
                }
                let mut quest = fields(t, &["id", "name", "trader", "level", "wiki"]);
                quest["xp"] = number(num(&t["xp"]));
                quest["rep"] = json!(array(&t["rep"]));
                quest["repOwn"] = number(num(&t["repOwn"]));
                quest["objectives"] = Value::Array(objectives);
                Some(quest)
            })
            .collect()
    }
}
