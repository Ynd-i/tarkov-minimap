//! Synthetic, portable input replay. The stage varies independently of DPI
//! and all text is measured in DIPs, as it is in the Win32 renderer.
use super::*;
use crate::{layout::MapView, profile};
use std::collections::BTreeSet;

const NOW: i64 = 10_000_000;
const ROOM: Point = Point::new(500., 7000.);
const SMALL: Point = Point::new(200., 150.);

fn measure(s: &str, f: Font) -> f64 {
    s.chars()
        .map(|ch| match ch {
            ' ' | 'i' | 'l' => 0.28,
            'W' | 'M' => 0.86,
            '\u{3000}'.. => 1.,
            _ => 0.55,
        })
        .sum::<f64>()
        * f.size
}

fn data() -> Value {
    let mut state = json!({
        "settings":profile::defaults(),
        "maps":[{"key":"a","name":"City"},{"key":"b","name":"Village"}],
        "map":{"key":"a","auto":true,"detectedKey":"a"},
        "player":{"x":0,"z":0,"y":1,"t":NOW},
        "bundle":{"name":"City","key":"a","def":{
            "bounds":[[-500,-500],[500,500]],"layerLabel":"Street","layers":[{"name":"Tunnel"},{"name":"Roof"}]
        },"extracts":[
            {"id":"p","name":"Shore","faction":"pmc"},
            {"id":"s","name":"Dock","faction":"shared"},
            {"id":"bad","name":"Hidden","faction":"shared"},
            {"id":"used","name":"Blocked","faction":"pmc"},
            {"id":"used","name":"Scav only","faction":"scav"}
        ]},
        "raid":{"key":"a","side":"pmc","startT":NOW-1000,"autoSide":"pmc","zone":"South","zones":2,"by":"near",
          "blocked":["used"],"hidden":["bad"],"needs":{"s":"coop","used":"flare"},"numbers":{"s":2}},
        "quests":{"active":["far","near","free"],"completed":["past"],"done":["past-leg"],
            "auto":{"past-leg":"visited"},"checked":{"near-leg":["3:4"]},
            "mapTasks":[
                {"id":"far","name":"Another quest","trader":"Ann","objectives":[
                    {"id":"far-leg","text":"Visit the market","points":[{"x":1250,"z":0}]},
                    {"id":"past-leg","text":"Locate the guard","points":[{"x":1,"z":0}],"plantTime":9}
                ]},
                {"id":"free","name":"Any mission","trader":"Bob","objectives":[
                    {"id":"free-leg","text":"Retrieve the watch","points":[],"optional":true,"type":"plantItem"}
                ]},
                {"id":"near","name":"Start here","trader":"Ann","repOwn":0.015,"wiki":"https://example.test/guide","objectives":[
                    {"id":"near-leg","text":"Plant the marker","points":[{"x":3,"z":4},{"x":0,"z":50}],"anyOf":true,"editableTime":true,"plantTime":30}
                ]},
                {"id":"later","name":"Rescue","trader":"Cara","level":20},
                {"id":"past","name":"Finished","trader":"Bob"}
            ]},
        "index":[
            {"id":"later","name":"Rescue","trader":"Cara","maps":["b"]},
            {"id":"past","name":"Finished","trader":"Bob","maps":["a"]},
            {"id":"near","name":"Start here","trader":"Ángel","maps":["a","b"]},
            {"id":"far","name":"Another quest","trader":"Ann","maps":["a"]},
            {"id":"more","name":"运输文件到火车站","trader":"Саша","maps":["a"]}
        ],
        "status":{"version":"1.0","storage":"X:\\Local\\Minimap","mode":"Regular","detectedMode":"Pve",
            "paths":{"screensOk":true,"screens":"X:\\测试\\My screenshots","logs":"X:\\Game\\Logs","logsOk":true},
            "logFolders":4,"hotkeys":{"lock":"ok","toggle":"failed"},"customControls":true,
            "controlsPath":"X:\\Game\\Control.ini","exitRead":{"on":true,"key":"O","double":true,"shots":true,
                "last":{"state":"unknown","text":"Read was incomplete","t":NOW}},
            "facing":{"on":true,"helper":"listening","calibrated":true,"lastError":2.5,"aim":0.478},
            "motion":{"on":true,"speeds":{"sprint":6.2},"using":{"walk":3.0,"sprint":6.2},"check":{"off":5,"moved":25},"ring":0.96},
            "corrections":{"checks":20,"last":{"t":NOW-10,"why":"aim","facingOff":-31,"whyPos":"slower","off":7},"causes":{"pos:slower":3,"heading:aim":2}},
            "geometry":{"count":2,"preset":"city-day","partial":true,"state":"active","root":"X:\\Maps"},
            "pack":{"on":true,"key":"Z","double":true},"autoShot":{"on":true,"key":"F9","keys":["F9","F12"],"state":"front","taken":4},
            "data":{"has":true,"fetchedAt":NOW-3600000},"party":{"on":false,"available":true}
        }
    });
    state["settings"]["autoShot"] = json!(true);
    state["settings"]["autoShotKey"] = json!("F9");
    let items = json!({
        "item":{"name":"Test item","short":"Test","price":20500},
        "other":{"name":"Alternative"},"key":{"name":"Tower key","short":"Tower"},
        "helmet":{"name":"Helmet"}
    });
    let bring = json!({
        "items":[{"key":"i:item,other","ids":["item","other"],"n":2,"stops":[1,2,3]}],
        "keys":[{"key":"k:key","ids":["key"],"n":1,"stops":[2]}],
        "gear":[{"obj":"g","ids":["helmet"]}]
    });
    state["plan"] = json!([{"key":"b","name":"Village","tier":"S","tasks":[{},{}],"rep":0.03,"stops":2,"bring":bring,"items":items}]);
    state["planRoute"] = json!({
        "key":"b","name":"Village","live":false,"stops":[
            {"n":1,"name":"First point","x":0,"z":20,"leg":300,"done":true,"objs":[{"id":"done","done":true}]},
            {"n":2,"name":"Wooden house","x":100,"z":50,"leg":1200,"objs":[{"id":"o"}]}],
        "next":2,"exit":{"name":"Bridge","leg":500,"x":400,"z":200},"total":2000,
        "quests":[{"id":"q","name":"First quest","in":true,"pick":"in","trader":"Ann","rep":0.1,"xp":3500,"tier":"S","placed":true,
           "objs":[{"id":"o","text":"Place the marker","points":[{"x":100,"z":50}],
             "bring":{"keys":[["key"]],"items":["item","other"],"n":2,"gear":["helmet"],"from":6,"to":18}},
             {"id":"done","text":"Visit the point","optional":true,"done":true,"points":[]}]},
           {"id":"q2","name":"Side trip","tier":"C","in":false,"pick":"out","detour":1200,"objs":[]}],
        "prices":true,"packed":[],"items":items,"bring":bring,
        "objs":{"o":{"text":"Place the marker","task":"First quest","many":2,"bring":{"items":["item"]}},
            "done":{"text":"Visit the point"}},
        "loose":[{"id":"g","text":"Wear the helmet","task":"First quest","bring":{"gear":["helmet"],"from":6,"to":18}}]
    });
    state["route"] = json!({"key":"a","name":"City","live":false,"quests":[],"stops":[]});
    state
}

fn panel(p: Panel) -> Panels {
    let mut m = Panels::default();
    assert!(m.toggle(p).is_empty());
    m
}

fn frame(m: &mut Panels, s: &Value, size: Point) -> PanelFrame {
    let mut view = MapView::default();
    view.resize(size.x, size.y);
    view.sync(s, NOW);
    m.frame(s, &view, size, NOW, None, measure)
}

