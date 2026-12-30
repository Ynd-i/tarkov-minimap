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

#[test]
fn startup_and_live_events_rebuild_the_same_raid() {
    exercise("replay", |s| {
        s.replay(history());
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
        assert_eq!(s.self_position(16001)["inRaid"], false);
        for ev in history() {
            s.event(ev, 20000);
        }
        s.sync(false);
        assert_eq!(s.ui["raid"]["side"], "pmc");
        assert!(s.ui["player"].is_null());
        assert!(s.in_raid());
    });
}

#[test]
fn unrelated_scene_does_not_inherit_player_or_wall_identity() {
    exercise("variant", |s| {
        s.replay(history());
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
        s.replay(history());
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
        s.replay(history());
        assert_eq!(s.raid.data["hidden"], json!(["d"]));
        assert_eq!(s.raid.pack["key"], "customs");
        s.set("autoShot", true.into());
        assert_eq!(s.shot_request(45000), None);
    });
}
