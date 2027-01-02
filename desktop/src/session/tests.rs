use super::*;
use crate::{layout::MapView, tracking::PACK_BIT};
use std::fs;

fn exercise(name: &str, run: impl FnOnce(&mut Session)) {
    let root = std::env::temp_dir().join(format!("mm-session-{name}-{}", std::process::id()));
    let mut profile = Profile::load(root.clone()).unwrap();
    profile.settings["liveGeometry"] = false.into();
    profile.settings["exitRead"] = false.into();
    profile::write_json(
        &root.join("mapdata/meta.json"),
        &json!({"lang":"en","fetchedAt":1}),
    )
    .unwrap();
    let map = json!({"nameId":"bigmap","normalizedName":"customs","id":"m","name":"Customs",
        "scenePath":"maps/customs_preset.bundle","extracts":[{"id":"d","key":"Dock","faction":"pmc","name":"Dock","x":100,"y":1,"z":10}]});
    profile::write_json(&root.join("mapdata/dataset_regular.json"),
        &json!({"version":7,"maps":{"m":map},"tasks":[{"id":"t","name":"Test task","objectives":[]}]})).unwrap();
    let mut app = Session::new(profile, "en", &root.join("native.exe"), true);
    app.ui["ready"] = true.into();
    run(&mut app);
    drop(app);
    fs::remove_dir_all(root).unwrap();
}

fn history() -> Vec<Value> {
    vec![
        json!({"kind":"mode","mode":"Regular","t":5000}),
        json!({"kind":"scene","scene":"maps/customs_preset.bundle","t":7000}),
        json!({"kind":"location","nameId":"bigmap","profile":"990022bb00ff11223344aacc","t":9000}),
        json!({"kind":"start","t":10000}),
    ]
}
fn photo(t: i64, x: f64) -> Photo {
    Photo {
        t,
        file: format!("test-{t}.png"),
        x,
        y: 4.,
        z: -40.,
        q: [0., 0., 0., 1.],
    }
}

fn measure_facing(s: &mut Session) {
    s.photo(photo(1000, 0.), false, 1000);
    s.tracker.turn(900., 2000);
    let mut turned = photo(3000, 0.);
    turned.q = tracking::quat_of_yaw(90.);
    s.photo(turned, false, 3000);
}

#[test]
fn only_a_readable_change_of_the_controls_counts() {
    exercise("controls", |s| {
        let read = |aim: &str, other: &str| {
            Controls::from_json(&json!({"MouseSensitivity":0.7,"keyBindings":[
                {"keyName":"Aim","pressType":aim,"variants":[{"keyCode":["Mouse1"]}]},
                {"keyName":"Mumble","pressType":"Press","variants":[{"keyCode":[other]}]}
            ]}))
        };
        s.bind_controls(read("Press", "Y"), 1000);
        assert!(!s.controls_changed(&read("Press", "Y")));
        // A key the minimap does not use, and a file the game is writing.
        assert!(!s.controls_changed(&read("Press", "U")));
        assert!(!s.controls_changed(&Err("invalid")));
        assert!(s.controls_changed(&read("Continuous", "Y")));
        s.bind_controls(read("Continuous", "Y"), 2000);
        assert!(!s.controls_changed(&read("Continuous", "Y")));
        assert!(s.controls_changed(&read("Press", "Y")));
    });
}

#[test]
fn the_aim_is_shown_and_can_be_switched_by_the_player() {
    exercise("aim", |s| {
        let mut view = MapView::default();
        let bind = |s: &mut Session, kind: &str| {
            let controls = Controls::from_json(&json!({"MouseSensitivity":0.7,
                "MouseAimingSensitivity":0.5,"keyBindings":[
                {"keyName":"Aim","pressType":kind,"variants":[{"keyCode":["Mouse1"]}]},
                {"keyName":"ReloadWeapon","pressType":"Release","variants":[{"keyCode":["R"]}]}
            ]}))
            .unwrap();
            s.bind_controls(Ok(controls), 1000)
        };
        let groups = bind(s, "Press");
        assert_eq!((&groups[11], &groups[12]), (&vec![2], &vec![82]));
        s.show_aim(&mut view);
        for (mask, t, on) in [(1 << 11, 2000, true), (1 << 12, 3000, false)] {
            s.keys(mask, t);
            assert!(s.show_aim(&mut view));
            assert!(!s.show_aim(&mut view));
            assert_eq!(s.ui["aiming"], on);
            s.keys(0, t + 100);
        }
        s.flip_aim(&mut view, 4000);
        assert!(s.show_aim(&mut view));
        assert_eq!(s.ui["aiming"], true);
        // A button that is held shows the aim by itself.
        assert!(bind(s, "Continuous")[12].is_empty());
        s.flip_aim(&mut view, 5000);
        s.show_aim(&mut view);
        assert_eq!(s.ui["aiming"], false);
    });
}