fn labels(f: &PanelFrame) -> String {
    f.paint
        .iter()
        .chain(&f.overlay)
        .filter_map(|p| {
            if let Paint::Text { text, .. } = p {
                Some(text.as_str())
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn hit(f: &PanelFrame, name: &str) -> Point {
    let p = f
        .hits
        .iter()
        .find(|h| h.title == name)
        .unwrap_or_else(|| {
            panic!(
                "missing hit {name:?} in {:?}",
                f.hits.iter().map(|h| &h.title).collect::<Vec<_>>()
            )
        })
        .rect
        .center();
    assert_eq!(f.hit(p).unwrap().title, name);
    p
}

fn click(m: &mut Panels, s: &Value, label: &str) -> Vec<Action> {
    let f = frame(m, s, ROOM);
    let actions = m.click(hit(&f, label));
    m.release();
    actions
}

fn key(m: &mut Panels, code: &str) -> Vec<Action> {
    m.key(code, false, false, false)
}

fn command(name: &'static str, args: Value) -> Vec<Action> {
    vec![Action::Command(name, args)]
}

#[test]
fn menus_track_main_camera_follow_and_manual_modes() {
    let s = data();
    let mut m = panel(Panel::Map);
    let f = frame(&mut m, &s, ROOM);
    assert!(m.contains(hit(&f, "Follow the game")));
    assert!(!m.contains(Point::new(400., 300.)));
    assert_eq!(
        click(&mut m, &s, "Village"),
        command("selectMap", json!(["b"]))
    );
    assert_eq!(m.open(), None);
    m.toggle(Panel::Map);
    assert_eq!(
        click(&mut m, &s, "Follow the game"),
        command("selectMap", json!([null]))
    );
    m.toggle(Panel::Floor);
    let f = frame(&mut m, &s, SMALL);
    assert!(labels(&f).contains("Street"));
    assert_eq!(
        m.click(hit(&f, "Roof")),
        command("setFloor", json!([1, false]))
    );
    m.toggle(Panel::Floor);
    assert_eq!(
        click(&mut m, &s, "Follow my height"),
        command("setFloor", json!([-1, true]))
    );
    m.toggle(Panel::Floor);
    assert_eq!(
        click(&mut m, &s, "Street"),
        command("setFloor", json!([-1, false]))
    );
    m.toggle(Panel::Map);
    frame(&mut m, &s, ROOM);
    m.click(Point::new(400., 500.));
    assert_eq!(m.open(), None);
}

#[test]
fn another_map_can_be_chosen_without_leaving_the_quests() {
    let mut s = data();
    let mut m = panel(Panel::Quests);
    // The closed list only names the map.
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("City") && !body.contains("Follow the game"));
    click(&mut m, &s, "Map");
    let popup = frame(&mut m, &s, ROOM);
    assert!(labels(&popup).contains("Follow the game (City)"));
    assert!(!popup.overlay.is_empty() && popup.grip.is_none());
    assert_eq!(
        click(&mut m, &s, "Village"),
        command("selectMap", json!(["b"]))
    );
    assert_eq!(m.open(), Some(Panel::Quests));
    assert!(m.dropdown.is_none());
    s["map"]["auto"] = json!(false);
    s["map"]["key"] = json!("b");
    s["map"]["detectedKey"] = Value::Null;
    click(&mut m, &s, "Map");
    assert_eq!(
        click(&mut m, &s, "Follow the game (no raid yet)"),
        command("selectMap", json!([null]))
    );
    m.toggle(Panel::Map);
    assert_eq!(m.open(), Some(Panel::Map));
}

#[test]
fn panels_leave_the_map_free_where_there_is_room() {
    for (size, beside) in [
        (Point::new(240., 240.), false),
        (Point::new(340., 372.), false),
        (Point::new(759., 900.), false),
        (Point::new(760., 420.), true),
        (Point::new(1400., 900.), true),
    ] {
        let window = Rect::new(0., 0., size.x, size.y);
        for p in [Panel::Settings, Panel::Quests] {
            let area = p.area(size);
            assert_eq!(area != window, beside);
            // The player stays in view in the middle of the map.
            assert!(!beside || area.x0 > size.x / 2. + 15.);
        }
        for p in [Panel::Map, Panel::Floor] {
            let area = p.area(size);
            assert!(area.height() > 150. && area.y0 >= 0. && area.y1 <= size.y);
        }
    }
}

#[test]
fn the_header_moves_the_window_between_the_tabs_and_the_cross() {
    let s = data();
    for p in [Panel::Settings, Panel::Quests] {
        let f = frame(&mut panel(p), &s, Point::new(420., 372.));
        let grip = f.grip.unwrap();
        assert!(grip.width() > 20.);
        assert!(!f.hits.iter().any(|h| h.rect.overlaps(grip)));
    }
}

#[test]
fn map_tasks_use_nearest_unfinished_point_then_name_and_keep_optional_actions() {
    let mut s = data();
    let mut m = panel(Panel::Quests);
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.find("Start here").unwrap() < body.find("Another quest").unwrap());
    assert!(body.find("Another quest").unwrap() < body.find("Any mission").unwrap());
    for word in ["+0.02", "auto", "5 m", "1.3 km", "Optional", "unmapped"] {
        assert!(body.contains(word), "{body}");
    }
    assert_eq!(
        click(&mut m, &s, "Done · Locate the guard"),
        command("objectiveDone", json!(["past-leg", false]))
    );
    assert_eq!(
        click(&mut m, &s, "Done · Plant the marker"),
        command("objectiveDone", json!(["near-leg", true]))
    );
    assert_eq!(
        click(&mut m, &s, "Open wiki"),
        command("open", json!(["https://example.test/guide"]))
    );
    assert_eq!(
        click(&mut m, &s, "Stop showing this quest"),
        command("questActive", json!(["near", false]))
    );
    click(&mut m, &s, "Show");
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("Lv 20") && !body.contains("Finished"));
    assert_eq!(
        click(&mut m, &s, "Rescue"),
        command("questActive", json!(["later", true]))
    );
    assert_eq!(
        click(&mut m, &s, "Loyalty"),
        vec![Action::Set("questFilter.loyalty".into(), json!(true))]
    );
    click(&mut m, &s, "Trader");
    assert_eq!(
        click(&mut m, &s, "Bob"),
        vec![Action::Set("questFilter.trader".into(), json!("Bob"))]
    );
    s["settings"]["questFilter"] = json!({"trader":"Ann","loyalty":true});
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("Start here") && !body.contains("Another quest"));
    s["map"]["detectedKey"] = json!("b");
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("2 possible"));
    assert_eq!(
        click(&mut m, &s, "Plant the marker"),
        command("navigate", json!(["near-leg"]))
    );
    assert!(m.open().is_none());
}

#[test]
fn planting_fields_reject_invalid_values_and_commit_on_blur() {
    let s = data();
    let mut m = panel(Panel::Quests);
    let label = "Placement time in seconds for Plant the marker";
    for (input, expected) in [
        ("601", None),
        ("1000", None),
        ("0", None),
        ("600", Some(600)),
        ("1", Some(1)),
        ("", Some(0)),
    ] {
        click(&mut m, &s, label);
        assert!(m.editing());
        m.key("KeyA", true, false, false);
        key(&mut m, "Backspace");
        m.input(input);
        let actions = click(&mut m, &s, "All quests");
        assert_eq!(
            actions,
            expected.map_or_else(Vec::new, |n| command(
                "plantTime",
                json!(["near-leg", n, "Regular"])
            ))
        );
        click(&mut m, &s, "This map");
    }
}

#[test]
fn switching_mode_discards_a_placement_draft_for_the_same_objective() {
    let mut s = data();
    let mut m = panel(Panel::Quests);
    let label = "Placement time in seconds for Plant the marker";
    click(&mut m, &s, label);
    m.key("KeyA", true, false, false);
    m.input("45");
    frame(&mut m, &s, ROOM);
    assert!(m.editing());
    s["status"]["mode"] = json!("Pve");
    frame(&mut m, &s, ROOM);
    assert!(!m.editing());
    assert!(key(&mut m, "Enter").is_empty());
    click(&mut m, &s, label);
    m.key("KeyA", true, false, false);
    m.input("12");
    assert_eq!(
        key(&mut m, "Enter"),
        command("plantTime", json!(["near-leg", 12, "Pve"]))
    );
}

#[test]
fn search_orders_by_status_and_matches_unicode_and_filters() {
    let s = data();
    let mut m = panel(Panel::Quests);
    click(&mut m, &s, "All quests");
    let f = frame(&mut m, &s, ROOM);
    assert!(hit(&f, "Another quest").y < hit(&f, "Start here").y);
    assert!(hit(&f, "Start here").y < hit(&f, "Rescue").y);
    assert!(hit(&f, "Rescue").y < hit(&f, "Finished").y);
    assert_eq!(
        click(&mut m, &s, "Finished"),
        command("questActive", json!(["past", true]))
    );
    m.key("KeyF", true, false, false);
    m.input("  САША  ");
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("运输文件到火车站"));
    m.key("KeyA", true, false, false);
    m.input("ÁNG");
    let f = frame(&mut m, &s, ROOM);
    assert!(labels(&f).contains("Start here") && !labels(&f).contains("Rescue"));
    m.key("KeyA", true, false, false);
    key(&mut m, "Delete");
    click(&mut m, &s, "Active");
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(!body.contains("Finished") && !body.contains("Rescue") && body.contains("Start here"));
    click(&mut m, &s, "Active");
    let f = frame(&mut m, &s, ROOM);
    let map_chip = f
        .hits
        .iter()
        .rev()
        .find(|h| h.title == "This map")
        .unwrap()
        .rect;
    m.click(map_chip.center());
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("Finished") && !body.contains("Rescue"));
}

#[test]
fn exits_respect_raid_character_and_authoritative_numbering() {
    let mut s = data();
    let mut m = panel(Panel::Quests);
    click(&mut m, &s, "Exits");
    assert!(!labels(&frame(&mut m, &s, ROOM)).contains("O twice"));
    click(&mut m, &s, "Explain exits");
    let body = labels(&frame(&mut m, &s, ROOM));
    for label in [
        "Auto (PMC)",
        "South spawn (likely)",
        "Read was incomplete",
        "Dock · co-op",
        "EXFIL02",
        "O twice",
    ] {
        assert!(body.contains(label), "{body}");
    }
    assert!(!body.contains("Hidden") && !body.contains("Blocked") && !body.contains("Scav only"));
    click(&mut m, &s, "Character this raid");
    assert_eq!(
        click(&mut m, &s, "Scav"),
        command("exitCharacter", json!(["scav"]))
    );
    click(&mut m, &s, "Shore");
    assert_eq!(
        click(&mut m, &s, "EXFIL08"),
        command("exitNumber", json!(["p", 8]))
    );
    click(&mut m, &s, "Dock · co-op");
    assert_eq!(
        click(&mut m, &s, "No number"),
        command("exitNumber", json!(["s", 0]))
    );
    s["raid"]["side"] = json!("scav");
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("Scav only") && !body.contains("flare") && !body.contains("Shore"));
    s["raid"]["listed"] = json!(true);
    let f = frame(&mut m, &s, ROOM);
    assert!(labels(&f).contains("EX2") && !labels(&f).contains("Scav only"));
    assert!(f.hits.iter().all(|h| !h.title.starts_with("Dock")));
    s["map"]["detectedKey"] = Value::Null;
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("identify the map"));
    s["map"]["auto"] = json!(false);
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("Start a raid"));
}

