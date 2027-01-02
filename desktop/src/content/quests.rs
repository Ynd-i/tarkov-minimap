//! Quest status is reconstructed from logs per character mode. Manual edits
//! carry a timestamp so a newer game event or a wipe supersedes them.

use super::{
    array,
    catalog::Objective,
    entries, num, object,
    progress::{Evidence, Progress},
    text, DataStore, Xz,
};
use indexmap::{IndexMap, IndexSet};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Active,
    Completed,
    Failed,
}

#[derive(Default)]
struct Profile {
    status: IndexMap<String, (Status, i64)>,
    wipe_at: i64,
}

#[derive(Default)]
pub struct Quests {
    profiles: IndexMap<String, Profile>,
    seen: HashSet<String>,
    permanent: HashSet<String>,
    needs: HashMap<String, Vec<String>>,
    progress: Progress,
}

pub struct RouteContext<'a> {
    pub raid: &'a mut Value,
    pub info: &'a Value,
    pub player: &'a Value,
    pub exits: &'a Value,
}

pub fn route_here(raid: &mut Value, player: &Value) -> bool {
    let Some(point) = Xz::point(player) else {
        return false;
    };
    if raid["from"].is_null() || raid["endT"].as_i64().is_some_and(|t| t != 0) {
        return false;
    }
    raid["from"] = json!({
        "x": point.x, "z": point.z, "secs": raid["from"]["secs"], "here": true
    });
    raid["fromY"] = player["y"].clone();
    raid["route"] = Value::Null;
    true
}

pub fn unpack_used(user: &mut Value) {
    if let Some(packed) = user.get_mut("packed").and_then(Value::as_object_mut) {
        packed.retain(|key, _| key.starts_with("k:"));
    }
}

/// What the minimap guessed in an earlier raid says nothing about this one. A
/// place that the player crossed off stays. Returns whether anything changed.
pub fn forget_guesses(user: &mut Value, raid: i64) -> bool {
    let mut changed = false;
    let modes = user.get_mut("checked").and_then(Value::as_object_mut);
    for places in modes
        .into_iter()
        .flatten()
        .filter_map(|(_, v)| v.as_object_mut())
    {
        places.retain(|_, v| {
            if num(&v["t"]) >= raid as f64 || array(&v["keys"]) == array(&v["own"]) {
                return true;
            }
            changed = true;
            keep_own(v)
        });
    }
    changed
}

/// Keep only the places that the player crossed off. Returns whether any is left.
fn keep_own(places: &mut Value) -> bool {
    let own = array(&places["own"]).to_vec();
    let any = !own.is_empty();
    places["keys"] = own.into();
    any
}

/// Steps of which the player has been to as many places as they need. That does
/// not prove them done, but the arrow and the route go on to the next stop.
pub(super) fn passed(user: &Value, mode: &str, tasks: &[Value]) -> IndexSet<String> {
    let steps = tasks.iter().flat_map(|t| array(&t["objectives"]));
    steps
        .filter(|obj| {
            let entry = &user["checked"][mode][text(&obj["id"])];
            let places: Vec<_> = array(&obj["points"])
                .iter()
                .filter_map(Xz::point)
                .map(|p| p.key())
                .collect();
            let among = |list: &str| {
                let list = array(&entry[list]);
                places
                    .iter()
                    .filter(|p| list.iter().any(|k| k == *p))
                    .count()
            };
            // A place crossed off may also be one with nothing in it.
            let own = among("own");
            let left = places.len() - own;
            let need = if obj["anyOf"] == true {
                left
            } else {
                left.min((num(&obj["count"]) as usize).max(1))
            };
            !places.is_empty() && among("keys") - own >= need
        })
        .map(|obj| text(&obj["id"]).to_owned())
        .collect()
}

fn bucket<'a>(user: &'a mut Value, name: &str, mode: &str) -> &'a mut Map<String, Value> {
    let group = object(user).entry(name).or_insert(Value::Null);
    object(object(group).entry(mode).or_insert(Value::Null))
}

