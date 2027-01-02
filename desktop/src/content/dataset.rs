//! Reduce tarkov.dev responses to the same per-mode cache used by the desktop app.
//! Retain language-independent ids and names of exits as well as their labels.

use super::{array, bosses, entries, fields, num, number, round, tenth, text, DATASET_VERSION};
use indexmap::IndexSet;
use serde_json::{json, Map, Value};

fn values(input: &Value) -> impl Iterator<Item = &Value> {
    entries(input).map(|(_, v)| v).chain(array(input))
}

fn one_or_many(value: &Value) -> &[Value] {
    value
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(value))
}

fn bring_of(obj: &Value) -> Option<Value> {
    let mut bring = json!({});
    let kind = text(&obj["type"]);
    let ids = match kind {
        "mark" => std::slice::from_ref(&obj["markerItem"]),
        "plantItem" => array(&obj["items"]),
        "useItem" => array(&obj["useAny"]),
        _ => &[],
    };
    let items: Vec<_> = ids.iter().filter_map(Value::as_str).collect();
    if !items.is_empty() {
        bring["items"] = json!(items);
        bring["n"] = if kind == "useItem" || num(&obj["count"]) == 0.0 {
            1.into()
        } else {
            obj["count"].clone()
        };
    }
    let keys: Vec<Vec<_>> = array(&obj["requiredKeys"])
        .iter()
        .map(|group| {
            one_or_many(group)
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
        })
        .filter(|ids| !ids.is_empty())
        .collect();
    if !keys.is_empty() {
        bring["keys"] = json!(keys);
    }
    let gear: IndexSet<_> = array(&obj["usingWeapon"])
        .iter()
        .chain(
            array(&obj["usingWeaponMods"])
                .iter()
                .chain(array(&obj["wearing"]))
                .flat_map(one_or_many),
        )
        .filter_map(|v| v["id"].as_str().or_else(|| v.as_str()))
        .collect();
    if !gear.is_empty() {
        bring["gear"] = json!(gear.into_iter().collect::<Vec<_>>());
    }
    let (from, to) = (&obj["timeFromHour"], &obj["timeUntilHour"]);
    let same_hour = from == to || (from.is_number() && from.as_f64() == to.as_f64());
    if !from.is_null() && !to.is_null() && !same_hour {
        bring["from"] = from.clone();
        bring["to"] = to.clone();
    }
    bring
        .as_object()
        .is_some_and(|o| !o.is_empty())
        .then_some(bring)
}

pub(super) fn item_ids(bring: &Value) -> impl Iterator<Item = &str> {
    array(&bring["items"])
        .iter()
        .chain(array(&bring["keys"]).iter().flat_map(one_or_many))
        .chain(array(&bring["gear"]))
        .filter_map(Value::as_str)
}

pub(super) fn translate(key: &Value, names: &Value, english: &Value) -> Option<Value> {
    let id = key.as_str()?;
    [names, english]
        .into_iter()
        .map(|dict| &dict[id])
        .find(|v| !v.is_null())
        .cloned()
}

fn label(key: &Value, names: &Value, english: &Value) -> Value {
    translate(key, names, english).unwrap_or_else(|| key.clone())
}

fn coord(p: &Value, axis: &str) -> Value {
    p[axis].as_f64().map(tenth).unwrap_or_default()
}

fn location(src: &Value) -> Value {
    let mut out = fields(src, &["top", "bottom"]);
    for axis in ["x", "y", "z"] {
        out[axis] = coord(&src["position"], axis);
    }
    let outline = array(&src["outline"]);
    if outline.len() >= 3 {
        out["outline"] = Value::Array(
            outline
                .iter()
                .map(|p| json!([coord(p, "x"), coord(p, "z")]))
                .collect(),
        );
    }
    out
}