fn expanded_settings(s: &Value) -> Panels {
    let mut m = panel(Panel::Settings);
    for (tab, groups) in [
        (
            "Preferences",
            &["Startup", "Updates", "Character & language", "Friends"][..],
        ),
        ("Map", &["Exits", "Quests & route"]),
        ("UI", &["Labels", "Hotkeys"]),
        (
            "Advanced",
            &[
                "Game logs",
                "Screenshots",
                "Facing & movement",
                "Turn speed",
                "Local walls",
                "Automatic screenshots",
                "Data",
            ],
        ),
    ] {
        assert!(click(&mut m, s, tab).is_empty());
        for group in groups {
            assert!(click(&mut m, s, group).is_empty());
        }
    }
    m
}

#[test]
fn settings_tabs_keep_disclosures_reset_scroll_and_use_one_tab_stop() {
    let s = data();
    let mut m = panel(Panel::Settings);
    let size = Point::new(340., 322.);
    let f = frame(&mut m, &s, size);
    assert_eq!(m.focus, Some(0));
    hit(&f, "Auto zoom");
    key(&mut m, "Tab");
    assert!(matches!(m.controls[m.focus.unwrap()].op, Op::Close));
    m.key("Tab", false, false, true);
    assert_eq!(m.focus, Some(0));
    key(&mut m, "ArrowLeft");
    assert_eq!(m.settings_tab, SettingsTab::Advanced);
    let f = frame(&mut m, &s, size);
    let target = hit(&f, "Facing & movement");
    assert!(!f.hits.iter().any(|h| h.title == "Choose folder"));
    m.click(target);
    frame(&mut m, &s, size);
    m.wheel(100.);
    let f = frame(&mut m, &s, size);
    assert!(f
        .hits
        .iter()
        .any(|h| h.title == "Move my marker with the movement keys between screenshots"));
    assert!(m.scrollbar.offset > 0.);
    m.key("Tab", true, false, false);
    frame(&mut m, &s, size);
    assert_eq!(m.settings_tab, SettingsTab::Preferences);
    assert_eq!(m.scrollbar.offset, 0.);
    key(&mut m, "End");
    let f = frame(&mut m, &s, size);
    assert!(f.hits.iter().any(|h| h.title == "Choose folder"));
    key(&mut m, "Home");
    key(&mut m, "ArrowRight");
    key(&mut m, "ArrowRight");
    let f = frame(&mut m, &s, size);
    assert_eq!(m.settings_tab, SettingsTab::Ui);
    assert!(f.hits.iter().any(|h| h.title == "Hide status when locked"));
    m.close();
    m.toggle(Panel::Settings);
    assert_eq!(m.focus, Some(SettingsTab::Ui as usize));
}

#[test]
fn zoom_preferences_hide_inactive_options_and_restore_a_fitted_view() {
    let mut s = data();
    let mut m = panel(Panel::Settings);
    let has = |frame: &PanelFrame, name: &str| frame.hits.iter().any(|h| h.title == name);
    assert_eq!(
        click(&mut m, &s, "Auto zoom"),
        vec![Action::Set("autoZoom".into(), json!(false))]
    );
    s["settings"]["autoZoom"] = json!(false);
    let f = frame(&mut m, &s, ROOM);
    for label in [
        "Raid view",
        "Zoom in at raid start",
        "Keep the map centred on me",
        "Turn the map with my view",
    ] {
        assert!(!has(&f, label));
    }
    assert!(!labels(&f).contains("Your marker moves and turns"));
    click(&mut m, &s, "Explain Raid zoom");
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("Your marker moves and turns"));
    assert_eq!(click(&mut m, &s, "Fit map now"), command("fit", json!([])));
    assert!(m.open().is_none());
    m.toggle(Panel::Settings);
    s["settings"]["autoZoom"] = json!(true);
    for (view, start, enabled) in [
        (0, false, false),
        (80, true, false),
        (120, true, false),
        (120, false, true),
        (160, true, true),
    ] {
        s["settings"]["raidView"] = json!(view);
        s["settings"]["zoomOnStart"] = json!(start);
        let f = frame(&mut m, &s, ROOM);
        assert_eq!(has(&f, "Zoom in on entering a building"), enabled);
        assert_eq!(has(&f, "Zoom out on leaving a building"), enabled);
        assert!(has(&f, "Keep the map centred on me"));
        assert_eq!(has(&f, "Fit map now"), !start);
    }
    s["settings"]["zoomOnEnd"] = json!(true);
    s["raid"]["endT"] = json!(NOW);
    let f = frame(&mut m, &s, ROOM);
    assert!(has(&f, "Fit map now") && labels(&f).contains("The raid has ended"));
}

#[test]
fn screenshot_controls_show_live_keys_conflicts_and_manual_or_automatic_state() {
    let mut s = data();
    let mut m = panel(Panel::Settings);
    click(&mut m, &s, "Advanced");
    click(&mut m, &s, "Screenshots");
    click(&mut m, &s, "Automatic screenshots");
    s["settings"]["autoShot"] = json!(false);
    s["settings"]["autoShotKey"] = json!("F7");
    s["status"]["autoShot"] = json!({"on":false, "key":"F12", "keys":["F12", "1"], "state":"off"});
    let f = frame(&mut m, &s, ROOM);
    assert!(labels(&f).contains("Automatic screenshots off. Press F12"));
    assert!(!f.hits.iter().any(|h| h.title == "At most"));
    click(&mut m, &s, "Screenshot key");
    assert_eq!(
        click(&mut m, &s, "1"),
        vec![Action::Set("autoShotKey".into(), json!("1"))]
    );
    click(&mut m, &s, "Screenshot key");
    frame(&mut m, &s, ROOM);
    assert!(m.dropdown.is_some());
    s["status"]["autoShot"]["consoleConflict"] = json!(true);
    s["status"]["autoShot"]["keys"] = json!(["F12"]);
    let f = frame(&mut m, &s, ROOM);
    assert!(m.dropdown.is_none());
    assert!(!f.hits.iter().any(|h| h.title == "Screenshot key"));
    let body = labels(&f);
    assert!(body.contains("also opens the Tarkov console"));
    assert!(body.contains("Take a Tarkov screenshot") && !body.contains("Press F12"));
    s["settings"]["autoShot"] = json!(true);
    s["status"]["autoShot"] = json!({"on":true,"bindingError":"missing","state":"missing"});
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(
        body.contains("Control.ini not found") && body.contains("Automatic screenshots paused")
    );
    s["status"]["autoShot"] = json!({"on":true,"key":"F9","state":"waiting"});
    s["player"]["file"] = json!("position.png");
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("F9 · Ready · Last screenshot"));
    s["raid"]["endT"] = json!(NOW);
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(
        body.contains("Waiting for a raid in the game logs") && !body.contains("Last screenshot")
    );
}

#[test]
fn live_key_changes_cannot_activate_recycling_or_automatic_input_by_index() {
    let mut s = data();
    s["settings"]["autoShot"] = false.into();
    s["settings"]["trashScreenshots"] = false.into();
    s["status"]["autoShot"] =
        json!({"on":false, "key":"F12", "keys":["F12","Print"], "state":"off"});
    let mut m = panel(Panel::Settings);
    click(&mut m, &s, "Advanced");
    click(&mut m, &s, "Screenshots");
    click(&mut m, &s, "Automatic screenshots");
    frame(&mut m, &s, ROOM);
    let before = m.focus.unwrap();

    // Removing the selector shifts the next control onto the former index
    // of the heading. Enter must still collapse the group.
    s["status"]["autoShot"]["keys"] = json!(["F12"]);
    frame(&mut m, &s, ROOM);
    assert_eq!(m.focus, Some(before - 1));
    assert!(matches!(
        m.controls[before].op,
        Op::Help("Automatic screenshots")
    ));
    assert!(key(&mut m, "Enter").is_empty());
    assert!(!m.toggled_groups.contains("Automatic screenshots"));

    for refresh_before_dismiss in [true, false] {
        s["status"]["autoShot"]["keys"] = json!(["F12", "Print"]);
        click(&mut m, &s, "Screenshot key");
        frame(&mut m, &s, ROOM);
        assert!(key(&mut m, "Escape").is_empty());
        if refresh_before_dismiss {
            frame(&mut m, &s, ROOM);
            assert!(matches!(m.controls[m.focus.unwrap()].op, Op::Select(_)));
        }
        // The chooser is closed. Losing a key before or after focus is
        // restored must never transfer it to the Recycle Bin switch.
        s["status"]["autoShot"]["keys"] = json!(["F12"]);
        frame(&mut m, &s, ROOM);
        assert!(m.focus.is_none());
        assert!(key(&mut m, "Enter").is_empty());
    }
}

#[test]
fn a_shifted_open_dropdown_returns_to_the_same_control() {
    let mut s = data();
    s["settings"]["autoShot"] = true.into();
    s["status"]["autoShot"] = json!({"on":true,"key":"F12","keys":["F12"],"state":"waiting"});
    let mut m = panel(Panel::Settings);
    click(&mut m, &s, "Advanced");
    click(&mut m, &s, "Screenshots");
    click(&mut m, &s, "Automatic screenshots");
    click(&mut m, &s, "At most");
    frame(&mut m, &s, ROOM);
    s["status"]["autoShot"]["keys"] = json!(["F12", "Print"]);
    frame(&mut m, &s, ROOM);
    assert!(m.dropdown.is_some());
    assert!(key(&mut m, "Escape").is_empty());
    frame(&mut m, &s, ROOM);
    assert!(matches!(&m.controls[m.focus.unwrap()].op, Op::Select(list)
        if matches!(&list[0].action, Action::Set(k, _) if k == "autoShotSeconds")));
}