#[test]
fn a_key_that_was_down_when_the_input_was_lost_does_not_keep_the_player_moving() {
    exercise("input-lost", |s| {
        let mut view = MapView::default();
        s.set_listening("listening");
        s.foreground(&mut view, true, 1000);
        s.keys(1, 2000);
        assert!(s.tracker.moving() && s.watched());
        s.input_lost(&mut view, 3000);
        assert!(!s.tracker.moving() && !s.watched());
        assert_eq!(s.ui["look"], false);
    });
}

#[test]
fn manual_capture_shows_live_options_and_rejects_an_unbound_preference() {
    exercise("screenshot-keys", |s| {
        s.isolated = false;
        let controls = Controls::from_json(&json!({"keyBindings":[
            {"keyName":"MakeScreenshot","variants":[{"keyCode":"PrintScreen"},{"keyCode":"F12"}]},
            {"keyName":"Console","variants":[{"keyCode":["F12"]}]}
        ]}))
        .unwrap();
        s.bind_controls(Ok(controls.clone()), 1000);
        assert_eq!(s.profile.settings["autoShot"], false);
        assert!(!s.set("autoShotKey", "F11".into()));
        assert!(s.set("autoShotKey", "F12".into()));
        s.bind_controls(Ok(controls), 1500);
        s.replay(history(), 14500);
        s.sync(false);
        let status = &s.ui["status"]["autoShot"];
        assert_eq!(status["state"], "off");
        assert_eq!(status["key"], "F12");
        assert_eq!(status["consoleConflict"], true);
        assert_eq!(s.shot_request(45000, 45000, false), None);
        s.bind_controls(Err("missing"), 50000);
        assert!(!s.set("autoShotKey", "PrintScreen".into()));
        assert_eq!(s.shots.info["bindingError"], "missing");
    });
}

#[test]
fn failed_profile_writes_retry_independently_until_success() {
    exercise("retry", |s| {
        let settings = s.profile.root.join("settings.json");
        let quests = s.profile.root.join("quests.json");
        // A directory at each destination makes atomic replacement fail on every OS.
        fs::create_dir(&settings).unwrap();
        fs::create_dir(&quests).unwrap();
        assert!(s.set("rotate", true.into()));
        assert_eq!(s.edit("quest-active", "t", &json!(true), 1000), true);
        assert!(matches!(s.effects.as_slice(), [
            Effect::Notice(first, _), Effect::Notice(second, _)
        ] if first.contains("settings") && second.contains("quest history")));
        s.effects.clear();
        s.flush();
        assert!(s.set("follow", false.into()));
        fs::remove_dir(&quests).unwrap();
        s.flush();
        assert_eq!(profile::read_json(&quests).unwrap(), s.profile.quests);
        // Remove each recovered file to catch any writes after a successful retry.
        fs::remove_file(&quests).unwrap();
        fs::remove_dir(&settings).unwrap();
        s.flush();
        assert_eq!(profile::read_json(&settings).unwrap(), s.profile.settings);
        fs::remove_file(&settings).unwrap();
        s.flush();
        assert!(!settings.exists() && !quests.exists());
        assert!(s.effects.is_empty());
        fs::create_dir(&settings).unwrap();
        s.save_settings();
        assert!(matches!(s.effects.as_slice(), [Effect::Notice(_, _)]));
    });
}

#[test]
fn a_failed_flush_retries_learned_facing_without_more_input() {
    exercise("learned-retry", |s| {
        let settings = s.profile.root.join("settings.json");
        fs::create_dir(&settings).unwrap();
        measure_facing(s);
        s.flush();
        assert_eq!(s.profile.settings["facing"]["k"], 0.1);
        fs::remove_dir(&settings).unwrap();
        s.flush();
        assert_eq!(profile::read_json(&settings).unwrap()["facing"]["k"], 0.1);
    });
}

#[test]
fn facing_notice_only_on_new_measurement() {
    exercise("facing-notice", |s| {
        s.sync(false);
        assert_eq!(s.ui["status"]["facing"]["calibrated"], false);
        measure_facing(s);
        s.sync(false);
        s.refresh_status();
        s.effects.retain(|e| matches!(e, Effect::Notice(..)));
        assert!(matches!(s.effects.as_slice(), [
            Effect::Notice(message, 4000)
        ] if message == "Facing measured: the arrow now turns with your mouse"));
        s.flush();
        let root = &s.profile.root;
        let mut loaded = Session::new(
            Profile::load(root.clone()).unwrap(),
            "en",
            &root.join("native.exe"),
            true,
        );
        loaded.sync(false);
        assert_eq!(loaded.ui["status"]["facing"]["calibrated"], true);
        assert!(loaded.effects.is_empty());
    });
}

