use super::*;

fn obj(id: &str, x: f64, z: f64) -> Value {
    json!({"id":id,"type":"visit","text":id,"optional":false,"points":[{"x":x,"y":0,"z":z}]})
}

fn task(id: &str, objectives: Vec<Value>, standing: f64, xp: u32) -> Value {
    json!({"id":id,"name":format!("quest {id}"),"trader":"T","xp":xp,
        "rep":[{"trader":"T","standing":standing}],"objectives":objectives})
}

fn simple(id: &str, x: f64, z: f64) -> Value {
    task(id, vec![obj(id, x, z)], 0.0, 0)
}

fn names(route: &Value) -> Vec<String> {
    array(&route["stops"])
        .iter()
        .map(|s| {
            let mut ids: Vec<_> = array(&s["objs"]).iter().map(|o| text(&o["id"])).collect();
            ids.sort_unstable();
            ids.join("+")
        })
        .collect()
}

fn build(tasks: &[Value], start: &Value, exits: &Value, labels: &[Value]) -> Value {
    Course::new(start, exits, labels).build(&tasks.iter().collect::<Vec<_>>(), &IndexSet::new())
}

fn plan(
    tasks: &[Value],
    done: &IndexSet<String>,
    start: &Value,
    exits: &Value,
    picks: &Value,
) -> Value {
    let wish = Wish {
        tasks,
        done,
        start,
        exits,
        labels: &[],
        picks,
        trader: "",
    };
    plan_route(wish, None)
}

#[test]
fn spawn_direction_and_nearest_exit_determine_the_order() {
    let tasks = [
        simple("far", 300.0, 0.0),
        simple("near", 100.0, 0.0),
        simple("mid", 200.0, 0.0),
    ];
    let route = build(
        &tasks,
        &json!({"x":0,"z":0}),
        &json!([{"id":"e","name":"Exit","x":400,"z":0}]),
        &[],
    );
    assert_eq!(names(&route), ["near", "mid", "far"]);
    assert!(array(&route["stops"]).iter().all(|s| s["leg"] == 100));
    assert_eq!(route["exit"]["id"], "e");
    assert_eq!(route["total"], 400);
    let reversed = build(&tasks, &json!({"x":400,"z":0}), &Value::Null, &[]);
    assert_eq!(names(&reversed), ["far", "mid", "near"]);
}

#[test]
fn exact_cost_matches_all_permutations_and_large_routes_follow_a_straight_line() {
    fn best(start: Xz, points: &mut [Xz]) -> f64 {
        if points.is_empty() {
            return start
                .distance(Xz::default())
                .min(start.distance(Xz { x: 800.0, z: 900.0 }));
        }
        let mut result = f64::INFINITY;
        for i in 0..points.len() {
            points.swap(0, i);
            result = result.min(start.distance(points[0]) + best(points[0], &mut points[1..]));
            points.swap(0, i);
        }
        result
    }
    let mut seed = 7u64;
    let mut rand = || {
        seed = (seed * 16807) % 2147483647;
        seed as f64 / 2147483647.0
    };
    for _ in 0..8 {
        let mut points: Vec<_> = (0..6)
            .map(|i| Xz {
                x: i as f64 * 130.0 + rand() * 60.0,
                z: rand() * 900.0,
            })
            .collect();
        let start = Xz {
            x: rand() * 800.0,
            z: rand() * 900.0,
        };
        let tasks: Vec<_> = points
            .iter()
            .enumerate()
            .map(|(i, p)| simple(&i.to_string(), p.x, p.z))
            .collect();
        let route = build(
            &tasks,
            &json!({"x":start.x,"z":start.z}),
            &json!([{"id":"a","x":0,"z":0},{"id":"b","x":800,"z":900}]),
            &[],
        );
        assert!((num(&route["cost"]) - best(start, &mut points)).abs() < 1e-6);
    }
    for count in [14, 17] {
        let tasks: Vec<_> = (0..count)
            .map(|i| simple(&i.to_string(), 100.0 * i as f64, 0.0))
            .collect();
        assert_eq!(
            build(&tasks, &json!({"x":-100,"z":0}), &Value::Null, &[])["cost"],
            100 * count
        );
        assert_eq!(
            build(&tasks, &Value::Null, &Value::Null, &[])["cost"],
            100 * (count - 1)
        );
    }
}

