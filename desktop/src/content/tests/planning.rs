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