/// Drop the counted parts without adding the field to files that never had any.
fn clear_tally(user: &mut Value, mode: &str, id: &str) {
    let counts = user.get_mut("tally").and_then(|t| t.get_mut(mode));
    if let Some(counts) = counts.and_then(Value::as_object_mut) {
        counts.shift_remove(id);
    }
}

fn objective<'a>(data: &'a DataStore, mode: &str, id: &str) -> Option<&'a Objective> {
    data.tasks(mode)
        .iter()
        .flat_map(|t| &t.objectives)
        .find(|o| o.id.as_deref() == Some(id))
}

/// Parts already done of an objective that has to be done several times.
pub(super) fn tally(user: &Value, mode: &str, id: &str) -> i64 {
    user["tally"][mode][id]["n"].as_i64().unwrap_or_default()
}

/// The trader the route works for in this mode, or nothing for all of them.
pub(super) fn route_trader<'a>(user: &'a Value, mode: &str) -> &'a str {
    text(&user["routeTrader"][mode])
}

fn owner<'a>(data: &'a DataStore, mode: &str, id: &str) -> Option<&'a str> {
    data.tasks(mode)
        .iter()
        .rev()
        .find(|t| t.objectives.iter().any(|o| o.id.as_deref() == Some(id)))
        .map(|t| t.id.as_str())
}

pub(super) fn done_ids(user: &Value, mode: &str) -> IndexSet<String> {
    entries(&user["done"][mode])
        .chain(entries(&user["auto"][mode]))
        .map(|(id, _)| id.clone())
        .collect()
}

impl Quests {
    pub fn rebuild(&mut self, data: &DataStore, events: &[Value]) -> String {
        self.profiles.clear();
        self.seen.clear();
        self.permanent.clear();
        self.needs.clear();
        for t in data.tasks("regular") {
            if !t.restartable {
                self.permanent.insert(t.id.clone());
            }
            if !t.needs.is_empty() {
                self.needs.insert(t.id.clone(), t.needs.to_vec());
            }
        }
        let mut mode = "Regular";
        for ev in events {
            match text(&ev["kind"]) {
                "mode" => mode = ev["mode"].as_str().unwrap_or(mode),
                "quest" => {
                    self.apply(ev, mode);
                }
                _ => {}
            }
        }
        mode.to_owned()
    }

    pub fn apply(&mut self, event: &Value, mode: &str) -> bool {
        let status = match text(&event["type"]) {
            "started" => Status::Active,
            "finished" => Status::Completed,
            "failed" => Status::Failed,
            _ => return false,
        };
        let Some(id) = event["id"].as_str().filter(|s| !s.is_empty()) else {
            return false;
        };
        let Some(t) = event["t"].as_i64() else {
            return false;
        };
        if let Some(msg) = event["msgId"].as_str().filter(|s| !s.is_empty()) {
            if !self.seen.insert(msg.to_owned()) {
                return false;
            }
        }
        // Only a wipe lets a player take a finished permanent quest again. One that
        // is still running starts over by itself.
        let wiped = status == Status::Active
            && self.permanent.contains(id)
            && self.profiles.get(mode).is_some_and(|p| {
                p.status
                    .get(id)
                    .is_some_and(|(s, _)| *s == Status::Completed)
                    || self.implied_done(p).contains(id)
            });
        let p = self.profiles.entry(mode.to_owned()).or_default();
        if wiped {
            p.status.clear();
            p.wipe_at = t;
        }
        p.status.insert(id.to_owned(), (status, t));
        true
    }

    pub fn summary(&self) -> Value {
        Value::Object(
            self.profiles
                .iter()
                .map(|(mode, p)| {
                    let count = |what| p.status.values().filter(|(s, _)| *s == what).count();
                    (
                        mode.clone(),
                        json!({
                            "active": count(Status::Active), "completed": count(Status::Completed),
                            "failed": count(Status::Failed), "wipeAt": p.wipe_at
                        }),
                    )
                })
                .collect(),
        )
    }