fn reduce_map(map: &Value, raw: &Value) -> Value {
    let say = |key: &Value| label(key, &raw["mapsLang"], &raw["mapsEn"]);
    let mut out = fields(map, &["id", "nameId", "normalizedName"]);
    if let Some(name) = map.get("name") {
        out["name"] = say(name);
    }
    out["scenePath"] = map["scenePath"].as_str().filter(|s| !s.is_empty()).into();
    if let Some(bosses) = bosses::api_bosses(map) {
        out["bosses"] = bosses;
    }
    if let Some(spawns) = map["spawns"].as_array() {
        out["spawns"] = Value::Array(
            spawns
                .iter()
                .filter_map(|s| {
                    let player = array(&s["categories"])
                        .iter()
                        .any(|c| text(c).eq_ignore_ascii_case("player"));
                    let pmc = array(&s["sides"]).iter().any(|f| {
                        matches!(
                            text(f).to_ascii_lowercase().as_str(),
                            "pmc" | "usec" | "bear" | "all"
                        )
                    });
                    let p = &s["position"];
                    (player && pmc && p["x"].is_number() && p["z"].is_number())
                        .then(|| json!([coord(p, "x"), coord(p, "z")]))
                })
                .collect(),
        );
    }
    out["extracts"] = Value::Array(
        array(&map["extracts"])
            .iter()
            .filter(|e| e["position"].is_object())
            .map(|e| {
                let mut exit = location(e);
                if let Some(id) = e.get("id") {
                    exit["id"] = id.clone();
                }
                if let Some(key) = e.get("name") {
                    exit["key"] = key.clone();
                    exit["name"] = say(key);
                }
                if let Some(faction) = e.get("faction") {
                    exit["faction"] = faction.clone();
                }
                exit
            })
            .collect(),
    );
    out["transits"] = Value::Array(
        array(&map["transits"])
            .iter()
            .filter(|t| t["position"].is_object())
            .map(|t| {
                let mut transit = location(t);
                transit["id"] = match &t["id"] {
                    Value::String(id) => id.clone(),
                    id => id.to_string(),
                }
                .into();
                if let Some(desc) = t.get("description") {
                    transit["name"] = say(desc);
                }
                if let Some(map) = t.get("map") {
                    transit["target"] = map.clone();
                }
                transit
            })
            .collect(),
    );
    // A route on foot keeps away from these.
    let hazards = array(&map["hazards"]).iter();
    let hazards = hazards.filter(|h| h["position"].is_object()).map(location);
    out["hazards"] = hazards.collect();
    let locks = array(&map["locks"]).iter();
    let doors = locks.filter(|l| l["lockType"] == "door" && l["position"].is_object());
    let door = |l: &Value| {
        let mut door = location(l);
        door["key"] = l["key"].clone();
        door
    };
    out["locks"] = doors.map(door).collect();
    out
}

fn objective(src: &Value, raw: &Value) -> Value {
    let say = |key: &Value| label(key, &raw["tasksLang"], &raw["tasksEn"]);
    let mut out = fields(src, &["id", "type"]);
    if let Some(desc) = src.get("description") {
        out["text"] = say(desc);
    }
    out["optional"] = (src["optional"] == true).into();
    out["count"] = number(num(&src["count"]));
    out["maps"] = json!(array(&src["maps"]));
    let zones = array(&src["zones"]);
    if !zones.is_empty() {
        out["zones"] = Value::Array(
            zones
                .iter()
                .filter(|z| z["position"].is_object())
                .map(|z| {
                    let mut zone = location(z);
                    if let Some(id) = z["id"].as_str() {
                        zone["id"] = id.into();
                    }
                    zone["map"] = z["map"].clone();
                    zone
                })
                .collect(),
        );
    }
    let locations = array(&src["possibleLocations"]);
    if !locations.is_empty() {
        out["locs"] = Value::Array(
            locations
                .iter()
                .map(|loc| {
                    let pts: Vec<_> = array(&loc["positions"])
                        .iter()
                        .map(|p| json!([coord(p, "x"), coord(p, "y"), coord(p, "z")]))
                        .collect();
                    json!({"map":loc["map"],"pts":pts})
                })
                .collect(),
        );
    }
    if !text(&src["exitName"]).is_empty() {
        out["exitKey"] = src["exitName"].clone();
        out["exit"] = say(&src["exitName"]);
    }
    if num(&src["plantTime"]) > 0.0 {
        out["plantTime"] = src["plantTime"].clone();
    }
    if let Some(bring) = bring_of(src) {
        out["bring"] = bring;
    }
    if let Some(qid) = src["questItem"].as_str().filter(|s| !s.is_empty()) {
        out["qid"] = qid.into();
        if let Some(name) = raw["tasks"]["questItems"][qid].get("name") {
            out["item"] = say(name);
        }
    }
    out
}

