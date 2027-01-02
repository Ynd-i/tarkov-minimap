use super::*;
use std::cell::Cell;
use std::time::{Duration, SystemTime};

const GRID: &str = "end-of-the-line";

fn feed(url: &str) -> Result<Vec<u8>, String> {
    let path = url
        .strip_prefix("https://json.tarkov.dev/")
        .ok_or("no map definitions")?;
    let (mode, part) = path.split_once('/').ok_or("missing mode")?;
    let rate = match mode {
        "regular" => 0.55,
        "pve" => 0.75,
        "pvp-season" => 0.30,
        _ => return Err("unknown mode".into()),
    };
    let p = json!({"x":14,"y":1,"z":22});
    let map = json!({
        "id":"m","scenePath":"maps/end_of_line_preset.bundle","nameId":"End_of_line","name":"m.name",
        "normalizedName":GRID,"extracts":[{"id":"exit","name":"gate","position":p,"faction":"pmc"}],
        "transits":[{"id":2,"position":p,"map":"m","description":"transit"}],
        "spawns":[{"position":p,"categories":["PLAYER"],"sides":["All"]},
            {"position":p,"categories":["player"],"sides":["scav"]},
            {"position":p,"categories":["bot"],"sides":["pmc"]}],
        "bosses":[{"mob":"bossKilla","spawnChance":rate,"spawnLocations":[{"chance":0.1,"positions":[p]}]}]
    });
    let task = json!({"id":"q","name":"task","trader":"p","experience":mode.len(),"objectives":[
        {"id":"known","type":"mark","description":"plant","zones":[
            {"id":"place_peacemaker_002_N1","map":"m","position":p},
            {"id":"place_peacemaker_002_N3","map":"m","position":p},
            {"id":"place_peacemaker_002_N2","map":"m","position":p}],
            "markerItem":"ms","requiredKeys":[["k1","k2"]],"plantTime":12},
        {"id":"other","type":"plantItem","zones":[{"map":"m","position":p}],"items":["box"]},
        {"id":"59674fe586f7744f4e358aa2","type":"plantQuestItem","zones":[{"map":"m","position":p}]},
        {"id":"gear","type":"shoot","usingWeapon":["gun"],"maps":["m"]}
    ]});
    let data = match part {
        "maps" => json!({"maps":{"m":map}}),
        "maps_en" => json!({"m.name":"End of the Line","gate":"Gate","transit":"Transit"}),
        "maps_es" => json!({"m.name":"Fin de la línea"}),
        "tasks" => json!({"tasks":{"t":task}}),
        "tasks_en" => json!({"task":"Test","plant":"Place marker"}),
        "tasks_es" => json!({"task":"Prueba"}),
        "traders" => json!({"p":{"id":"p","name":"trader"}}),
        "traders_en" => json!({"trader":"Trader"}),
        "traders_es" => json!({"trader":"Comerciante"}),
        "items" => json!({"items":{
            "ms":{"name":"marker","shortName":"abbr","avg24hPrice":5000},
            "k1":{"name":"key1","avg24hPrice":-5},"unused":{"name":"ignored","avg24hPrice":1}
        }}),
        "items_en" => json!({"marker":"Marker","abbr":"MS","key1":"First key"}),
        "items_es" => json!({"marker":"Marcador"}),
        _ => return Err(format!("unavailable {part}")),
    };
    Ok(serde_json::to_vec(&json!({"data":data})).unwrap())
}

