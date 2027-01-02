//! Plays a raid's logs, screenshots and edits through the session and compares
//! every checkpoint with session.json: the answers the earlier Electron client
//! gave to the same sequence. Each entry lists what changed since the previous
//! one. Times are "@" plus milliseconds since the start of the fixture.
use chrono::{Local, TimeZone};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tarkov_minimap::{
    content::exits::visible,
    ingest::{LogWatcher, Photo},
    profile::{read_json, write_json, Profile},
    session::Session,
};

const TASK: &str = "aaaaaaaaaaaaaaaaaaaaaaaa";
const FOLDER: &str = "Logs/log_2026.01.15_12-00-00";
const PROFILE: &str = "000000000000000000000011";
const TIMER: &str = "GameTimer utcNow:01/15/2026 10:00:00 start:01/15/2026 10:00:00 \
    escape:01/15/2026 10:30:00 PastTime:00:00:00.0100000 stop: (startTime:, sessionTime:00:30:00)";

fn at(second: i64) -> i64 {
    Local
        .with_ymd_and_hms(2026, 1, 15, 12, 0, 0)
        .unwrap()
        .timestamp_millis()
        + second * 1000
}

fn fixture(root: &Path) {
    fs::create_dir_all(root.join(FOLDER)).unwrap();
    let dir = root.join("mapdata");
    let settings = json!({
        "raidView":160, "show":{"future":true}, "manualMap":"removed", "liveGeometry":false,
        "exitRead":false, "zoom":{"factory":1.25}, "renderOnCpu":false,
        "walkSpeed":0, "sprintSpeed":0,
        "autoZoom":true, "zoomOnStart":true, "outdoorZoom":true, "zoomOnEnd":false, "autoShotKey":""
    });
    write_json(&root.join("settings.json"), &settings).unwrap();
    let mut quests = json!({"future":{"untouched":true}});
    for field in [
        "manual",
        "done",
        "checked",
        "auto",
        "plantTimes",
        "routePick",
    ] {
        quests[field] = json!({"Regular":{}, "Pve":{}, "PvpSeason":{}});
    }
    write_json(&root.join("quests.json"), &quests).unwrap();
    let ts = "2026-01-15 12:00:00.000|1|Info|application|";
    fs::write(
        root.join(FOLDER).join("test application.log"),
        format!("{ts}scene preset path: maps/customs_preset.bundle\n{ts}GameStarted:0\n"),
    )
    .unwrap();
    write_json(
        &root.join("raid-now.json"),
        &json!({
            "startT":at(0), "sideOverride":"pmc", "listedSide":"pmc", "listed":{"east":2,"car":3},
            "pack":{"key":"customs","x":10,"y":1,"z":2,"t":at(0),"r":3,"pending":false}
        }),
    )
    .unwrap();
    write_json(&dir.join("meta.json"), &json!({"lang":"es","fetchedAt":1})).unwrap();
    let mut ds = json!({"version":7, "maps":{
        "m":{"id":"m","nameId":"bigmap","normalizedName":"customs","name":"Aduanas",
            "scenePath":"maps/customs_preset.bundle","spawns":[],"bosses":[],"transits":[],"extracts":[
                {"id":"west","key":"Crossroads","name":"West","faction":"pmc","x":-250,"z":0},
                {"id":"east","key":"ZB-1011","name":"East","faction":"pmc","x":560,"z":0},
                {"id":"car","key":"Dorms V-Ex","name":"Car","faction":"pmc","x":200,"z":0},
                {"id":"scav","key":"Hut","name":"Hut","faction":"scav","x":300,"z":0}
            ]},
        "day":{"id":"day","nameId":"factory4_day","normalizedName":"factory","name":"Factory",
            "scenePath":"maps/factory_day_preset.bundle","spawns":[],"bosses":[],"transits":[],
            "extracts":[{"id":"day-door","key":"Door","name":"Door","faction":"scav","x":1,"z":1}]},
        "night":{"id":"night","nameId":"factory4_night","normalizedName":"night-factory","name":"Night",
            "scenePath":"maps/factory_night_preset.bundle","spawns":[[3,4]],"bosses":[],"transits":[],
            "extracts":[{"id":"night-door","key":"Door","name":"Door","x":2,"z":3}]}
    }, "tasks":[{"id":TASK,"name":"Visita","trader":"Test","map":"m","xp":6000,"objectives":[
        {"id":"visit","type":"visit","text":"Visit","maps":["m"],"zones":[{"map":"m","x":15,"y":1,"z":5}]},
        {"id":"plant","type":"mark","text":"Mark","maps":["m"],"zones":[{"map":"m","x":200,"y":1,"z":5}]}
    ]}]});
    write_json(&dir.join("dataset_regular.json"), &ds).unwrap();
    ds["tasks"][0]["name"] = "Visita PvE".into();
    write_json(&dir.join("dataset_pve.json"), &ds).unwrap();
}

