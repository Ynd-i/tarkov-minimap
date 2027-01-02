use super::*;

fn store() -> DataStore {
    tasks_data(json!([
        {"id":"a","name":"First","objectives":[
            {"id":"v","type":"visit","text":"Visit","zones":[{"map":"mC","x":0,"z":0}]},
            {"id":"i","type":"findQuestItem","text":"Item","locs":[{"map":"mC","pts":[[10,0,10]]}]},
            {"id":"p","type":"plantItem","text":"Plant","zones":[{"map":"mC","x":25,"z":25}]}
        ]},
        {"id":"b","needs":["a"],"objectives":[]},
        {"id":"c","needs":["b"],"objectives":[]},
        {"id":"d","objectives":[]},
        {"id":"e","needs":["d"],"objectives":[]},
        {"id":"r","restartable":true,"objectives":[]}
    ]))
}

fn event(id: &str, kind: &str, t: i64) -> Value {
    json!({"kind":"quest","type":kind,"id":id,"t":t})
}

#[test]
fn replay_tracks_profiles_failed_and_completed_quests_separately() {
    let store = store();
    let mut q = Quests::default();
    let mode = q.rebuild(
        &store,
        &[
            event("a", "started", 1),
            event("b", "started", 2),
            event("a", "finished", 3),
            event("b", "failed", 4),
            json!({"kind":"mode","mode":"Pve"}),
            event("c", "started", 5),
        ],
    );
    assert_eq!(mode, "Pve");
    let mut user = json!({});
    let p = q.payload(&store, &mut user, "Regular", "customs");
    assert_eq!(p["active"], json!([]));
    assert_eq!(p["completed"], json!(["a"]));
    assert_eq!(
        q.payload(&store, &mut user, "Pve", "customs")["active"],
        json!(["c"])
    );
    assert_eq!(
        q.summary()["Regular"],
        json!({"active":0,"completed":1,"failed":1,"wipeAt":0})
    );
    assert_eq!(q.rebuild(&store, &[]), "Regular");
    assert_eq!(q.summary(), json!({}));
}

#[test]
fn duplicate_messages_dailies_and_restarts_do_not_wipe_other_quests() {
    let store = store();
    let mut q = Quests::default();
    let mut first = event("a", "started", 1);
    first["msgId"] = "m1".into();
    q.rebuild(
        &store,
        &[
            first.clone(),
            event("d", "started", 2),
            event("daily", "started", 3),
            event("daily", "started", 4),
            event("r", "started", 5),
            event("r", "started", 6),
        ],
    );
    assert!(!q.apply(&first, "Regular"));
    assert_eq!(q.summary()["Regular"]["active"], 4);
    let mut user = json!({"manual":{"Regular":{"e":{"on":true,"t":7}}},
        "done":{"Regular":{"v":3}},"auto":{"Regular":{"i":{"how":"visited","t":2}}},
        "checked":{"Regular":{"p":{"keys":["1:2"],"t":4}}}});
    assert_eq!(
        q.payload(&store, &mut user, "Regular", "customs")["active"],
        json!(["a", "d", "r", "e"])
    );
    assert!(q.apply(&event("a", "finished", 8), "Regular"));
    assert!(q.apply(&event("a", "started", 9), "Regular"));
    let p = q.payload(&store, &mut user, "Regular", "customs");
    assert_eq!(p["active"], json!(["a"]));
    assert_eq!(q.summary()["Regular"]["wipeAt"], 9);
    for name in ["manual", "done", "auto", "checked"] {
        assert_eq!(user[name]["Regular"], json!({}));
    }
}

#[test]
fn a_repeated_start_is_a_wipe_only_if_the_quest_was_finished() {
    let store = store();
    let mut q = Quests::default();
    let again = |t: i64| {
        let mut ev = event("a", "started", t);
        ev["msgId"] = format!("m{t}").into();
        ev
    };
    q.rebuild(
        &store,
        &[
            event("d", "finished", 1),
            again(2),
            event("r", "started", 3),
        ],
    );
    let mut user = json!({"done":{"Regular":{"v":4,"other":4}}});
    // Taken again while it still runs. Only this quest starts over.
    assert!(q.apply(&again(5), "Regular"));
    let p = q.payload(&store, &mut user, "Regular", "customs");
    assert_eq!(p["active"], json!(["a", "r"]));
    assert_eq!(p["completed"], json!(["d"]));
    assert_eq!(p["done"], json!(["other"]));
    // Quest c needs a, so a was finished even if the log does not say so.
    assert!(q.apply(&event("c", "started", 6), "Regular"));
    assert!(q.apply(&again(7), "Regular"));
    let p = q.payload(&store, &mut user, "Regular", "customs");
    assert_eq!(p["active"], json!(["a"]));
    assert_eq!(p["completed"], json!([]));
    assert_eq!(p["done"], json!([]));
}

