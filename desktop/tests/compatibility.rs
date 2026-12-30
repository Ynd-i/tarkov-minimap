//! Offline compatibility checks. With Node installed, run the original Electron
//! session logic too: cargo test --test compatibility -- --ignored
//! Set TARKOV_TEST_MAPDATA to a public map cache to compare its variants as well.
use chrono::{Local, TimeZone};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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

fn fixture(root: &Path, cache: Option<&Path>) {
    fs::create_dir_all(root.join(FOLDER)).unwrap();
    let dir = root.join("mapdata");
    let mut settings = json!({
        "raidView":160, "show":{"future":true}, "manualMap":"removed", "liveGeometry":false,
        "exitRead":false, "zoom":{"factory":1.25}, "renderOnCpu":false,
        "walkSpeed":0, "sprintSpeed":0,
        "autoZoom":true, "zoomOnStart":true, "outdoorZoom":true, "zoomOnEnd":false, "autoShotKey":""
    });
    if let Some(cache) = cache {
        fs::create_dir(&dir).unwrap();
        for file in ["mapdefs.json", "meta.json", "dataset_regular.json"] {
            fs::copy(cache.join(file), dir.join(file)).unwrap();
        }
        settings["language"] = read_json(&dir.join("meta.json")).unwrap()["lang"].clone();
    }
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
    if cache.is_some() {
        return;
    }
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

fn boot(root: &Path) -> (Session, LogWatcher) {
    let (logs, events) = LogWatcher::replay(&root.join("Logs"), root, false);
    let mut app = Session::new(
        Profile::load(root.into()).unwrap(),
        "es-mx",
        &root.join("test.exe"),
        true,
    );
    app.replay(events);
    (app, logs)
}

// The same sequence goes to both runtimes. Only the observations and user
// actions are shared. Each side parses its own files and saves its own profile.
struct Run {
    root: PathBuf,
    cache: Option<PathBuf>,
    app: Session,
    logs: LogWatcher,
    steps: Vec<Value>,
    now: i64,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Run {
    fn new(name: &str, cache: Option<PathBuf>) -> Self {
        let root = std::env::temp_dir().join(format!("mm-compat-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fixture(&root, cache.as_deref());
        let (app, logs) = boot(&root);
        Self {
            root,
            cache,
            app,
            logs,
            steps: vec![],
            now: at(0),
        }
    }

    fn log(&mut self, second: i64, kind: &str, body: &str) {
        let file = format!("{FOLDER}/test {kind}.log");
        let line = format!("2026-01-15 12:00:{second:02}.000|1|Info|{kind}|{body}\r\n");
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.join(&file))
            .unwrap()
            .write_all(line.as_bytes())
            .unwrap();
        self.now = self.now.max(at(second));
        self.steps.push(json!(["log", file, line, self.now]));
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
        self.steps.push(json!(["photo", file, t, self.now]));
    }

    fn edit(&mut self, second: i64, action: &str, id: &str, value: Value) {
        let t = at(second);
        self.now = t;
        self.steps.push(json!(["edit", action, id, value, t]));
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
        (self.app, self.logs) = boot(&self.root);
        self.steps.push(json!(["restart"]));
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
        self.steps.push(json!(["check", name, state]));
    }

    fn compare(&self) {
        let root = self.root.join("reference");
        fixture(&root, self.cache.as_deref());
        let mut node = Command::new("node")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference.cjs"))
            .arg(root)
            .stdin(Stdio::piped())
            .spawn()
            .expect("offline comparison requires Node");
        serde_json::to_writer(node.stdin.take().unwrap(), &self.steps).unwrap();
        assert!(node.wait().unwrap().success());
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
    // Deliberate difference: Electron loses the map on this restart. Native
    // retains the saved names while the selected language is unavailable.
    run.app.sync(true);
    assert_eq!(run.app.ui["status"]["requestedLang"], "en");
    assert_eq!(run.app.data.lang, "es");
    assert_eq!(run.app.detected["apiMapId"], "night");
    assert_eq!(run.app.ui["bundle"], cached_map);
    run.steps
        .push(json!(["uncached-language", run.app.profile.settings]));
    run.edit(22, "set", "language", json!("auto"));
    run.restart();
    run.check("original cache restored");
    assert_eq!(run.app.detected["apiMapId"], "night");
}

#[test]
fn log_to_session_to_saved_profile() {
    play(&mut Run::new("native", None));
}

#[test]
#[ignore = "requires Node to run the original desktop session offline"]
fn compare_with_javascript() {
    let mut run = Run::new("node", None);
    play(&mut run);
    run.compare();
    if let Some(cache) = std::env::var_os("TARKOV_TEST_MAPDATA") {
        let mut run = Run::new("maps", Some(cache.into()));
        let ds = run.app.data.dataset("regular").expect("public map data");
        let maps = ds.maps.as_object().unwrap().clone();
        let tasks = run.app.data.quest_index("regular");
        for (i, map) in maps.values().enumerate() {
            let second = i as i64;
            let name = map["nameId"].as_str().unwrap();
            run.application(
                second,
                &format!("scene preset path: {}", map["scenePath"].as_str().unwrap()),
            );
            run.application(
                second,
                &format!("TRACE-NetworkGameCreate Profileid: {PROFILE} Location: {name}"),
            );
            run.application(second, "GameStarted:1");
            let key = run.app.map_key();
            if let Some(task) = tasks
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["maps"][0] == key)
            {
                run.edit(
                    second,
                    "quest-active",
                    task["id"].as_str().unwrap(),
                    json!(true),
                );
            }
            run.check(name);
        }
        run.compare();
    }
}

#[test]
fn replacing_a_quest_also_retires_saved_corrections() {
    let mut run = Run::new("wipe", None);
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