#[test]
fn map_shortcuts_leave_text_editors_shortcut_recorders_and_pickers_alone() {
    let s = data();
    let mut m = panel(Panel::Settings);
    frame(&mut m, &s, ROOM);
    assert!(m.allows_map_zoom());
    click(&mut m, &s, "Raid view");
    assert!(!m.allows_map_zoom());
    key(&mut m, "Escape");
    frame(&mut m, &s, ROOM);
    assert!(!m.allows_map_zoom());
    click(&mut m, &s, "Friends");
    assert!(m.allows_map_zoom());
    click(&mut m, &s, "My name for the others");
    assert!(!m.allows_map_zoom());
    click(&mut m, &s, "UI");
    click(&mut m, &s, "Hotkeys");
    click(&mut m, &s, "Zoom in");
    assert!(!m.allows_map_zoom());
    assert_eq!(
        key(&mut m, "NumpadAdd"),
        vec![Action::Set("hotkeys.zoomIn".into(), json!("numadd"))]
    );
    m.close();
    assert!(m.allows_map_zoom());
}

#[test]
fn friends_explain_why_positions_are_missing_even_when_browsing_another_map() {
    let mut s = data();
    let mut m = panel(Panel::Settings);
    click(&mut m, &s, "Friends");
    s["status"]["party"] = json!({"on":true, "open":1, "relays":3});
    s["map"]["key"] = json!("b");
    s["friends"] = json!([
        {"name":"Maya","inRaid":true,"map":"b","x":0},
        {"name":"Sam","inRaid":true,"map":"a"},
        {"name":"Liz","inRaid":false},
    ]);
    let body = labels(&frame(&mut m, &s, ROOM));
    for message in [
        "Sharing your position on City",
        "Maya · on this map",
        "Sam · City · waiting for position",
        "Liz · no raid detected",
    ] {
        assert!(body.contains(message), "missing {message}");
    }
    s["player"] = Value::Null;
    s["friends"] = json!([]);
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(
        body.contains("Waiting for your position. Press F9")
            && body.contains("No friends online yet")
    );
    s["raid"] = Value::Null;
    assert!(
        labels(&frame(&mut m, &s, ROOM)).contains("No raid detected. If in raid, check Game logs.")
    );
    s["status"]["party"]["open"] = json!(0);
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("Connecting…") && !body.contains("No raid detected"));
}

#[test]
fn settings_cover_all_toggles_options_and_folders() {
    let mut s = data();
    s["settings"]["forceShot"] = true.into();
    let mut m = expanded_settings(&s);
    let mut toggles = BTreeSet::new();
    let mut selects = BTreeSet::new();
    let mut hotkeys = BTreeSet::new();
    let mut dirs = BTreeSet::new();
    let mut controls = Vec::new();
    for tab in SettingsTab::ALL {
        click(&mut m, &s, tab.label());
        let f = frame(&mut m, &s, ROOM);
        for control in &m.controls {
            let p = control
                .visible
                .expect("settings should fit on a tall page")
                .center();
            assert!(f.hit(p).is_some());
        }
        controls.append(&mut m.controls);
    }
    for control in &controls {
        match &control.op {
            Op::Run(Action::Set(k, v)) if k.ends_with("Speed") || k.ends_with("Turn") => {
                assert!(v.is_f64() && setting(&s, k).is_number());
            }
            Op::Run(Action::Set(k, v)) => {
                assert_eq!(
                    *v,
                    !setting(&s, k).as_bool().expect("toggle must be boolean")
                );
                toggles.insert(k.as_str());
            }
            Op::Select(list) => {
                assert_eq!(list.iter().filter(|c| c.on).count(), 1);
                for choice in list {
                    let Action::Set(k, value) = &choice.action else {
                        panic!("non-setting choice");
                    };
                    if choice.on {
                        assert_eq!(setting(&s, k), value);
                    }
                    selects.insert(k.as_str());
                }
            }
            Op::Hotkey(k) => {
                hotkeys.insert(*k);
            }
            Op::Run(Action::Command("chooseDir", args)) => {
                dirs.insert(text(&args[0]));
            }
            _ => (),
        }
    }
    let expected: BTreeSet<_> = [
        "alwaysOnTop",
        "raidShow",
        "compact",
        "startWithWindows",
        "autoUpdate",
        "follow",
        "show.clock",
        "autoZoom",
        "zoomOnStart",
        "indoorZoom",
        "outdoorZoom",
        "zoomOnEnd",
        "rotate",
        "liveFacing",
        "liveMove",
        "liveGeometry",
        "floorPlans",
        "show.walls",
        "autoShot",
        "autoShotSmart",
        "autoShotTrash",
        "forceShot",
        "show.pmc",
        "show.scav",
        "show.shared",
        "myExits",
        "show.exitsExtra",
        "exitRead",
        "show.exitsUnlisted",
        "exitList",
        "show.transits",
        "show.spawns",
        "show.bosses",
        "packMark",
        "autoQuests",
        "show.extractLabels",
        "show.questLabels",
        "show.labels",
        "placeZoom",
        "show.trail",
        "show.edges",
        "show.route",
        "show.keys",
        "nearAlert",
        "trashScreenshots",
    ]
    .into_iter()
    .collect();
    assert_eq!(toggles, expected);
    assert_eq!(
        selects,
        BTreeSet::from([
            "style",
            "raidView",
            "marker",
            "exitLabel",
            "autoShotKey",
            "autoShotSeconds",
            "forceInside",
            "forceOutside",
            "spawnSeconds",
            "nearMeters",
            "modeOverride",
            "language"
        ])
    );
    assert_eq!(
        hotkeys,
        BTreeSet::from([
            "toggle",
            "lock",
            "zoomIn",
            "zoomOut",
            "nextTarget",
            "done",
            "side",
            "aim"
        ])
    );
    assert_eq!(
        dirs,
        BTreeSet::from([
            "controls",
            "controls-default",
            "geometry",
            "geometry-default",
            "screens",
            "logs"
        ])
    );
    click(&mut m, &s, "UI");
    assert_eq!(
        click(&mut m, &s, "Always on top"),
        vec![Action::Set("alwaysOnTop".into(), json!(false))]
    );
    click(&mut m, &s, "Preferences");
    assert_eq!(
        click(&mut m, &s, "Follow the map the game loads"),
        command("selectMap", json!(["a"]))
    );
    for (tab, field, entry, key, value) in [
        (
            "Preferences",
            "Quest and map names",
            "Русский",
            "language",
            json!("ru"),
        ),
        ("UI", "Map style", "Satellite", "style", json!("tile")),
        ("UI", "My marker", "Arrow", "marker", json!("arrow")),
        (
            "Preferences",
            "Quest progress for",
            "PvP season",
            "modeOverride",
            json!("PvpSeason"),
        ),
        (
            "Advanced",
            "At most",
            "every 10 s",
            "autoShotSeconds",
            json!(10),
        ),
        (
            "Map",
            "Hide PMC spawns after",
            "never",
            "spawnSeconds",
            json!(0),
        ),
        ("Map", "Alert distance", "80 m", "nearMeters", json!(80)),
        (
            "Preferences",
            "Raid view",
            "120 m across",
            "raidView",
            json!(120),
        ),
    ] {
        click(&mut m, &s, tab);
        assert!(click(&mut m, &s, field).is_empty());
        assert_eq!(
            click(&mut m, &s, entry),
            vec![Action::Set(key.into(), value)]
        );
    }
    click(&mut m, &s, "Advanced");
    for (button, name) in [
        ("Update now", "refreshData"),
        ("Rescan", "rescanLogs"),
        ("Measure again", "facingReset"),
    ] {
        assert_eq!(click(&mut m, &s, button), command(name, json!([])));
    }
    s["settings"]["liveMove"] = json!(false);
    s["status"]["data"]["loading"] = json!(true);
    s["status"]["facing"]["calibrated"] = json!(false);
    let f = frame(&mut m, &s, ROOM);
    for unavailable in [
        "Measure again",
        "Draw the walls that stop my marker, within 16 m of my last fix",
        "Update now",
    ] {
        assert!(!f.hits.iter().any(|h| h.title == unavailable));
    }
    click(&mut m, &s, "UI");
    assert_eq!(
        click(&mut m, &s, "Lock now"),
        command("windowAction", json!(["lock"]))
    );
    assert!(m.open().is_none());
}

#[test]
fn settings_feedback_covers_geometry_hotkeys_uncertainty_and_data() {
    let s = data();
    let mut m = expanded_settings(&s);
    let mut body = String::new();
    for tab in SettingsTab::ALL {
        click(&mut m, &s, tab.label());
        body.push_str(&labels(&frame(&mut m, &s, ROOM)));
    }
    for part in [
        "Ctrl+Alt+L",
        "Auto (PvE)",
        "Control.ini (custom)",
        "last heading correction 2.5°",
        "3.0 m/s (assumed)",
        "6.2 m/s",
        "5 m off after 25 m",
        "ring at 96%",
        "5 in 20 checks",
        "Loaded City Day (partial) · 2 layouts",
        "F9",
        "4 taken",
        "Z pressed twice",
        "Not in a group",
        "Watching for new screenshots",
        "4 game sessions read",
        "Updated 1 h ago",
        "Anti-cheat",
    ] {
        assert!(body.contains(part), "missing {part:?}");
    }
    let mut s = s;
    s["status"]["autoShot"]["state"] = json!("unconfirmed");
    s["status"]["geometry"]["state"] = json!("error");
    s["status"]["data"]["error"] = json!("offline");
    s["status"]["data"]["seasonError"] = json!("No season data");
    let body = labels(&frame(&mut m, &s, ROOM));
    for msg in [
        "The walls of City Day are damaged",
        "No position received",
        "last try failed",
        "No season data",
    ] {
        assert!(body.contains(msg), "{msg}");
    }
}