fn boot(root: &Path, now: i64) -> (Session, LogWatcher) {
    let (logs, events) = LogWatcher::replay(&root.join("Logs"), root, false);
    let mut app = Session::new(
        Profile::load(root.into()).unwrap(),
        "es-mx",
        &root.join("test.exe"),
        true,
    );
    app.replay(events, now);
    (app, logs)
}

struct Run {
    root: PathBuf,
    app: Session,
    logs: LogWatcher,
    seen: Vec<(String, Value)>,
    now: i64,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Run {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("mm-compat-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fixture(&root);
        let (app, logs) = boot(&root, at(0));
        Self {
            root,
            app,
            logs,
            seen: vec![],
            now: at(0),
        }
    }

    fn log(&mut self, second: i64, kind: &str, body: &str) {
        let file = format!("{FOLDER}/test {kind}.log");
        let line = format!("2026-01-15 12:00:{second:02}.000|1|Info|{kind}|{body}\r\n");
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.join(file))
            .unwrap()
            .write_all(line.as_bytes())
            .unwrap();
        self.now = self.now.max(at(second));
        for event in self.logs.poll() {
            self.app.event(event, self.now);
        }
    }

    fn application(&mut self, second: i64, body: &str) {
        self.log(second, "application", body);
    }

    fn chat(&mut self, second: i64, kind: u8, id: &str) {
        let msg =
            json!({"message":{"type":kind,"templateId":format!("{TASK} aceptación"),"_id":id}});
        self.log(
            second,
            "push-notifications",
            &format!("Got notification ChatMessageReceived\n{msg}"),
        );
    }

    fn photo(&mut self, second: i64, pos: &str) {
        let file = format!("2026-01-15[12-00]_{pos}_0, 0, 0, 1.png");
        let t = at(second);
        self.now = self.now.max(t);
        self.app
            .photo(Photo::parse(&file, t).unwrap(), false, self.now);
    }

    fn edit(&mut self, second: i64, action: &str, id: &str, value: Value) {
        let t = at(second);
        self.now = t;
        match action {
            "set" => assert!(self.app.set(id, value)),
            "select-map" => assert!(self.app.select(Some(id))),
            _ => {
                self.app.edit(action, id, &value, t);
            }
        }
    }

    fn restart(&mut self) {
        self.app.flush();
        (self.app, self.logs) = boot(&self.root, self.now);
    }

    fn check(&mut self, name: &str) {
        let app = &mut self.app;
        app.sync(true);
        app.flush();
        let ui = &app.ui;
        let mut state = json!({
            "events":app.history, "detected":app.detected, "lang":app.data.lang,
            "raidFile":read_json(&self.root.join("raid-now.json")).ok(),
            "questFile":read_json(&self.root.join("quests.json")).unwrap(),
            "visible":ui["bundle"]["extracts"].as_array().unwrap().iter()
                .filter(|e| visible(e,&ui["raid"],&ui["settings"]["show"])).map(|e|&e["id"]).collect::<Vec<_>>(),
        });
        for k in [
            "map", "settings", "player", "trail", "pack", "raid", "quests", "index", "route",
            "plan",
        ] {
            state[k] = ui[k].clone();
        }
        for k in ["name", "bosses", "spawns", "extracts", "transits"] {
            state[k] = ui["bundle"][k].clone();
        }
        self.seen.push((name.into(), state));
    }
}

