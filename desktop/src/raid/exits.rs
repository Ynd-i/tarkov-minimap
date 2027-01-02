use super::{array, num, present, round, text, time, Raid};
use crate::content::exits::{
    exit_chance, exit_needs, exit_order, exit_usable, for_character, inside_outline,
    shared_duplicate, sides_without, LEARN_M,
};
use serde_json::{json, Value};

fn exit_key(exit: &Value) -> String {
    text(&exit["key"]).trim().to_lowercase()
}

/// Saved scans are trusted only in their original scope, and only if every
/// row still matches the current variant. A hand edit can be global.
fn exit_table(rr: &Value, zone: &str, saved: &Value) -> Value {
    let name = text(&rr["nameId"]);
    let own = &saved["exitOrder"][name];
    let scope = if !zone.is_empty() && own[zone].is_object() {
        zone
    } else {
        "*"
    };
    let table = &own[scope];
    let scan = time(&saved["exitOrderAt"][name][scope]) != 0;
    if table.is_object() && (scope != "*" || array(&rr["sides"]).len() < 2 || !scan) {
        if scan {
            let extracts = &rr["extracts"];
            for key in table.as_object().unwrap().keys() {
                if exit_usable(&rr["rules"], key, zone) == Some(false)
                    || exit_chance(&rr["rules"], key) == Some(0.)
                    || !array(extracts).iter().any(|e| {
                        for_character(e, "pmc")
                            && !shared_duplicate(e, extracts, "pmc")
                            && exit_key(e) == *key
                    })
                {
                    return json!({});
                }
            }
        }
        return table.clone();
    }
    let defaults = &exit_order()["maps"][name];
    let keys = if defaults[zone].is_array() {
        &defaults[zone]
    } else {
        &defaults["*"]
    };
    Value::Object(
        array(keys)
            .iter()
            .enumerate()
            .map(|(i, k)| (text(k).to_owned(), (i + 1).into()))
            .collect(),
    )
}

fn learn(user: &mut Value, rr: &Value, spawn: &Value, zone: &Value, by: &str, now: i64) {
    if !spawn.is_object() {
        return;
    }
    let (x, z) = (num(&spawn["x"]), num(&spawn["z"]));
    let name = text(&rr["nameId"]);
    let mut list = array(&user["spawns"][name]).to_vec();
    list.retain(|p| (num(&p["x"]) - x).hypot(num(&p["z"]) - z) > LEARN_M);
    if present(zone) {
        list.push(json!({"x":round(x) as i64,"z":round(z) as i64,"zone":zone,"t":now,"by":by}));
    }
    user["spawns"][name] = list.into();
}

impl Raid {
    pub fn info(&self, key: &Value, user: &Value) -> Value {
        let r = &self.data;
        let rr = &self.rules;
        let side = self.side();
        let pmc = side == "pmc";
        let sides = array(&rr["sides"]);
        let mut out = json!({
            "key":key, "startT":r["startT"], "endT":r["endT"],"clockEnd":r["clockEnd"],
            "side":(!side.is_empty()).then_some(side),
            "autoSide":if present(&r["side"]){&r["side"]}else{&r["listedSide"]},
            "sideOverride":r["sideOverride"],"zone":null,"by":null,"zones":sides.len(),"transit":r["transit"],
            "blocked":[],"hidden":if pmc {array(&r["hidden"])}else{&[]},
            "needs":{},"chance":{},"numbers":{},"listed":false
        });
        if rr.is_null() {
            return out;
        }
        let local = pmc && r["transit"] != true;
        if local {
            if sides.contains(&r["zone"]) {
                out["zone"] = r["zone"].clone();
            } else if sides.len() == 1 {
                out["zone"] = sides[0].clone();
            }
            if present(&out["zone"]) || r["zoneBy"] == "user" {
                out["by"] = r["zoneBy"].clone();
            }
        }
        let zone = text(&out["zone"]).to_owned();
        let pool = Value::Array(
            array(&rr["extracts"])
                .iter()
                .filter(|e| for_character(e, side))
                .cloned()
                .collect(),
        );
        let listed = r["listed"].as_object().is_some_and(|ids| {
            !ids.is_empty()
                && (!present(&r["listedSide"]) || r["listedSide"] == side)
                && ids
                    .keys()
                    .all(|id| array(&pool).iter().any(|e| e["id"] == id.as_str()))
        });
        out["listed"] = listed.into();
        let rules = &rr["rules"];
        let mut blocked = Vec::new();
        for e in array(&rr["extracts"])
            .iter()
            .filter(|e| e["faction"] != "scav")
        {
            let (id, exit) = (text(&e["id"]), text(&e["key"]));
            let chance = exit_chance(rules, exit);
            let confirmed = listed && time(&r["listed"][id]) > 0;
            if let Some(needs) = exit_needs(rules, e) {
                out["needs"][id] = needs.into();
            }
            if let Some(pct) = chance.filter(|&pct| pct != 0. || !confirmed) {
                out["chance"][id] = pct.into();
            }
            let unavailable =
                pmc && (chance == Some(0.) || exit_usable(rules, exit, &zone) == Some(false));
            if !confirmed && (unavailable || shared_duplicate(e, &pool, side)) {
                blocked.push(e["id"].clone());
            }
        }
        if listed {
            out["numbers"] = r["listed"].clone();
            for id in array(&r["uncertain"]) {
                out["numbers"].as_object_mut().unwrap().remove(text(id));
            }
        } else if local {
            let table = exit_table(rr, &zone, user);
            for e in array(&pool) {
                let n = &table[exit_key(e)];
                if time(n) > 0 && !blocked.contains(&e["id"]) {
                    out["numbers"][text(&e["id"])] = n.clone();
                }
            }
        }
        out["blocked"] = blocked.into();
        out
    }

