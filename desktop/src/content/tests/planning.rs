use super::*;

fn task(id: &str, trader: &str, rep: f64, xp: i64, objectives: Value) -> Value {
    json!({"id":id,"name":format!("Task {id}"),"trader":trader,"level":1,"kappa":false,
        "xp":xp,"rep":[{"trader":trader,"standing":rep}],"repOwn":rep,"objectives":objectives})
}

fn sample() -> Vec<Value> {
    let obj = |id: &str, map: &str| json!({"id":id,"text":format!("Do {id}"),"type":"visit","maps":[map]});
    vec![
        task(
            "a",
            "Prapor",
            0.05,
            10000,
            json!([obj("a1", "mC"), obj("a2", "mC")]),
        ),
        task(
            "b",
            "Therapist",
            0.03,
            8000,
            json!([obj("b1", "mC"), obj("b2", "mW")]),
        ),
        task(
            "c",
            "Prapor",
            0.02,
            30000,
            json!([obj("c1","mW"),{"id":"c2","type":"giveItem","maps":[]}]),
        ),
        task("d", "Skier", 0.0, 5000, json!([obj("d1", "mFn")])),
        task("e", "Jaeger", 0.1, 9000, json!([obj("e1", "mS")])),
        task(
            "f",
            "Peacekeeper",
            0.04,
            7000,
            json!([{"id":"f1","maps":["mFn"],"optional":true},{"id":"f2","maps":[]}]),
        ),
        task(
            "g",
            "Ragman",
            0.01,
            100,
            json!([
                {"id":"g1","zones":[{"map":"mS","x":0,"y":0,"z":0}]},
                {"id":"g2","locs":[{"map":"mS","pts":[[1,2,3]]}]}
            ]),
        ),
    ]
}

fn keys(maps: &[Value]) -> Vec<&str> {
    maps.iter().map(|m| text(&m["key"])).collect()
}

#[test]
fn ranking_counts_open_mapped_work_and_weights_positive_standing() {
    let data = tasks_data(Value::Array(sample()));
    let active = ids(&["a", "b", "c", "d", "f", "g"]);
    let plan = data.plan_for("Regular", &active, &ids(&[]), &Value::Null);
    assert_eq!(keys(&plan), ["customs", "woods", "shoreline", "factory"]);
    assert_eq!(
        plan.iter().map(|m| text(&m["tier"])).collect::<Vec<_>>(),
        ["S", "A", "C", "C"]
    );
    assert_eq!(plan[0]["score"], 6.64);
    assert_eq!(plan[0]["rep"], 0.08);
    assert_eq!(plan[0]["xp"], 18000);
    assert_eq!(plan[0]["finishable"], 1);
    assert_eq!(plan[0]["by"], "standing");
    assert_eq!(plan[1]["score"], 3.84);
    assert_eq!(plan[2]["tasks"][0]["open"], 2);
    assert_eq!(plan[3]["score"], 0.05);
    assert_eq!(
        plan[0]["tasks"][0]["objectives"],
        json!([{"id":"a1","text":"Do a1"},{"id":"a2","text":"Do a2"}])
    );
    let traders = data.plan_traders("Regular", &active, &ids(&[]));
    assert_eq!(
        Value::Array(traders),
        json!([
            {"trader":"Prapor","tasks":2,"rep":0.07},{"trader":"Therapist","tasks":1,"rep":0.03},
            {"trader":"Ragman","tasks":1,"rep":0.01},{"trader":"Skier","tasks":1,"rep":0}
        ])
    );
}

#[test]
fn completed_objectives_shift_the_share_and_optional_work_never_adds_a_map() {
    let data = tasks_data(Value::Array(sample()));
    let plan = data.plan_for(
        "Regular",
        &ids(&["a", "b", "c", "d", "f", "g"]),
        &ids(&["a1", "b1", "d1"]),
        &Value::Null,
    );
    assert_eq!(keys(&plan), ["woods", "customs", "shoreline"]);
    assert_eq!(plan[1]["tasks"][0]["open"], 1);
    assert_eq!(plan[1]["tasks"][0]["total"], 2);
    let b = array(&plan[0]["tasks"])
        .iter()
        .find(|t| t["id"] == "b")
        .unwrap();
    assert_eq!(b["finishHere"], true);
    assert_eq!(b["share"], 1);
    assert!(data
        .plan_for(
            "Regular",
            &ids(&["a", "f"]),
            &ids(&["a1", "a2"]),
            &Value::Null
        )
        .is_empty());
    assert!(data
        .plan_for("Regular", &ids(&[]), &ids(&[]), &Value::Null)
        .is_empty());
}