fn play(run: &mut Run) {
    run.check("restored character, pack and assigned exits");
    assert_eq!(run.app.ui["raid"]["numbers"], json!({"east":2,"car":3}));
    assert_eq!(run.app.ui["pack"]["x"], 10);
    run.edit(0, "exit-character", "scav", Value::Null);
    run.check("assigned list belongs to PMC only");
    assert_eq!(run.app.ui["raid"]["listed"], false);
    run.application(1, "Session mode: Regular");
    run.chat(2, 10, "start");
    run.application(3, "scene preset path: maps/customs_preset.bundle");
    run.application(
        4,
        "TRACE-NetworkGameCreate Profileid: invalid Location: bigmap",
    );
    run.application(5, "GameStarted:1");
    run.log(6, "output", TIMER);
    run.check("unknown character");
    assert_eq!(run.app.data.lang, "es");
    assert!(run.app.ui["pack"].is_null());
    assert!(run.app.ui["raid"]["side"].is_null());
    assert_eq!(run.app.ui["raid"]["clockEnd"], at(6) + 1_799_990);
    run.application(
        8,
        "Reason:PacketsQueue, Position:(15, 1, 5), SpeedLimit:7, CurrentState:Run",
    );
    run.photo(6, "571,4, 1, -53,5");
    run.log(
        4,
        "output",
        &format!("[exfiltration] PMC scav exits applied ({PROFILE}):"),
    );
    run.check("delayed photo and character");
    assert_eq!(run.app.ui["player"]["t"], at(8));
    assert_eq!(run.app.ui["raid"]["zone"], "Boiler Tanks");
    assert_eq!(run.app.ui["quests"]["auto"]["visit"], "visited");
    run.photo(9, "42,5, 1, 21,3");
    run.edit(9, "route-here", "", Value::Null);
    run.edit(9, "exit-number", "west", json!(2));
    run.edit(9, "exit-not-mine", "car", Value::Null);
    run.edit(9, "plant-time", "plant", json!(8));
    run.edit(9, "packed", "i:marker", json!(true));
    run.edit(9, "packed", "k:key", json!(true));
    run.check("manual corrections");
    run.restart();
    run.check("same raid after restart");
    assert_eq!(run.app.ui["raid"]["numbers"], json!({"west":2}));
    assert_eq!(run.app.ui["raid"]["hidden"], json!(["car"]));
    assert_eq!(run.app.ui["route"]["exit"]["id"], "west");
    assert_eq!(run.app.ui["route"]["from"]["x"], 42.5);
    run.edit(10, "exit-side", "", Value::Null);
    run.check("learned spawn correction");
    assert_eq!(run.app.ui["raid"]["zone"], "Customs");
    run.edit(10, "objective-done", "visit", json!(false));
    run.edit(10, "objective-done", "plant", json!(true));
    run.edit(10, "exit-character", "scav", Value::Null);
    run.check("scav correction and manual objective");
    assert_eq!(run.app.ui["raid"]["numbers"], json!({}));
    assert_eq!(run.app.ui["quests"]["done"], json!(["plant"]));
    run.edit(11, "set", "modeOverride", json!("Pve"));
    run.edit(11, "quest-active", TASK, json!(true));
    run.edit(11, "route-pick", TASK, json!("out"));
    run.chat(12, 10, "start");
    run.check("PvE with duplicate PvP notification");
    assert_eq!(run.app.ui["quests"]["mapTasks"][0]["name"], "Visita PvE");
    assert_eq!(run.app.ui["quests"]["done"], json!([]));
    run.application(13, "Session mode: PvpSeason");
    run.edit(13, "set", "modeOverride", json!("auto"));
    run.check("season with regular map fallback");
    assert_eq!(run.app.ui["quests"]["active"], json!([]));
    run.log(14, "backend", "payloadType=userMatchOver");
    run.edit(15, "select-map", "factory", Value::Null);
    run.application(16, "scene preset path: maps/unknown.bundle");
    run.application(12, "TRACE-NetworkGameCreate Location: bigmap");
    run.check("unknown scene and stale location");
    assert!(run.app.detected.is_null());
    assert_eq!(run.app.profile.quests["packed"], json!({"k:key":at(9)}));
    run.application(17, "TRACE-NetworkGameCreate Location: factory4_night");
    run.photo(2, "20, 1, 30");
    run.check("known variant without recognized walls");
    assert!(run.app.detected["preset"].is_null());
    assert!(run.app.ui["player"].is_null());
    assert_eq!(run.app.ui["bundle"]["extracts"][0]["faction"], "scav");
    run.application(18, "scene preset path: maps/factory_event_preset.bundle");
    run.application(
        19,
        &format!("TRACE-NetworkGameCreate Profileid: {PROFILE} Location: factory4_night"),
    );
    run.application(20, "GameStarted:2");
    run.application(
        19,
        "CompleteSelectedProfile ProfileId: 000000000000000000000010",
    );
    run.check("event scene, late base profile");
    assert_eq!(run.app.detected["preset"], "factory-event");
    assert_eq!(run.app.ui["raid"]["side"], "scav");
    assert!(run.app.ui["raid"]["sideOverride"].is_null());
    run.edit(21, "set", "language", json!("es"));
    run.restart();
    run.check("explicit choice of the cached language");
    let cached_map = run.app.ui["bundle"].clone();
    run.edit(21, "set", "language", json!("en"));
    run.restart();
    // Keep the saved names while the selected language is unavailable.
    run.app.sync(true);
    assert_eq!(run.app.ui["status"]["requestedLang"], "en");
    assert_eq!(run.app.data.lang, "es");
    assert_eq!(run.app.detected["apiMapId"], "night");
    assert_eq!(run.app.ui["bundle"], cached_map);
    run.edit(22, "set", "language", json!("auto"));
    run.restart();
    run.check("original cache restored");
    assert_eq!(run.app.detected["apiMapId"], "night");
}

