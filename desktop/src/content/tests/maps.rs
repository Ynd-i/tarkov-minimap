use super::*;
use crate::content::bosses::{api_bosses, fallback, places_for_rolls};
use crate::content::dataset::build_dataset;

#[test]
fn variant_keys_and_log_lookup_use_exact_alt_then_longest_prefix() {
    let mut store = tasks_data(json!([{"id":"task","objectives":[]}]));
    std::sync::Arc::make_mut(&mut store.map_defs).push(json!({"key":"ground"}));
    for (name, expected) in [
        ("customs", "customs"),
        ("night-factory", "factory"),
        ("ground-zero-21", "ground-zero"),
        ("ground-zero-tutorial", "ground-zero"),
        ("the-lab-dark", "the-lab"),
    ] {
        assert_eq!(
            store.key_for_map(&json!({"normalizedName":name})),
            Some(expected)
        );
    }
    assert!(store
        .key_for_map(&json!({"normalizedName":"not-a-map"}))
        .is_none());
    assert_eq!(
        store.resolve_scene("maps/woods_preset.bundle").unwrap()["key"],
        "woods"
    );
    assert_eq!(
        store
            .resolve_scene("MAPS/factory4_night_preset.bundle")
            .unwrap()["apiMapId"],
        "mFn"
    );
    assert_eq!(store.resolve_name_id("BIGMAP").unwrap()["key"], "customs");
    assert_eq!(store.map_name("factory"), "Factory");
    assert_eq!(store.map_name("end-of-the-line"), "End Of The Line");
    assert!(store.resolve_scene("maps/unknown.bundle").is_none());
    assert!(store.resolve_name_id("absent").is_none());
}

#[test]
fn filter_off_map_exits_and_inherit_factions_in_order_without_mutating_cache() {
    let ds = json!({
        "version":7,"tasks":[{"id":"q","objectives":[]}],
        "maps":{
            "day":{"id":"day","nameId":"Sandbox","normalizedName":"ground-zero","name":"Ground Zero",
                "extracts":[{"key":"door","faction":"pmc"},{"key":"Door","faction":"scav"}]},
            "high":{"id":"high","nameId":"Sandbox_high","normalizedName":"ground-zero-21",
                "extracts":[
                    {"key":"Door","name":"Emercom Checkpoint","x":152,"z":-97},
                    {"key":" Door ","name":"Pinewood Basement (Co-Op)","x":-114,"z":66},
                    {"key":"new","x":10,"z":-20},
                    {"key":"s","name":"UN Roadblock South","x":-528,"z":288},
                    {"key":"b","name":"Scav Bunker","x":220,"z":-706}
                ],
                "transits":[{"x":230,"z":65},{"x":510,"z":510}]}
        }
    });
    let store = Cache::new().data(&ds);
    let chosen = store.map_variant("ground-zero", "regular", "high").unwrap();
    let factions: Vec<_> = array(&chosen["extracts"])
        .iter()
        .map(|e| text(&e["faction"]))
        .collect();
    assert_eq!(factions, ["pmc", "scav", "pmc"]);
    assert_eq!(array(&chosen["transits"]).len(), 1);
    assert_eq!(
        store.dataset("Regular").unwrap(),
        &serde_json::from_value::<Dataset>(ds).unwrap()
    );
}

#[test]
fn variants_borrow_exits_without_inheriting_bosses_or_starts() {
    let mut ds = json!({
        "version":7,"tasks":[{"id":"q","objectives":[]}],
        "maps":{
            "main":{"id":"main","normalizedName":"the-lab","nameId":"laboratory","name":"The Lab",
                "extracts":[{"id":"e","faction":"pmc"}],"transits":[]},
            "dark":{"id":"dark","normalizedName":"the-lab-dark","nameId":"laboratory_dark",
                "extracts":[],"transits":[],"spawns":[[1,2]],"bosses":[]}
        }
    });
    let cache = Cache::new();
    let data = cache.data(&ds);
    let main = data.map_bundle("the-lab", "regular", "main");
    assert!(!array(&main["bosses"]).is_empty());
    let dark = data.map_bundle("the-lab", "regular", "dark");
    assert_eq!(dark["bosses"], json!([]));
    assert_eq!(dark["extracts"], main["extracts"]);
    assert_eq!(dark["spawns"], json!([{"x":1,"z":2,"zone":""}]));
    ds["maps"]["dark"]["bosses"] = json!([{"boss":"Killa","chance":80,"places":[{"x":1,"z":2}]}]);
    assert_eq!(
        cache.data(&ds).map_bundle("the-lab", "regular", "dark")["bosses"][0]["chance"],
        80
    );
}

