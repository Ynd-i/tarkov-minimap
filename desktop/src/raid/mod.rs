//! Match lifecycle shared by historical replay and the live watcher. The raid
//! object is also the route planner's state and the source of raid-now.json.
use crate::content::exits::{is_scav_profile, spawn_guess, SPAWN_S};
use serde_json::{json, Value};
use std::collections::HashSet;

mod exits;
#[cfg(test)]
mod tests;

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn time(v: &Value) -> i64 {
    v.as_f64().unwrap_or_default() as i64
}
fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default()
}
fn round(n: f64) -> f64 {
    (n + 0.5).floor()
}
fn tenth(v: &Value) -> f64 {
    round(num(v) * 10.) / 10.
}
fn present(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.is_empty())
}

/// The game takes everyone out of a raid when its clock runs out. This leaves
/// time for the end to be logged, and for a PC clock that is set a little.
const AFTER_CLOCK: i64 = 5 * 60_000;
/// For a raid whose clock was not read. The longest ones take less than an hour.
/// The rest is for events that extend them, because ending too late does little
/// harm, but ending too early takes the map away in the middle of a raid.
const LONGEST: i64 = 2 * 3_600_000;

fn fresh(scene: i64) -> Value {
    json!({
        "sceneT":scene,"startT":null,"endT":null,"firstPos":null,"profile":null,
        "side":null,"transit":false,"explicitSide":false,"sideOverride":null,
        "listedSide":null,"clockEnd":null,"zone":null,"zoneBy":null,"spawn":null,
        "from":null,"route":null,"hidden":[],"listed":null,"uncertain":[]
    })
}

pub struct Raid {
    pub data: Value,
    pub rules: Value,
    pub pack: Value,
    profiles: HashSet<String>,
}

impl Default for Raid {
    fn default() -> Self {
        Self {
            data: fresh(0),
            rules: Value::Null,
            pack: Value::Null,
            profiles: HashSet::new(),
        }
    }
}

impl Raid {
    pub fn scene(&mut self, t: i64) {
        self.data = fresh(t);
        self.rules = Value::Null;
        self.pack = Value::Null;
    }

    pub fn started(&self) -> bool {
        time(&self.data["startT"]) > 0 && time(&self.data["endT"]) == 0
    }

    /// When a raid ended that is still open although it must be over by now. The
    /// game logs no end if it crashes or is closed.
    pub fn overdue(&self, now: i64) -> Option<i64> {
        let (start, clock) = (time(&self.data["startT"]), time(&self.data["clockEnd"]));
        let end = if clock > start {
            clock + AFTER_CLOCK
        } else {
            start + LONGEST
        };
        (self.started() && now >= end).then_some(end)
    }

    pub fn side(&self) -> &str {
        ["sideOverride", "side", "listedSide"]
            .iter()
            .map(|&field| text(&self.data[field]))
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    }

    /// The selected base profile can arrive one poll after the raid's own
    /// profile. It may refine an inference but never override explicit evidence.
    pub fn character(&mut self, event: &Value) {
        let r = &mut self.data;
        let id = text(&event["profile"]);
        let t = time(&event["t"]);
        let start = time(&r["startT"]);
        if event["kind"] == "selected" {
            if id.is_empty() {
                return;
            }
            self.profiles.insert(id.to_owned());
            if present(&r["profile"])
                && r["explicitSide"] != true
                && time(&r["endT"]) == 0
                && (start == 0 || t <= start)
                && is_scav_profile(text(&r["profile"]), [id])
            {
                r["side"] = "scav".into();
            }
            return;
        }
        if time(&r["endT"]) != 0 || t < time(&r["sceneT"]) {
            return;
        }
        if !id.is_empty()
            && event["kind"] != "location"
            && present(&r["profile"])
            && r["profile"] != id
        {
            return;
        }
        if event["kind"] == "transit" {
            r["transit"] = (time(&event["count"]) > 0).into();
            if r["transit"] == true {
                for key in ["zone", "zoneBy", "spawn"] {
                    r[key] = Value::Null;
                }
            }
        }
        let explicit = present(&event["side"]);
        if id.is_empty() || (r["profile"] == id && r["explicitSide"] == true && !explicit) {
            return;
        }
        self.profiles.insert(id.to_owned());
        r["profile"] = id.into();
        r["explicitSide"] = explicit.into();
        r["side"] = if explicit {
            event["side"].clone()
        } else if is_scav_profile(id, &self.profiles) {
            "scav".into()
        } else {
            "pmc".into()
        };
    }

    pub fn set_character(&mut self, side: &str, user: &Value) -> bool {
        if !self.started() || !matches!(side, "pmc" | "scav" | "auto") {
            return false;
        }
        let before = self.side().to_owned();
        self.data["sideOverride"] = if side == "auto" {
            Value::Null
        } else {
            side.into()
        };
        if self.side() != before {
            self.data["hidden"] = json!([]);
            self.data["route"] = Value::Null;
            self.settle(user);
        }
        true
    }