/// Write times relative to the fixture, so that the time zone does not matter,
/// and whole numbers as JavaScript does: 1 rather than 1.0.
fn normalize(value: &mut Value) {
    match value {
        Value::Array(list) => list.iter_mut().for_each(normalize),
        Value::Object(map) => map.values_mut().for_each(normalize),
        _ => {
            if let Some(n) = value.as_f64().filter(|n| n.fract() == 0.0) {
                let t = n as i64 - at(0);
                *value = if t.abs() < 86_400_000 {
                    format!("@{t}").into()
                } else {
                    (n as i64).into()
                };
            }
        }
    }
}

#[test]
fn log_to_session_to_saved_profile() {
    let mut run = Run::new("native");
    play(&mut run);
    let expected: Vec<(String, serde_json::Map<String, Value>)> =
        serde_json::from_str(include_str!("session.json")).unwrap();
    assert_eq!(run.seen.len(), expected.len());
    let mut want = serde_json::Map::new();
    for ((name, mut state), (label, changes)) in run.seen.drain(..).zip(expected) {
        assert_eq!(name, label);
        want.extend(changes);
        normalize(&mut state);
        // The recording is older than the list of finished steps.
        if let Some(route) = state["route"].as_object_mut() {
            route.remove("finished");
        }
        assert_eq!(state.as_object().unwrap().len(), want.len());
        // In the recording, a quest switched off in the route still ranked its map.
        let mut want = want.clone();
        let maps = state["plan"].as_array_mut().into_iter().flatten();
        for (i, map) in maps.enumerate().filter(|(_, map)| !map["off"].is_null()) {
            assert_eq!(map["off"], 1, "{name}");
            assert_eq!(map["tasks"], json!([]), "{name}");
            for key in ["score", "rep", "xp", "finishable"] {
                assert_eq!(map[key], 0, "{name}: {key}");
            }
            map.as_object_mut().unwrap().remove("off");
            for key in ["tier", "score", "rep", "xp", "finishable", "tasks"] {
                want["plan"][i][key] = map[key].clone();
            }
        }
        for (key, value) in &want {
            // The recording covers the settings, switches and hotkeys that existed at the time.
            if let ("settings", Some(settings)) = (key.as_str(), value.as_object()) {
                for (id, value) in settings {
                    let now = &state[key][id];
                    if let ("hotkeys", Some(hotkeys)) = (id.as_str(), value.as_object()) {
                        for (action, value) in hotkeys {
                            // The key the minimap chose then moves to its new one.
                            let value = if action == "nextTarget" && value == "Ctrl+Alt+N" {
                                &json!("Alt+J")
                            } else {
                                value
                            };
                            assert_eq!(&now[action], value, "{name}: hotkeys.{action}");
                        }
                    } else if let ("show", Some(switches)) = (id.as_str(), value.as_object()) {
                        for (switch, value) in switches {
                            assert_eq!(&now[switch], value, "{name}: show.{switch}");
                        }
                    } else {
                        assert_eq!(now, value, "{name}: settings.{id}");
                    }
                }
            } else {
                assert_eq!(&state[key], value, "{name}: {key}");
            }
        }
    }
}

#[test]
fn starting_the_game_after_a_crash_ends_the_raid_once() {
    let mut run = Run::new("crash");
    run.app.isolated = false;
    run.log(6, "output", TIMER);
    assert!(run.app.in_raid());
    // The minimap starts while the game is loading and has not logged anything yet.
    let next = run.root.join("Logs/log_2026.01.15_12-10-00");
    fs::create_dir(&next).unwrap();
    run.restart();
    assert!(run.app.in_raid());
    run.app.isolated = false;
    fs::write(
        next.join("test application.log"),
        "2026-01-15 12:11:00.000|1|Info|application|Session mode: Regular\n",
    )
    .unwrap();
    run.now = at(660);
    for _ in 0..2 {
        for event in run.logs.poll() {
            run.app.event(event, run.now);
        }
        assert!(!run.app.in_raid());
        let records = fs::read_to_string(run.root.join("raids.jsonl")).unwrap();
        assert_eq!(records.lines().count(), 1);
        run.restart();
        assert!(!run.app.in_raid());
        run.app.isolated = false;
    }
}

#[test]
fn replacing_a_quest_also_retires_saved_corrections() {
    let mut run = Run::new("wipe");
    run.chat(1, 10, "first");
    run.edit(2, "quest-active", TASK, json!(false));
    run.edit(2, "objective-done", "plant", json!(true));
    run.chat(3, 10, "second");
    run.check("reaccepted");
    assert_eq!(run.app.ui["quests"]["active"], json!([TASK]));
    assert_eq!(run.app.ui["quests"]["done"], json!([]));
    let disk = read_json(&run.root.join("quests.json")).unwrap();
    assert_eq!(disk, run.app.profile.quests);
}