#[test]
fn settings_show_where_walls_come_from_and_how_far_they_are() {
    let mut s = data();
    s["status"]["geometry"] = json!({"count":0,"preset":null,"partial":false,"state":"ready"});
    let mut m = expanded_settings(&s);
    click(&mut m, &s, "Advanced");
    let mut shows = |s: &Value, message: &str| {
        let body = labels(&frame(&mut m, s, ROOM));
        assert!(body.contains(message), "missing {message:?}");
    };
    shows(&s, "Walls come from your game once you play or open a map");
    s["status"]["wallSetup"] = json!({"map":"streets-of-tarkov","done":61,"total":246});
    shows(
        &s,
        "Getting the walls of Streets Of Tarkov from your game · 25%",
    );
    s["status"]["wallSetup"] = json!({"done":2,"total":13});
    shows(&s, "Preparing walls · 3 of 13");
    s["status"]["wallSetup"] = Value::Null;
    s["status"]["wallError"] = json!({"map":"woods","unknown":false});
    shows(&s, "Could not read the walls of Woods from your game");
    s["status"]["wallError"]["unknown"] = json!(true);
    shows(&s, "Walls need a newer version of the minimap");
    s["status"]["wallError"] = Value::Null;
    s["status"]["paths"]["logsOk"] = json!(false);
    shows(&s, "Choose your game folder above to get walls");
}

#[test]
fn settings_tell_what_keeps_new_maps_from_being_drawn() {
    let mut s = data();
    let mut m = expanded_settings(&s);
    click(&mut m, &s, "Advanced");
    let mut told = |s: &Value| {
        let body = labels(&frame(&mut m, s, ROOM));
        body.contains("New maps are only drawn while")
    };
    assert!(!told(&s));
    for needed in ["liveMove", "liveGeometry"] {
        s["settings"][needed] = json!(false);
        assert!(told(&s), "{needed}");
        s["settings"][needed] = json!(true);
    }
    s["settings"]["liveMove"] = json!(false);
    s["settings"]["floorPlans"] = json!(false);
    assert!(!told(&s));
}

#[test]
fn settings_show_every_step_of_an_update() {
    let mut s = data();
    let mut m = expanded_settings(&s);
    click(&mut m, &s, "Preferences");
    let mut show = |update: Value, automatic: bool| {
        s["status"]["update"] = update;
        s["settings"]["autoUpdate"] = automatic.into();
        let f = frame(&mut m, &s, ROOM);
        let has = |name| f.hits.iter().any(|h| h.title == name);
        let buttons = [
            has("Check for updates"),
            has("Update now"),
            has("Open the download page"),
        ];
        (labels(&f), buttons)
    };
    let (body, buttons) = show(Value::Null, true);
    assert!(body.contains("Version 1.0") && !body.contains("latest"));
    assert_eq!(buttons, [true, false, false]);
    let (body, buttons) = show(json!({"state":"checking"}), true);
    assert!(body.contains("Looking for a new version"));
    assert_eq!(buttons, [false; 3]);
    let (body, buttons) = show(json!({"state":"current"}), true);
    assert!(body.contains("Version 1.0 is the latest"));
    assert_eq!(buttons, [true, false, false]);
    let ready = json!({"state":"ready","version":"1.1"});
    let (body, buttons) = show(ready.clone(), true);
    assert!(body.contains("Version 1.1 is ready. It installs between raids"));
    assert_eq!(buttons, [false, true, false]);
    let (body, _) = show(ready, false);
    assert!(body.contains("Version 1.1 is ready") && !body.contains("between raids, once"));
    let again = json!({"state":"ready","version":"1.1","failed":true});
    let (body, buttons) = show(again, true);
    assert!(body.contains("Version 1.1 did not work here before"));
    assert!(!body.contains("between raids, once"));
    assert_eq!(buttons, [false, true, false]);
    let (body, buttons) = show(json!({"state":"failed","error":"No connection."}), true);
    assert!(body.contains("Could not update. No connection."));
    assert_eq!(buttons, [true, false, true]);
    let (body, buttons) = show(json!({"state":"off"}), true);
    assert!(body.contains("does not update itself"));
    assert_eq!(buttons, [false; 3]);
    show(json!({"state":"ready","version":"1.1"}), true);
    assert_eq!(
        click(&mut m, &s, "Update now"),
        command("installUpdate", json!([]))
    );
}

#[test]
fn text_edits_respect_utf16_selection_clipboard_and_party_lifecycle() {
    let mut s = data();
    let mut m = panel(Panel::Settings);
    click(&mut m, &s, "Friends");
    click(&mut m, &s, "My name for the others");
    m.input("A测试😀");
    key(&mut m, "ArrowLeft");
    m.key("ArrowLeft", false, false, true);
    assert_eq!(
        m.key("KeyC", true, false, false),
        vec![Action::Copy("试".into())]
    );
    assert_eq!(
        m.key("KeyX", true, false, false),
        vec![Action::Copy("试".into())]
    );
    m.input("β");
    assert_eq!(
        key(&mut m, "Enter"),
        command("party", json!(["name", "A测β😀"]))
    );
    click(&mut m, &s, "My name for the others");
    m.input("12345678901234😀ignored");
    assert_eq!(
        click(&mut m, &s, "Create invitation"),
        vec![
            Action::Command("party", json!(["name", "12345678901234😀"])),
            Action::Command("party", json!(["new"]))
        ]
    );
    click(&mut m, &s, "Invitation code");
    assert_eq!(m.key("KeyV", true, false, false), vec![Action::Paste]);
    m.input("ABCD-EFGH-IJKL\r\n");
    assert_eq!(
        click(&mut m, &s, "Join"),
        command("party", json!(["join", "ABCD-EFGH-IJKL"]))
    );
    s["status"]["party"] =
        json!({"on":true,"open":2,"relays":3,"code":"ABCD-EFGH-IJKL","clock":true,"delay":54});
    s["friends"] = json!([{"name":"Sam"},{"name":"Léa"}]);
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(
        body.contains("Connected (2 of 3 relays, 54 ms)")
            && body.contains("Sam · no raid detected")
            && body.contains("Léa · no raid detected")
            && body.contains("PC clock")
    );
    assert!(m.code.is_empty());
    assert_eq!(
        click(&mut m, &s, "Copy"),
        vec![Action::Copy("ABCD-EFGH-IJKL".into())]
    );
    assert_eq!(
        click(&mut m, &s, "Leave"),
        command("party", json!(["leave"]))
    );
}

#[test]
fn hotkeys_require_modifiers_except_function_keys_and_numpad() {
    let s = data();
    let mut m = panel(Panel::Settings);
    click(&mut m, &s, "UI");
    click(&mut m, &s, "Hotkeys");
    click(&mut m, &s, "Lock / unlock");
    assert!(key(&mut m, "Tab").is_empty());
    assert_eq!(m.hotkey, Some("zoomIn"));
    assert!(matches!(
        m.controls[m.focus.unwrap()].op,
        Op::Hotkey("zoomIn")
    ));
    assert_eq!(
        key(&mut m, "F12"),
        vec![Action::Set("hotkeys.zoomIn".into(), json!("F12"))]
    );
    assert!(m.key("Tab", false, false, true).is_empty());
    assert_eq!(m.hotkey, Some("lock"));
    click(&mut m, &s, "Lock / unlock");
    assert!(key(&mut m, "KeyA").is_empty());
    assert!(key(&mut m, "Digit5").is_empty());
    assert!(key(&mut m, "ShiftLeft").is_empty());
    assert_eq!(
        m.key("ArrowRight", true, true, true),
        vec![Action::Set(
            "hotkeys.lock".into(),
            json!("Ctrl+Alt+Shift+Right")
        )]
    );
    for (code, expected) in [
        ("F12", "F12"),
        ("NumpadAdd", "numadd"),
        ("Numpad2", "num2"),
        ("Delete", ""),
    ] {
        click(&mut m, &s, "Zoom out");
        assert_eq!(
            key(&mut m, code),
            vec![Action::Set("hotkeys.zoomOut".into(), json!(expected))]
        );
    }
    click(&mut m, &s, "Zoom out");
    key(&mut m, "Escape");
    assert_eq!(m.open(), Some(Panel::Settings));
    key(&mut m, "Escape");
    assert!(m.open().is_none());
}

#[test]
fn only_a_tapped_sprint_gets_a_hint_about_ignored_taps() {
    let mut s = data();
    let mut m = panel(Panel::Settings);
    for toggles in [false, true] {
        s["status"]["motion"]["sprintToggles"] = toggles.into();
        let body = labels(&frame(&mut m, &s, ROOM));
        assert_eq!(body.contains("Set Sprint to Continuous"), toggles);
    }
}

#[test]
fn only_a_toggled_aim_gets_a_hint_about_counting_clicks() {
    let mut s = data();
    let mut m = panel(Panel::Settings);
    click(&mut m, &s, "Advanced");
    if !labels(&frame(&mut m, &s, ROOM)).contains("Aiming multiplier") {
        click(&mut m, &s, "Turn speed");
    }
    for toggles in [false, true] {
        s["status"]["motion"]["aimToggles"] = toggles.into();
        let body = labels(&frame(&mut m, &s, ROOM));
        assert!(body.contains("Aiming multiplier"));
        assert_eq!(body.contains("Set Aim to Continuous"), toggles);
    }
}