#[test]
fn a_changed_turn_speed_moves_the_arrow_and_measuring_again_clears_the_normal_one() {
    exercise("turn-speed", |s| {
        let mut view = MapView::default();
        s.replay(history(), 14500);
        s.photo(photo(11000, 0.), false, 11000);
        s.tracker.turn(900., 12000);
        let mut turned = photo(13000, 0.);
        turned.q = tracking::quat_of_yaw(90.);
        s.photo(turned, false, 13000);
        s.sync(false);
        let arrow = |s: &Session| {
            let q = serde_json::from_value(s.ui["player"]["q"].clone()).unwrap();
            tracking::yaw_of(q).unwrap().round()
        };
        assert!(s.turn(&mut view, 500., 14000));
        assert_eq!(arrow(s), 140.);
        assert!(s.set("normalTurn", json!(80.)));
        s.refresh_facing(&mut view);
        assert_eq!(arrow(s), 130.);
        assert!(s.set("proneTurn", json!(60.)));
        s.edit("facing-reset", "", &Value::Null, 15000);
        let saved = Profile::load(s.profile.root.clone()).unwrap().settings;
        assert_eq!([&saved["normalTurn"], &saved["proneTurn"]], [0, 60]);
    });
}

#[test]
fn startup_report_preserves_raid_times_without_party_invites() {
    exercise("report", |s| {
        s.sync(false);
        assert!(s.startup_report()["raid"]["started"].is_null());
        s.replay(history(), 14500);
        s.sync(false);
        s.ui["status"]["party"] = json!({"on":true,"code":"invitation","name":"player"});
        let report = s.startup_report();
        assert_eq!(report["raid"]["started"], "1970-01-01T00:00:10.000Z");
        assert_eq!(report["status"]["party"], json!({"on":true}));
        assert_eq!(s.ui["status"]["party"]["code"], "invitation");
    });
}

#[test]
fn raid_start_enables_follow_through_the_next_sync_and_restart() {
    exercise("follow", |s| {
        s.set("follow", false.into());
        s.set("zoomOnStart", true.into());
        s.replay(history(), 14500);
        let mut view = MapView::default();
        view.resize(340., 372.);
        s.sync(false);
        s.sync_view(&mut view, 10100);
        assert_eq!(s.ui["settings"]["follow"], true);
        s.photo(photo(11500, 183.), true, 11500);
        s.sync(false);
        s.sync_view(&mut view, 11600);
        assert!(view.following());
        assert_eq!(view.camera().unwrap().center, view.player_map().unwrap());
        assert_eq!(
            Profile::load(s.profile.root.clone()).unwrap().settings["follow"],
            true
        );
    });
}

/// What the window does when a raid starts or ends.
fn raid_window(s: &mut Session, start: bool) {
    if s.profile.raid_lock(start) {
        assert!(s.set("locked", start.into()));
    }
}
/// Whether the window is locked, and whether it will be after a restart.
fn locks(s: &Session) -> [bool; 2] {
    let saved = Profile::load(s.profile.root.clone()).unwrap().settings;
    [&s.profile.settings, &saved].map(|settings| settings["locked"] == true)
}

#[test]
fn the_lock_of_a_raid_is_never_saved_as_the_choice_of_the_player() {
    exercise("raid-lock", |s| {
        raid_window(s, true);
        assert_eq!(locks(s), [true, false]);
        s.set("rotate", true.into());
        s.remember_zoom(2.);
        s.save_settings();
        assert_eq!(locks(s), [true, false]);
        // The minimap closes during the raid and starts again.
        s.profile = Profile::load(s.profile.root.clone()).unwrap();
        assert_eq!(s.profile.settings["rotate"], true);
        raid_window(s, true);
        assert_eq!(locks(s), [true, false]);
        raid_window(s, false);
        assert_eq!(locks(s), [false, false]);
        // A lock from before the raid is not the raid's to undo.
        s.set("locked", true.into());
        for start in [true, false] {
            raid_window(s, start);
            s.save_settings();
            assert_eq!(locks(s), [true, true]);
        }
    });
}