#[test]
fn a_new_raid_forgets_guessed_places_but_not_those_of_the_player() {
    let store = store();
    let mut q = Quests::default();
    q.rebuild(&store, &[event("a", "started", 10)]);
    let mut user = json!({});
    let seen = |x: i32, t: i64| {
        json!({"watched":true,"trusted":true,"err":0,"points":[
            {"x":x,"y":0,"z":x,"t":t,"slack":0,"real":true},
            {"x":x,"y":0,"z":x,"t":t+3000,"slack":0,"real":true}]})
    };
    let place = |key: &str, on: bool| json!({"place":key,"on":on});
    q.on_leg(&store, &mut user, "Regular", "customs", &seen(10, 1000));
    for (id, key, on) in [
        ("i", "70:70", true),
        ("i", "80:80", true),
        ("i", "80:80", false),
    ] {
        assert!(q.edit(
            &store,
            &mut user,
            "Regular",
            "place-checked",
            id,
            &place(key, on),
            5000
        ));
    }
    let shown = |q: &Quests, user: &mut Value| {
        q.payload(&store, user, "Regular", "customs")["checked"].clone()
    };
    assert_eq!(shown(&q, &mut user), json!({"i":["10:10","70:70"]}));
    // A restart during the same raid keeps them.
    assert!(!forget_guesses(&mut user, 900));
    assert!(forget_guesses(&mut user, 6000));
    assert_eq!(shown(&q, &mut user), json!({"i":["70:70"]}));
    assert!(!forget_guesses(&mut user, 7000));
    // What the player confirms is no guess any more.
    q.on_leg(&store, &mut user, "Regular", "customs", &seen(10, 8000));
    assert!(q.edit(
        &store,
        &mut user,
        "Regular",
        "place-checked",
        "i",
        &place("10:10", true),
        9000
    ));
    assert!(!forget_guesses(&mut user, 10000));
    assert_eq!(shown(&q, &mut user), json!({"i":["70:70","10:10"]}));
    // Version 0.3.0 saved only guesses.
    let mut old = json!({"checked":{"Regular":{"i":{"keys":["10:10"],"t":1000}}}});
    assert!(forget_guesses(&mut old, 2000));
    assert_eq!(old["checked"]["Regular"], json!({}));
}

#[test]
fn fractional_screenshot_marks_are_compared_to_the_wipe_time() {
    let store = store();
    let mut q = Quests::default();
    q.rebuild(
        &store,
        &[event("a", "finished", 10), event("a", "started", 20)],
    );
    let mut user = json!({"checked":{"Regular":{"old":{"t":19.99,"keys":["x"]},"new":{"t":20.01,"keys":["y"]}}},
        "auto":{"Regular":{"old":{"t":19.5},"new":{"t":20.25}}}});
    q.payload(&store, &mut user, "Regular", "customs");
    for k in ["auto", "checked"] {
        assert!(user[k]["Regular"]["old"].is_null());
        assert!(user[k]["Regular"]["new"].is_object());
    }
}

#[test]
fn manual_status_yields_to_newer_game_events_and_ticks_expire_on_reacceptance() {
    let store = store();
    let mut q = Quests::default();
    let mut user = json!({});
    q.rebuild(&store, &[event("a", "started", 10)]);
    assert!(q.edit(
        &store,
        &mut user,
        "Regular",
        "quest-active",
        "a",
        &json!(false),
        20
    ));
    assert!(q.edit(
        &store,
        &mut user,
        "Regular",
        "quest-active",
        "d",
        &json!(true),
        20
    ));
    assert!(q.edit(
        &store,
        &mut user,
        "Regular",
        "objective-done",
        "v",
        &json!(true),
        21
    ));
    assert_eq!(
        q.payload(&store, &mut user, "Regular", "customs")["active"],
        json!(["d"])
    );
    q.apply(&event("d", "finished", 30), "Regular");
    q.apply(&event("a", "failed", 31), "Regular");
    q.apply(&event("a", "started", 32), "Regular");
    let p = q.payload(&store, &mut user, "Regular", "customs");
    assert_eq!(p["active"], json!(["a"]));
    assert_eq!(p["completed"], json!(["d"]));
    assert_eq!(p["done"], json!([]));
    assert_eq!(user["manual"]["Regular"], json!({}));
    assert_eq!(q.summary()["Regular"]["wipeAt"], 0);
}