#[test]
fn lighthouse_preview_matches_electron_stop_numbers_in_a_symmetric_route() {
    // Public Lighthouse objectives. Either direction has the same total length.
    let tasks = [
        simple("water", -51.2, -573.2),
        simple("gift", 136.9, 47.9),
        task(
            "chalet",
            vec![
                obj("a", -120.6, 79.7),
                obj("b", -123.4, 97.3),
                obj("resort", -79.9, -88.4),
            ],
            0.0,
            0,
        ),
    ];
    let route = build(&tasks, &Value::Null, &Value::Null, &[]);
    assert_eq!(names(&route), ["gift", "a+b", "resort", "water"]);
    assert_eq!(route["total"], 930);
}

#[test]
fn clustered_stops_obey_the_span_limit_and_use_nearby_labels() {
    let tasks = [
        task(
            "a",
            vec![obj("r1", 0.0, 0.0), obj("r2", 20.0, 10.0)],
            0.0,
            0,
        ),
        simple("b", 300.0, 0.0),
    ];
    let route = build(
        &tasks,
        &json!({"x":-50,"z":0}),
        &Value::Null,
        &[json!({"text":"Dorms","x":30,"z":0})],
    );
    assert_eq!(names(&route), ["r1+r2", "b"]);
    assert_eq!(route["stops"][0]["name"], "Dorms");
    assert_eq!(route["stops"][1]["name"], "quest b");
    let chain = [
        simple("a", 0.0, 0.0),
        simple("b", 45.0, 0.0),
        simple("c", 85.0, 0.0),
    ];
    assert_eq!(
        names(&build(&chain, &json!({"x":0,"z":0}), &Value::Null, &[])),
        ["a", "b+c"]
    );
}

#[test]
fn alternative_location_on_the_way_beats_a_long_detour() {
    let truck = json!({"id":"truck","type":"mark","points":[{"x":-500,"z":0},{"x":200,"z":10},{"x":0,"z":700}]});
    let tasks = [simple("goal", 400.0, 0.0), task("b", vec![truck], 0.0, 0)];
    let route = build(&tasks, &json!({"x":0,"z":0}), &Value::Null, &[]);
    assert_eq!(names(&route), ["truck", "goal"]);
    assert_eq!(route["stops"][0]["x"], 200);
}

#[test]
fn collect_before_plant_and_fall_back_for_contradictory_requirements() {
    let requirement = |id: &str, kind: &str, item: &str, x: i32| json!({"id":id,"type":kind,"qid":item,"points":[{"x":x,"z":0}]});
    let first = task(
        "a",
        vec![
            requirement("put", "plantQuestItem", "q", 100),
            requirement("find", "findQuestItem", "q", 300),
        ],
        0.0,
        0,
    );
    let go = |tasks: &[Value]| build(tasks, &json!({"x":0,"z":0}), &Value::Null, &[]);
    assert_eq!(names(&go(std::slice::from_ref(&first))), ["find", "put"]);
    let second = task(
        "b",
        vec![
            requirement("put2", "plantQuestItem", "r", 300),
            requirement("find2", "findQuestItem", "r", 100),
        ],
        0.0,
        0,
    );
    let conflict = go(&[first, second]);
    assert_eq!(array(&conflict["stops"]).len(), 2);
    assert_eq!(conflict["total"], 300);
}

#[test]
fn completed_and_optional_requirements_leave_no_route_or_exit() {
    let mut optional = obj("y", 200.0, 1.0);
    optional["optional"] = true.into();
    let tasks = [task("a", vec![obj("x", 1.0, 1.0), optional], 0.0, 0)];
    let route = plan(
        &tasks,
        &IndexSet::from(["x".to_owned()]),
        &Value::Null,
        &json!([{"id":"e","x":0,"z":0}]),
        &Value::Null,
    );
    assert_eq!(
        route,
        json!({"stops":[],"quests":[],"exit":null,"total":0,"cost":0})
    );
}