#[test]
fn quest_points_merge_duplicate_zones_and_nearby_items_but_preserve_floors() {
    let data = tasks_data(json!([{
        "id":"a","name":"Carry","trader":"T","map":"mFn","objectives":[
            {"id":"one","type":"visit","maps":["mF","mFn","mW"],"zones":[
                {"map":"mF","x":1,"y":0,"z":5,"top":2},
                {"map":"mFn","x":1.1,"y":0,"z":5},{"map":"mW","x":95,"y":0,"z":5}]},
            {"id":"two","type":"findQuestItem","maps":[],"locs":[
                {"map":"mF","pts":[[0,0,0],[1,0.2,1],[0,4,0],[50,0,0]]},
                {"map":"mW","pts":[[75,0,0]]}]}
        ]
    }]));
    assert_eq!(
        data.quest_index("Regular")[0]["maps"],
        json!(["factory", "woods"])
    );
    let tasks = data.map_quests("Regular", "factory", &Value::Null, None);
    let o = &tasks[0]["objectives"];
    assert_eq!(o[0]["anyOf"], false);
    assert_eq!(o[0]["points"], json!([{"x":1,"y":0,"z":5,"top":2}]));
    assert_eq!(o[1]["anyOf"], true);
    assert_eq!(
        o[1]["points"],
        json!([{"x":0.5,"y":0.1,"z":0.5},{"x":0,"y":4,"z":0},{"x":50,"y":0,"z":0}])
    );
    assert!(data
        .map_quests("Regular", "customs", &Value::Null, None)
        .is_empty());
}

#[test]
fn legacy_quest_fields_keep_explicit_nulls_and_omit_missing_fields() {
    let data = tasks_data(json!([{
        "id":"a","wiki":null,"objectives":[
            {"id":"one","zones":[{"map":"mC","x":1,"y":null,"z":2,"top":null}]},
            {"id":"two","locs":[{"map":"mC","pts":[[0,null,0],[4,2,8]]}]}
        ]
    }]));
    let tasks = data.map_quests("Regular", "customs", &Value::Null, None);
    assert_eq!(tasks[0].get("wiki"), Some(&Value::Null));
    assert!(tasks[0].get("name").is_none());
    let objectives = &tasks[0]["objectives"];
    assert_eq!(
        objectives[0]["points"],
        json!([{"x":1,"y":null,"z":2,"top":null}])
    );
    assert_eq!(objectives[1]["points"], json!([{"x":4,"y":2,"z":8}]));
    assert!(objectives[0].get("type").is_none());
}

#[test]
fn bundled_map_lookups_match_all_modes_and_variants() {
    let bosses: Value =
        serde_json::from_str(include_str!("../../../../data/boss-spawns.json")).unwrap();
    for (mode, group) in [
        ("Regular", "maps"),
        ("Pve", "pve"),
        ("PvpSeason", "pvp-season"),
    ] {
        for (key, rolls) in entries(&bosses[group]) {
            assert_eq!(fallback(mode, key), rolls);
        }
    }
    let rules: Value =
        serde_json::from_str(include_str!("../../../../data/exit-rules.json")).unwrap();
    for (key, records) in entries(&rules["maps"]) {
        assert_eq!(exits::rules_for(key), records);
    }
}

