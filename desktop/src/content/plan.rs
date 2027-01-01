//! Rank maps by the share of open work that can be done in a single raid.

use super::{
    catalog::{Objective, Task},
    num, number, round, text, DataStore,
};
use indexmap::{IndexMap, IndexSet};
use serde_json::{json, Value};
use std::collections::HashSet;

fn r3(n: f64) -> f64 {
    round(n * 1000.0) / 1000.0
}

pub(super) fn standing<'a>(rewards: impl Iterator<Item = &'a Value>) -> f64 {
    r3(rewards
        .map(|r| num(&r["standing"]))
        .filter(|n| *n > 0.0)
        .sum())
}

fn tier(score: f64, best: f64) -> &'static str {
    if best > 0.0 {
        for (name, share) in [("S", 0.8), ("A", 0.55), ("B", 0.3)] {
            if score >= share * best - 1e-9 {
                return name;
            }
        }
    }
    "C"
}

fn on_map(objective: &Objective, ids: &HashSet<&str>) -> bool {
    objective.maps.iter().any(|id| ids.contains(id.as_str()))
        || objective
            .zones
            .iter()
            .any(|z| ids.contains(z.map.as_deref().unwrap_or_default()))
        || objective
            .locs
            .iter()
            .any(|l| ids.contains(l.map.as_deref().unwrap_or_default()))
}

struct Part<'a> {
    key: &'a str,
    open: Vec<&'a Objective>,
    total: usize,
}

struct Work<'a> {
    task: &'a Task,
    standing: f64,
    per_map: Vec<Part<'a>>,
    placed: usize,
}

#[derive(Default)]
struct Score {
    off: usize,
    value: f64,
    rep: f64,
    xp: f64,
    finishable: usize,
    tasks: Vec<Value>,
}

