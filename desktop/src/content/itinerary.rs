//! Adapt quest selection to the live route and the per-map planning panel.
//! A raid keeps its stop numbers when objectives are ticked off. Changing
//! the selected quests after travel has begun restarts at the player.

use super::{
    array, data_mode,
    dataset::item_ids,
    entries, fields,
    maps::labels,
    quests::done_ids,
    route::{bring_list, open, plan_route, set_exit},
    route_here, text, DataStore, Quests, RouteContext,
};
use indexmap::IndexSet;
use serde_json::{json, Value};
use std::collections::HashSet;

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

    pub fn plan(
        &self,
        data: &DataStore,
        user: &mut Value,
        mode: &str,
        ctx: &mut RouteContext<'_>,
    ) -> Value {
        let selection = self.selection(data, user, mode);
        let mut maps = data.plan_for(mode, &selection.active, &selection.done, &Value::Null);
        for map in &mut maps {
            let mut route = selection.route(text(&map["key"]), ctx);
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

impl Selection<'_> {
    fn live_route(
        &self,
        tasks: &[Value],
        def: &Value,
        picks: &Value,
        ctx: &mut RouteContext<'_>,
    ) -> Value {
        let known = &ctx.raid["route"];
        let same_map = known["key"] == def["key"];
        let same = same_map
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
            let begun = same_map
                && array(&known["stops"])
                    .iter()
                    .flat_map(|s| array(&s["objs"]))
                    .any(|o| self.done.contains(text(&o["id"])));
            if begun {
                route_here(ctx.raid, ctx.player);
            }
            let mut route = plan_route(
                tasks,
                &self.done,
                &ctx.raid["from"],
                ctx.exits,
                &labels(def),
                picks,
            );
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
        let all = self
            .data
            .map_quests(self.mode, key, &Value::Null, Some(&self.active));
        let picks = &self.user["routePick"][self.mode];
        let live = ctx.info["key"] == key
            && ctx.info["side"] == "pmc"
            && ctx.raid["from"].is_object()
            && ctx.raid["endT"].as_i64().is_none_or(|t| t == 0);
        let mut route = if live {
            self.live_route(&all, def, picks, ctx)
        } else {
            plan_route(
                &all,
                &self.done,
                &Value::Null,
                &Value::Null,
                &labels(def),
                picks,
            )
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
        let mut stops = route["stops"].take();
        for stop in stops.as_array_mut().into_iter().flatten() {
            let mut complete = true;
            for obj in stop["objs"].as_array_mut().into_iter().flatten() {
                let done =
                    self.done.contains(text(&obj["id"])) || !selected.contains(text(&obj["task"]));
                obj["done"] = done.into();
                complete &= done;
            }
            stop["done"] = complete.into();
        }
        let next = array(&stops)
            .iter()
            .find(|s| s["done"] != true)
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
                quest["done"] =
                    (!array(&t["objectives"]).iter().any(|o| open(o, &self.done))).into();
                quest["bring"] = bring_list(&[t], &self.done, array(&stops));
                quest["objs"] = Value::Array(
                    array(&t["objectives"])
                        .iter()
                        .map(|obj| {
                            let mut row = fields(obj, &["id", "text", "optional", "bring"]);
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
                    let mut row = fields(o, &["text", "bring"]);
                    row["task"] = task["name"].clone();
                    row["many"] = if o["anyOf"] == true && count > 1 {
                        count.into()
                    } else {
                        0.into()
                    };
                    objs[id] = row;
                }
                if open(o, &self.done) && count == 0 {
                    let mut row = fields(o, &["id", "text", "bring"]);
                    row["task"] = task["name"].clone();
                    loose.push(row);
                }
            }
        }
        let mut out = json!({
            "key": key, "name": self.data.map_name(key), "live": live,
            "from": live.then_some(&ctx.raid["from"]),
            "exit": route["exit"], "total": route["total"], "next": next,
            "packed": entries(&self.user["packed"]).map(|(key, _)| key).collect::<Vec<_>>(),
            "prices": data_mode(self.mode) != "pve"
        });
        out["stops"] = stops;
        out["quests"] = Value::Array(quests);
        out["objs"] = objs;
        out["loose"] = Value::Array(loose);
        out["bring"] = bring;
        out["items"] = items;
        out
    }
}