#[test]
fn movement_speeds_step_from_the_measured_value_and_return_to_automatic() {
    let mut s = data();
    let mut m = panel(Panel::Settings);
    let set = |key: &str, v: f64| vec![Action::Set(key.into(), json!(v))];
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("3.0 auto") && body.contains("6.2 auto"));
    assert_eq!(
        click(&mut m, &s, "Normal speed: slower"),
        set("walkSpeed", 2.9)
    );
    assert_eq!(
        click(&mut m, &s, "Sprint speed: faster"),
        set("sprintSpeed", 6.3)
    );
    s["settings"]["walkSpeed"] = json!(1.0);
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("1.0 m/s"));
    assert_eq!(
        click(&mut m, &s, "Normal speed: slower"),
        set("walkSpeed", 1.0)
    );
    assert_eq!(
        click(&mut m, &s, "Measure automatically"),
        command("autoSpeed", json!([]))
    );
}

#[test]
fn turn_speeds_step_from_the_automatic_ones_and_prone_follows_normal_until_set() {
    let mut s = data();
    let mut m = expanded_settings(&s);
    let set = |key: &str, v: f64| vec![Action::Set(key.into(), json!(v))];
    let body = labels(&frame(&mut m, &s, ROOM));
    assert_eq!(body.matches("100% auto").count(), 2);
    assert!(body.contains("48% auto") && !body.contains("Reset turn speeds"));
    assert_eq!(
        click(&mut m, &s, "Aiming multiplier: slower"),
        set("aimTurn", 47.)
    );
    s["settings"]["aimTurn"] = json!(40);
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("40%") && body.contains("Reset turn speeds"));
    assert_eq!(
        click(&mut m, &s, "Prone turn speed: much slower"),
        set("proneTurn", 90.)
    );
    s["settings"]["normalTurn"] = json!(104);
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("104% auto") && !body.contains("100% auto"));
    assert_eq!(
        click(&mut m, &s, "Prone turn speed: slower"),
        set("proneTurn", 103.)
    );
    s["settings"]["proneTurn"] = json!(12);
    assert_eq!(
        click(&mut m, &s, "Prone turn speed: much slower"),
        set("proneTurn", 10.)
    );
    assert_eq!(
        click(&mut m, &s, "Normal turn speed: faster"),
        set("normalTurn", 105.)
    );
    assert_eq!(
        click(&mut m, &s, "Reset turn speeds"),
        command("autoTurn", json!([]))
    );
    assert!(!labels(&frame(&mut m, &s, ROOM)).contains("need movement tracking"));
    s["settings"]["liveMove"] = json!(false);
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("need movement tracking"));
}

#[test]
fn scrollbar_slider_and_keyboard_stay_bounded() {
    let s = data();
    let mut m = panel(Panel::Settings);
    click(&mut m, &s, "UI");
    let f = frame(&mut m, &s, SMALL);
    let p = hit(&f, "Opacity");
    assert_eq!(m.click(p), vec![Action::Set("opacity".into(), json!(0.65))]);
    assert_eq!(
        m.drag(Point::new(-500., p.y)),
        vec![Action::Set("opacity".into(), json!(0.3))]
    );
    assert_eq!(
        m.drag(Point::new(500., p.y)),
        vec![Action::Set("opacity".into(), json!(1.))]
    );
    m.release();
    assert!(m.drag(p).is_empty());
    assert_eq!(
        key(&mut m, "ArrowLeft"),
        vec![Action::Set("opacity".into(), json!(0.91))]
    );
    let thumb = m.scrollbar.thumb.center();
    m.click(thumb);
    m.drag(Point::new(thumb.x, SMALL.y * 2.));
    m.release();
    let f = frame(&mut m, &s, SMALL);
    assert!(f.hits.iter().any(|h| h.title == "Hotkeys"));
    assert_eq!(m.scrollbar.offset, m.scrollbar.max);
    m.wheel(-1e6);
    let f = frame(&mut m, &s, SMALL);
    assert_eq!(m.scrollbar.offset, 0.);
    assert!(f.hit(p).is_some());
    let mut m = panel(Panel::Quests);
    frame(&mut m, &s, SMALL);
    m.key("Tab", true, false, false);
    assert_eq!(m.tab, Tab::All);
    frame(&mut m, &s, SMALL);
    for _ in 0..6 {
        key(&mut m, "Tab");
    }
    assert!(m.editing());
    m.input("transport");
    key(&mut m, "Escape");
    assert_eq!(m.open(), Some(Panel::Quests));
    m.key("Tab", true, false, true);
    assert_eq!(m.tab, Tab::Map);
}

#[test]
fn route_browser_keeps_preview_separate_from_map_and_handles_picks() {
    let s = data();
    let mut m = panel(Panel::Quests);
    click(&mut m, &s, "Route");
    let f = frame(&mut m, &s, ROOM);
    let body = labels(&f);
    for label in ["2 quests, 2 stops", "the most right now", "Plan route"] {
        assert!(body.contains(label), "{body}");
    }
    assert_eq!(
        f.icons.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
        ["item", "key", "helmet"]
    );
    click(&mut m, &s, "Village");
    assert_eq!(m.route_key(), Some("b"));
    click(&mut m, &s, "First quest");
    let f = frame(&mut m, &s, ROOM);
    let mini = f.mini.as_ref().unwrap();
    assert_eq!(mini.key, "b");
    assert_eq!(mini.selected.as_deref(), Some("q"));
    let body = labels(&f);
    for phrase in [
        "2 stops, 2.0 km",
        "Quests 1/2",
        "+0.10 · 4k experience",
        "Removed by you, would add 1.2 km",
        "Needs Tower key, Test item or similar ×2",
        "Between 6:00 and 18:00",
        "Optional · Visit the point",
    ] {
        assert!(body.contains(phrase), "{phrase} missing from {body}");
    }
    assert_eq!(
        click(&mut m, &s, "Let the minimap decide"),
        command("routePick", json!(["q", null]))
    );
    assert_eq!(
        click(&mut m, &s, "Add to route · Side trip"),
        command("routePick", json!(["q2", "in"]))
    );
    assert_eq!(
        click(&mut m, &s, "Remove from route · First quest"),
        command("routePick", json!(["q", "out"]))
    );
    click(&mut m, &s, "First quest");
    // The map only shows where a quest leads, and makes room for the list again.
    assert!(frame(&mut m, &s, ROOM).mini.is_none());
    click(&mut m, &s, "Stops");
    assert!(frame(&mut m, &s, ROOM).mini.unwrap().selected.is_none());
    click(&mut m, &s, "Back to maps");
    assert!(m.route_key().is_none());
    assert_eq!(s["map"]["key"], "a");
}

#[test]
fn quests_that_open_many_others_carry_a_star() {
    let mut s = data();
    for q in s["planRoute"]["quests"].as_array_mut().unwrap() {
        if q["id"] == "q" {
            q["unlocks"] = json!(7);
        }
    }
    let mut m = panel(Panel::Quests);
    click(&mut m, &s, "Route");
    click(&mut m, &s, "Village");
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("★ First quest"), "{body}");
    assert!(body.contains("leads to 7 more quests"), "{body}");
    assert!(!body.contains("★ Side trip"), "{body}");
}

#[test]
fn pack_and_steps_handle_counts_costs_gear_and_live_recalculation() {
    let mut s = data();
    let mut m = panel(Panel::Quests);
    for label in ["Route", "Village", "To bring"] {
        click(&mut m, &s, label);
    }
    let f = frame(&mut m, &s, ROOM);
    assert!(f.mini.is_none());
    let body = labels(&f);
    for label in [
        "You still need 2 things",
        "About 41,000 ₽ on the flea market, plus 1 without a price",
        "Wear the helmet",
        "Tower",
    ] {
        assert!(body.contains(label), "{body}");
    }
    assert_eq!(
        click(&mut m, &s, "Tower key"),
        command("packed", json!(["k:key", true]))
    );
    s["planRoute"]["packed"] = json!(["k:key"]);
    s["planRoute"]["items"]["item"]["price"] = json!(2000);
    let body = labels(&frame(&mut m, &s, ROOM));
    for label in ["You still need 1 thing", "About 4,000 ₽ on the flea market"] {
        assert!(body.contains(label), "{body}");
    }
    s["planRoute"]["packed"] = json!(["k:key", "i:item,other"]);
    assert_eq!(
        click(&mut m, &s, "Test item or similar"),
        command("packed", json!(["i:item,other", false]))
    );
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("You have everything"));
    click(&mut m, &s, "Show stops");
    let body = labels(&frame(&mut m, &s, ROOM));
    for label in [
        "This order may change.",
        "Wooden house",
        "In one of 2 places",
        "Exit · Bridge",
        "No fixed place",
    ] {
        assert!(body.contains(label), "{body}");
    }
    // Finished steps stay, so a wrong tick can be corrected.
    assert!(body.contains("Visit the point"));
    assert_eq!(
        click(&mut m, &s, "Open Village map"),
        command("selectMap", json!(["b"]))
    );
    assert_eq!(m.open(), None);
    s["route"] = s["planRoute"].clone();
    s["route"]["live"] = json!(true);
    s["route"]["from"] = json!({"here":true,"x":5,"z":10});
    s["map"]["key"] = json!("b");
    m.toggle(Panel::Quests);
    let f = frame(&mut m, &s, ROOM);
    assert!(labels(&f).contains("Planned from where you were"));
    assert_eq!(
        click(&mut m, &s, "Plan again from here"),
        command("routeHere", json!([]))
    );
    click(&mut m, &s, "Back to maps");
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("Plan route"));
    assert_eq!(m.route_key(), None);
}