    // Traverse prerequisites newest first. A follow-up accepted before the
    // recorded start of its prerequisite belongs to a different run.
    fn implied_done(&self, p: &Profile) -> IndexSet<String> {
        let mut done = IndexSet::new();
        if self.needs.is_empty() {
            return done;
        }
        let mut later: Vec<_> = p
            .status
            .iter()
            .filter(|(_, (s, _))| *s != Status::Failed)
            .collect();
        later.sort_by_key(|(_, (_, t))| std::cmp::Reverse(*t));
        let mut seen = HashSet::new();
        for (start, (_, t)) in later {
            let mut stack = vec![start];
            while let Some(node) = stack.pop() {
                for pre in self.needs.get(node).into_iter().flatten() {
                    if !seen.insert(pre) {
                        continue;
                    }
                    if matches!(p.status.get(pre),Some((Status::Active,accepted)) if accepted <= t)
                    {
                        done.insert(pre.clone());
                    }
                    stack.push(pre);
                }
            }
        }
        done
    }

    pub(super) fn active(
        &self,
        data: &DataStore,
        user: &mut Value,
        mode: &str,
    ) -> IndexSet<String> {
        let empty = Profile::default();
        let p = self.profiles.get(mode).unwrap_or(&empty);
        let implied = self.implied_done(p);
        let mut active: IndexSet<_> = p
            .status
            .iter()
            .filter(|(id, (s, _))| *s == Status::Active && !implied.contains(*id))
            .map(|(id, _)| id.clone())
            .collect();
        if user["manual"][mode].is_object() {
            bucket(user, "manual", mode).retain(|id, m| {
                let t = m["t"].as_f64().unwrap_or_default() as i64;
                if t < p.wipe_at || p.status.get(id).is_some_and(|(_, time)| *time > t) {
                    return false;
                }
                if m["on"] == true {
                    active.insert(id.clone());
                } else {
                    active.shift_remove(id);
                }
                true
            });
        }
        if !active.is_empty() && !data.tasks(mode).is_empty() {
            let known: HashSet<_> = data.tasks(mode).iter().map(|t| t.id.as_str()).collect();
            active.retain(|id| known.contains(id.as_str()));
        }
        active
    }

    fn drop_stale(&self, data: &DataStore, user: &mut Value, mode: &str) {
        let Some(p) = self.profiles.get(mode) else {
            return;
        };
        let mut accepted = HashMap::new();
        for task in data.tasks(mode) {
            if let Some((Status::Active, t)) = p.status.get(&task.id) {
                for obj in &task.objectives {
                    accepted.insert(obj.id.as_deref().unwrap_or_default(), *t);
                }
            }
        }
        for name in ["done", "auto", "checked", "tally"] {
            if !user[name][mode].is_object() {
                continue;
            }
            bucket(user, name, mode).retain(|id, v| {
                let t = v.as_f64().or_else(|| v["t"].as_f64()).unwrap_or_default();
                t == 0.
                    || (t >= p.wipe_at as f64
                        && accepted.get(id.as_str()).is_none_or(|&new| t >= new as f64))
            });
        }
    }