#[test]
fn trader_filters_include_cross_rewards_and_sort_by_experience_on_ties() {
    let mut tasks = sample();
    tasks.push(task(
        "h",
        "Mechanic",
        0.05,
        20000,
        json!([{"id":"h1","maps":["mC"]}]),
    ));
    tasks.push(
        json!({"id":"x","name":"Cross","trader":"Skier","objectives":[{"id":"x1","maps":["mS"]}],
        "rep":[{"trader":"Prapor","standing":0.02},{"trader":"Skier","standing":-0.05}]}),
    );
    let data = tasks_data(Value::Array(tasks));
    let active = ids(&["a", "b", "c", "d", "f", "g", "h", "x"]);
    let filtered = data.plan_for("Regular", &active, &ids(&[]), &json!({"trader":["Prapor"]}));
    assert_eq!(keys(&filtered), ["customs", "woods", "shoreline"]);
    assert_eq!(filtered[2]["rep"], 0.02);
    assert_eq!(
        filtered,
        data.plan_for("Regular", &active, &ids(&[]), &json!({"trader":"Prapor"}))
    );
    let paying = data.plan_for("Regular", &active, &ids(&[]), &json!({"onlyRep":true}));
    assert!(!keys(&paying).contains(&"factory"));
    let names: Vec<_> = array(&paying[0]["tasks"])
        .iter()
        .map(|t| text(&t["id"]))
        .collect();
    assert_eq!(names, ["h", "a", "b"]);
}

#[test]
fn live_route_keeps_stop_numbers_until_selection_changes_then_restarts_here() {
    let task_at = |id: &str, x: i32| {
        task(
            id,
            "T",
            0.75,
            3000,
            json!([{
                "id":format!("o{id}"),"type":"mark","text":format!("Place {id}"),"optional":false,
                "zones":[{"map":"mC","x":x,"y":0,"z":0}],
                "bring":{"items":["ms"],"n":1,"keys":[["key"]]}
            }]),
        )
    };
    let mut data = tasks_data(json!([
        task_at("a", 100),
        task_at("b", 200),
        task_at("c", 300)
    ]));
    data.items = std::sync::Arc::new(json!({"items":{"ms":{"name":"Marker","price":1500}}}));
    let mut q = Quests::default();
    let mut user = json!({"packed":{"k:key":1}});
    for id in ["a", "b", "c"] {
        q.edit(
            &data,
            &mut user,
            "Regular",
            "quest-active",
            id,
            &json!(true),
            1,
        );
    }
    let mut raid = json!({"from":{"x":0,"z":0,"secs":3}});
    let info = json!({"key":"customs","side":"pmc"});
    let player = json!({"x":400,"z":10});
    let exits = json!([{"id":"e","name":"Gate","x":400,"z":0}]);
    let mut ctx = RouteContext {
        raid: &mut raid,
        info: &info,
        player: &player,
        exits: &exits,
    };
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(route["total"], 400);
    assert_eq!(route["next"], 1);
    assert_eq!(route["bring"]["items"][0]["n"], 3);
    assert_eq!(route["items"]["ms"]["price"], 1500);
    assert_eq!(route["packed"], json!(["k:key"]));
    assert_eq!(route["live"], true);
    q.edit(
        &data,
        &mut user,
        "Regular",
        "objective-done",
        "oa",
        &json!(true),
        20,
    );
    let after = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(after["next"], 2);
    assert_eq!(after["stops"][0]["done"], true);
    assert_eq!(after["bring"]["items"][0]["n"], 2);
    let plan = q.plan(&data, &mut user, "Regular", &mut ctx);
    assert_eq!(plan[0]["going"], 2);
    assert_eq!(plan[0]["stops"], 3);
    assert_eq!(plan[0]["bring"], after["bring"]);
    q.edit(
        &data,
        &mut user,
        "Regular",
        "route-pick",
        "b",
        &json!("out"),
        30,
    );
    let changed = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(changed["from"]["here"], true);
    assert_eq!(changed["from"]["secs"], 3);
    assert_eq!(num(&changed["from"]["x"]), 400.0);
    assert_eq!(changed["next"], 1);
    assert_eq!(changed["stops"][0]["objs"][0]["id"], "oc");
    assert_eq!(changed["bring"]["items"][0]["n"], 1);
    assert!(route_here(ctx.raid, &player));
    assert!(ctx.raid["route"].is_null());
    ctx.raid["endT"] = 99.into();
    assert!(!route_here(ctx.raid, &player));
    let preview = q.route(&data, &mut user, "Pve", "customs", &mut ctx);
    assert_eq!(preview["live"], false);
    assert_eq!(preview["prices"], false);
    assert_eq!(preview["stops"], json!([]));
}