fn check_frame(f: &PanelFrame, size: Point) {
    let bounds = Rect::new(-0.001, -0.001, size.x + 0.001, size.y + 0.001);
    let inside = |r: Rect| {
        assert!(
            r.x0 >= bounds.x0
                && r.y0 >= bounds.y0
                && r.x1 <= bounds.x1
                && r.y1 <= bounds.y1
                && r.width() >= 0.
                && r.height() >= 0.,
            "out of bounds {r:?} in {size:?}"
        );
    };
    for (i, h) in f.hits.iter().enumerate() {
        inside(h.rect);
        for b in &f.hits[..i] {
            assert!(
                !h.rect.expand(-0.001).overlaps(b.rect),
                "overlap {h:?} and {b:?} at {size:?}"
            );
        }
    }
    for paints in [&f.paint, &f.overlay] {
        let mut labels: Vec<(&str, Rect)> = vec![];
        for p in paints {
            match p {
                Paint::Text {
                    text, rect, font, ..
                } => {
                    inside(*rect);
                    assert!(
                        measure(text, *font) <= rect.width() + 0.01,
                        "{text} does not fit {rect:?}"
                    );
                    for (t, r) in &labels {
                        assert!(
                            !rect.expand(-0.001).overlaps(*r),
                            "overlap {text} {rect:?} with {t} {r:?} at {size:?}"
                        );
                    }
                    labels.push((text, *rect));
                }
                Paint::Path { points, .. } => assert!(points.iter().all(|p| bounds.contains(*p))),
                Paint::Circle { center, radius, .. } => {
                    inside(Rect::at(*center, radius * 2., radius * 2.))
                }
                Paint::Rect { rect, .. } => inside(*rect),
                Paint::Cone { .. } => panic!("unexpected field of view"),
            }
        }
        if std::ptr::eq(paints, &f.paint) {
            for c in f
                .icons
                .iter()
                .map(|i| i.clip)
                .chain(f.mini.iter().map(|m| m.clip))
            {
                inside(c);
                for (text, r) in &labels {
                    assert!(!c.overlaps(*r), "{text} at {r:?} obstructed by {c:?}");
                }
            }
        }
    }
}

fn sweep(m: &mut Panels, s: &Value, size: Point) {
    let mut view = MapView::default();
    view.resize(size.x, size.y);
    view.sync(s, NOW);
    let page = |m: &mut Panels| {
        let f = m.frame(s, &view, size, NOW, None, measure);
        check_frame(&f, size);
    };
    page(m);
    let max = m.scrollbar.max;
    let step = (m.scrollbar.viewport.height() * 0.73).max(23.);
    let steps = (max / step).ceil() as usize;
    for _ in 0..steps {
        m.wheel(step);
        page(m);
    }
    assert!((m.scrollbar.offset - max).abs() < 0.01);
    m.wheel(-1e8);
}

#[test]
fn controls_text_and_images_never_overlap_or_escape_at_narrow_or_wide_sizes() {
    let mut s = data();
    s["settings"]["party"]["name"] = json!("中华人民共和国国際😀");
    s["status"]["storage"] = json!(format!("X:\\{}", "文件夹路径".repeat(25)));
    s["planRoute"]["quests"][0]["name"] = json!("無線機を発見して持ち帰る方法を調べる");
    s["index"][0]["name"] =
        json!("A long long task description with words too large for the stage");
    for size in [
        SMALL,
        Point::new(222., 175.),
        Point::new(278., 230.),
        Point::new(320., 250.),
        Point::new(425., 375.),
        Point::new(744., 860.),
    ] {
        for p in [Panel::Map, Panel::Floor] {
            let mut m = panel(p);
            sweep(&mut m, &s, size);
        }
        let mut m = expanded_settings(&s);
        for tab in SettingsTab::ALL {
            click(&mut m, &s, tab.label());
            sweep(&mut m, &s, size);
        }
        let mut m = panel(Panel::Quests);
        m.show_others = true;
        for tab in Tab::ALL {
            m.tab = tab;
            sweep(&mut m, &s, size);
        }
        m.tab = Tab::Plan;
        m.plan.key = Some("b".into());
        m.plan.selected = Some("q".into());
        for segment in [Segment::Quests, Segment::Pack, Segment::Steps] {
            m.plan.segment = segment;
            sweep(&mut m, &s, size);
        }
    }
}

#[test]
fn dropdown_scroll_and_keyboard_focus_survive_reflow_and_cancel() {
    let s = data();
    let mut m = panel(Panel::Settings);
    click(&mut m, &s, "Character & language");
    click(&mut m, &s, "Quest and map names");
    let f = frame(&mut m, &s, SMALL);
    check_frame(&f, SMALL);
    assert!(m.scrollbar.max > 0.);
    key(&mut m, "End");
    let f = frame(&mut m, &s, SMALL);
    check_frame(&f, SMALL);
    assert!(labels(&f).contains("한국어"));
    assert_eq!(
        key(&mut m, "Enter"),
        vec![Action::Set("language".into(), json!("ko"))]
    );
    click(&mut m, &s, "UI");
    click(&mut m, &s, "Map style");
    frame(&mut m, &s, SMALL);
    key(&mut m, "Escape");
    assert!(m.dropdown.is_none());
    assert_eq!(m.open(), Some(Panel::Settings));
}

#[test]
fn redraw_reuses_hidden_paragraphs_and_reorders_changed_localized_quests() {
    let mut s = data();
    let mut m = expanded_settings(&s);
    m.wraps.clear();
    let view = MapView::default();
    let mut measurements = 0;
    let mut draw = |m: &mut Panels, s: &Value, size: Point| {
        let before = measurements;
        let f = m.frame(s, &view, size, NOW, None, |label, font| {
            measurements += 1;
            measure(label, font)
        });
        (f, measurements - before)
    };
    let (a, cold) = draw(&mut m, &s, SMALL);
    let (b, warm) = draw(&mut m, &s, SMALL);
    assert_eq!(a.paint, b.paint);
    assert!(
        warm < cold / 2,
        "hidden paragraphs were reshaped on redraw ({warm} vs {cold})"
    );
    let (wide, _) = draw(&mut m, &s, ROOM);
    assert!(labels(&wide).contains("Turn my marker with the mouse between screenshots"));
    m.toggle(Panel::Quests);
    click(&mut m, &s, "All quests");
    let f = frame(&mut m, &s, ROOM);
    assert!(hit(&f, "Another quest").y < hit(&f, "Start here").y);
    s["index"][3]["name"] = json!("Zone");
    let f = frame(&mut m, &s, ROOM);
    assert!(hit(&f, "Start here").y < hit(&f, "Zone").y);
    s["quests"]["active"] = json!(["far"]);
    let f = frame(&mut m, &s, ROOM);
    assert!(hit(&f, "Zone").y < hit(&f, "Start here").y);
    s["index"] = json!([]);
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("No quests match."));
}

#[test]
fn state_changes_retire_stale_edits_and_restrict_locked_ui() {
    let mut s = data();
    let mut m = panel(Panel::Quests);
    click(&mut m, &s, "Placement time in seconds for Plant the marker");
    m.key("KeyA", true, false, false);
    m.input("90");
    s["quests"]["done"] = json!(["near-leg"]);
    frame(&mut m, &s, ROOM);
    assert!(!m.editing());
    assert!(m.close().is_empty());
    m.toggle(Panel::Settings);
    s["settings"]["locked"] = json!(true);
    let f = frame(&mut m, &s, ROOM);
    assert!(f.paint.is_empty() && f.hits.is_empty());
    assert!(m.open().is_none());
}

#[test]
fn incomplete_route_data_never_shows_a_stale_preview_and_pack_summary_stays_on_screen() {
    let mut s = data();
    let mut m = panel(Panel::Quests);
    click(&mut m, &s, "Route");
    click(&mut m, &s, "Village");
    s["planRoute"]["key"] = json!("wrong");
    let f = frame(&mut m, &s, ROOM);
    assert!(f.mini.is_none() && labels(&f).contains("Planning the route…"));
    s["planRoute"]["key"] = json!("b");
    click(&mut m, &s, "To bring");
    let size = Point::new(340., 320.);
    let f = frame(&mut m, &s, size);
    let go = hit(&f, "Show stops");
    assert!(m.scrollbar.max > 0.);
    m.wheel(250.);
    assert_eq!(go, hit(&frame(&mut m, &s, size), "Show stops"));
    m.click(go);
    assert!(frame(&mut m, &s, size).mini.is_some());
}

#[test]
fn route_texts_are_not_cut_off_in_the_narrowest_window() {
    let mut s = data();
    s["planRoute"]["name"] = json!("Streets of Tarkov");
    let mut m = panel(Panel::Quests);
    m.tab = Tab::Plan;
    m.plan.selected = Some("q".into());
    for (key, segment) in [
        (None, Segment::Quests),
        (Some("b"), Segment::Quests),
        (Some("b"), Segment::Pack),
        (Some("b"), Segment::Steps),
    ] {
        m.plan.key = key.map(str::to_owned);
        m.plan.segment = segment;
        // A low window has narrower tabs, a high one shows the whole page.
        for height in [180., 2000.] {
            let body = labels(&frame(&mut m, &s, Point::new(240., height)));
            assert!(!body.contains('…'), "{body}");
        }
    }
}

#[test]
fn hover_descriptions_and_menu_hits_are_limited_to_the_stage() {
    let s = data();
    let mut m = panel(Panel::Quests);
    let f = frame(&mut m, &s, SMALL);
    let p = hit(&f, "Loyalty");
    let view = MapView::default();
    assert!(m
        .frame(&s, &view, SMALL, NOW, Some(p), measure)
        .overlay
        .is_empty());
    let tip = m.frame(&s, &view, SMALL, NOW + 600, Some(p), measure);
    check_frame(&tip, SMALL);
    assert!(labels(&tip).contains("raise your standing"));
    m.click(hit(&tip, "Trader"));
    let menu = frame(&mut m, &s, SMALL);
    assert_eq!(
        menu.hits
            .iter()
            .map(|h| h.title.as_str())
            .collect::<Vec<_>>(),
        ["All traders", "Ann", "Bob"]
    );
    let choice = hit(&menu, "Ann");
    assert_eq!(
        m.click(choice),
        vec![Action::Set("questFilter.trader".into(), json!("Ann"))]
    );
    assert!(frame(&mut m, &s, SMALL).overlay.is_empty());
}

