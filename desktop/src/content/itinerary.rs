//! Adapt quest selection to the live route and the per-map planning panel.
//! A raid keeps its stop numbers when objectives are ticked off. Changing
//! the selected quests after travel has begun restarts at the player.

use super::{
    array, data_mode,
    dataset::item_ids,
    entries, fields,
    floorplan::has_ways,
    guide::{conditions, ids, Errand, Trip},
    maps::labels,
    quests::{done_ids, passed, route_trader, tally},
    route::{bring_list, open, plan_route, set_exit, Wish},
    route_here, text, DataStore, Quests, RouteContext, Xz,
};
use indexmap::IndexSet;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

struct Selection<'a> {
    data: &'a DataStore,
    user: &'a Value,
    mode: &'a str,
    active: IndexSet<String>,
    done: IndexSet<String>,
}

impl Quests {
    fn selection<'a>(
        &self,
        data: &'a DataStore,
        user: &'a mut Value,
        mode: &'a str,
    ) -> Selection<'a> {
        let active = self.active(data, user, mode);
        let done = done_ids(user, mode);
        Selection {
            data,
            user,
            mode,
            active,
            done,
        }
    }

    pub fn route(
        &self,
        data: &DataStore,
        user: &mut Value,
        mode: &str,
        key: &str,
        ctx: &mut RouteContext<'_>,
    ) -> Value {
        self.selection(data, user, mode).route(key, ctx)
    }

    /// The search for the way on foot, while the route has straight lines.
    pub fn errand(
        &self,
        data: &DataStore,
        user: &mut Value,
        mode: &str,
        key: &str,
        ctx: &RouteContext<'_>,
        rules: &Value,
    ) -> Option<Errand> {
        let known = &ctx.raid["route"];
        if known["key"] != key
            || !known["walk"].is_null()
            || array(&known["stops"]).is_empty()
            || !has_ways(&data.cache_dir, key)
        {
            return None;
        }
        let def = data.def(key)?;
        let conditions = conditions(rules, &user["packed"]);
        let s = self.selection(data, user, mode);
        let tasks = data.map_quests(mode, key, &Value::Null, Some(&s.active));
        let mut start = ctx.raid["from"].clone();
        start["y"] = ctx.raid["fromY"].clone();
        let trip = Trip {
            tasks,
            done: s.done.clone(),
            start,
            exits: ctx.exits.clone(),
            labels: labels(def),
            picks: s.user["routePick"][mode].clone(),
            trader: route_trader(s.user, mode).to_owned(),
            base: known.clone(),
        };
        Some(Errand::new(
            data.cache_dir.clone(),
            def.clone(),
            conditions,
            trip,
        ))
    }

    /// The traders you can work for now, by the standing their quests pay.
    pub fn traders(&self, data: &DataStore, user: &mut Value, mode: &str) -> Value {
        let s = self.selection(data, user, mode);
        Value::Array(data.plan_traders(mode, &s.active, &s.done))
    }

    pub fn plan(
        &self,
        data: &DataStore,
        user: &mut Value,
        mode: &str,
        ctx: &mut RouteContext<'_>,
    ) -> Value {
        let selection = self.selection(data, user, mode);
        let filter = json!({"trader": route_trader(selection.user, mode)});
        let (active, done) = (&selection.active, &selection.done);
        let mut maps = data.plan_for(mode, active, done, &filter);
        let mut routes = HashMap::new();
        let mut off = HashSet::new();
        for map in &maps {
            let key = text(&map["key"]);
            let route = selection.route(key, ctx);
            for q in array(&route["quests"]).iter().filter(|q| q["in"] != true) {
                off.insert((key.to_owned(), text(&q["id"]).to_owned()));
            }
            routes.insert(key.to_owned(), route);
        }
        // What the route leaves out must not make its map look better either.
        if !off.is_empty() {
            maps = data.plan_without(mode, active, done, &filter, &off);
        }
        for map in &mut maps {
            let mut route = routes.remove(text(&map["key"])).unwrap_or_default();
            map["going"] = array(&route["quests"])
                .iter()
                .filter(|q| q["in"] == true && q["done"] != true)
                .count()
                .into();
            map["stops"] = array(&route["stops"]).len().into();
            map["bring"] = route["bring"].take();
            map["items"] = route["items"].take();
        }
        Value::Array(maps)
    }
}

const STEP: [&str; 6] = ["id", "text", "optional", "bring", "count", "got"];

/// A step the player can tick off, wherever the panel shows it.
fn step(obj: &Value, task: &Value, keys: &[&str]) -> Value {
    let mut row = fields(obj, keys);
    row["task"] = task["name"].clone();
    row
}

