use super::*;
use crate::content::exits::*;

fn rules() -> Value {
    json!({
        "zones":{"West":[[0,0],[10,0],[0,400]],"East":[[600,0],[610,10],[600,400]]},
        "exits":{"east gate":{"entry":["West"]},"west gate":{"entry":["East"]},
            "car":{"needs":"paid","chance":50},"hatch":{"entry":["West"],"needs":"switch"}}
    })
}

#[test]
fn spawn_requires_a_single_reachable_side_or_an_unambiguous_estimate() {
    let rules = rules();
    let guess =
        |x: i32, z: i32, s: f64| spawn_guess(&rules, &json!({"x":x,"z":z}), s, &Value::Null);
    assert_eq!(guess(3, 2, 1.0), Some(json!({"zone":"West","how":"spawn"})));
    assert_eq!(
        guess(598, 398, 0.0),
        Some(json!({"zone":"East","how":"spawn"}))
    );
    assert_eq!(
        guess(110, 0, 2.0),
        Some(json!({"zone":"West","how":"near"}))
    );
    for (x, z, seconds) in [
        (300, 200, 1.0),
        (220, 0, 2.0),
        (110, 0, 60.0),
        (3, 2, -1.0),
        (3, 2, f64::NAN),
    ] {
        assert_eq!(guess(x, z, seconds), None);
    }
    let old = json!({"zones":{"Old Station":[[63,-656]],"House":[[352,-546]]}});
    let woods = json!({"x":81,"z":-546});
    assert_eq!(spawn_side(&old, &woods, 1.0), None);
    assert_eq!(
        spawn_guess(&old, &woods, 1.0, &Value::Null).unwrap()["how"],
        "near"
    );
    for (map, p, zone) in [
        ("Woods", woods, "Old Station"),
        ("Interchange", json!({"x":-239.6,"z":12}), "MallSE"),
    ] {
        assert_eq!(
            spawn_guess(rules_for(map), &p, 1.0, &Value::Null),
            Some(json!({"zone":zone,"how":"spawn"}))
        );
    }
    let start = &rules_for("BigMap")["zones"]["Boiler Tanks"][0];
    let pos = json!({"x":num(&start[0])+3.0,"z":num(&start[1])-2.0});
    assert_eq!(
        spawn_side(rules_for("bigmap"), &pos, 5.0),
        Some("Boiler Tanks")
    );
    assert_eq!(spawn_side(rules_for("bigmap"), &pos, 600.0), None);
    assert_eq!(
        spawn_side(rules_for("factory4_day"), &pos, 600.0),
        Some("Factory")
    );
}

#[test]
fn learned_spawns_override_only_when_valid_nearby_and_consistent() {
    let rules = rules();
    let guess =
        |learned: Value| spawn_guess(&rules, &json!({"x":110,"z":0}), 2.0, &learned).unwrap();
    let east = json!({"x":108,"z":4,"zone":"East"});
    assert_eq!(guess(json!([east])), json!({"zone":"East","how":"learned"}));
    assert_eq!(
        guess(json!([east,{"x":112,"z":-3,"zone":"West"}]))["how"],
        "near"
    );
    assert_eq!(
        guess(json!([{"x":110,"z":0,"zone":"Gone"}]))["zone"],
        "West"
    );
    assert_eq!(
        guess(json!([{"x":135,"z":0,"zone":"East"}]))["zone"],
        "West"
    );
    let single = json!({"zones":{"Only":[[0,0]]}});
    assert_eq!(
        spawn_guess(&single, &json!({"x":900,"z":900}), 500.0, &Value::Null).unwrap()["zone"],
        "Only"
    );
}

#[test]
fn published_spawns_need_an_exact_unambiguous_side_label() {
    let rules = json!({"zones":{"East":[[1,2],[20,20]],"West":[[20,20]]}});
    let places = map_spawns(&json!([[1, 2], [20, 20], [90, 90]]), &rules);
    assert_eq!(
        places.iter().map(|p| text(&p["zone"])).collect::<Vec<_>>(),
        ["East", "", ""]
    );
    assert!(map_spawns(&json!([]), &rules).is_empty());
    assert_eq!(map_spawns(&Value::Null, &rules).len(), 3);
    let groups = json!({"zones":{"A":[[0,0],[4,3],[-3,2],[200,0],[204,2]],"B":[[10,0],[500,500]]}});
    assert_eq!(
        Value::Array(map_spawns(&Value::Null, &groups)),
        json!([
            {"x":0.3,"z":1.7,"zone":"A"},{"x":202,"z":1,"zone":"A"},
            {"x":10,"z":0,"zone":"B"},{"x":500,"z":500,"zone":"B"}
        ])
    );
    assert!((20..=40).contains(&map_spawns(&Value::Null, rules_for("woods")).len()));
}

