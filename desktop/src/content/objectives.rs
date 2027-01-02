//! Resolve API objective locations against every variant drawn by a map.

use super::{
    catalog::{Objective, Task},
    entries, num, number, round, tenth, DataStore, Xz,
};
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
fn cluster_points(positions: &[&[Option<f64>; 3]]) -> Vec<Value> {
    const REACH: f64 = 1.5;
    let mut groups: Vec<ItemCluster> = vec![];
    for pos in positions {
        let [Some(x), Some(y), Some(z)] = **pos else {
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

fn objective_for(obj: &Objective, ids: &HashSet<&str>, manual_times: &Value) -> Option<Value> {
    let zones: Vec<_> = obj
        .zones
        .iter()
        .filter(|z| ids.contains(z.map.as_deref().unwrap_or_default()))
        .collect();
    let locations: Vec<_> = obj
        .locs
        .iter()
        .filter(|l| ids.contains(l.map.as_deref().unwrap_or_default()))
        .flat_map(|l| &l.pts)
        .collect();
    if zones.is_empty()
        && locations.is_empty()
        && !obj.maps.iter().any(|id| ids.contains(id.as_str()))
    {
        return None;
    }
    let mut seen = HashSet::new();
    let points: Vec<_> = zones
        .iter()
        .map(|z| json!(z))
        .chain(cluster_points(&locations))
        .filter(|p| seen.insert(["x", "y", "z"].map(|axis| round(num(&p[axis])) as i64)))
        .collect();

    let mut out = json!(obj);
    let id = obj.id.as_deref().unwrap_or_default();
    let timed = matches!(
        obj.kind.as_deref(),
        Some("mark" | "plantItem" | "plantQuestItem")
    );
    let known =
        obj.plant_time
            .filter(|n| *n > 0.0)
            .or_else(|| if timed { plant_time(id) } else { None });
    if timed {
        if let Some(seconds) = known.or_else(|| manual_times[id].as_f64()) {
            out["plantTime"] = number(seconds);
        }
    }
    // Nothing is guessed at a marker, so its time is only information.
    let guessed = timed && obj.kind.as_deref() != Some("mark");
    out["editableTime"] = (guessed && known.is_none() && !points.is_empty()).into();
    out["anyOf"] = (zones.is_empty() && !locations.is_empty()).into();
    out["points"] = Value::Array(points);
    Some(out)
}

impl DataStore {
    pub(super) fn tasks(&self, mode: &str) -> &[Task] {
        self.dataset(mode)
            .map(|d| d.tasks.as_ref())
            .unwrap_or_default()
    }

    // Keep every match. Multiple catalog objectives may share a trigger.
    pub(crate) fn marker_objectives(&self, mode: &str, map: &str, zone: &str) -> Vec<Value> {
        let mut matches = Vec::new();
        for task in self.tasks(mode) {
            for obj in &task.objectives {
                if obj.kind.as_deref() == Some("mark")
                    && obj
                        .zones
                        .iter()
                        .any(|z| z.map.as_deref() == Some(map) && z.id.as_deref() == Some(zone))
                {
                    if let Some(id) = &obj.id {
                        matches.push(json!({"quest":task.id, "objective":id}));
                    }
                }
            }
        }
        matches
    }

    pub fn quest_index(&self, mode: &str) -> Value {
        let Some(ds) = self.dataset(mode) else {
            return json!([]);
        };
        let by_id: HashMap<_, _> = entries(&ds.maps)
            .filter_map(|(_, m)| Some((m["id"].as_str()?, self.key_for_map(m)?)))
            .collect();
        Value::Array(
            ds.tasks
                .iter()
                .map(|t| {
                    let ids = t.map.as_deref().into_iter().chain(
                        t.objectives
                            .iter()
                            .flat_map(|o| &o.maps)
                            .map(String::as_str),
                    );
                    let keys: IndexSet<_> = ids.filter_map(|id| by_id.get(id)).collect();
                    let mut quest = t.label();
                    if let Some(kappa) = t.kappa {
                        quest["kappa"] = kappa.into();
                    }
                    if let Some(lightkeeper) = t.lightkeeper {
                        quest["lightkeeper"] = lightkeeper.into();
                    }
                    if let Some(faction) = &t.faction {
                        quest["faction"] = faction.as_ref().into();
                    }
                    quest["maps"] = json!(keys.into_iter().collect::<Vec<_>>());
                    quest
                })
                .collect(),
        )
    }

    /// What the active quests of this map still ask for somewhere else, such as
    /// handing over an item. Nothing on the map can stand for these.
    pub(super) fn elsewhere(&self, mode: &str, key: &str, active: &IndexSet<String>) -> Value {
        let ids: HashSet<_> = self
            .variants(mode, key)
            .into_iter()
            .filter_map(|m| m["id"].as_str())
            .collect();
        let Some(ds) = self.dataset(mode).filter(|_| !ids.is_empty()) else {
            return json!({});
        };
        let by_id: HashMap<_, _> = entries(&ds.maps)
            .filter_map(|(_, m)| Some((m["id"].as_str()?, self.key_for_map(m)?)))
            .collect();
        let mut out = json!({});
        for task in ds.tasks.iter().filter(|t| active.contains(&t.id)) {
            let (here, away): (Vec<_>, Vec<_>) = task
                .objectives
                .iter()
                .partition(|o| objective_for(o, &ids, &Value::Null).is_some());
            if here.is_empty() || away.is_empty() {
                continue;
            }
            out[&task.id] = away
                .into_iter()
                .map(|o| {
                    let mut row = o.label();
                    let maps: IndexSet<_> = o
                        .maps
                        .iter()
                        .filter_map(|id| by_id.get(id.as_str()))
                        .map(|key| self.map_name(key))
                        .collect();
                    row["optional"] = (o.optional == Some(true)).into();
                    row["count"] = o.amount().into();
                    row["maps"] = json!(maps.into_iter().collect::<Vec<_>>());
                    row
                })
                .collect();
        }
        out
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
            .filter(|t| active.is_none_or(|a| a.contains(&t.id)))
            .filter_map(|t| {
                let objectives: Vec<_> = t
                    .objectives
                    .iter()
                    .filter_map(|o| objective_for(o, &ids, manual_times))
                    .collect();
                if objectives.is_empty() {
                    return None;
                }
                let mut quest = t.label();
                if let Some(wiki) = &t.wiki {
                    quest["wiki"] = wiki.clone();
                }
                quest["xp"] = number(t.xp);
                quest["rep"] = Value::Array(t.rep.to_vec());
                quest["repOwn"] = number(t.rep_own);
                quest["objectives"] = Value::Array(objectives);
                Some(quest)
            })
            .collect()
    }
}