    pub fn note_start(&mut self, pos: &Value) -> bool {
        let r = &mut self.data;
        if !r["from"].is_null() || time(&r["endT"]) > 0 {
            return false;
        }
        let (t, scene, start) = (time(&pos["t"]), time(&r["sceneT"]), time(&r["startT"]));
        let dt = if start > 0 {
            t - start
        } else if scene > 0 && (0..150_000).contains(&(t - scene)) {
            0
        } else {
            return false;
        };
        if dt < -150_000 {
            return false;
        }
        r["from"] = json!({"x":tenth(&pos["x"]),"z":tenth(&pos["z"]),"secs":(dt.max(0)+500)/1000});
        r["fromY"] = pos["y"].clone();
        true
    }

    pub fn note_spawn(&mut self, pos: &Value) -> bool {
        let r = &mut self.data;
        let (scene, start) = (time(&r["sceneT"]), time(&r["startT"]));
        let Some(t) = pos["t"].as_f64().map(|ms| ms as i64) else {
            return false;
        };
        if scene == 0 && start == 0
            || time(&r["endT"]) > 0
            || t < scene
            || !pos["x"].is_number()
            || !pos["z"].is_number()
            || start != 0 && t < start - 5000
        {
            return false;
        }
        if r["firstPos"]["t"]
            .as_i64()
            .is_some_and(|first| first <= t && (start == 0 || first >= start - 5000))
        {
            return false;
        }
        r["firstPos"] = json!({"x":pos["x"],"z":pos["z"],"t":t});
        true
    }

    pub fn settle(&mut self, user: &Value) -> bool {
        if !self.started()
            || array(&self.rules["sides"]).len() < 2
            || self.data["transit"] == true
            || self.side() != "pmc"
        {
            return false;
        }
        let r = &mut self.data;
        let first = &r["firstPos"];
        if let Some(t) = first["t"].as_i64() {
            let secs = (t - time(&r["startT"])) as f64 / 1000.;
            if (-5.0..=SPAWN_S).contains(&secs)
                && (r["spawn"].is_null() || secs < num(&r["spawn"]["secs"]))
            {
                r["spawn"] =
                    json!({"x":tenth(&first["x"]),"z":tenth(&first["z"]),"secs":secs.max(0.)});
            }
        }
        if r["spawn"].is_null() || r["zoneBy"] == "user" {
            return false;
        }
        let learned = &user["spawns"][text(&self.rules["nameId"])];
        let guess = spawn_guess(
            &self.rules["rules"],
            &r["spawn"],
            num(&r["spawn"]["secs"]),
            learned,
        )
        .unwrap_or_default();
        let changed = r["zone"] != guess["zone"] || r["zoneBy"] != guess["how"];
        if changed {
            r["zone"] = guess["zone"].clone();
            r["zoneBy"] = guess["how"].clone();
        }
        changed
    }

    pub fn snapshot(&self) -> Option<Value> {
        if !self.started() {
            return None;
        }
        let mut saved = json!({"pack":self.pack});
        for key in [
            "startT",
            "sideOverride",
            "zone",
            "zoneBy",
            "spawn",
            "from",
            "firstPos",
            "hidden",
            "listed",
            "listedSide",
        ] {
            saved[key] = self.data[key].clone();
        }
        if !array(&self.data["uncertain"]).is_empty() {
            saved["uncertain"] = self.data["uncertain"].clone();
        }
        Some(saved)
    }

    /// A replay can finish before the periodic save. Prefer a live snapshot
    /// only when it belongs to the same start event.
    pub fn restore(&mut self, saved: &Value) {
        if !self.started() || self.data["startT"] != saved["startT"] {
            return;
        }
        if matches!(text(&saved["sideOverride"]), "pmc" | "scav") {
            self.data["sideOverride"] = saved["sideOverride"].clone();
        }
        if self.data["transit"] != true {
            if present(&saved["zone"]) || present(&saved["zoneBy"]) {
                self.data["zone"] = saved["zone"].clone();
                self.data["zoneBy"] = saved["zoneBy"].clone();
            }
            if saved["spawn"]["secs"]
                .as_f64()
                .is_some_and(|s| s <= SPAWN_S)
            {
                self.data["spawn"] = saved["spawn"].clone();
            }
            self.note_spawn(&saved["firstPos"]);
        }
        let r = &mut self.data;
        if saved["from"].is_object() {
            r["from"] = saved["from"].clone();
            r["route"] = Value::Null;
        }
        if !array(&saved["hidden"]).is_empty() {
            r["hidden"] = saved["hidden"].clone();
        }
        if r["listed"].is_null() && saved["listed"].is_object() {
            r["listed"] = saved["listed"].clone();
            r["uncertain"] = saved["uncertain"].clone();
            r["listedSide"] = if present(&saved["listedSide"]) {
                &saved["listedSide"]
            } else {
                &r["side"]
            }
            .clone();
        }
        if self.pack.is_null() && saved["pack"].is_object() {
            self.pack = saved["pack"].clone();
        }
    }
}
