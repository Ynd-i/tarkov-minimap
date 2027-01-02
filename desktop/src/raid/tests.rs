use super::*;
use crate::content::exits::{route_exits, visible};
const PMC: &str = "5f0000000000000000aabbd0";
const SCAV: &str = "5f0000000000000000aabbd1";

fn raid() -> Raid {
    let mut r = Raid::default();
    r.scene(1000);
    r.data["startT"] = 10000.into();
    r.data["side"] = "pmc".into();
    r.rules = json!({
        "nameId":"test","sides":["West","East"],
        "rules":{"zones":{"West":[[0,0]],"East":[[600,0]]},
        "exits":{"dock":{"entry":["East"]},"bridge":{"entry":["West"]},"car":{"chance":50,"needs":"paid"},"closed":{"chance":0}}},
        "extracts":[
            {"id":"d","key":"Dock","faction":"pmc","name":"Dock","top":6,"bottom":2,"outline":[[0,0],[10,0],[10,10],[0,10]]},
            {"id":"b","key":"Bridge","faction":"pmc","name":"Bridge"},
            {"id":"d","key":"Scav Dock","faction":"scav","name":"Scav Dock"},
            {"id":"s","key":"Scav Hut","faction":"scav","name":"Scav Hut"},
            {"id":"h","key":"Hatch","faction":"shared","name":"Hatch"},
            {"id":"c","key":"Car","faction":"pmc","name":"Car"},
            {"id":"x","key":"Closed","faction":"pmc","name":"Closed"},
            {"id":"u","key":"New","faction":"pmc","name":"New"}]
    });
    r
}

fn names(r: &Raid, user: &Value) -> Vec<String> {
    let info = r.info(&"test".into(), user);
    array(&r.rules["extracts"])
        .iter()
        .filter(|e| visible(e, &info, &Value::Null))
        .map(|e| text(&e["name"]).to_owned())
        .collect()
}

#[test]
fn out_of_order_base_profiles_never_override_explicit_evidence() {
    let mut r = raid();
    r.data["side"] = Value::Null;
    let selected = json!({"kind":"selected","profile":PMC,"t":500});
    r.character(&json!({"kind":"location","profile":SCAV,"t":3000}));
    r.character(&selected);
    r.character(&json!({"kind":"character","profile":PMC,"t":800,"side":"pmc"}));
    assert_eq!(r.side(), "scav");
    assert_eq!(names(&r, &Value::Null), ["Scav Dock", "Scav Hut", "Hatch"]);
    r.character(&json!({"kind":"character","profile":SCAV,"t":9990,"side":"pmc"}));
    r.character(&selected);
    r.character(&json!({"kind":"transit","profile":SCAV,"t":10100,"count":0}));
    assert_eq!(r.side(), "pmc");
}

#[test]
fn only_earliest_fix_counts_and_transits_keep_all_sides() {
    let mut r = raid();
    let user = json!({"exitOrder":{"test":{"West":{"bridge":1},"*":{"dock":1}}}});
    r.data["startT"] = Value::Null;
    assert!(!r.note_spawn(&json!({"x":0,"z":0,"t":900})));
    assert!(r.note_spawn(&json!({"x":600,"z":0,"t":9900})));
    assert!(!r.settle(&user));
    r.data["startT"] = 10000.into();
    assert!(r.settle(&user));
    assert_eq!(r.data["zone"], "East");
    assert!(!r.note_spawn(&json!({"x":0,"z":0,"t":12000})));
    assert_eq!(names(&r, &Value::Null), ["Dock", "Hatch", "Car", "New"]);
    assert_eq!(names(&r, &user), ["Dock"]);
    r.character(&json!({"kind":"transit","count":1,"t":10100}));
    assert!(!r.settle(&user));
    let out = r.info(&"test".into(), &user);
    assert_eq!(out["numbers"], json!({}));
    assert_eq!(names(&r, &user), ["Dock", "Bridge", "Hatch", "Car", "New"]);
}

#[test]
fn confirmed_exit_list_beats_guess_but_cannot_teach_conflicting_numbers() {
    let mut r = raid();
    r.data["zone"] = "West".into();
    let mut user = json!({"exitOrder":{"test":{"West":{"bridge":1}}}});
    let exits = json!([{"id":"d","key":"Dock","n":1},{"id":"x","key":"Closed","n":2},{"id":"c","key":"Car","n":3}]);
    assert!(r.apply_list(&mut user, "pmc", array(&exits), 900));
    assert_eq!(user["exitOrder"]["test"]["West"], json!({"bridge":1}));
    let info = r.info(&"test".into(), &user);
    assert_eq!(names(&r, &user), ["Dock", "Car", "Closed"]);
    assert!(info["chance"]["x"].is_null());
    let route = route_exits(&r.rules["extracts"], &info, &Value::Null);
    assert_eq!(array(&route).len(), 2);
    assert!(r.set_character("scav", &user));
    assert_eq!(r.info(&Value::Null, &user)["numbers"], json!({}));
    assert!(r.set_character("auto", &user));
    r.data["listed"]["invalid"] = 4.into();
    assert_eq!(r.info(&Value::Null, &user)["listed"], false);
}