#[test]
fn refresh_and_offline_restart_keep_modes_separate() {
    let cache = Cache::new();
    let mut store = DataStore::load(&cache.0, "");
    assert!(!store.has_data() && store.is_stale(NOW));
    store.refresh(NOW, &feed).unwrap();
    let store = DataStore::load(&cache.0, "en");
    assert!(!store.is_stale(NOW + 6 * 3_600_000));
    assert!(store.is_stale(NOW + 6 * 3_600_000 + 1));
    assert_eq!(["Regular", "Pve", "PvpSeason"].map(data_mode), MODES);
    for (mode, rate) in [("Regular", 55), ("Pve", 75), ("PvpSeason", 30)] {
        let dataset = store.dataset(mode).unwrap();
        assert_eq!(dataset.version, DATASET_VERSION);
        for zone in [
            "place_peacemaker_002_N1",
            "place_peacemaker_002_N2",
            "place_peacemaker_002_N3",
        ] {
            assert_eq!(
                store.marker_objectives(mode, "m", zone),
                vec![json!({"quest":"q","objective":"known"})]
            );
            assert!(store.marker_objectives(mode, "other", zone).is_empty());
        }
        assert!(store.marker_objectives(mode, "m", "unknown").is_empty());
        assert_eq!(dataset.tasks[0].xp, data_mode(mode).len() as f64);
        assert_eq!(dataset.maps["m"]["spawns"], json!([[14, 22]]));
        let bundle = store.map_bundle(GRID, mode, "");
        assert_eq!(bundle["bosses"][0]["chance"], rate);
        assert_eq!(bundle["spawns"], json!([{"x":14,"z":22,"zone":""}]));
        assert_eq!(bundle["transits"][0]["id"], "2");
        assert_eq!(bundle["transits"][0]["targetName"], "End of the Line");
    }
    assert!(store.map_bundle("absent", "Pve", "").is_null());
    assert!(!DataStore::load(&cache.0, "es").has_data());
}