#[test]
fn the_player_can_change_the_lock_during_a_raid() {
    exercise("own-lock", |s| {
        // Unlocked for good, or only until the player goes on playing.
        for after in [false, true] {
            raid_window(s, true);
            s.set("locked", false.into());
            assert_eq!(locks(s), [false, false]);
            if after {
                s.set("locked", true.into());
                assert_eq!(locks(s), [true, false]);
            }
            raid_window(s, false);
            assert_eq!(locks(s), [false, false]);
        }
        // Without the automatic lock every lock is the player's own.
        raid_window(s, true);
        s.set("locked", false.into());
        s.set("raidShow", false.into());
        s.set("locked", true.into());
        assert_eq!(locks(s), [true, true]);
        raid_window(s, true);
        s.set("locked", false.into());
        raid_window(s, false);
        assert_eq!(locks(s), [false, false]);
    });
}

#[test]
fn switching_maps_before_the_zoom_save_does_not_redirect_the_update() {
    exercise("zoom", |s| {
        assert!(s.select(Some("customs")));
        s.remember_zoom(1.23456);
        assert!(s.select(Some("factory")));
        s.save_settings();
        let zoom = Profile::load(s.profile.root.clone()).unwrap().settings["zoom"].clone();
        assert_eq!(zoom["customs"], 1.235);
        assert!(zoom["factory"].is_null());
        s.remember_zoom(2.5424);
        s.select(Some("customs"));
        let zoom = Profile::load(s.profile.root.clone()).unwrap().settings["zoom"].clone();
        assert_eq!(zoom["customs"], 1.235);
        assert_eq!(zoom["factory"], 2.542);
    });
}

#[test]
fn a_rescan_applies_only_the_final_sensitivity_once() {
    exercise("sensitivity", |s| {
        s.profile.settings["facing"] = json!({"k":0.1,"sens":null});
        s.tracker = Tracker::new(
            &s.profile.settings,
            &s.profile.root,
            &s.profile.root.join("native.exe"),
        );
        let events = vec![
            json!({"kind":"sens","value":0.5}),
            json!({"kind":"sens","value":1.0}),
        ];
        for _ in 0..2 {
            s.replay(events.clone(), 14500);
            s.flush();
            assert_eq!(s.profile.settings["facing"]["k"], 0.1);
            assert_eq!(s.profile.settings["facing"]["sens"], 1.);
        }
    });
}

#[test]
fn metadata_updates_preserve_the_scene_and_cached_data_across_language_changes() {
    exercise("catalog", |s| {
        s.replay(history(), 14500);
        assert!(s.sync(true));
        let mut data = s.data.clone();
        data.meta["fetchedAt"] = 20000.into();
        assert!(!s.replace_data(data));
        assert!(!s.sync(true));
        assert_eq!(s.ui["status"]["data"]["fetchedAt"], 20000);
        s.set("language", "es".into());
        let root = &s.profile.root;
        let mut retry = Session::new(
            Profile::load(root.clone()).unwrap(),
            "en",
            &root.join("native.exe"),
            true,
        );
        retry.sync(false);
        assert_eq!(retry.ui["status"]["lang"], "en");
        assert_eq!(retry.ui["status"]["requestedLang"], "es");
        assert!(retry.data.has_data() && retry.needs_refresh(20000));
    });
}

#[test]
fn a_refresh_that_panicked_keeps_the_catalogue() {
    exercise("unrefreshed", |s| {
        s.ui["status"]["data"]["loading"] = true.into();
        let data = s.unrefreshed();
        assert!(data.meta["error"].is_string());
        assert!(!s.replace_data(data));
        assert!(s.data.has_data() && s.needs_refresh(20000));
        // The answer is for the new language, but the names are still the old ones.
        s.set("language", "es".into());
        let data = s.unrefreshed();
        assert_eq!(
            (data.lang.as_str(), &data.meta["lang"]),
            ("es", &json!("en"))
        );
        // It died after the catalogue was in.
        s.data.meta["error"] = Value::Null;
        s.ui["status"]["data"]["loading"] = false.into();
        assert!(s.unrefreshed().meta["error"].is_null());
    });
}

#[test]
fn early_photo_and_exit_fallback_survive_a_cold_start_and_missing_listener() {
    exercise("cold", |s| {
        let regular = s.data.clone();
        s.data = DataStore::load(s.profile.root.join("empty"), "en");
        s.replay(history(), 14500);
        assert!(s.raid.started() && !s.in_raid());
        s.photo(photo(6990, 99.), true, 70000);
        assert!(s.ui["player"].is_null());
        s.first_photo(&photo(12000, 17.));
        s.photo(photo(70000, 180.), true, 70000);
        s.replace_data(regular);
        assert_eq!(s.raid.data["from"]["x"], 17.);
        assert_eq!(s.raid.data["firstPos"]["t"], 12000);
        s.profile.settings["exitRead"] = true.into();
        s.controls.exits = Some(tracking::Binding {
            name: "O".into(),
            keys: vec![79],
            double: true,
            release: false,
            timeout: 0.3,
        });
        s.set_listening("failed");
        s.photo(photo(72000, 181.), false, 72000);
        assert!(s.effects.iter().any(|e| matches!(
            e,
            Effect::InspectPhoto {
                read_panel: true,
                own: false,
                ..
            }
        )));
        s.refresh_status();
        assert!(s.ui["status"]["exitRead"]["key"].is_null());
    });
}

