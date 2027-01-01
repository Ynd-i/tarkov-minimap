use super::open;
use crate::content::{array, fields, num, number, text};
use indexmap::{IndexMap, IndexSet};
use serde_json::{json, Value};
use std::collections::HashMap;

struct Entry<'a> {
    ids: &'a Value,
    n: f64,
    stops: Vec<u64>,
}

type Supplies<'a> = IndexMap<String, Entry<'a>>;

fn add<'a>(list: &mut Supplies<'a>, kind: char, ids: &'a Value, n: f64, stop: Option<u64>) {
    let mut keys: Vec<_> = array(ids).iter().filter_map(Value::as_str).collect();
    keys.sort_unstable();
    let key = format!("{kind}:{}", keys.join(","));
    let entry = list.entry(key).or_insert_with(|| Entry {
        ids,
        n: 0.0,
        stops: vec![],
    });
    // One key suffices for every objective that uses the same alternatives.
    if kind == 'k' {
        entry.n = 1.0;
    } else {
        entry.n += n;
    }
    if let Some(stop) = stop {
        if !entry.stops.contains(&stop) {
            entry.stops.push(stop);
        }
    }
}

fn by_stop(items: Supplies<'_>) -> Value {
    let mut items: Vec<_> = items.into_iter().collect();
    for (_, entry) in &mut items {
        entry.stops.sort_unstable();
    }
    items.sort_by_key(|(_, entry)| entry.stops.first().copied().unwrap_or(99).min(99));
    Value::Array(items.into_iter().map(|(key,entry)| {
        json!({"key":key,"ids":entry.ids,"n":number(entry.n),"stops":entry.stops})
    }).collect())
}

pub(in crate::content) fn bring_list(
    tasks: &[&Value],
    done: &IndexSet<String>,
    stops: &[Value],
) -> Value {
    let mut at = HashMap::new();
    for s in stops {
        for obj in array(&s["objs"]) {
            if let Some(n) = s["n"].as_u64() {
                at.insert(text(&obj["id"]), n);
            }
        }
    }
    let mut keys = Supplies::new();
    let mut items = Supplies::new();
    let mut gear = vec![];
    for task in tasks {
        for obj in array(&task["objectives"]).iter().filter(|o| open(o, done)) {
            let b = &obj["bring"];
            if !b.is_object() {
                continue;
            }
            let stop = at.get(text(&obj["id"])).copied();
            for group in array(&b["keys"]) {
                add(&mut keys, 'k', group, 1.0, stop);
            }
            if b["items"].is_array() {
                // Markers already placed need not be brought again.
                let whole = num(&b["n"]);
                let n = if whole > 1.0 && whole == num(&obj["count"]) {
                    (whole - num(&obj["got"])).max(1.0)
                } else {
                    whole
                };
                add(
                    &mut items,
                    'i',
                    &b["items"],
                    if n == 0.0 { 1.0 } else { n },
                    stop,
                );
            }
            if b["gear"].is_array() || !b["from"].is_null() {
                let mut row = fields(b, &["from", "to"]);
                row["task"] = task["id"].clone();
                row["obj"] = obj["id"].clone();
                row["ids"] = json!(array(&b["gear"]));
                gear.push(row);
            }
        }
    }
    json!({"items":by_stop(items),"keys":by_stop(keys),"gear":gear})
}