    fn pmc_exit(&self, id: &str) -> Option<&Value> {
        array(&self.rules["extracts"])
            .iter()
            .find(|e| e["id"] == id && e["faction"] != "scav")
    }

    pub fn number(&self, user: &mut Value, id: &str, n: i64) -> bool {
        let Some(exit) = self.pmc_exit(id) else {
            return false;
        };
        let info = self.info(&Value::Null, user);
        if self.side() != "pmc" || self.data["transit"] == true || info["listed"] == true {
            return false;
        }
        let zone = info["zone"].as_str().unwrap_or("*");
        let name = text(&self.rules["nameId"]);
        let mut table = exit_table(&self.rules, text(&info["zone"]), user);
        let key = exit_key(exit);
        let n = n.clamp(0, 20);
        table
            .as_object_mut()
            .unwrap()
            .retain(|k, v| *k != key && *v != n);
        if n > 0 {
            table[key] = n.into();
        }
        user["exitOrder"][name][zone] = table;
        if let Some(scan) = user
            .get_mut("exitOrderAt")
            .and_then(|v| v.get_mut(name))
            .and_then(Value::as_object_mut)
        {
            scan.remove(zone);
        }
        true
    }

    fn scope(&self, exits: &[Value]) -> Option<&str> {
        let rr = &self.rules;
        if self.side() != "pmc"
            || self.data["transit"] == true
            || exits
                .iter()
                .any(|e| exit_chance(&rr["rules"], text(&e["key"])) == Some(0.))
        {
            return None;
        }
        if array(&rr["sides"]).len() < 2 {
            return Some("*");
        }
        let zone = &self.data["zone"];
        if !array(&rr["sides"]).contains(zone)
            || self.data["zoneBy"] == "near"
            || exits
                .iter()
                .any(|e| exit_usable(&rr["rules"], text(&e["key"]), text(zone)) == Some(false))
        {
            return None;
        }
        zone.as_str()
    }

    /// The caller checks OCR confidence and rejects results belonging to a
    /// previous raid, variant or character before entering this method.
    pub fn apply_list(
        &mut self,
        user: &mut Value,
        faction: &str,
        exits: &[Value],
        now: i64,
    ) -> bool {
        if !self.started() || exits.is_empty() || !matches!(faction, "pmc" | "scav") {
            return false;
        }
        let mut listed = json!({});
        for e in exits {
            let id = text(&e["id"]);
            if id.is_empty() || !listed[id].is_null() || time(&e["n"]) <= 0 {
                return false;
            }
            listed[id] = e["n"].clone();
        }
        let r = &mut self.data;
        r["listedSide"] = faction.into();
        r["hidden"]
            .as_array_mut()
            .unwrap()
            .retain(|id| listed[text(id)].is_null());
        r["listed"] = listed;
        r["uncertain"] = exits
            .iter()
            .filter(|e| e["uncertain"] == true)
            .map(|e| e["id"].clone())
            .collect();
        self.settle(user);
        if let Some(zone) = self.scope(exits) {
            let mut table = json!({});
            for e in exits {
                let key = exit_key(e);
                if key.is_empty() || !table[&key].is_null() {
                    return true;
                }
                table[key] = e["n"].clone();
            }
            let name = text(&self.rules["nameId"]);
            user["exitOrder"][name][zone] = table;
            user["exitOrderAt"][name][zone] = now.into();
        }
        true
    }