impl Selection<'_> {
    /// Whether the player has been to one of the stops.
    fn begun(&self, route: &Value, tasks: &[Value]) -> bool {
        let passed = passed(self.user, self.mode, tasks);
        array(&route["stops"])
            .iter()
            .flat_map(|s| array(&s["objs"]))
            .map(|o| text(&o["id"]))
            .any(|id| self.done.contains(id) || passed.contains(id))
    }

    fn live_route(
        &self,
        tasks: &[Value],
        def: &Value,
        picks: &Value,
        ctx: &mut RouteContext<'_>,
    ) -> Value {
        let known = &ctx.raid["route"];
        let same_map = known["key"] == def["key"];
        let trader = route_trader(self.user, self.mode);
        let stopped: HashSet<_> = array(&known["stops"])
            .iter()
            .flat_map(|s| array(&s["objs"]))
            .map(|o| text(&o["id"]))
            .collect();
        // A step that was done when the route was made has no stop. It needs
        // one after the player opens it again.
        let missing = |task: &Value| {
            array(&known["quests"])
                .iter()
                .any(|q| q["id"] == task["id"] && q["in"] == true)
                && array(&task["objectives"]).iter().any(|o| {
                    open(o, &self.done)
                        && !stopped.contains(text(&o["id"]))
                        && array(&o["points"]).iter().any(|p| Xz::point(p).is_some())
                })
        };
        // The walls can come after the first stops. The way on foot then starts at
        // the player.
        let late = known["walk"].is_null()
            && has_ways(&self.data.cache_dir, text(&def["key"]))
            && Xz::point(ctx.player).is_some()
            && self.begun(known, tasks);
        let same = same_map
            && !late
            && text(&known["trader"]) == trader
            && (known["walk"] != true || known["exits"] == ids(ctx.exits))
            && !tasks.iter().any(missing)
            && tasks.iter().all(|task| {
                let id = text(&task["id"]);
                known["picks"][id] == picks[id]
                    && (array(&known["quests"]).iter().any(|q| q["id"] == id)
                        || !array(&task["objectives"])
                            .iter()
                            .any(|o| open(o, &self.done)))
            });
        if same {
            set_exit(&mut ctx.raid["route"], ctx.exits);
        } else {
            if same_map && self.begun(known, tasks) {
                route_here(ctx.raid, ctx.player);
            }
            let wish = Wish {
                tasks,
                done: &self.done,
                start: &ctx.raid["from"],
                exits: ctx.exits,
                labels: &labels(def),
                picks,
                trader,
            };
            let mut route = plan_route(wish, None);
            route["trader"] = trader.into();
            route["key"] = def["key"].clone();
            route["picks"] = if picks.is_object() {
                picks.clone()
            } else {
                json!({})
            };
            ctx.raid["route"] = route;
        }
        ctx.raid["route"].clone()
    }

    fn route(&self, key: &str, ctx: &mut RouteContext<'_>) -> Value {
        let Some(def) = self.data.def(key) else {
            return Value::Null;
        };
        let mut all = self
            .data
            .map_quests(self.mode, key, &Value::Null, Some(&self.active));
        for task in &mut all {
            for obj in task["objectives"].as_array_mut().into_iter().flatten() {
                let got = tally(self.user, self.mode, text(&obj["id"]));
                if got > 0 {
                    obj["got"] = got.into();
                }
            }
        }
        let picks = &self.user["routePick"][self.mode];
        let live = ctx.info["key"] == key
            && ctx.info["side"] == "pmc"
            && ctx.raid["from"].is_object()
            && ctx.raid["endT"].as_i64().is_none_or(|t| t == 0);
        let mut route = if live {
            self.live_route(&all, def, picks, ctx)
        } else {
            let wish = Wish {
                tasks: &all,
                done: &self.done,
                start: &Value::Null,
                exits: &Value::Null,
                labels: &labels(def),
                picks,
                trader: route_trader(self.user, self.mode),
            };
            plan_route(wish, None)
        };
        let going: HashSet<_> = array(&route["quests"])
            .iter()
            .filter(|q| q["in"] == true)
            .map(|q| text(&q["id"]))
            .collect();
        let tasks: Vec<_> = all
            .iter()
            .filter(|t| going.contains(text(&t["id"])))
            .collect();
        let selected: HashSet<_> = tasks.iter().map(|t| text(&t["id"])).collect();
        let passed = if live {
            passed(self.user, self.mode, &all)
        } else {
            IndexSet::new()
        };
        let mut stops = route["stops"].take();
        for stop in stops.as_array_mut().into_iter().flatten() {
            let [mut complete, mut been] = [true; 2];
            for obj in stop["objs"].as_array_mut().into_iter().flatten() {
                let done =
                    self.done.contains(text(&obj["id"])) || !selected.contains(text(&obj["task"]));
                obj["done"] = done.into();
                complete &= done;
                been &= done || passed.contains(text(&obj["id"]));
            }
            stop["done"] = complete.into();
            if been {
                stop["passed"] = true.into();
            }
        }
        let next = array(&stops)
            .iter()
            .find(|s| s["passed"] != true)
            .and_then(|s| s["n"].as_u64())
            .unwrap_or_default();
        let bring = bring_list(&tasks, &self.done, array(&stops));
        let quests: Vec<_> = array(&route["quests"])
            .iter()
            .filter_map(|q| {
                let t = all.iter().find(|t| t["id"] == q["id"])?;
                let mut quest = q.clone();
                quest["name"] = t["name"].clone();
                quest["trader"] = t["trader"].clone();
                if !t["unlocks"].is_null() {
                    quest["unlocks"] = t["unlocks"].clone();
                }
                quest["done"] =
                    (!array(&t["objectives"]).iter().any(|o| open(o, &self.done))).into();
                quest["bring"] = bring_list(&[t], &self.done, array(&stops));
                quest["objs"] = Value::Array(
                    array(&t["objectives"])
                        .iter()
                        .map(|obj| {
                            let mut row = fields(obj, &STEP);
                            row["done"] = self.done.contains(text(&obj["id"])).into();
                            row["points"] = Value::Array(
                                array(&obj["points"])
                                    .iter()
                                    .map(|p| fields(p, &["x", "y", "z", "outline"]))
                                    .collect(),
                            );
                            row
                        })
                        .collect(),
                );
                Some(quest)
            })
            .collect();

        let mut items = json!({});
        let quest_ids = quests
            .iter()
            .flat_map(|q| array(&q["objs"]))
            .flat_map(|o| item_ids(&o["bring"]));
        let packed_ids = ["items", "keys", "gear"]
            .into_iter()
            .flat_map(|k| array(&bring[k]))
            .flat_map(|b| array(&b["ids"]))
            .filter_map(Value::as_str);
        for id in quest_ids.chain(packed_ids) {
            items[id] = self.data.items["items"]
                .get(id)
                .cloned()
                .unwrap_or_else(|| json!({}));
        }
        let placed: HashSet<_> = array(&stops)
            .iter()
            .flat_map(|s| array(&s["objs"]))
            .map(|o| text(&o["id"]))
            .collect();
        let mut objs = json!({});
        let mut loose = vec![];
        for task in tasks {
            for o in array(&task["objectives"]) {
                let id = text(&o["id"]);
                let count = array(&o["points"]).len();
                if placed.contains(id) {
                    let mut row = step(o, task, &["text", "bring", "count", "got"]);
                    row["many"] = if o["anyOf"] == true && count > 1 {
                        count.into()
                    } else {
                        0.into()
                    };
                    objs[id] = row;
                }
                if open(o, &self.done) && count == 0 {
                    loose.push(step(o, task, &STEP));
                }
            }
        }
        // Done steps leave the route the next time it is made. Keep them at
        // hand, so a wrong tick or a missing part can always be corrected.
        let finished: Vec<_> = all
            .iter()
            .flat_map(|task| array(&task["objectives"]).iter().map(move |o| (task, o)))
            .filter(|(_, o)| {
                let id = text(&o["id"]);
                self.done.contains(id) && objs[id].is_null()
            })
            .map(|(task, o)| step(o, task, &STEP))
            .collect();
        let mut out = json!({
            "key": key, "name": self.data.map_name(key), "live": live,
            "from": live.then_some(&ctx.raid["from"]),
            "exit": route["exit"], "total": route["total"], "next": next,
            "packed": entries(&self.user["packed"]).map(|(key, _)| key).collect::<Vec<_>>(),
            "prices": data_mode(self.mode) != "pve"
        });
        if live && route["walk"] == true {
            out["walk"] = true.into();
        }
        out["stops"] = stops;
        out["quests"] = Value::Array(quests);
        out["objs"] = objs;
        out["loose"] = Value::Array(loose);
        if !finished.is_empty() {
            out["finished"] = Value::Array(finished);
        }
        let trader = route_trader(self.user, self.mode);
        if !trader.is_empty() {
            out["trader"] = trader.into();
        }
        out["bring"] = bring;
        out["items"] = items;
        out
    }
}