#[test]
fn unchanged_catalog_and_item_updates_do_not_replace_map_data() {
    let cache = Cache::new();
    let mut store = DataStore::load(&cache.0, "en");
    let empty = store.clone();
    store.refresh(NOW, &feed).unwrap();
    assert!(!empty.same_catalog(&store));
    let original = store.clone();
    store.refresh(NOW + 1, &feed).unwrap();
    assert!(original.same_catalog(&store));
    store.refresh_items(NOW + 1, &feed).unwrap();
    assert!(original.same_catalog(&store));
    assert!(!original.same_items(&store));
    let changed = |url: &str| {
        if url.ends_with("/maps_en") {
            Ok(br#"{"data":{"m.name":"Changed name"}}"#.to_vec())
        } else {
            feed(url)
        }
    };
    store.refresh(NOW + 2, &changed).unwrap();
    assert!(!original.same_catalog(&store));
    assert_eq!(store.map_name(GRID), "Changed name");
}

#[test]
fn session_uses_the_previous_language_until_the_new_catalog_is_complete() {
    let cache = Cache::new();
    let mut original = DataStore::load(&cache.0, "en");
    original.refresh(NOW, &feed).unwrap();
    original.refresh_items(NOW, &feed).unwrap();
    let mut attempt = DataStore::load_for_session(cache.0.clone(), "es");
    assert_eq!(attempt.lang, "en");
    assert_eq!(attempt.items["items"]["ms"]["name"], "Marker");
    attempt.lang = "es".into();
    assert!(attempt
        .refresh(NOW + 1, &|_| Err("offline".into()))
        .is_err());
    let restored = DataStore::load_for_session(cache.0.clone(), "es");
    assert_eq!(restored.lang, "en");
    assert_eq!(restored.map_name(GRID), "End of the Line");
    attempt.refresh(NOW + 2, &feed).unwrap();
    let spanish = DataStore::load_for_session(cache.0.clone(), "es");
    assert_eq!(spanish.lang, "es");
    assert_eq!(spanish.map_name(GRID), "Fin de la línea");
}

#[test]
fn seasonal_fallback_and_mandatory_mode_failure_preserve_good_files() {
    let cache = Cache::new();
    let mut store = DataStore::load(&cache.0, "en");
    let no_season = |url: &str| {
        if url.contains("/pvp-season/") {
            Err("season".into())
        } else {
            feed(url)
        }
    };
    store.refresh(NOW, &no_season).unwrap();
    assert_eq!(store.dataset("PvpSeason"), store.dataset("regular"));
    assert_eq!(store.meta["seasonError"], "Season unavailable, using PvP");
    store.refresh(NOW + 1, &feed).unwrap();
    assert!(store.meta["seasonError"].is_null());
    let saved = store.dataset("pvp-season").unwrap().clone();
    store.refresh(NOW + 2, &no_season).unwrap();
    assert_eq!(store.dataset("PvpSeason"), Some(&saved));
    assert_eq!(store.meta["seasonError"], "Seasonal data cached");
    let before = store.dataset("regular").unwrap().clone();
    store.lang = "es".into();
    let err = store.refresh(NOW+3,&|url| {
        if url.contains("/pve/") { Err("offline".into()) }
        else if url.contains("githubusercontent") {
            Ok(serde_json::to_vec(&json!([{"normalizedName":"wrong","maps":[{
                "projection":"interactive","transform":[1,2,3,4],"bounds":[[0,0],[1,1]],"tilePath":"tiles"
            }]}])).unwrap())
        } else { feed(url) }
    });
    assert!(err.is_err());
    assert_eq!(store.meta["error"], "offline");
    assert_eq!(store.dataset("regular"), Some(&before));
    assert!(store.def("wrong").is_none());
    assert!(!cache.0.join("mapdefs.json").exists());
    let restarted = DataStore::load(&cache.0, "en");
    assert_eq!(restarted.meta["fetchedAt"], NOW + 2);
    assert_eq!(restarted.dataset("regular"), Some(&before));
    store.refresh(NOW + 4, &no_season).unwrap();
    let es = DataStore::load(&cache.0, "es");
    assert_eq!(es.dataset("PvpSeason"), es.dataset("Regular"));
    assert_eq!(es.map_name(GRID), "Fin de la línea");
    assert!(!cache.0.join("dataset_pvp-season.json").exists());
}

#[test]
fn quests_only_the_season_list_has_are_known_in_every_mode() {
    // tarkov.dev listed a new quest for the season before PvE and PvP. Here it
    // has the same name as a known one, like the two halves of Textile.
    let late = |url: &str| {
        let bytes = feed(url)?;
        let mut raw: Value = serde_json::from_slice(&bytes).unwrap();
        if url.ends_with("/pvp-season/tasks") {
            raw["data"]["tasks"]["late"] = json!({"id":"late","name":"task","trader":"p","objectives":[
                {"id":"trailer","type":"mark","zones":[
                    {"id":"trailer_park","map":"m","position":{"x":14,"y":1,"z":22}}]}
            ]});
        }
        Ok(serde_json::to_vec(&raw).unwrap())
    };
    let listed = |store: &DataStore, mode: &str| {
        array(&store.quest_index(mode))
            .iter()
            .map(|q| text(&q["id"]).to_owned())
            .collect::<Vec<_>>()
    };
    let cache = Cache::new();
    let mut store = DataStore::load(&cache.0, "en");
    store.refresh(NOW, &late).unwrap();
    for store in [&store, &DataStore::load(&cache.0, "en")] {
        for mode in ["Regular", "Pve", "PvpSeason"] {
            assert_eq!(listed(store, mode), ["q", "late"]);
            assert_eq!(
                store.marker_objectives(mode, "m", "trailer_park"),
                vec![json!({"quest":"late","objective":"trailer"})]
            );
            let mut quests = Quests::default();
            quests.apply(
                &json!({"kind":"quest","type":"started","id":"late","t":NOW}),
                mode,
            );
            let shown = quests.payload(store, &mut json!({}), mode, GRID);
            assert_eq!(shown["active"], json!(["late"]));
        }
    }

    let before = store.clone();
    store.refresh(NOW + 1, &late).unwrap();
    assert!(before.same_catalog(&store));
    store
        .refresh(NOW + 2, &|url| {
            if url.contains("/pvp-season/") {
                Err("season".into())
            } else {
                late(url)
            }
        })
        .unwrap();
    assert_eq!(listed(&store, "Pve"), ["q", "late"]);
}

#[test]
fn partial_or_invalid_downloads_cannot_replace_the_cache() {
    let cache = Cache::new();
    let mut store = DataStore::load(&cache.0, "en");
    store.refresh(NOW, &feed).unwrap();
    for missing in ["tasks_en", "maps", "tasks"] {
        let result = store.refresh(NOW + 5, &|url| {
            if url.ends_with(missing) {
                Ok(b"invalid".to_vec())
            } else {
                feed(url)
            }
        });
        assert!(result.is_err());
        assert_eq!(store.meta["fetchedAt"], NOW);
    }
    let empty = store.refresh(NOW + 6, &|url| {
        if url.ends_with("/maps") {
            Ok(b"{}".to_vec())
        } else {
            feed(url)
        }
    });
    assert!(empty.is_err());
    // Simulate an unwritable destination without changing permissions.
    fs::rename(
        cache.0.join("dataset_pve.json"),
        cache.0.join("old-pve.json"),
    )
    .unwrap();
    fs::create_dir(cache.0.join("dataset_pve.json")).unwrap();
    store.lang = "es".into();
    assert!(store.refresh(NOW + 7, &feed).is_err());
    assert_eq!(store.meta["fetchedAt"], NOW);
    assert_eq!(
        DataStore::load(&cache.0, "en").map_name(GRID),
        "End of the Line"
    );
}

#[test]
fn localization_falls_back_property_by_property_and_items_are_daily() {
    let cache = Cache::new();
    let mut store = DataStore::load(&cache.0, "es");
    assert!(!store.refresh_items(NOW, &feed).unwrap());
    store.refresh(NOW, &feed).unwrap();
    let tasks = store.map_quests(
        "Regular",
        GRID,
        &json!({"known":99,"other":15,"59674fe586f7744f4e358aa2":40}),
        None,
    );
    assert_eq!(tasks[0]["name"], "Prueba");
    assert_eq!(tasks[0]["trader"], "Comerciante");
    let objs = &tasks[0]["objectives"];
    assert_eq!(objs[0]["text"], "Place marker");
    assert_eq!(objs[0]["plantTime"], 12);
    assert_eq!(objs[1]["editableTime"], true);
    assert_eq!(objs[1]["plantTime"], 15);
    assert_eq!(objs[2]["plantTime"], 10);
    assert_eq!(objs[2]["editableTime"], false);
    assert!(store.refresh_items(NOW, &feed).unwrap());
    let mut store = DataStore::load(&cache.0, "es");
    assert_eq!(
        store.items["items"]["ms"],
        json!({"name":"Marcador","short":"MS","price":5000})
    );
    assert_eq!(
        store.items["items"]["k1"],
        json!({"name":"First key","short":null,"price":null})
    );
    for id in ["k2", "box", "gun"] {
        assert_eq!(store.items["items"][id], json!({}));
    }
    assert!(store.items["items"].get("unused").is_none());
    let count = Cell::new(0);
    let counted = |url: &str| {
        count.set(count.get() + 1);
        feed(url)
    };
    assert!(store.refresh_items(NOW + 86_399_999, &counted).unwrap());
    assert_eq!(count.get(), 0);
    assert!(store.refresh_items(NOW + 86_400_000, &counted).unwrap());
    assert_eq!(count.get(), 3);
    assert!(DataStore::load(&cache.0, "en").items["items"]
        .as_object()
        .unwrap()
        .is_empty());
}

#[test]
fn legacy_versions_load_but_need_refresh() {
    let cache = Cache::new();
    let mut ds = json!({
        "maps":{"m":{"id":"m","normalizedName":"customs","nameId":"bigmap"}},
        "tasks":[{"id":"q","objectives":[{"id":"o","maps":["m"]}]}]
    });
    for version in 3..=DATASET_VERSION + 1 {
        ds["version"] = version.into();
        let data = cache.data(&ds);
        assert_eq!(data.has_data(), (4..=DATASET_VERSION).contains(&version));
        assert_eq!(data.is_stale(NOW), version != DATASET_VERSION);
        if version == 4 {
            let tasks = data.map_quests("Regular", "customs", &Value::Null, None);
            assert_eq!(tasks[0]["xp"], 0);
            assert_eq!(tasks[0]["rep"], json!([]));
            assert_eq!(tasks[0]["repOwn"], 0);
            let plan = data.plan_for("Regular", &ids(&["q"]), &ids(&[]), &Value::Null);
            assert_eq!(plan[0]["by"], "tasks");
            assert_eq!(plan[0]["score"], 1);
        }
    }
}

#[test]
fn a_placement_time_is_asked_only_for_objectives_it_can_tick() {
    let cache = Cache::new();
    let zones = json!([{"map":"m","x":1,"y":0,"z":1}]);
    let data = cache.data(&json!({
        "version":DATASET_VERSION,
        "maps":{"m":{"id":"m","normalizedName":"customs","nameId":"bigmap"}},
        "tasks":[{"id":"q","objectives":[
            {"id":"stash","type":"plantItem","maps":["m"],"zones":zones},
            {"id":"marker","type":"mark","maps":["m"],"zones":zones},
            {"id":"timed marker","type":"mark","maps":["m"],"zones":zones,"plantTime":30}
        ]}]
    }));
    let tasks = data.map_quests("Regular", "customs", &Value::Null, None);
    let objs = &tasks[0]["objectives"];
    assert_eq!(objs[0]["editableTime"], true);
    assert_eq!(objs[1]["editableTime"], false);
    // A known time is still shown.
    assert_eq!(objs[2]["plantTime"], 30);
}

#[test]
fn grid_projection_yields_to_published_art() {
    let cache = Cache::new();
    let mut store = DataStore::load(&cache.0, "en");
    store.refresh(NOW, &feed).unwrap();
    for found in [
        store.resolve_scene("MAPS/END_OF_LINE_PRESET.BUNDLE"),
        store.resolve_name_id("end_of_line"),
    ] {
        assert_eq!(found, Some(json!({"key":GRID,"apiMapId":"m"})));
    }
    let bundle = store.map_bundle(GRID, "regular", "");
    assert_eq!(bundle["def"]["grid"], true);
    assert_eq!(bundle["def"]["transform"], json!([0.64, 80, 0.64, 96]));
    let svg = text(&bundle["svg"]);
    assert!(svg.contains("25 m grid"));
    assert!(svg.contains("M5 0V"), "a line every five metres");
    assert!(!svg.contains("pattern"), "the map view draws none");
    assert_eq!(bundle["def"]["hasSvg"], true);
    store
        .refresh(NOW + 1, &|url| {
            if !url.contains("githubusercontent") {
                return feed(url);
            }
            let mut def = bundle["def"].clone();
            def["projection"] = "interactive".into();
            def["tilePath"] = "tiles".into();
            Ok(serde_json::to_vec(&json!([{"normalizedName":GRID,"maps":[def]}])).unwrap())
        })
        .unwrap();
    assert_eq!(store.map_defs.len(), 1);
    let bundle = DataStore::load(&cache.0, "en").map_bundle(GRID, "Regular", "");
    assert_eq!(bundle["def"]["grid"], false);
    assert!(!bundle["def"]["hasSvg"].as_bool().unwrap());
}

#[test]
fn newly_downloaded_drawing_fills_only_the_requested_map() {
    let cache = Cache::new();
    let store = DataStore::load(&cache.0, "en");
    let mut main = store.map_bundle("factory", "Regular", "");
    let mut preview = store.map_bundle("customs", "Regular", "");
    assert!(store
        .get_svg("customs", &|_| Err("disconnected".into()))
        .is_none());
    assert!(!store.attach_drawing(&mut preview, "customs"));
    let svg = r#"<svg viewBox="0 0 1 1"></svg>"#;
    store
        .get_svg("customs", &|_| Ok(svg.as_bytes().to_vec()))
        .unwrap();
    assert!(!store.attach_drawing(&mut main, "customs"));
    assert!(main["svg"].is_null());
    assert!(store.attach_drawing(&mut preview, "customs"));
    assert_eq!(preview["svg"], svg);
    assert_eq!(preview["def"]["hasSvg"], true);
    assert!(!store.attach_drawing(&mut preview, "customs"));
}

#[test]
fn svg_cache_reuses_fresh_art_and_keeps_stale_art_on_failure() {
    let cache = Cache::new();
    let store = DataStore::load(&cache.0, "en");
    assert_eq!(
        store.get_svg("customs", &|_| Ok(b"<html>not an svg</html>".to_vec())),
        None
    );
    let svg = "<svg viewBox=\"0 0 1 1\"></svg>";
    let calls = Cell::new(0);
    let fetch = |url: &str| {
        assert!(url.ends_with("/Customs.svg"));
        calls.set(calls.get() + 1);
        Ok(svg.as_bytes().to_vec())
    };
    for _ in 0..2 {
        assert_eq!(store.get_svg("customs", &fetch).as_deref(), Some(svg));
    }
    assert_eq!(calls.get(), 1);
    let path = cache.0.join("svg").join("Customs.svg");
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(4 * 24 * 3600))
        .unwrap();
    assert_eq!(
        store
            .get_svg("customs", &|_| Err("offline".into()))
            .as_deref(),
        Some(svg)
    );
    assert_eq!(
        store
            .get_svg("customs", &|_| Ok(b"unavailable".to_vec()))
            .as_deref(),
        Some(svg)
    );
    assert_eq!(store.get_svg("customs", &fetch).as_deref(), Some(svg));
    assert_eq!(calls.get(), 2);
    assert_eq!(store.map_bundle("customs", "Regular", "")["svg"], svg);
    let mut store = store;
    let defs = std::sync::Arc::make_mut(&mut store.map_defs);
    defs[0]["key"] = "unsafe".into();
    defs[0]["svgPath"] = "https://assets.tarkov.dev/maps/..\\evil.svg".into();
    assert!(store
        .get_svg("unsafe", &|_| panic!(
            "invalid path should never be fetched"
        ))
        .is_none());
}