#[test]
fn extra_pictures_show_their_limits_and_what_the_last_one_found() {
    let mut s = data();
    s["settings"]["autoShot"] = true.into();
    s["settings"]["forceShot"] = false.into();
    s["status"]["autoShot"] = json!({"on":true,"key":"F12","keys":["F12"],"state":"waiting"});
    let mut m = panel(Panel::Settings);
    click(&mut m, &s, "Advanced");
    click(&mut m, &s, "Automatic screenshots");
    let extra = "Take an extra one when my marker may be far off";
    assert_eq!(
        click(&mut m, &s, extra),
        vec![Action::Set("forceShot".into(), json!(true))]
    );
    assert!(!labels(&frame(&mut m, &s, ROOM)).contains("Outdoors"));
    s["settings"]["forceShot"] = true.into();
    s["settings"]["forceInside"] = 5.into();
    s["settings"]["forceOutside"] = 12.into();
    s["status"]["autoShot"]["forced"] = json!({"n":3,"why":"floor","off":4.25});
    let shown = labels(&frame(&mut m, &s, ROOM));
    for text in [
        "from 5 m off",
        "from 12 m off",
        "3 extra this raid",
        "you changed floors",
    ] {
        assert!(shown.contains(text), "{text}");
    }
    click(&mut m, &s, "Outdoors");
    assert_eq!(
        click(&mut m, &s, "never"),
        vec![Action::Set("forceOutside".into(), json!(0))]
    );
}

#[test]
fn every_step_can_be_ticked_counted_and_reopened_from_the_lists() {
    let mut s = data();
    s["quests"]["mapTasks"][2]["objectives"][0]["count"] = json!(3);
    s["quests"]["tally"] = json!({"near-leg":1});
    s["quests"]["elsewhere"] =
        json!({"near":[{"id":"hand","text":"Hand it over","count":1,"maps":["Village"]}]});
    let mut m = panel(Panel::Quests);
    // Only the player crosses off a place, and one click brings it back.
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(!body.contains("✓ 5 m") && !body.contains('?') && !body.contains("probably"));
    assert_eq!(
        click(&mut m, &s, "Place 1 · Plant the marker"),
        command(
            "placeChecked",
            json!(["near-leg", {"place":"3:4","on":true}])
        )
    );
    s["quests"]["own"] = json!({"near-leg":["3:4"]});
    let body = labels(&frame(&mut m, &s, ROOM));
    for word in ["1 / 3", "✓ 5 m", "50 m", "Hand it over", "Village"] {
        assert!(body.contains(word), "{word} missing from {body}");
    }
    for (label, name, args) in [
        (
            "+1 · Plant the marker",
            "objectiveCount",
            json!(["near-leg", 2]),
        ),
        (
            "−1 · Plant the marker",
            "objectiveCount",
            json!(["near-leg", 0]),
        ),
        (
            "Place 1 · Plant the marker",
            "placeChecked",
            json!(["near-leg", {"place":"3:4","on":false}]),
        ),
        (
            "Place 2 · Plant the marker",
            "placeChecked",
            json!(["near-leg", {"place":"0:50","on":true}]),
        ),
        (
            "Done · Hand it over",
            "objectiveDone",
            json!(["hand", true]),
        ),
        (
            "Whole quest done · Start here",
            "questDone",
            json!(["near", true]),
        ),
    ] {
        assert_eq!(click(&mut m, &s, label), command(name, args));
    }

    s["planRoute"]["objs"]["o"]["count"] = json!(3);
    s["planRoute"]["objs"]["o"]["got"] = json!(2);
    s["planRoute"]["finished"] =
        json!([{"id":"past","text":"Drop the box","task":"Another","count":2}]);
    for label in ["Route", "Village"] {
        click(&mut m, &s, label);
    }
    click(&mut m, &s, "First quest");
    assert_eq!(
        click(&mut m, &s, "Mark the whole quest done"),
        command("questDone", json!(["q", true]))
    );
    click(&mut m, &s, "Stops");
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("Already done") && body.contains("2 / 3"));
    for (label, name, args) in [
        (
            "Done · Place the marker",
            "objectiveDone",
            json!(["o", true]),
        ),
        ("+1 · Place the marker", "objectiveCount", json!(["o", 3])),
        (
            "Done · Drop the box",
            "objectiveDone",
            json!(["past", false]),
        ),
        ("−1 · Drop the box", "objectiveCount", json!(["past", 1])),
        (
            "Done · Wear the helmet",
            "objectiveDone",
            json!(["g", true]),
        ),
    ] {
        assert_eq!(click(&mut m, &s, label), command(name, args));
    }
    for w in [160., 220., 300., 420.] {
        let size = Point::new(w, 4000.);
        check_frame(&frame(&mut m, &s, size), size);
        m.tab = Tab::Map;
        check_frame(&frame(&mut m, &s, size), size);
        m.tab = Tab::Plan;
    }
}

#[test]
fn the_route_can_work_for_one_trader() {
    let mut s = data();
    s["traders"] =
        json!([{"trader":"Prapor","tasks":2,"rep":0.07},{"trader":"Skier","tasks":1,"rep":0}]);
    let mut m = panel(Panel::Quests);
    click(&mut m, &s, "Route");
    click(&mut m, &s, "Trader for the route");
    assert_eq!(
        click(&mut m, &s, "Prapor · 2 quests · +0.07"),
        command("routeTrader", json!(["Prapor"]))
    );
    s["route"]["trader"] = json!("Prapor");
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("the most with Prapor"));
    s["planRoute"]["trader"] = json!("Prapor");
    s["planRoute"]["quests"][1]["mine"] = json!(false);
    click(&mut m, &s, "Village");
    click(&mut m, &s, "Explain the order");
    let body = labels(&frame(&mut m, &s, ROOM));
    assert!(body.contains("standing with Prapor") && body.contains("From other traders"));
    click(&mut m, &s, "Back to maps");
    s["plan"] = json!([]);
    s["traders"] = json!([]);
    assert!(labels(&frame(&mut m, &s, ROOM)).contains("No active quests from Prapor"));
    click(&mut m, &s, "Trader for the route");
    assert_eq!(
        click(&mut m, &s, "All traders"),
        command("routeTrader", json!([""]))
    );
}

#[test]
fn explanations_wait_behind_a_question_mark_but_warnings_do_not() {
    let s = data();
    let mut m = expanded_settings(&s);
    for (tab, group, hidden, visible) in [
        (
            "Preferences",
            "Friends",
            "Look before you shoot",
            "Relays see your internet address",
        ),
        ("Map", "Exits", "Hollow markers indicate", "PMC exits"),
        (
            "Advanced",
            "Automatic screenshots",
            "Extra pictures don't wait",
            "forbid macros",
        ),
        (
            "Advanced",
            "Facing & movement",
            "The dashed ring",
            "Running",
        ),
    ] {
        click(&mut m, &s, tab);
        let body = labels(&frame(&mut m, &s, ROOM));
        assert!(!body.contains(hidden) && body.contains(visible), "{group}");
        click(&mut m, &s, &format!("Explain {group}"));
        assert!(labels(&frame(&mut m, &s, ROOM)).contains(hidden), "{group}");
        click(&mut m, &s, group);
        let body = labels(&frame(&mut m, &s, ROOM));
        assert!(!body.contains(hidden) && !body.contains(visible), "{group}");
        click(&mut m, &s, group);
        click(&mut m, &s, &format!("Explain {group}"));
        assert!(
            !labels(&frame(&mut m, &s, ROOM)).contains(hidden),
            "{group}"
        );
    }
}

#[test]
fn every_level_of_tabs_shares_one_strip_and_leaves_a_handle() {
    let s = data();
    let strips = |f: &PanelFrame| {
        let dark = |p: &&Paint| {
            matches!(
                p,
                Paint::Rect {
                    fill: Some(0xff0d0f10),
                    ..
                }
            )
        };
        f.paint.iter().filter(dark).count()
    };
    for size in [Point::new(340., 372.), Point::new(350., 584.)] {
        for p in [Panel::Settings, Panel::Quests] {
            let mut m = panel(p);
            let f = frame(&mut m, &s, size);
            assert_eq!(strips(&f), 1);
            assert!(f.grip.is_some_and(|r| r.width() >= 24.));
        }
        let mut m = panel(Panel::Quests);
        m.tab = Tab::Plan;
        m.plan.key = Some("b".into());
        let f = frame(&mut m, &s, size);
        assert_eq!(strips(&f), 2);
        assert!(labels(&f).contains("Quests 1/2 To bring 0/2 Stops 2"));
    }
}

#[test]
fn a_planned_route_shows_its_list_in_the_upper_half() {
    let s = data();
    let size = Point::new(340., 372.);
    let mut m = panel(Panel::Quests);
    m.tab = Tab::Plan;
    m.plan.key = Some("b".into());
    let top = |m: &mut Panels, name: &str| {
        let f = frame(m, &s, size);
        let hit = f.hits.iter().find(|h| h.title == name);
        (hit.map_or(f64::INFINITY, |h| h.rect.y0), f.mini.is_some())
    };
    assert!(matches!(top(&mut m, "First quest"), (y, false) if y < 186.));
    m.plan.segment = Segment::Pack;
    assert!(matches!(top(&mut m, "Test item or similar"), (y, false) if y < 186.));
    m.plan.segment = Segment::Steps;
    assert!(top(&mut m, "Open Village map").1);
}