    fn set_zone(&mut self, user: &mut Value, zone: Value, now: i64) {
        learn(user, &self.rules, &self.data["spawn"], &zone, "user", now);
        self.data["zone"] = zone;
        self.data["zoneBy"] = "user".into();
    }

    pub fn hide_exit(&mut self, user: &mut Value, id: &str, now: i64) -> Value {
        if !self.started() || self.side() != "pmc" {
            return json!({"ok":false});
        }
        let Some(e) = self.pmc_exit(id) else {
            return json!({"ok":false});
        };
        let sides =
            if self.data["transit"] != true && self.info(&Value::Null, user)["listed"] != true {
                sides_without(&self.rules["rules"], text(&e["key"]))
            } else {
                vec![]
            };
        let switch = sides.len() == 1 && self.data["zone"] != sides[0];
        let hidden = self.data["hidden"].as_array_mut().unwrap();
        if switch {
            hidden.retain(|h| h != id);
            self.set_zone(user, Value::from(sides[0].as_str()), now);
            json!({"ok":true,"zone":sides[0],"learned":self.data["spawn"].is_object()})
        } else {
            if !hidden.iter().any(|h| h == id) {
                hidden.push(id.into());
            }
            json!({"ok":true,"zone":null})
        }
    }

    pub fn cycle(&mut self, user: &mut Value, now: i64) -> Value {
        let names = array(&self.rules["sides"]);
        if !self.started()
            || names.len() < 2
            || self.side() != "pmc"
            || self.data["transit"] == true
            || self.info(&Value::Null, user)["listed"] == true
        {
            return json!({"ok":false});
        }
        let selected = names.iter().position(|v| v == &self.data["zone"]);
        self.data["hidden"] = json!([]);
        if let Some(i) = selected {
            self.set_zone(user, names.get(i + 1).cloned().unwrap_or_default(), now);
        } else if self.data["zoneBy"] == "user" {
            learn(
                user,
                &self.rules,
                &self.data["spawn"],
                &Value::Null,
                "user",
                now,
            );
            self.data["zoneBy"] = Value::Null;
            self.settle(user);
        } else {
            self.set_zone(user, names[0].clone(), now);
        }
        json!({"ok":true,"zone":self.data["zone"],"by":self.data["zoneBy"]})
    }

    pub fn end_record(&mut self, user: &mut Value, fix: &Value, now: i64) -> Value {
        let side = self.side().to_owned();
        let r = &mut self.data;
        let rr = &self.rules;
        let mut left = Value::Null;
        if side == "pmc"
            && fix.is_object()
            && (0..=15_000).contains(&(time(&r["endT"]) - time(&fix["t"])))
        {
            let y = num(&fix["y"]);
            let found = array(&rr["extracts"]).iter().find(|e| {
                e["faction"] != "scav"
                    && inside_outline(&e["outline"], num(&fix["x"]), num(&fix["z"]))
                    && match (e["top"].as_f64(), e["bottom"].as_f64()) {
                        (Some(a), Some(b)) => (a.min(b) - 2.0..=a.max(b) + 2.).contains(&y),
                        _ => true,
                    }
            });
            if let Some(e) = found {
                left = e["name"].clone();
                let names = array(&rr["sides"]);
                let without = sides_without(&rr["rules"], text(&e["key"]));
                let sides = names
                    .iter()
                    .filter(|s| !without.iter().any(|v| v == text(s)))
                    .collect::<Vec<_>>();
                if names.len() > 1
                    && sides.len() == 1
                    && (!present(&r["zoneBy"]) || r["zoneBy"] == "near")
                    && r["transit"] != true
                {
                    learn(user, rr, &r["spawn"], sides[0], "exit", now);
                    r["zone"] = sides[0].clone();
                    r["zoneBy"] = "exit".into();
                }
            }
        }
        json!({"t":r["startT"],"end":r["endT"],"map":rr["nameId"],"side":(!side.is_empty()).then_some(side),
            "spawn":r["spawn"],"zone":r["zone"],"by":r["zoneBy"],"hidden":array(&r["hidden"]).len(),"left":left})
    }
}