#[test]
fn startup_and_live_events_rebuild_the_same_raid() {
    exercise("replay", |s| {
        s.replay(history(), 14500);
        s.first_photo(&photo(11000, 180.));
        s.photo(photo(14000, 182.), true, 14500);
        assert!(s.sync(true));
        assert_eq!(s.ui["bundle"]["key"], "customs");
        assert_eq!(s.ui["map"]["detectedKey"], "customs");
        assert_eq!(s.ui["raid"]["side"], "pmc");
        assert_eq!(s.ui["raid"]["startT"], 10000);
        assert_eq!(s.raid.data["firstPos"]["x"], 180.);
        assert_eq!(s.ui["player"]["x"], 182.);
        assert!(s.in_raid());
        let mut view = MapView::default();
        view.resize(340., 372.);
        view.sync(&s.ui, 14500);
        let frame = view.frame(14500, false, None, |v, f| v.len() as f64 * f.size / 2.);
        assert!(frame.hud.in_raid);
        assert!(frame.camera.is_some());
        let position = s.self_position(15000);
        assert_eq!(position["map"], "customs");
        assert_eq!(position["r"], 5.);
        s.flush();
        assert_eq!(
            profile::read_json(&s.profile.root.join("raid-now.json")).unwrap()["startT"],
            10000
        );
        s.event(json!({"kind":"end","t":16000}), 16000);
        assert!(!s.in_raid());
        assert_eq!(s.self_position(16001), json!({"inRaid":false}));
        for ev in history() {
            s.event(ev, 20000);
        }
        s.sync(false);
        assert_eq!(s.ui["raid"]["side"], "pmc");
        assert!(s.ui["player"].is_null());
        assert!(s.in_raid());
        assert_eq!(
            s.self_position(20000),
            json!({"inRaid":true,"map":"customs"})
        );
    });
}

const MINUTE: i64 = 60_000;