#[test]
fn a_trader_leads_the_ranking_and_the_route_and_the_rest_only_joins_on_the_way() {
    let at = |id: &str, trader: &str, rep: f64, map: &str, x: i32| {
        task(
            id,
            trader,
            rep,
            1000,
            json!([{"id":format!("o{id}"),"type":"visit","zones":[{"map":map,"x":x,"y":0,"z":0}]}]),
        )
    };
    let data = tasks_data(json!([
        at("small", "Skier", 0.01, "mC", 1000),
        at("big", "Prapor", 0.5, "mC", 5000),
        at("way", "Prapor", 0.01, "mC", 500),
        at("woods", "Prapor", 0.9, "mW", 0)
    ]));
    let mut q = Quests::default();
    let mut user = json!({});
    for id in ["small", "big", "way", "woods"] {
        let on = json!(true);
        q.edit(&data, &mut user, "Regular", "quest-active", id, &on, 1);
    }
    let mut raid = json!({"from":{"x":0,"z":0,"secs":3}});
    let info = json!({"key":"customs","side":"pmc"});
    let player = json!({"x":10,"z":0});
    let mut ctx = RouteContext {
        raid: &mut raid,
        info: &info,
        player: &player,
        exits: &Value::Null,
    };
    let going = |route: &Value| {
        let mut ids: Vec<_> = array(&route["quests"])
            .iter()
            .filter(|q| q["in"] == true)
            .map(|q| text(&q["id"]).to_owned())
            .collect();
        ids.sort();
        ids
    };
    let everyone = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(going(&everyone), ["big", "small", "way"]);
    assert_eq!(
        q.plan(&data, &mut user, "Regular", &mut ctx)[0]["key"],
        "woods"
    );
    let none = Value::Null;
    assert!(q.edit(
        &data,
        &mut user,
        "Regular",
        "route-trader",
        "Skier",
        &none,
        2
    ));
    let plan = q.plan(&data, &mut user, "Regular", &mut ctx);
    assert_eq!(keys(array(&plan)), ["customs"]);
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(route["trader"], "Skier");
    // The large reward 4 km further is left out, the one half way joins.
    assert_eq!(going(&route), ["small", "way"]);
    assert_eq!(route["quests"][0]["id"], "small");
    assert_eq!(route["quests"][1]["mine"], false);
    // The choice belongs to the character mode it was made in.
    let pve = q.route(&data, &mut user, "Pve", "customs", &mut ctx);
    assert_eq!(pve["trader"], Value::Null);
    q.edit(&data, &mut user, "Regular", "route-trader", "", &none, 3);
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(going(&route), ["big", "small", "way"]);
    let traders = q.traders(&data, &mut user, "Regular");
    assert_eq!(traders[0]["trader"], "Prapor");
}