    pub fn payload(&self, data: &DataStore, user: &mut Value, mode: &str, key: &str) -> Value {
        let active = self.active(data, user, mode);
        self.drop_stale(data, user, mode);
        let mut completed = IndexSet::new();
        if let Some(p) = self.profiles.get(mode) {
            completed.extend(
                p.status
                    .iter()
                    .filter(|(_, (s, _))| *s == Status::Completed)
                    .map(|(id, _)| id.clone()),
            );
            completed.extend(self.implied_done(p));
        }
        let part = |name: &str, field: &str| {
            Value::Object(
                entries(&user[name][mode])
                    .filter_map(|(id, v)| Some((id.clone(), v.get(field)?.clone())))
                    .collect(),
            )
        };
        let mut out = json!({
            "mode": mode, "mapKey": (!key.is_empty()).then_some(key),
            "active": active.iter().collect::<Vec<_>>(),
            "completed": completed.into_iter().collect::<Vec<_>>(),
            "done": done_ids(user, mode).into_iter().collect::<Vec<_>>(),
            "auto": part("auto", "how"), "checked": part("checked", "keys")
        });
        for (name, extra) in [
            ("tally", part("tally", "n")),
            ("own", part("checked", "own")),
            ("elsewhere", data.elsewhere(mode, key, &active)),
        ] {
            if entries(&extra).next().is_some() {
                out[name] = extra;
            }
        }
        let tasks = data.map_quests(mode, key, &user["plantTimes"][mode], None);
        let passed = passed(user, mode, &tasks);
        if !passed.is_empty() {
            out["passed"] = passed.into_iter().collect();
        }
        out["mapTasks"] = Value::Array(tasks);
        out
    }

    pub fn reset_progress(&mut self) {
        self.progress.reset();
    }

    // The shell passes only legs from a live PMC raid with automatic quests enabled.
    // None means no persisted change. An empty note is a newly checked place.
    pub fn on_leg(
        &mut self,
        data: &DataStore,
        user: &mut Value,
        mode: &str,
        key: &str,
        leg: &Value,
    ) -> Option<String> {
        let active = self.active(data, user, mode);
        let done = done_ids(user, mode);
        let tasks = data.map_quests(mode, key, &user["plantTimes"][mode], Some(&active));
        let mut open = IndexMap::new();
        for task in &tasks {
            for obj in array(&task["objectives"]) {
                let id = text(&obj["id"]);
                if !done.contains(id) {
                    open.insert(id, (task, obj));
                }
            }
        }
        let events = self.progress.leg(leg, open.values().map(|(_, obj)| *obj));
        let mut changed = false;
        let mut notes = vec![];
        for event in events {
            let id = event.id;
            let (task, obj) = open[id];
            match event.how {
                Evidence::Checked(place) => {
                    let checked = bucket(user, "checked", mode)
                        .entry(id)
                        .or_insert(Value::Null);
                    if array(&checked["keys"]).iter().any(|k| k == &place) {
                        continue;
                    }
                    if !checked["keys"].is_array() {
                        *checked = json!({"keys":[]});
                    }
                    checked["keys"].as_array_mut().unwrap().push(place.into());
                    checked["t"] = event.t.into();
                }
                Evidence::Visited => {
                    bucket(user, "auto", mode)
                        .insert(id.to_owned(), json!({"t": event.t, "how": "visited"}));
                    bucket(user, "checked", mode).shift_remove(id);
                    notes.push(format!(
                        "Visited: {} – {}",
                        text(&task["name"]),
                        text(&obj["text"])
                    ));
                }
            }
            changed = true;
        }
        changed.then(|| notes.join("\n"))
    }