#[test]
fn lower_tiers_join_only_within_their_budget_and_manual_picks_win() {
    let tasks = [
        task("top", vec![obj("t", 500.0, 0.0)], 0.75, 0),
        task("onway", vec![obj("w", 250.0, 20.0)], 0.01, 0),
        task("off", vec![obj("o", 250.0, 600.0)], 0.01, 0),
        task("kill", vec![json!({"id":"k","points":[]})], 0.01, 0),
    ];
    let go = |picks: &Value| {
        plan(
            &tasks,
            &IndexSet::new(),
            &json!({"x":0,"z":0}),
            &Value::Null,
            picks,
        )
    };
    let route = go(&Value::Null);
    assert_eq!(names(&route), ["w", "t"]);
    let quest = |id: &str| {
        array(&route["quests"])
            .iter()
            .find(|q| q["id"] == id)
            .unwrap()
    };
    assert_eq!(quest("top")["tier"], "S");
    assert_eq!(quest("onway")["tier"], "C");
    assert_eq!(quest("kill")["in"], true);
    assert_eq!(quest("off")["in"], false);
    assert!(num(&quest("off")["detour"]) > 100.0);
    assert_eq!(
        names(&go(&json!({"off":"in","top":"out","onway":"out"}))),
        ["o"]
    );
    let no_kill = go(&json!({"kill":"out"}));
    assert_eq!(
        array(&no_kill["quests"])
            .iter()
            .find(|q| q["id"] == "kill")
            .unwrap()["in"],
        false
    );
}

#[test]
fn fixed_tiers_and_map_work_without_coordinates() {
    let tasks = [
        task("s", vec![obj("s", 0.0, 0.0)], 0.75, 0),
        task("a", vec![obj("a", 0.0, 0.0)], 0.25, 0),
        task("x", vec![obj("x", 0.0, 0.0)], 0.0, 65000),
        task("b", vec![obj("b", 0.0, 0.0)], 0.1, 3000),
        task("c", vec![obj("c", 0.0, 0.0)], 0.03, 3000),
    ];
    let list = rank(&tasks, &IndexSet::new(), &Value::Null, "");
    assert_eq!(
        list.iter()
            .map(|q| (text(&q.task["id"]), q.tier))
            .collect::<Vec<_>>(),
        [("s", "S"), ("x", "A"), ("a", "A"), ("b", "B"), ("c", "C")]
    );
    let tasks = [
        task("kill", vec![json!({"id":"k","points":[]})], 0.1, 0),
        task("low", vec![obj("l", 900.0, 0.0)], 0.01, 0),
    ];
    let route = plan(
        &tasks,
        &IndexSet::new(),
        &json!({"x":0,"z":0}),
        &Value::Null,
        &Value::Null,
    );
    assert_eq!(names(&route), ["l"]);
}

#[test]
fn selected_exit_is_kept_until_it_is_no_longer_valid() {
    let a = json!({"id":"a","name":"A","x":110,"z":0});
    let b = json!({"id":"b","name":"B","x":400,"z":0});
    let mut route = build(
        &[simple("t", 100.0, 0.0)],
        &json!({"x":0,"z":0}),
        &json!([b]),
        &[],
    );
    set_exit(&mut route, &json!([a, b]));
    assert_eq!(route["exit"]["id"], "b");
    set_exit(&mut route, &json!([a]));
    assert_eq!(route["exit"]["id"], "a");
    assert_eq!(route["total"], 110);
    set_exit(&mut route, &json!([]));
    assert!(route["exit"].is_null());
    assert_eq!(route["total"], 100);
}

#[test]
fn markers_add_keys_are_reused_and_gear_retains_time_windows() {
    let tasks = [
        task(
            "a",
            vec![json!({"id":"m1","bring":{"items":["ms"],"n":1,"keys":[["k1","k2"]]}})],
            0.0,
            0,
        ),
        task(
            "b",
            vec![
                json!({"id":"m2","bring":{"items":["ms"],"n":2,"keys":[["k2","k1"]]}}),
                json!({"id":"old","bring":{"items":["x"],"n":1}}),
            ],
            0.0,
            0,
        ),
        task(
            "c",
            vec![json!({"id":"kill","bring":{"gear":["gun"],"from":21,"to":4}})],
            0.0,
            0,
        ),
    ];
    let stops = [
        json!({"n":1,"objs":[{"id":"m2"}]}),
        json!({"n":2,"objs":[{"id":"m1"}]}),
    ];
    let bring = bring_list(
        &tasks.iter().collect::<Vec<_>>(),
        &IndexSet::from(["old".to_owned()]),
        &stops,
    );
    assert_eq!(
        bring,
        json!({
            "items":[{"key":"i:ms","ids":["ms"],"n":3,"stops":[1,2]}],
            "keys":[{"key":"k:k1,k2","ids":["k1","k2"],"n":1,"stops":[1,2]}],
            "gear":[{"task":"c","obj":"kill","ids":["gun"],"from":21,"to":4}]
        })
    );
}