#[test]
fn parts_can_be_counted_and_a_finished_step_reopened_in_a_new_raid() {
    let data = tasks_data(json!([task(
        "a",
        "T",
        0.75,
        3000,
        json!([
            {"id":"mark","type":"mark","count":3,"zones":[{"map":"mC","x":100,"y":0,"z":0}],
             "bring":{"items":["ms"],"n":3}},
            {"id":"see","type":"visit","zones":[{"map":"mC","x":200,"y":0,"z":0}]},
            {"id":"give","type":"giveItem","text":"Hand over","count":2}
        ]),
    )]));
    let mut q = Quests::default();
    let mut user = json!({});
    let mut raid = json!({"from":{"x":0,"z":0,"secs":3}});
    let info = json!({"key":"customs","side":"pmc"});
    let mut ctx = RouteContext {
        raid: &mut raid,
        info: &info,
        player: &Value::Null,
        exits: &Value::Null,
    };
    let on = json!(true);
    let edit = |q: &mut Quests, user: &mut Value, action: &str, id: &str, v: Value| {
        q.edit(&data, user, "Regular", action, id, &v, 10)
    };
    edit(&mut q, &mut user, "quest-active", "a", on.clone());
    assert!(edit(
        &mut q,
        &mut user,
        "objective-step",
        "mark",
        Value::Null
    ));
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(route["objs"]["mark"]["got"], 1);
    assert_eq!(route["bring"]["items"][0]["n"], 2);
    let p = q.payload(&data, &mut user, "Regular", "customs");
    assert_eq!(p["tally"], json!({"mark":1}));
    assert_eq!(p["elsewhere"]["a"][0]["id"], "give");
    assert_eq!(p["elsewhere"]["a"][0]["count"], 2);
    // Another click on a place that already counts changes nothing.
    for counts in [true, false] {
        let place = json!("100:0");
        assert_eq!(
            edit(&mut q, &mut user, "objective-step", "mark", place),
            counts
        );
        let p = q.payload(&data, &mut user, "Regular", "customs");
        assert_eq!(p["tally"], json!({"mark":2}));
    }
    edit(&mut q, &mut user, "objective-step", "mark", Value::Null);
    assert!(!edit(
        &mut q,
        &mut user,
        "objective-step",
        "mark",
        Value::Null
    ));
    let p = q.payload(&data, &mut user, "Regular", "customs");
    assert_eq!(p["done"], json!(["mark"]));
    assert_eq!(p["tally"], Value::Null);
    // A new raid makes a new route. What was done stays within reach.
    ctx.raid["route"] = Value::Null;
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(array(&route["stops"]).len(), 1);
    assert_eq!(route["finished"][0]["id"], "mark");
    // One part was missing after all, so its stop has to come back.
    assert!(edit(&mut q, &mut user, "objective-count", "mark", json!(2)));
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(array(&route["stops"]).len(), 2);
    assert_eq!(route["finished"], Value::Null);
    assert_eq!(route["objs"]["mark"]["got"], 2);
    assert_eq!(route["bring"]["items"][0]["n"], 1);
    assert!(edit(&mut q, &mut user, "quest-done", "a", on.clone()));
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert!(array(&route["stops"]).iter().all(|s| s["done"] == true));
    let p = q.payload(&data, &mut user, "Regular", "customs");
    assert_eq!(array(&p["done"]).len(), 3);
    assert!(edit(&mut q, &mut user, "quest-done", "a", json!(false)));
    let p = q.payload(&data, &mut user, "Regular", "customs");
    assert_eq!(p["done"], json!([]));
    assert!(!edit(&mut q, &mut user, "quest-done", "none", on.clone()));
    assert!(!edit(
        &mut q,
        &mut user,
        "objective-count",
        "none",
        json!(1)
    ));
    let place = |on: bool| json!({"place":"100:0","on":on});
    assert!(edit(
        &mut q,
        &mut user,
        "place-checked",
        "mark",
        place(true)
    ));
    let p = q.payload(&data, &mut user, "Regular", "customs");
    assert_eq!(p["checked"], json!({"mark":["100:0"]}));
    assert!(edit(
        &mut q,
        &mut user,
        "place-checked",
        "mark",
        place(false)
    ));
    let p = q.payload(&data, &mut user, "Regular", "customs");
    assert_eq!(p["checked"], json!({}));
}