fn reduce_task(task: &Value, raw: &Value, traders: &Map<String, Value>) -> Option<Value> {
    let id = task["id"].as_str().filter(|s| !s.is_empty())?;
    let objectives = task["objectives"].as_array()?;
    let trader = |v: &Value| traders.get(text(v)).map(text).unwrap_or("");
    let mut own = 0.0;
    let mut rep = vec![];
    for reward in array(&task["finishRewards"]["traderStanding"]) {
        let standing = num(&reward["standing"]);
        if standing == 0.0 {
            continue;
        }
        if reward["trader"] == task["trader"] {
            own += standing;
        }
        rep.push(json!({"trader":trader(&reward["trader"]),"standing":reward["standing"]}));
    }
    let needs: Vec<_> = array(&task["taskRequirements"])
        .iter()
        .filter(|r| matches!(array(&r["status"]), [s] if s == "complete"))
        .filter_map(|r| r["task"].as_str().filter(|s| !s.is_empty()))
        .collect();
    let mut out = json!({
        "id": id, "trader": trader(&task["trader"]),
        "xp": number(num(&task["experience"]).max(0.0)),
        "rep": rep, "repOwn": number(round(own * 1000.0) / 1000.0),
        "map": task["map"].as_str().filter(|s| !s.is_empty()),
        "level": number(num(&task["minPlayerLevel"])),
        "kappa": task["kappaRequired"] == true, "lightkeeper": task["lightkeeperRequired"] == true,
        "faction": task["factionName"].as_str().filter(|s| !s.is_empty()).unwrap_or("Any"),
        "restartable": task["restartable"] == true, "needs": needs,
        "wiki": task["wikiLink"].as_str().filter(|s| !s.is_empty())
    });
    if let Some(name) = task.get("name") {
        out["name"] = label(name, &raw["tasksLang"], &raw["tasksEn"]);
    }
    out["objectives"] = Value::Array(objectives.iter().map(|o| objective(o, raw)).collect());
    Some(out)
}

pub(super) fn build_dataset(raw: &Value) -> Value {
    let maps = values(&raw["maps"]["maps"])
        .filter_map(|m| {
            let id = m["id"].as_str().filter(|s| !s.is_empty())?;
            Some((id.to_owned(), reduce_map(m, raw)))
        })
        .collect();
    let traders = values(&raw["traders"])
        .filter_map(|t| {
            let id = t["id"].as_str()?;
            Some((
                id.to_owned(),
                label(&t["name"], &raw["tradersLang"], &raw["tradersEn"]),
            ))
        })
        .collect();
    let story = values(&raw["tasks"]["story"]).flat_map(|chapter| values(&chapter["tasks"]));
    let tasks = values(&raw["tasks"]["tasks"])
        .chain(story)
        .filter_map(|t| reduce_task(t, raw, &traders))
        .collect();
    let mut dataset = json!({"version":DATASET_VERSION});
    dataset["maps"] = Value::Object(maps);
    dataset["tasks"] = Value::Array(tasks);
    dataset
}