    /// Set how much of an objective is done. Reaching the full amount ticks it
    /// off, and going back below it opens it again with the parts that remain.
    fn count(
        &mut self,
        data: &DataStore,
        user: &mut Value,
        mode: &str,
        id: &str,
        n: i64,
        now: i64,
    ) -> bool {
        let Some(amount) = objective(data, mode, id).map(Objective::amount) else {
            return false;
        };
        clear_tally(user, mode, id);
        if n >= amount {
            bucket(user, "done", mode).insert(id.to_owned(), now.into());
            return true;
        }
        for name in ["done", "auto"] {
            if bucket(user, name, mode).shift_remove(id).is_some() {
                self.progress.forget(id, now);
                let places = bucket(user, "checked", mode);
                if places.get_mut(id).is_some_and(|p| !keep_own(p)) {
                    places.shift_remove(id);
                }
            }
        }
        if n > 0 {
            bucket(user, "tally", mode).insert(id.to_owned(), json!({"n": n, "t": now}));
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn edit(
        &mut self,
        data: &DataStore,
        user: &mut Value,
        mode: &str,
        action: &str,
        id: &str,
        value: &Value,
        now: i64,
    ) -> bool {
        match action.strip_prefix("mm:").unwrap_or(action) {
            "quest-active" => {
                bucket(user, "manual", mode)
                    .insert(id.to_owned(), json!({"on": value == true, "t": now}));
            }
            "plant-time" => {
                let Some(seconds) = value
                    .as_f64()
                    .filter(|s| s.fract() == 0.0 && (0.0..=600.0).contains(s))
                else {
                    return false;
                };
                if owner(data, mode, id).is_none() {
                    return false;
                }
                let times = bucket(user, "plantTimes", mode);
                if seconds == 0.0 {
                    times.shift_remove(id);
                } else {
                    times.insert(id.to_owned(), (seconds as i64).into());
                }
            }
            "objective-done" if value == true => {
                bucket(user, "done", mode).insert(id.to_owned(), now.into());
                clear_tally(user, mode, id);
            }
            "objective-done" => {
                for name in ["done", "auto", "checked"] {
                    bucket(user, name, mode).shift_remove(id);
                }
                clear_tally(user, mode, id);
                self.progress.forget(id, now);
            }
            "objective-count" => {
                let Some(n) = value.as_i64() else {
                    return false;
                };
                return self.count(data, user, mode, id, n, now);
            }
            // One more part, such as the second of three markers.
            "objective-step" => {
                // A place that the player crossed off already counts.
                let own = array(&user["checked"][mode][id]["own"]);
                if done_ids(user, mode).contains(id) || own.contains(value) {
                    return false;
                }
                let n = tally(user, mode, id) + 1;
                if !self.count(data, user, mode, id, n, now) {
                    return false;
                }
                if value.is_string() && !done_ids(user, mode).contains(id) {
                    let place = json!({"place": value, "on": true});
                    self.edit(data, user, mode, "place-checked", id, &place, now);
                }
            }
            "quest-done" => {
                let Some(task) = data.tasks(mode).iter().find(|t| t.id == id) else {
                    return false;
                };
                let done = done_ids(user, mode);
                for obj in task.objectives.iter().filter_map(|o| o.id.as_deref()) {
                    // Keep the reason and time of what was ticked before.
                    if value != true || !done.contains(obj) {
                        self.edit(data, user, mode, "objective-done", obj, value, now);
                    }
                }
            }
            "place-checked" => {
                let place = text(&value["place"]);
                if place.is_empty() || objective(data, mode, id).is_none() {
                    return false;
                }
                let checked = bucket(user, "checked", mode);
                let entry = checked.get(id).unwrap_or(&Value::Null);
                // "own" holds those of the keys that the player crossed off.
                let [mut keys, mut own] = ["keys", "own"].map(|k| array(&entry[k]).to_vec());
                for list in [&mut keys, &mut own] {
                    list.retain(|k| k != place);
                    if value["on"] == true {
                        list.push(place.into());
                    }
                }
                if value["on"] != true {
                    self.progress.forget(id, now);
                }
                if keys.is_empty() {
                    checked.shift_remove(id);
                } else {
                    checked.insert(id.to_owned(), json!({"keys": keys, "own": own, "t": now}));
                }
            }
            "route-trader" => {
                let group = object(user).entry("routeTrader").or_insert(Value::Null);
                object(group).insert(mode.to_owned(), id.into());
            }
            "route-pick" => {
                let picks = bucket(user, "routePick", mode);
                if value == "in" || value == "out" {
                    picks.insert(id.to_owned(), value.clone());
                } else {
                    picks.shift_remove(id);
                }
            }
            "packed" => {
                let packed = object(object(user).entry("packed").or_insert(Value::Null));
                if value == true {
                    packed.insert(id.to_owned(), now.into());
                } else {
                    packed.shift_remove(id);
                }
            }
            _ => return false,
        }
        true
    }
}