#[test]
fn dataset_keeps_rewards_story_prerequisites_and_bring_requirements() {
    let objs = json!([
        {"id":"m","type":"mark","count":1,"markerItem":"ms","requiredKeys":[["k1","k2"],"k3"]},
        {"id":"g","type":"giveItem","count":3,"items":["no"]},
        {"id":"s","type":"shoot","count":5,"usingWeapon":["w"],"usingWeaponMods":[["m","w"]],
            "wearing":[[{"id":"h","name":"H"}]],"timeFromHour":21,"timeUntilHour":4},
        {"id":"d","type":"shoot","count":5,"timeFromHour":0,"timeUntilHour":0},
        {"id":"p","type":"plantItem","items":["box"],"count":3},
        {"id":"u","type":"useItem","count":5,"useAny":["aid","med"]},
        {"id":"q","type":"findQuestItem","questItem":"folder","exitName":"exit","possibleLocations":[
            {"map":"m","positions":[{"x":-0.05,"y":1.96,"z":3.55}]}]}
    ]);
    let raw = json!({
        "tasks":{"questItems":{"folder":{"name":"f"}},"tasks":{
            "q1":{"id":"q1","name":"n1","trader":"p","experience":18500,"objectives":objs,
                "finishRewards":{"traderStanding":[{"standing":0.15,"trader":"p"},{"standing":-0.15,"trader":"s"},{"standing":0,"trader":"p"}]},
                "taskRequirements":[{"task":"before","status":["complete"]},{"task":"either","status":["complete","fail"]}]},
            "bad":{"id":"invalid"}
        },"story":{"chapter":{"tasks":[{"id":"q2","name":"n2","objectives":[]}]}}},
        "traders":{"p":{"id":"p","name":"tp"},"s":{"id":"s","name":"ts"}},
        "tradersEn":{"tp":"Prapor","ts":"Skier"},"tasksEn":{"n1":"First","n2":"Second","f":"Folder","exit":"Gate"}
    });
    let ds = build_dataset(&raw);
    assert_eq!(ds["version"], DATASET_VERSION);
    assert_eq!(array(&ds["tasks"]).len(), 2);
    let q = &ds["tasks"][0];
    assert_eq!(q["xp"], 18500);
    assert_eq!(q["repOwn"], 0.15);
    assert_eq!(
        q["rep"],
        json!([{"trader":"Prapor","standing":0.15},{"trader":"Skier","standing":-0.15}])
    );
    assert_eq!(q["needs"], json!(["before"]));
    assert_eq!(ds["tasks"][1]["name"], "Second");
    assert_eq!(ds["tasks"][1]["xp"], 0);
    let o = &q["objectives"];
    assert_eq!(
        o[0]["bring"],
        json!({"items":["ms"],"n":1,"keys":[["k1","k2"],["k3"]]})
    );
    assert!(o[1].get("bring").is_none());
    assert_eq!(
        o[2]["bring"],
        json!({"gear":["w","m","h"],"from":21,"to":4})
    );
    assert!(o[3].get("bring").is_none());
    assert_eq!(o[4]["bring"], json!({"items":["box"],"n":3}));
    assert_eq!(o[5]["bring"], json!({"items":["aid","med"],"n":1}));
    assert_eq!(o[6]["item"], "Folder");
    assert_eq!(o[6]["exit"], "Gate");
    assert_eq!(o[6]["locs"][0]["pts"], json!([[0, 2, 3.6]]));
}

#[test]
fn dataset_keeps_what_a_way_has_to_avoid() {
    let at = json!({"x":1,"y":2,"z":3});
    let corner = |x: i32, z: i32| json!({"x":x,"y":0,"z":z});
    let raw = json!({"maps":{"maps":{"m":{"id":"m","normalizedName":"customs","hazards":[
        {"hazardType":"minefield","position":at,"outline":[corner(0,0),corner(9,0),corner(9,9)],"top":5,"bottom":-5},
        {"hazardType":"spike_pit","position":at},{"hazardType":"lost"}],
        "locks":[{"lockType":"door","key":"k","position":at},{"lockType":"trunk","key":"k","position":at}]}}}});
    let map = build_dataset(&raw)["maps"]["m"].clone();
    assert_eq!(
        map["hazards"],
        json!([{"top":5,"bottom":-5,"x":1,"y":2,"z":3,"outline":[[0,0],[9,0],[9,9]]},
            {"x":1,"y":2,"z":3}])
    );
    assert_eq!(map["locks"], json!([{"x":1,"y":2,"z":3,"key":"k"}]));
}