#[test]
fn exit_rules_unknown_sides_and_shared_exits() {
    let custom = rules_for(" BigMap ");
    assert_eq!(
        exit_usable(custom, "ex_customs_pmc_crossroads", "Boiler Tanks"),
        Some(true)
    );
    assert_eq!(
        exit_usable(custom, "ex_customs_pmc_crossroads", "Customs"),
        Some(false)
    );
    assert_eq!(
        exit_usable(custom, "ex_customs_pmc_zb1011", "Customs"),
        Some(true)
    );
    assert_eq!(
        exit_usable(custom, "ex_customs_pmc_auto", "Customs"),
        Some(true)
    );
    assert_eq!(exit_usable(custom, "ex_customs_pmc_crossroads", ""), None);
    assert_eq!(
        exit_usable(custom, "ex_customs_pmc_rail_milbase", "Customs"),
        None
    );
    assert_eq!(exit_chance(custom, "ex_customs_pmc_gasstation"), Some(50.0));
    assert_eq!(exit_chance(custom, "ex_customs_pmc_crossroads"), None);
    assert_eq!(sides_without(&rules(), "East Gate"), ["East"]);
    assert!(sides_without(&rules(), "car").is_empty());
    assert!(sides_without(&rules(), "unknown").is_empty());
    for (key, name, expected) in [
        ("hatch", "Hatch", Some("switch")),
        ("x_sniper_exit", "Passage (Flare)", Some("flare")),
        ("woods_secret_minefield", "Railway Bridge", Some("secret")),
        ("Factory Gate", "Friendship Bridge (Co-Op)", Some("coop")),
        ("v", "Some V-Ex", Some("paid")),
        ("v", "V-Example", None),
        ("Unity_free_exit", "Emercom Checkpoint", None),
        (
            "Nakatani_stairs_free_exit",
            "Nakatani Basement Stairs",
            None,
        ),
    ] {
        assert_eq!(
            exit_needs(&rules(), &json!({"key":key,"name":name,"faction":"shared"})).as_deref(),
            expected
        );
    }
    assert_eq!(exit_order()["maps"]["sandbox"]["*"][1], "unity_free_exit");
}

#[test]
fn scav_profile_handles_hex_carries_and_rejects_malformed_ids() {
    let seen = [
        "5f0000000000000000aabbd0",
        "5f0000000000000000aabbd1",
        "6a00000000000000000000ff",
    ];
    assert!(is_scav_profile("5f0000000000000000aabbd1", seen));
    assert!(is_scav_profile("6A0000000000000000000100", seen));
    for id in [
        "5f0000000000000000aabbd0",
        "6a00000000000000000000ff",
        "not-an-id",
        "000000000000000000000000",
    ] {
        assert!(!is_scav_profile(id, seen));
    }
}

#[test]
fn visible_exits_share_character_rules_but_routes_prefer_known_free_exits() {
    let exits = json!([
        {"id":"d","faction":"pmc"},{"id":"b","faction":"pmc"},{"id":"d","faction":"scav"},
        {"id":"h","faction":"shared"},{"id":"c","faction":"pmc"},{"id":"x","faction":"pmc"}
    ]);
    let mut info = json!({"side":"pmc","numbers":{"d":1,"c":2,"x":3},"needs":{"c":"paid"},
        "chance":{"c":50,"x":75},"blocked":["b"],"hidden":[]});
    let show = json!({"exitsUnlisted":true});
    assert!(visible(&exits[3], &info, &show));
    assert!(!visible(&exits[3], &info, &Value::Null));
    assert!(!visible(&exits[1], &info, &show));
    assert!(!visible(&exits[2], &info, &show));
    assert!(!visible(&exits[4], &info, &json!({"exitsExtra":false})));
    assert_eq!(route_exits(&exits, &info, &show), json!([exits[0]]));
    info["hidden"] = json!(["d"]);
    assert_eq!(route_exits(&exits, &info, &show), json!([exits[5]]));
    info["hidden"] = json!(["d", "x"]);
    assert_eq!(route_exits(&exits, &info, &show), json!([exits[4]]));
    info["hidden"] = json!(["d", "x", "c"]);
    assert_eq!(route_exits(&exits, &info, &show), json!([]));
    info["side"] = "scav".into();
    assert!(visible(&exits[2], &info, &show));
    assert_eq!(route_exits(&exits, &info, &show), json!([]));
}

#[test]
fn duplicate_exit_requires_the_same_door_and_floor() {
    let mut shared = json!({"id":"alt","faction":"shared","x":-267.04,"y":-1.53,"z":219.48,"name":"Sewer River"});
    let mut pmc = shared.clone();
    pmc["faction"] = "pmc".into();
    pmc["id"] = "p".into();
    let exits = json!([pmc, shared]);
    assert!(shared_duplicate(&shared, &exits, "pmc"));
    assert!(!shared_duplicate(&shared, &exits, "scav"));
    shared["y"] = 1.into();
    assert!(!shared_duplicate(&shared, &exits, "pmc"));
}

#[test]
fn short_labels_keep_the_word_that_distinguishes_nearby_doors() {
    for (a, b) in [
        ("Gate 0", "Gate 3"),
        ("UN Roadblock North", "UN Roadblock South"),
        ("Scav Hut", "Scav House"),
        ("Railroad to Port", "Railroad to Reserve"),
        ("Klimov Shopping Mall Exfil", "Klimov Street (Flare)"),
        ("Sewer Manhole", "Sewer River"),
        ("Passage to Shoreline", "Path to Shoreline"),
    ] {
        assert_ne!(short_name(a), short_name(b));
    }
    for (full, short) in [
        ("Path to Shoreline", "Shoreline"),
        ("Exit to Railway", "Exit to Railway"),
        ("Hole in the Fence", "Hole in Fence"),
        ("Gate Near Medblock", "Medblock"),
    ] {
        assert_eq!(short_name(full), short);
    }
}