/// The raid of `history`, with 30 minutes on its clock.
fn raid_with_clock() -> Vec<Value> {
    let mut events = history();
    events.push(json!({"kind":"clock","t":11000,"endT":10000 + 30 * MINUTE}));
    events
}
fn raid_ends(s: &mut Session) -> usize {
    let effects = std::mem::take(&mut s.effects);
    let ends = effects
        .iter()
        .filter(|e| matches!(e, Effect::RaidWindow(false)));
    ends.count()
}
fn records(s: &Session) -> Vec<Value> {
    let lines = fs::read_to_string(s.profile.root.join("raids.jsonl")).unwrap_or_default();
    lines
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn a_raid_whose_end_was_never_logged_is_over_once_its_clock_has_run_out() {
    exercise("overdue", |s| {
        s.isolated = false;
        s.replay(vec![], 1000);
        for ev in raid_with_clock() {
            s.event(ev, 11000);
        }
        s.event(json!({"kind":"pos","t":15000,"x":55,"y":4,"z":20}), 15000);
        s.raid.pack = json!({"key":"customs","x":1});
        // The game may still be showing the end screen.
        let out = 10000 + 30 * MINUTE;
        assert!(!s.end_overdue(out + MINUTE));
        assert!(s.in_raid());
        assert_eq!(raid_ends(s), 0);
        s.flush();
        let late = out + 20 * MINUTE;
        assert!(s.end_overdue(late));
        assert!(!s.in_raid() && !s.raid.started());
        assert!(s.raid.pack.is_null());
        assert_eq!(s.self_position(late), json!({"inRaid":false}));
        assert!(!s.end_overdue(late + 2000));
        // The line of the next launch comes too late to count.
        s.event(json!({"kind":"end","t":late + MINUTE}), late + MINUTE);
        assert_eq!(raid_ends(s), 1);
        assert_eq!(records(s).len(), 1);
        assert_eq!(records(s)[0]["t"], 10000);

        // The logs are the same after a restart, and still without an end.
        let root = s.profile.root.clone();
        let mut next = Session::new(Profile::load(root.clone()).unwrap(), "en", &root, false);
        next.replay(raid_with_clock(), late);
        assert!(next.detected.is_object() && !next.in_raid());
        assert_eq!(next.raid.data["endT"], s.raid.data["endT"]);
        assert!(!next.end_overdue(late));
        assert_eq!(raid_ends(&mut next), 0);
        assert_eq!(records(&next).len(), 1);
    });
}

#[test]
fn a_running_raid_goes_on_after_a_restart_a_transit_and_a_new_raid_clock() {
    exercise("running", |s| {
        let out = 10000 + 30 * MINUTE;
        s.replay(raid_with_clock(), out - MINUTE);
        assert!(s.in_raid());
        // The server gives the raid more time.
        s.event(
            json!({"kind":"clock","t":out,"endT":out + 10 * MINUTE}),
            out,
        );
        assert!(!s.end_overdue(out + 9 * MINUTE));
        // The next map of a transit has its own start and its own clock.
        let t = out + 9 * MINUTE;
        s.event(json!({"kind":"transit","count":1,"t":t}), t);
        for mut ev in history() {
            ev["t"] = (t + ev["t"].as_i64().unwrap()).into();
            s.event(ev, t + 10000);
        }
        assert!(!s.end_overdue(t + 50 * MINUTE));
        assert!(s.in_raid());
    });
}

#[test]
fn coming_back_after_a_crash_begins_a_new_raid() {
    exercise("crash", |s| {
        s.isolated = false;
        s.replay(raid_with_clock(), 14500);
        let t = 10 * MINUTE;
        s.event(json!({"kind":"end","t":t}), t);
        assert!(!s.in_raid());
        assert_eq!(raid_ends(s), 1);
        for mut ev in history() {
            ev["t"] = (t + ev["t"].as_i64().unwrap()).into();
            s.event(ev, t + 10000);
        }
        assert!(s.in_raid());
        assert_eq!(s.raid.data["startT"], t + 10000);
        assert_eq!(records(s).len(), 1);
    });
}

#[test]
fn a_raid_that_ends_while_the_logs_are_read_again_lets_the_window_go() {
    exercise("reread", |s| {
        s.replay(history(), 14500);
        assert_eq!(raid_ends(s), 0);
        let mut events = history();
        events.push(json!({"kind":"end","t":15000}));
        for count in [1, 0] {
            s.replay(events.clone(), 16000);
            assert_eq!(raid_ends(s), count);
        }
    });
}

#[test]
fn unrelated_scene_does_not_inherit_player_or_wall_identity() {
    exercise("variant", |s| {
        s.replay(history(), 14500);
        s.photo(photo(11000, 1.), false, 11000);
        assert!(s.ui["player"].is_object());
        s.event(
            json!({"kind":"scene","t":22000,"scene":"maps/unrecognized.bundle"}),
            22000,
        );
        assert!(!s.in_raid());
        assert!(s.ui["player"].is_null());
        s.event(
            json!({"kind":"location","t":21000,"nameId":"bigmap"}),
            22000,
        );
        assert!(s.detected.is_null());
        s.event(
            json!({"kind":"location","t":23000,"nameId":"bigmap"}),
            23000,
        );
        assert_eq!(s.detected["key"], "customs");
        assert!(s.detected["preset"].is_null());
        s.photo(photo(9000, 1.), false, 23000);
        assert!(s.ui["player"].is_null());
    });
}

#[test]
fn delayed_photo_refines_spawn_without_overwriting_newer_fix() {
    exercise("position", |s| {
        s.replay(history(), 14500);
        s.event(json!({"kind":"pos","t":15000,"x":55,"y":4,"z":20}), 15000);
        s.photo(photo(12000, 60.), false, 16000);
        assert_eq!(s.raid.data["firstPos"]["t"], 12000);
        assert_eq!(s.ui["player"]["x"], 55.);
        s.keys(PACK_BIT, 16000);
        s.keys(0, 16030);
        s.keys(PACK_BIT, 16100);
        assert_eq!(s.raid.pack["x"], 55.);
        s.photo(photo(18100, 58.), false, 18100);
        assert_eq!(s.raid.pack["pending"], false);
        s.raid.data["hidden"] = json!(["d"]);
        s.replay(history(), 14500);
        assert_eq!(s.raid.data["hidden"], json!(["d"]));
        assert_eq!(s.raid.pack["key"], "customs");
        s.set("autoShot", true.into());
        assert_eq!(s.shot_request(45000, 45000, false), None);
    });
}

#[test]
fn the_accuracy_log_says_why_a_picture_was_forced() {
    let tag = |record: Option<Value>, why| {
        let mut record = record;
        events::tag_record(&mut record, why, true, Some(3.21), 5000);
        record
    };
    assert_eq!(tag(None, None), None);
    assert_eq!(
        tag(None, Some("floor")).unwrap(),
        json!({"t":5000,"source":"own screenshot","indoor":true,"forced":"floor","off":3.2})
    );
    let kept = tag(Some(json!({"t":1,"off":9.9})), Some("ring")).unwrap();
    assert_eq!(kept, json!({"t":1,"off":9.9,"indoor":true,"forced":"ring"}));
}

#[test]
fn beacon_entry_is_diagnostic_only_during_the_current_raid() {
    exercise("marker-zone", |app| {
        let path = app.profile.root.join("marker-zones.jsonl");
        let ev = json!({"kind":"markerZone","zone":"place_peacemaker_002_N3","t":11_000});
        app.replay(history(), 14500);
        let before = app.profile.quests.clone();
        app.event(ev.clone(), 11_000);
        assert!(!path.exists());
        app.trace_markers = true;
        let mut stale = ev.clone();
        stale["t"] = 9999.into();
        app.event(stale, 11_000);
        assert!(!path.exists());
        app.event(ev.clone(), 11_000);
        assert_eq!(app.profile.quests, before);
        assert_eq!(app.history, history());
        app.event(json!({"kind":"end","t":12_000}), 12_000);
        app.event(ev, 13_000);
        assert_eq!(
            profile::read_json(&path).unwrap(),
            json!({
                "kind":"markerZone","zone":"place_peacemaker_002_N3","t":11_000,"map":"m","matches":[]
            })
        );
    });
}

/// A quest with a place to visit and an item to find.
fn with_quest(s: &mut Session) {
    let dir = s.profile.root.join("mapdata");
    let mut data = profile::read_json(&dir.join("dataset_regular.json")).unwrap();
    data["tasks"][0]["objectives"] = json!([
        {"id":"v","type":"visit","text":"Visit","zones":[{"map":"m","x":20,"z":-40}]},
        {"id":"i","type":"findQuestItem","text":"Item","locs":[{"map":"m","pts":[[90,4,-40]]}]}
    ]);
    profile::write_json(&dir.join("dataset_regular.json"), &data).unwrap();
    s.data = DataStore::load(dir, "en");
}

#[test]
fn only_a_pmc_raid_ticks_quests() {
    exercise("scav-quests", |s| {
        with_quest(s);
        for (raid, last, side, ticked) in [(1, 'd', "scav", false), (2, 'c', "pmc", true)] {
            let t = raid * 100_000;
            let base = "990022bb00ff11223344aac";
            for ev in [
                json!({"kind":"selected","profile":format!("{base}c"),"t":t}),
                json!({"kind":"quest","type":"started","id":"t","t":t}),
                json!({"kind":"scene","scene":"maps/customs_preset.bundle","t":t}),
                json!({"kind":"location","nameId":"bigmap","profile":format!("{base}{last}"),"t":t}),
                json!({"kind":"start","t":t}),
            ] {
                s.event(ev, t);
            }
            assert_eq!(s.raid.side(), side);
            s.photo(photo(t + 20_000, 20.), false, t + 20_000);
            assert_eq!(s.profile.quests["auto"]["Regular"]["v"].is_object(), ticked);
            s.event(json!({"kind":"end","t":t + 30_000}), t + 30_000);
        }
    });
}

#[test]
fn guessed_places_last_for_one_raid_also_across_a_restart() {
    exercise("guesses", |s| {
        with_quest(s);
        let guess = |t: i64| json!({"Regular":{"i":{"keys":["90:-40"],"t":t}}});
        let saved = |s: &Session| {
            profile::read_json(&s.profile.root.join("quests.json")).unwrap()["checked"].clone()
        };
        // The raid starts while the minimap runs.
        let (start, before) = (history().pop().unwrap(), &history()[..3]);
        s.replay(before.to_vec(), 9500);
        s.profile.quests["checked"] = guess(4000);
        s.event(start, 10_000);
        assert_eq!(saved(s), json!({"Regular":{}}));
        // The minimap starts during the raid, which may be a later one.
        for (t, kept) in [(4000, json!({"Regular":{}})), (11_000, guess(11_000))] {
            s.profile.quests["checked"] = guess(t);
            s.save_quests();
            s.replay(history(), 14_500);
            assert_eq!(saved(s), kept);
        }
    });
}

#[test]
fn the_route_leads_around_walls_and_follows_the_player_and_the_exits() {
    exercise("way", |s| {
        // Two rooms of 200 by 50 m with a door at the far right.
        let open = ".".repeat(100);
        let wall = "#".repeat(97) + "...";
        let mut rows = vec![open.as_str(); 51];
        rows[25] = &wall;
        let at = |id: &str, x: f64, z: f64| json!({"id":id,"type":"visit","zones":[{"map":"m","x":x,"y":0,"z":z}]});
        let task = json!({"id":"t","name":"Walk","trader":"T","xp":1,"rep":[{"trader":"T","standing":1}],
            "objectives":[at("far", 21., 71.), at("same", 101., 11.)]});
        let exit = |id: &str, x: f64, z: f64| json!({"id":id,"key":id,"name":id,"faction":"pmc","x":x,"y":0,"z":z});
        let map = json!({"nameId":"bigmap","normalizedName":"customs","id":"m","name":"Customs",
            "scenePath":"maps/customs_preset.bundle","hazards":[],"locks":[],
            "extracts":[exit("Back", 3., 99.), exit("Front", 151., 3.)]});
        let root = s.profile.root.clone();
        profile::write_json(
            &root.join("mapdata/dataset_regular.json"),
            &json!({"version":9,"maps":{"m":map},"tasks":[task]}),
        )
        .unwrap();
        assert!(s.replace_data(DataStore::load(root.join("mapdata"), "en")));
        s.replay(history(), 10000);
        s.edit("quest-active", "t", &json!(true), 10001);
        let mut view = MapView::default();
        let mut stand = |s: &mut Session, x: f64, z: f64| {
            s.ui["player"] = json!({"x":x,"y":1,"z":z,"t":12000,"q":[0,0,0,1],"r":0});
            s.position(&mut view, x, z, 0.);
        };
        s.raid.data["from"] = json!({"x":3,"z":11,"secs":2});
        stand(s, 3., 11.);
        s.sync(false);
        let stops = |s: &Session| -> Vec<String> {
            let stops = s.ui["route"]["stops"].as_array().unwrap().iter();
            stops.map(|s| text(&s["objs"][0]["id"]).into()).collect()
        };
        assert_eq!(stops(s), ["far", "same"], "straight lines");
        assert!(s.errand().is_none(), "no walls yet");

        let def = s.data.def("customs").unwrap().clone();
        content::save_drawn(&root.join("mapdata"), &def, &rows, 2.);
        let paths = content::Paths::default();
        let errand = s.errand().unwrap();
        assert!(s.errand().is_none(), "one search at a time");
        assert!(s.answer(errand.run(&paths)));
        s.sync(false);
        assert_eq!(s.ui["route"]["walk"], true);
        assert_eq!(stops(s), ["same", "far"]);
        assert_eq!(s.ui["route"]["exit"]["id"], "Back");
        assert!(num(&s.ui["route"]["total"]) > 300.);

        // From the player to the first stop, and no further search on the way.
        let errand = s.errand().unwrap();
        assert!(!s.answer(errand.run(&paths)));
        assert_eq!(s.ui["leg"]["n"], 1);
        stand(s, 50., 12.);
        assert!(s.errand().is_none());
        stand(s, 50., 40.);
        let errand = s.errand().unwrap();
        s.answer(errand.run(&paths));
        assert_eq!(s.ui["leg"]["from"], json!([50, 40]));
        assert!(s.errand().is_none());

        // The next stop is behind the wall. The way leads through the door.
        s.edit("objective-done", "same", &json!(true), 13000);
        stand(s, 101., 11.);
        s.sync(false);
        let errand = s.errand().unwrap();
        s.answer(errand.run(&paths));
        assert_eq!(s.ui["leg"]["n"], 2);
        let way = s.ui["leg"]["way"].as_array().unwrap();
        assert!(way.iter().any(|p| num(&p[0]) > 193.), "{way:?}");

        // Another choice of exits plans the rest again from here.
        s.raid.data["hidden"] = json!(["Back"]);
        s.sync(false);
        assert!(s.ui["route"]["walk"].is_null());
        let stale = s.errand().unwrap();
        // They change once more during the search, so its result does not count.
        s.raid.data["hidden"] = json!([]);
        s.answer(stale.run(&paths));
        s.sync(false);
        assert!(s.ui["route"]["walk"].is_null());
        let errand = s.errand().unwrap();
        assert!(s.answer(errand.run(&paths)));
        s.sync(false);
        assert_eq!(stops(s), ["far"]);
        assert_eq!(s.ui["route"]["from"]["here"], true);
        assert_eq!(s.ui["route"]["exit"]["id"], "Back");

        // A damaged file leaves the straight lines, without trying forever.
        paths.clear();
        fs::write(root.join("mapdata/plans/customs.ways"), "broken").unwrap();
        s.raid.data["route"] = Value::Null;
        s.sync(false);
        let errand = s.errand().unwrap();
        assert!(!s.answer(errand.run(&paths)));
        s.sync(false);
        assert!(s.errand().is_none());
        s.profile.settings["show"]["route"] = false.into();
        s.raid.data["route"] = Value::Null;
        s.sync(false);
        assert!(s.errand().is_none());
    });
}