impl DataStore {
    fn open_work(
        &self,
        mode: &str,
        active: &IndexSet<String>,
        done: &IndexSet<String>,
        filter: &Value,
    ) -> Vec<Work<'_>> {
        let maps: Vec<_> = self
            .map_defs
            .iter()
            .filter_map(|def| {
                let key = def["key"].as_str()?;
                let ids: HashSet<_> = self
                    .variants(mode, key)
                    .into_iter()
                    .filter_map(|m| m["id"].as_str())
                    .collect();
                (!ids.is_empty()).then_some((key, ids))
            })
            .collect();
        let wanted = |trader: Option<&str>| match &filter["trader"] {
            Value::String(s) if !s.is_empty() => trader == Some(s.as_str()),
            Value::Array(names) => names.iter().any(|n| n.as_str() == trader),
            _ => true,
        };
        let one_trader = match &filter["trader"] {
            Value::String(s) => !s.is_empty(),
            other => other.is_array(),
        };
        let mut work = vec![];
        for task in self.tasks(mode) {
            if !active.contains(&task.id) {
                continue;
            }
            // Working for one trader, only what raises that standing counts.
            let rep = if one_trader {
                let own = task.rep.iter().filter(|r| wanted(r["trader"].as_str()));
                standing(own)
            } else {
                standing(task.rep.iter())
            };
            if filter["onlyRep"] == true && rep <= 0.0 {
                continue;
            }
            if !wanted(task.trader.as_deref())
                && !task
                    .rep
                    .iter()
                    .any(|r| num(&r["standing"]) > 0.0 && wanted(r["trader"].as_str()))
            {
                continue;
            }
            let mut per_map = vec![];
            let mut placed = 0;
            for (key, ids) in &maps {
                let mut total = 0;
                let mut open = vec![];
                for obj in &task.objectives {
                    if obj.optional == Some(true) || !on_map(obj, ids) {
                        continue;
                    }
                    total += 1;
                    if !done.contains(obj.id.as_deref().unwrap_or_default()) {
                        open.push(obj);
                    }
                }
                if !open.is_empty() {
                    placed += open.len();
                    per_map.push(Part { key, open, total });
                }
            }
            if placed > 0 {
                work.push(Work {
                    task,
                    standing: rep,
                    per_map,
                    placed,
                });
            }
        }
        work
    }

    pub fn plan_for(
        &self,
        mode: &str,
        active: &IndexSet<String>,
        done: &IndexSet<String>,
        filter: &Value,
    ) -> Vec<Value> {
        self.plan_without(mode, active, done, filter, &HashSet::new())
    }

    /// Rank the maps without the quests that are switched off there, given as
    /// map and quest. Their map stays listed, so they can be switched on again.
    pub(super) fn plan_without(
        &self,
        mode: &str,
        active: &IndexSet<String>,
        done: &IndexSet<String>,
        filter: &Value,
        off: &HashSet<(String, String)>,
    ) -> Vec<Value> {
        let work = self.open_work(mode, active, done, filter);
        // Pre-reward caches use the number of quests the map can advance.
        let paid = work.iter().any(|w| w.standing > 0.0 || w.task.xp > 0.0);
        let mut by: IndexMap<&str, Score> = IndexMap::new();
        for w in work {
            let xp = w.task.xp;
            for p in w.per_map {
                let score = by.entry(p.key).or_default();
                if off.contains(&(p.key.to_owned(), w.task.id.clone())) {
                    score.off += 1;
                    continue;
                }
                let share = p.open.len() as f64 / w.placed as f64;
                let finish = p.open.len() == w.placed;
                score.value += if paid {
                    100.0 * share * w.standing + (share * xp) / 100_000.0
                } else {
                    share
                };
                score.rep += w.standing;
                score.xp += xp;
                score.finishable += usize::from(finish);
                score.tasks.push(json!({
                    "id": w.task.id, "name": w.task.name, "trader": w.task.trader,
                    "level": number(w.task.level.as_ref().and_then(|n| n.as_f64()).unwrap_or_default()), "kappa": w.task.kappa == Some(true),
                    "rep": number(w.standing), "repOwn": number(w.task.rep_own),
                    "xp": number(xp), "open": p.open.len(), "total": p.total,
                    "share": number(round(share * 100.0) / 100.0), "finishHere": finish,
                    "objectives": p.open.iter().map(|o| o.label()).collect::<Vec<_>>()
                }));
            }
        }
        let best = by.values().map(|s| r3(s.value)).fold(0.0, f64::max);
        let mut out: Vec<_> = by
            .into_iter()
            .map(|(key, mut s)| {
                s.tasks
                    .sort_by(|a, b| descending(a, b, "rep", "xp", "name"));
                let value = r3(s.value);
                let mut entry = json!({
                    "key": key, "name": self.map_name(key),
                    "tier": tier(value, best), "score": number(value),
                    "rep": number(r3(s.rep)), "xp": number(s.xp),
                    "by": if paid { "standing" } else { "tasks" },
                    "finishable": s.finishable
                });
                entry["tasks"] = Value::Array(s.tasks);
                if s.off > 0 {
                    entry["off"] = s.off.into();
                }
                entry
            })
            .collect();
        out.sort_by(|a, b| descending(a, b, "score", "xp", "name"));
        out
    }

    pub fn plan_traders(
        &self,
        mode: &str,
        active: &IndexSet<String>,
        done: &IndexSet<String>,
    ) -> Vec<Value> {
        let mut traders: IndexMap<&str, (usize, f64)> = IndexMap::new();
        for w in self.open_work(mode, active, done, &Value::Null) {
            if let Some(trader) = w.task.trader.as_deref().filter(|s| !s.is_empty()) {
                traders.entry(trader).or_default().0 += 1;
            }
            for reward in &w.task.rep {
                let (name, rep) = (text(&reward["trader"]), num(&reward["standing"]));
                if !name.is_empty() && rep > 0.0 {
                    traders.entry(name).or_default().1 += rep;
                }
            }
        }
        let mut list: Vec<_> = traders.into_iter().map(|(trader, (count, rep))| {
            json!({"trader": trader, "tasks": count, "rep": number(r3(rep))})
        }).collect();
        list.sort_by(|a, b| descending(a, b, "rep", "tasks", "trader"));
        list
    }
}

fn descending(
    a: &Value,
    b: &Value,
    primary: &str,
    secondary: &str,
    name: &str,
) -> std::cmp::Ordering {
    num(&b[primary])
        .total_cmp(&num(&a[primary]))
        .then_with(|| num(&b[secondary]).total_cmp(&num(&a[secondary])))
        .then_with(|| super::compare_name(text(&a[name]), text(&b[name])))
}