#[test]
fn quests_switched_off_in_the_route_do_not_rank_their_map() {
    let at = |id: &str, rep: f64, map: &str| {
        let zone = json!({"map":map,"x":100,"y":0,"z":0});
        let obj = json!([{"id":format!("o{id}"),"type":"visit","zones":[zone]}]);
        task(id, "T", rep, 1000, obj)
    };
    let data = tasks_data(json!([
        at("big", 0.9, "mC"),
        at("small", 0.3, "mC"),
        at("woods", 0.5, "mW")
    ]));
    let mut q = Quests::default();
    let mut user = json!({});
    for id in ["big", "small", "woods"] {
        q.edit(
            &data,
            &mut user,
            "Regular",
            "quest-active",
            id,
            &json!(true),
            1,
        );
    }
    let mut ctx = RouteContext {
        raid: &mut json!({}),
        info: &Value::Null,
        player: &Value::Null,
        exits: &Value::Null,
    };
    let plan = q.plan(&data, &mut user, "Regular", &mut ctx);
    assert_eq!(keys(array(&plan)), ["customs", "woods"]);
    assert!(plan[0]["off"].is_null());
    let out = json!("out");
    q.edit(&data, &mut user, "Regular", "route-pick", "big", &out, 2);
    let plan = q.plan(&data, &mut user, "Regular", &mut ctx);
    assert_eq!(keys(array(&plan)), ["woods", "customs"]);
    assert_eq!(plan[1]["rep"], 0.3);
    assert_eq!(plan[1]["off"], 1);
    assert_eq!(array(&plan[1]["tasks"]).len(), 1);
    // Without any quest left the map must stay, to switch them on again.
    q.edit(&data, &mut user, "Regular", "route-pick", "small", &out, 3);
    let plan = q.plan(&data, &mut user, "Regular", &mut ctx);
    assert_eq!(keys(array(&plan)), ["woods", "customs"]);
    assert_eq!(plan[1]["score"], 0);
    assert_eq!(plan[1]["stops"], 0);
}

#[test]
fn a_quest_counts_the_whole_chain_behind_it_once() {
    let link = |id: &str, needs: &[&str]| {
        let mut t = task(
            id,
            "T",
            0.1,
            0,
            json!([{"id":format!("o{id}"),"maps":["mC"]}]),
        );
        t["needs"] = json!(needs);
        t
    };
    // Two branches that join again, and a loop that must not hang.
    let data = tasks_data(json!([
        link("a", &[]),
        link("b", &["a"]),
        link("c", &["a"]),
        link("d", &["b", "c"]),
        link("e", &["d", "f"]),
        link("f", &["e"])
    ]));
    let index = data.quest_index("Regular");
    assert_eq!(index[0]["unlocks"], 5);
    assert!(array(&index)[1..].iter().all(|q| q["unlocks"].is_null()));
}

#[test]
fn the_route_goes_on_after_the_player_has_been_there() {
    let at = |x: i32| json!({"map":"mC","x":x,"y":0,"z":0});
    let data = tasks_data(json!([task(
        "a",
        "T",
        0.75,
        3000,
        json!([
            {"id":"stash","type":"plantItem","count":2,"zones":[at(100)]},
            {"id":"both","type":"plantItem","count":2,"zones":[at(300), at(400)]},
            {"id":"either","type":"plantItem","count":1,"zones":[at(600), at(700)]},
            {"id":"item","type":"findQuestItem","locs":[{"map":"mC","pts":[[900,0,0],[1000,0,0]]}]}
        ]),
    )]));
    let mut q = Quests::default();
    let mut user = json!({});
    q.edit(
        &data,
        &mut user,
        "Regular",
        "quest-active",
        "a",
        &json!(true),
        1,
    );
    let mut raid = json!({"from":{"x":0,"z":0,"secs":3}});
    let info = json!({"key":"customs","side":"pmc"});
    let player = json!({"x":100,"z":0});
    let mut ctx = RouteContext {
        raid: &mut raid,
        info: &info,
        player: &player,
        exits: &Value::Null,
    };
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(
        (array(&route["stops"]).len(), &route["next"]),
        (4, &json!(1))
    );
    for (id, keys, passed, next) in [
        ("stash", json!(["100:0"]), true, 2),
        ("both", json!(["300:0"]), false, 2),
        ("both", json!(["300:0", "400:0"]), true, 3),
        ("either", json!(["700:0"]), true, 4),
        ("item", json!(["900:0"]), false, 4),
        ("item", json!(["900:0", "1000:0"]), true, 0),
    ] {
        user["checked"]["Regular"][id] = json!({"keys":keys,"t":5});
        let p = q.payload(&data, &mut user, "Regular", "customs");
        assert_eq!(array(&p["passed"]).iter().any(|p| p == id), passed);
        let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
        assert_eq!(route["next"], next, "{id} {keys}");
        assert!(array(&route["stops"]).iter().all(|s| s["done"] == false));
        assert_eq!(array(&route["quests"])[0]["done"], false);
    }
    // The plan for the next raid has every stop again.
    ctx.raid["endT"] = 99.into();
    let plan = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!((&plan["live"], &plan["next"]), (&json!(false), &json!(1)));
    assert!(array(&plan["stops"]).iter().all(|s| s["passed"].is_null()));
    ctx.raid["endT"] = Value::Null;
    // A new choice of quests plans the rest from the player, as after a tick.
    q.edit(
        &data,
        &mut user,
        "Regular",
        "route-pick",
        "a",
        &json!("in"),
        30,
    );
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(route["from"]["here"], true);
}