#[test]
fn boss_rolls_keep_floors_and_prefer_untriggered_encounters() {
    let points = json!([{"x":14,"z":22,"y":1},{"x":14,"z":22,"y":6},null,{"x":0,"z":0}]);
    let boss = |mob: &str, chance: f64| {
        json!({"mob":mob,"spawnChance":chance,
        "spawnLocations":[{"chance":0.1,"positions":points}]})
    };
    let mut killa = boss("bossKilla", 0.375);
    killa["spawnTrigger"] = "switch".into();
    killa["spawnTime"] = 3600.into();
    let mut rogues = boss("ExUsecFree", 0.375);
    rogues["spawnTime"] = 150.into();
    let map = json!({"raidDuration":40,"bosses":[boss("bossKilla",0.0),boss("bossKilla",2.0),
        boss("pmcBEAR",0.25),killa,rogues,{"mob":"bossPartisan","spawnLocations":[],"spawnChance":0.25}]});
    let rolls = api_bosses(&map).unwrap();
    let places = places_for_rolls(&rolls);
    assert_eq!(places.len(), 2);
    assert_eq!(
        places[0]["who"],
        json!([{"boss":"Killa","chance":37.5,"trigger":true},{"boss":"Rogues","chance":37.5,"after":150}])
    );
    assert!(places[0].get("after").is_none());
    assert!(places[0].get("trigger").is_none());
    let mut both = map;
    both["bosses"]
        .as_array_mut()
        .unwrap()
        .push(boss("bossKilla", 0.15));
    let marker = &places_for_rolls(&api_bosses(&both).unwrap())[0];
    assert_eq!(marker["boss"], "Rogues / Killa");
    assert_eq!(marker["who"][1], json!({"boss":"Killa","chance":15}));
    assert_eq!(api_bosses(&json!({"bosses":[]})), Some(json!([])));
    assert_eq!(api_bosses(&json!({})), None);
}

#[test]
fn cluster_wide_zones_and_use_labyrinth_specific_fallback_only_for_tagilla() {
    let pts: Vec<_> = (0..40)
        .map(|i| json!({"x":i%8*60,"z":i/8*60,"y":0}))
        .collect();
    let wide = json!({"bosses":[{"mob":"sectantPriest","spawnChance":0.44,
        "spawnLocations":[{"spawnKey":"Wide","positions":pts}]}]});
    let places = places_for_rolls(&api_bosses(&wide).unwrap());
    assert!((2..=8).contains(&places.len()));
    assert!(places.iter().all(|p| num(&p["spread"]) > 0.0));
    let lab = json!({"nameId":"Labyrinth","bosses":[
        {"mob":"bossTagillaAgro","spawnChance":1.0},{"mob":"bossPartisan","spawnChance":0.4}],
        "spawns":[{"categories":["boss"],"position":{"x":1,"z":2,"y":3}}]});
    let rolls = api_bosses(&lab).unwrap();
    assert_eq!(
        rolls,
        json!([{"boss":"Tagilla","chance":100,"places":[{"x":1,"z":2,"y":3,"zone":"BotZone"}]}])
    );
}

#[test]
fn bundled_boss_locations_resolve_in_game_coordinates() {
    let dorms = Xz { x: 180.0, z: 150.0 };
    let customs = places_for_rolls(fallback("Regular", " BigMap "));
    assert!(customs
        .iter()
        .any(|p| text(&p["boss"]).contains("Reshala")
            && Xz::point(p).unwrap().distance(dorms) < 60.0));
    for (map, boss) in [
        ("Interchange", "Killa"),
        ("Woods", "Shturman"),
        ("TarkovStreets", "Kaban"),
    ] {
        assert!(places_for_rolls(fallback("regular", map))
            .iter()
            .any(|p| text(&p["boss"]).contains(boss) && num(&p["chance"]) > 0.0));
    }
    assert!(places_for_rolls(fallback("Regular", "Sandbox")).is_empty());
    assert!(places_for_rolls(fallback("Regular", "no-such-map")).is_empty());
}

#[test]
fn overlapping_boss_rolls_show_the_earliest_shared_delay_and_the_highest_chance() {
    let p = json!({"x": 1, "z": 1, "y": 2, "zone": "B"});
    let rolls = json!([
        {"boss":"Raiders", "chance":60, "after":900, "trigger":true, "places":[p]},
        {"boss":"Cultists", "chance":20, "after":450, "trigger":true, "places":[p]},
        {"boss":"The Goons", "chance":20, "after":600, "trigger":true, "places":[p]}
    ]);
    let markers = places_for_rolls(&rolls);
    assert_eq!(markers.len(), 1);
    assert_eq!(markers[0]["boss"], "Raiders / Cultists / The Goons");
    assert_eq!(markers[0]["chance"], 60);
    assert_eq!(markers[0]["trigger"], true);
    assert_eq!(markers[0]["after"], 450);
}