#[test]
fn prerequisites_imply_missing_finishes_only_for_later_followups() {
    let store = store();
    let mut q = Quests::default();
    q.rebuild(
        &store,
        &[
            event("a", "started", 1),
            event("e", "started", 2),
            event("c", "started", 5),
            event("d", "started", 6),
        ],
    );
    let mut user = json!({});
    let p = q.payload(&store, &mut user, "Regular", "customs");
    assert_eq!(p["completed"], json!(["a"]));
    assert_eq!(p["active"], json!(["e", "c", "d"]));
    q.edit(
        &store,
        &mut user,
        "Regular",
        "quest-active",
        "a",
        &json!(true),
        50,
    );
    assert_eq!(
        q.payload(&store, &mut user, "Regular", "customs")["active"],
        json!(["e", "c", "d", "a"])
    );
}

#[test]
fn auto_ticks_place_checks_manual_timers_and_retractions_round_trip() {
    let store = store();
    let mut q = Quests::default();
    let mut user = json!({});
    q.rebuild(&store, &[event("a", "started", 10)]);
    let leg = |x: i32, t0: i64, t1: i64| {
        json!({"watched":true,"trusted":true,"err":0,"points":[
            {"x":x,"y":0,"z":x,"t":t0,"slack":0,"real":true},{"x":x,"y":0,"z":x,"t":t1,"slack":0,"real":true}
        ]})
    };
    let apply = |q: &mut Quests, user: &mut Value, leg: Value| {
        q.on_leg(&store, user, "Regular", "customs", &leg)
    };
    assert_eq!(
        apply(&mut q, &mut user, leg(0, 100, 200)).as_deref(),
        Some("Visited: First – Visit")
    );
    assert_eq!(
        apply(&mut q, &mut user, leg(10, 1000, 4000)).as_deref(),
        Some("")
    );
    assert_eq!(apply(&mut q, &mut user, leg(10, 4000, 5000)), None);
    let p = q.payload(&store, &mut user, "Regular", "customs");
    assert_eq!(p["auto"], json!({"v":"visited"}));
    assert_eq!(p["checked"], json!({"i":["10:10"]}));
    for id in ["i", "v"] {
        q.edit(
            &store,
            &mut user,
            "Regular",
            "objective-done",
            id,
            &json!(false),
            5100,
        );
    }
    assert_eq!(apply(&mut q, &mut user, leg(0, 4000, 5000)), None);
    assert_eq!(apply(&mut q, &mut user, leg(10, 4000, 5000)), None);
    for bad in [json!(-1), json!(601), json!(1.5), json!("15")] {
        assert!(!q.edit(&store, &mut user, "Regular", "plant-time", "p", &bad, 5200));
    }
    assert!(!q.edit(
        &store,
        &mut user,
        "Regular",
        "plant-time",
        "unknown",
        &json!(12),
        5200
    ));
    assert!(q.edit(
        &store,
        &mut user,
        "Regular",
        "plant-time",
        "p",
        &json!(12),
        5200
    ));
    q.reset_progress();
    assert_eq!(apply(&mut q, &mut user, leg(25, 6000, 17000)), None);
    // The player may only have waited there.
    assert_eq!(
        apply(&mut q, &mut user, leg(25, 17000, 18000)).as_deref(),
        Some("")
    );
    let p = q.payload(&store, &mut user, "Regular", "customs");
    assert_eq!(p["done"], json!([]));
    assert_eq!(p["checked"], json!({"p":["25:25"]}));
    assert!(q.edit(
        &store,
        &mut user,
        "Regular",
        "plant-time",
        "p",
        &json!(0),
        19000
    ));
    assert_eq!(user["plantTimes"]["Regular"], json!({}));
}

#[test]
fn route_picks_are_per_profile_and_raid_consumables_are_unpacked() {
    let store = store();
    let mut q = Quests::default();
    let mut user = json!({});
    for (mode, pick) in [("Pve", "in"), ("Regular", "out")] {
        assert!(q.edit(&store, &mut user, mode, "route-pick", "d", &json!(pick), 10));
    }
    assert!(q.edit(
        &store,
        &mut user,
        "Regular",
        "route-pick",
        "d",
        &Value::Null,
        11
    ));
    assert_eq!(user["routePick"], json!({"Pve":{"d":"in"},"Regular":{}}));
    for id in ["i:marker", "k:key", "i:food"] {
        assert!(q.edit(&store, &mut user, "Pve", "packed", id, &json!(true), 20));
    }
    assert!(q.edit(
        &store,
        &mut user,
        "Pve",
        "packed",
        "i:food",
        &json!(false),
        25
    ));
    assert_eq!(user["packed"], json!({"i:marker":20,"k:key":20}));
    unpack_used(&mut user);
    assert_eq!(user["packed"], json!({"k:key":20}));
}