#[test]
fn language_only_quest_names_and_optional_catalog_failures_leave_maps_usable() {
    let cache = Cache::new();
    let mut store = DataStore::load(&cache.0, "es");
    let partial = |url: &str| {
        if url.ends_with("tasks_en") || url.contains("/traders") || url.contains("/items_") {
            Err("optional name feed unavailable".into())
        } else {
            feed(url)
        }
    };
    store.refresh(NOW, &partial).unwrap();
    let index = store.quest_index("Regular");
    assert_eq!(index[0]["name"], "Prueba");
    assert_eq!(index[0]["trader"], "");
    assert!(!store.refresh_items(NOW, &partial).unwrap());
    assert!(DataStore::load(&cache.0, "es").has_data());
}

#[test]
fn corrupted_cache_uses_the_bundled_drawings_and_ignores_invalid_exit_records() {
    let cache = Cache::new();
    fs::write(cache.0.join("mapdefs.json"), b"[broken").unwrap();
    fs::write(cache.0.join("meta.json"), b"null").unwrap();
    let store = DataStore::load(&cache.0, "en");
    assert!(store.def("customs").is_some());
    assert!(store.is_stale(NOW));
    let ds = json!({
        "version": DATASET_VERSION,
        "maps": {"m": {"id": "m", "nameId": "Woods", "normalizedName": "woods",
            "extracts": [false, null, {"id": "gate", "key": "gate"}],
            "transits": [0, "bad"]
        }},
        "tasks": [{"id": "q", "objectives": []}]
    });
    let store = cache.data(&ds);
    let b = store.map_bundle("woods", "Regular", "m");
    assert_eq!(
        b["extracts"],
        json!([{"id":"gate","key":"gate","faction":"pmc"}])
    );
    assert_eq!(b["transits"], json!([]));
}