#[test]
fn a_place_crossed_off_does_not_skip_the_others() {
    let at = |x: i32| json!({"map":"mC","x":x,"y":0,"z":0});
    let data = tasks_data(json!([task(
        "a",
        "T",
        0.75,
        3000,
        json!([
            {"id":"any","type":"plantItem","count":1,"zones":[at(100), at(200), at(300)]},
            {"id":"all","type":"plantItem","count":3,"zones":[at(900), at(1000), at(1100)]},
            {"id":"near","type":"visit","zones":[at(110)]}
        ]),
    )]));
    let mut q = Quests::default();
    let mut user = json!({});
    let on = json!(true);
    q.edit(&data, &mut user, "Regular", "quest-active", "a", &on, 1);
    let passed = |user: &mut Value, id: &str, keys: Value, own: Value| {
        user["checked"]["Regular"] = json!({id:{"keys":keys,"own":own,"t":5}});
        let p = q.payload(&data, user, "Regular", "customs");
        assert!(p["passed"].is_null() || p["passed"] == json!([id]));
        !p["passed"].is_null()
    };
    for (id, keys, own, expected) in [
        ("any", json!(["200:0"]), json!(["200:0"]), false),
        ("any", json!(["200:0", "300:0"]), json!(["200:0"]), true),
        (
            "any",
            json!(["100:0", "200:0", "300:0"]),
            json!(["100:0", "200:0", "300:0"]),
            true,
        ),
        ("all", json!(["900:0", "1000:0"]), json!(["900:0"]), false),
        (
            "all",
            json!(["900:0", "1000:0", "1100:0"]),
            json!(["900:0"]),
            true,
        ),
    ] {
        assert_eq!(
            passed(&mut user, id, keys.clone(), own),
            expected,
            "{id} {keys}"
        );
    }
    // A stop that two steps share is passed once one is ticked and the other passed.
    user["checked"] = json!({"Regular":{"any":{"keys":["100:0"],"t":5}}});
    let mut raid = json!({"from":{"x":0,"z":0,"secs":3}});
    let info = json!({"key":"customs","side":"pmc"});
    let mut ctx = RouteContext {
        raid: &mut raid,
        info: &info,
        player: &Value::Null,
        exits: &Value::Null,
    };
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(
        (array(&route["stops"][0]["objs"]).len(), &route["next"]),
        (2, &json!(1))
    );
    q.edit(
        &data,
        &mut user,
        "Regular",
        "objective-done",
        "near",
        &on,
        10,
    );
    let route = q.route(&data, &mut user, "Regular", "customs", &mut ctx);
    assert_eq!(route["next"], 2);
    // One part was missing after all, so its stop has to come back.
    user["checked"] = json!({"Regular":{"all":{"keys":["900:0","1000:0","1100:0"],"t":5}}});
    for (n, skipped) in [(3, true), (2, false)] {
        q.edit(
            &data,
            &mut user,
            "Regular",
            "objective-count",
            "all",
            &json!(n),
            20,
        );
        let p = q.payload(&data, &mut user, "Regular", "customs");
        assert_eq!(array(&p["passed"]).iter().any(|p| p == "all"), skipped);
    }
}