#[test]
fn listed_exits_with_question_marks_are_left_out_until_they_open() {
    let mut r = raid();
    r.data["zone"] = "West".into();
    let mut user = json!({});
    let mut exits = json!([
        {"id":"b","key":"Bridge","n":1},
        {"id":"c","key":"Car","n":2,"uncertain":true},
        {"id":"h","key":"Hatch","n":3}
    ]);
    assert!(r.apply_list(&mut user, "pmc", array(&exits), 900));
    assert_eq!(names(&r, &user), ["Bridge", "Hatch"]);
    let info = r.info(&"test".into(), &user);
    assert_eq!(info["numbers"], json!({"b":1,"h":3}));
    assert_eq!(info["listed"], true);
    assert_eq!(user["exitOrder"]["test"]["West"]["car"], 2);
    let all = json!({"exitsUnlisted":true});
    assert!(visible(&r.rules["extracts"][5], &info, &all));

    let mut restored = raid();
    restored.restore(&r.snapshot().unwrap());
    assert_eq!(names(&restored, &user), ["Bridge", "Hatch"]);

    for e in exits.as_array_mut().unwrap() {
        e["uncertain"] = true.into();
    }
    assert!(r.apply_list(&mut user, "pmc", array(&exits), 1000));
    assert!(names(&r, &user).is_empty());
    for e in exits.as_array_mut().unwrap() {
        e["uncertain"] = false.into();
    }
    assert!(r.apply_list(&mut user, "pmc", array(&exits), 1100));
    assert_eq!(names(&r, &user), ["Bridge", "Hatch", "Car"]);
}

#[test]
fn scans_are_scoped_and_hand_edits_replace_duplicate_numbers() {
    let mut r = raid();
    r.data["zone"] = "West".into();
    let mut user = json!({"exitOrder":{"test":{"*":{"new":1}}},"exitOrderAt":{"test":{"*":100}}});
    assert_eq!(r.info(&Value::Null, &user)["numbers"], json!({}));
    assert!(r.apply_list(
        &mut user,
        "pmc",
        &[json!({"id":"b","key":"Bridge","n":1})],
        100
    ));
    assert_eq!(user["exitOrder"]["test"]["West"]["bridge"], 1);
    r.data["listed"] = Value::Null;
    assert!(r.number(&mut user, "c", 1));
    assert_eq!(r.info(&Value::Null, &user)["numbers"], json!({"c":1}));
    assert!(user["exitOrderAt"]["test"]["West"].is_null());
    user["exitOrderAt"]["test"]["West"] = 500.into();
    user["exitOrder"]["test"]["West"]["removed"] = 2.into();
    assert_eq!(r.info(&Value::Null, &user)["numbers"], json!({}));
}

#[test]
fn a_raid_is_overdue_after_its_clock_or_without_one_after_the_longest_raid() {
    let mut r = raid();
    let hour = 3_600_000;
    for clock in [Value::Null, json!(9000)] {
        r.data["clockEnd"] = clock;
        assert_eq!(r.overdue(10_000 + hour), None);
        assert_eq!(r.overdue(10_000 + 24 * hour), Some(10_000 + LONGEST));
    }
    r.data["clockEnd"] = (10_000 + hour / 2).into();
    assert_eq!(r.overdue(10_000 + hour / 2), None);
    let end = 10_000 + hour / 2 + AFTER_CLOCK;
    assert_eq!(r.overdue(end), Some(end));
    r.data["endT"] = 20_000.into();
    assert_eq!(r.overdue(end), None);
    r.scene(30_000);
    assert_eq!(r.overdue(24 * hour), None);
}

#[test]
fn electron_first_fix_may_have_fractional_milliseconds() {
    let mut r = raid();
    r.restore(&json!({"startT":10000,"firstPos":{"x":4,"z":0,"t":11500.625}}));
    assert_eq!(r.data["firstPos"]["t"], 11500);
    assert!(r.settle(&Value::Null));
    assert_eq!(r.data["zone"], "West");
}

#[test]
fn corrections_last_one_raid_and_survive_restart() {
    let mut r = raid();
    let mut user = json!({});
    let pos = json!({"t":11000,"x":1,"z":0});
    assert!(r.note_start(&pos));
    assert!(r.note_spawn(&pos));
    assert!(r.settle(&user));
    assert_eq!(r.hide_exit(&mut user, "b", 20000)["zone"], "East");
    assert_eq!(user["spawns"]["test"][0]["zone"], "East");
    r.pack = json!({"key":"test","x":55});
    r.data["hidden"] = json!(["c"]);
    let snapshot = r.snapshot().unwrap();
    let mut restored = raid();
    restored.restore(&snapshot);
    assert_eq!(restored.snapshot().unwrap(), snapshot);
    assert_eq!(restored.cycle(&mut user, 22000)["by"], "user");
    assert_eq!(restored.cycle(&mut user, 23000)["zone"], "West");
    assert!(array(&user["spawns"]["test"]).is_empty());
    restored.scene(50_000);
    restored.data["startT"] = 50_100.into();
    restored.restore(&snapshot);
    assert!(restored.pack.is_null());
    assert!(restored.data["from"].is_null());
}

#[test]
fn exit_learning_requires_a_recent_fix_on_the_right_floor() {
    let mut r = raid();
    let mut user = json!({});
    r.data["spawn"] = json!({"x":6,"z":4,"secs":3});
    r.data["endT"] = 100000.into();
    for fix in [
        json!({"x":3,"z":3,"y":3,"t":84000}),
        json!({"x":3,"z":3,"y":20,"t":90000}),
    ] {
        assert!(r.end_record(&mut user, &fix, 100000)["left"].is_null());
    }
    let record = r.end_record(&mut user, &json!({"x":3,"z":3,"y":3,"t":90000}), 100000);
    assert_eq!(record["left"], "Dock");
    assert_eq!(record["zone"], "East");
    assert_eq!(record["by"], "exit");
}
