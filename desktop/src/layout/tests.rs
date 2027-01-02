use super::controls::Part;
use super::paint::{BAD, ME, PMC, QUEST, SCAV, TEXT};
use super::*;
use serde_json::json;
use std::f64::consts::{FRAC_PI_2, PI};

const NOW: i64 = 1_000_000;
/// A building of 40 by 20 m around the player, on a map with one unit per metre.
const HOUSE: Rect = Rect::new(-20., -10., 20., 10.);

fn measure(label: &str, font: Font) -> f64 {
    label.encode_utf16().count() as f64 * font.size / 2.
}

fn frame(view: &mut MapView, now: i64) -> Frame {
    view.frame(now, false, None, measure)
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} differs from {b}");
}

fn state() -> Value {
    json!({
        "map":{"key":"customs","detectedKey":"customs","auto":true},
        "settings":{"follow":true,"raidView":"auto","show":{"route":true},
            "hotkeys":{"lock":"Ctrl+Alt+L","side":"Ctrl+Alt+E"},"spawnSeconds":180},
        "bundle":{"key":"customs","name":"Customs","def":{
            "bounds":[[-500,-500],[500,500]],"hasSvg":true,"svgLayer":"ground","tilePath":"base",
            "layers":[
              {"name":"Second","svgLayer":"up","tilePath":"upper",
               "extents":[{"height":[3,6],"bounds":[[[20,20],[-20,-20],"building"]]}]},
              {"name":"Tunnel","tilePath":"below","extents":[{"height":[-6,0]}]}
            ]
        }},
        "player":{"x":0,"y":1,"z":0,"t":NOW,"q":[0,0,0,1]},
        "raid":{"key":"customs","side":"pmc","startT":NOW-1000,"zones":2,"numbers":{},"clockEnd":NOW+900000},
        "status":{"ready":true,"mode":"Regular","paths":{"logsOk":true,"screensOk":true},
            "hotkeys":{"lock":"ok","side":"ok"},"party":{"on":true}}
    })
}

fn view(s: &Value, w: f64, h: f64) -> MapView {
    let mut v = MapView::default();
    v.resize(w, h);
    v.sync(s, NOW);
    v
}

fn marker<'a>(f: &'a Frame, id: &str) -> &'a Marker {
    f.markers
        .iter()
        .find(|m| m.id == id)
        .unwrap_or_else(|| panic!("missing marker {id}"))
}

fn text_shown(f: &Frame, wanted: &str) -> bool {
    f.paint
        .iter()
        .chain(&f.tooltip)
        .any(|p| matches!(p,Paint::Text {text,..} if text==wanted))
}

fn peer(id: &str, name: &str, x: f64, z: f64) -> Value {
    json!({"id":id,"name":name,"x":x,"y":1,"z":z,"map":"customs","inRaid":true,"seen":NOW,
        "at":NOW,"yaw":0,"r":4,"vx":0,"vz":0})
}

fn exit(id: &str, name: &str, x: f64, z: f64) -> Value {
    json!({"id":id,"name":name,"x":x,"y":1,"z":z,"faction":"pmc"})
}

fn quest_state() -> Value {
    let mut s = state();
    s["quests"] = json!({
        "active":["t","v"],"done":[],
        "mapTasks":[{"id":"t","name":"Cache","trader":"R","repOwn":0.1,"objectives":[
            {"id":"a","text":"Visit the cache","points":[{"x":25,"z":0,"y":1,
             "outline":[[20,-4],[20,4],[32,4],[32,-4]]}]},
            {"id":"b","text":"Find the note","anyOf":true,"points":[{"x":60,"z":0},{"x":-65,"z":0}]}]},
            {"id":"v","name":"Pipes","trader":"T","objectives":[
                {"id":"c","text":"Optional","optional":true,"points":[{"x":-12.5,"z":-12.5,"y":9}]}]},
            {"id":"inactive","name":"Ignore","objectives":[{"id":"d","points":[{"x":0,"z":20}]}]}]
    });
    s
}

#[test]
fn fallback_projections_round_trip_and_match_unity_heading() {
    let defs: Value =
        serde_json::from_str(include_str!("../../../data/maps.fallback.json")).unwrap();
    let mut tested = 0;
    for group in array(&defs) {
        let Some(def) = array(&group["maps"])
            .iter()
            .find(|d| d["projection"] == "interactive")
        else {
            continue;
        };
        let rotation = number(&def["coordinateRotation"]);
        let proj = Projection::new(def);
        let point = proj.project(123.4, -56.7);
        let back = proj.unproject(point);
        close(back.x, 123.4);
        close(back.y, -56.7);
        let reference = Point::new(10., 20.);
        for yaw in [0_f64, 37., 90., 200., 315.] {
            let a = yaw.to_radians() / 2.;
            let heading = proj.heading(reference, [0., a.sin(), 0., a.cos()]).unwrap();
            let expected = (yaw - rotation).to_radians() - FRAC_PI_2;
            close(heading.sin(), expected.sin());
            close(heading.cos(), expected.cos());
        }
        let map = Map::read(&json!({"def":def})).unwrap();
        if group["normalizedName"] == "customs" {
            let a = proj.project(100., 50.);
            let b = proj.project(200., 50.);
            let c = proj.project(100., 150.);
            assert!(b.x < a.x && c.y > a.y);
            close(a.y, b.y);
            close(a.x, c.x);
            close(
                map.map_rect.width(),
                (number(&def["bounds"][0][0]) - number(&def["bounds"][1][0])).abs()
                    * proj.units_per_meter(),
            );
            for (x, y, z, expected) in [
                (200, 1, 160, "Ground"),
                (200, 4, 160, "2nd Floor"),
                (200, 7, 160, "3rd Floor"),
                (-300, 4, 0, "Ground"),
            ] {
                let p = Place::read(&json!({"x":x,"y":y,"z":z})).unwrap();
                let idx = map.floor_for(p);
                if expected == "Ground" {
                    assert_eq!(idx, -1)
                } else {
                    assert_eq!(map.floor_name(idx), expected)
                }
                assert!(map.visible(idx, p));
                if x < 0 {
                    assert!(!map.visible(0, p));
                }
            }
        }
        tested += 1;
    }
    assert!(tested >= 13);
}

#[test]
fn pitch_and_vertical_look_do_not_create_false_headings() {
    let proj = Projection::new(&Value::Null);
    let pos = Point::new(0.1, 0.1);
    let (a, b) = (PI / 8., 0.2_f64);
    let q = [
        a.cos() * b.sin(),
        a.sin() * b.cos(),
        -a.sin() * b.sin(),
        a.cos() * b.cos(),
    ];
    close(proj.heading(pos, q).unwrap(), -PI / 4.);
    assert_eq!(
        proj.heading(pos, [(PI / 4.).sin(), 0., 0., (PI / 4.).cos()]),
        None
    );
    let mut s = state();
    s["settings"]["marker"] = json!("arrow");
    s["player"]["q"] = Value::Null;
    let mut v = view(&s, 340., 372.);
    let f = frame(&mut v, NOW);
    assert!(f
        .paint
        .iter()
        .any(|p| matches!(p, Paint::Circle { fill: Some(ME), .. })));
    assert!(!f.paint.iter().any(|p| matches!(p, Paint::Cone { .. })));
    v.live_facing(&json!([0, 0, 0, 1]));
    let f = frame(&mut v, NOW);
    assert!(f
        .paint
        .iter()
        .any(|p| matches!(p,Paint::Path {closed:true,points,..} if points.len()==4)));
}

#[test]
fn automatic_floor_is_bounded_and_manual_choice_survives_fixes() {
    let mut s = state();
    s["player"]["y"] = json!(3);
    s["bundle"]["def"]["labels"] = json!([
        {"text":"Everywhere","x":90,"z":0},
        {"text":"Upper","x":5,"z":5,"bottom":3,"top":6},
        {"text":"Ground","x":5,"z":5,"bottom":1,"top":2},
        {"text":"Tall","x":5,"z":5,"bottom":2,"top":4}
    ]);
    let mut v = view(&s, 400., 300.);
    let f = frame(&mut v, NOW);
    assert_eq!(f.camera.unwrap().floor, 0);
    assert!(!marker(&f, "pl:0").off_floor);
    assert!(!marker(&f, "pl:1").off_floor);
    assert!(marker(&f, "pl:2").off_floor);
    assert!(!marker(&f, "pl:3").off_floor);
    v.set_floor(-1, false);
    s["player"]["t"] = json!(NOW + 1);
    v.sync(&s, NOW + 1);
    let f = frame(&mut v, NOW + 1);
    assert_eq!(f.camera.unwrap().floor, -1);
    assert!(marker(&f, "pl:1").off_floor);
    assert!(!marker(&f, "pl:3").off_floor);
    v.set_floor(-1, true);
    assert_eq!(v.camera().unwrap().floor, 0);
    s["player"]["y"] = json!(6);
    v.sync(&s, NOW + 2);
    assert_eq!(v.camera().unwrap().floor, -1);
}

/// A house by the player with its own floors: one below ground, two above.
fn house() -> Value {
    let mut s = state();
    s["bundle"]["def"]["heightRange"] = json!([0, 10]);
    s["bundle"]["def"]["layers"] = json!([
        {"name":"Second","extents":[{"height":[10,15]},
            {"height":[2,20],"bounds":[[[100,-40],[-100,40],"block"]]}]},
        {"name":"Third","extents":[{"height":[15,1000]}]},
        {"name":"Cellar","extents":[{"height":[-1000,0]}]}
    ]);
    s["bundle"]["def"]["buildings"] = json!([
        {"area":[[-20,-20],[20,-20],[20,20],[-20,20]],"floors":[[2,-3],[-1,0.7],[0,3.9],[1,7.08]]}
    ]);
    s
}

#[test]
fn streets_buildings_use_their_own_storey_heights() {
    let cache = std::env::temp_dir().join("mm-no-cache");
    let store = crate::content::DataStore::load(cache, "en");
    let mut s = state();
    for name in ["map", "raid"] {
        s[name]["key"] = "streets-of-tarkov".into();
    }
    s["map"]["detectedKey"] = "streets-of-tarkov".into();
    s["bundle"] = store.map_bundle("streets-of-tarkov", "regular", "");
    s["player"] = json!({"x":44.36,"y":8.61,"z":107.29,"t":NOW,"q":[0,0,0,1]});
    let floor = |s: &Value| {
        let v = view(s, 340., 372.);
        v.floor_name(v.camera().unwrap().floor).to_owned()
    };
    assert_eq!(floor(&s), "3rd Floor");
    // The log has the height of the feet, a screenshot that of the camera.
    for (slab, name) in [(1.18, "Ground"), (4.18, "2nd Floor"), (7.18, "3rd Floor")] {
        for eyes in [0., 0.6, 1.6] {
            s["player"]["y"] = json!(slab + eyes);
            assert_eq!(floor(&s), name, "{slab} + {eyes}");
        }
    }
    s["player"]["y"] = json!(8.61);
    s["bundle"]["def"]["buildings"] = Value::Null;
    assert_eq!(floor(&s), "Ground", "the published range");
}

#[test]
fn measured_floors_replace_the_published_ranges_only_in_their_building() {
    let bundle = &house()["bundle"];
    let map = Map::read(bundle).unwrap();
    let mut published = bundle.clone();
    published["def"]["buildings"] = Value::Null;
    let published = Map::read(&published).unwrap();
    let at = |x: f64, y: f64| Place::read(&json!({"x":x,"y":y,"z":0})).unwrap();
    for (y, floor) in [
        (-3., 2),
        (0.69, 2),
        (0.7, -1),
        (3.89, -1),
        (3.9, 0),
        (7.07, 0),
        (7.08, 1),
        (500., 1),
    ] {
        let p = at(5., y);
        assert_eq!(map.floor_for(p), floor, "{y}");
        assert_eq!(map.indoors(p).is_some(), floor >= 0, "{y}");
        for n in -1..3 {
            assert_eq!(map.visible(n, p), n == floor, "{y} on {n}");
        }
    }
    assert!(
        published.indoors(at(5., 2.5)).is_some(),
        "the published block"
    );
    // On tiles alone only the published block proves that someone is inside,
    // also with a plan for the drawn style.
    for (drawn, group) in [(false, "ground"), (true, "mm-ground")] {
        let mut tiles = bundle.clone();
        tiles["svg"] = Value::Null;
        tiles["def"]["hasSvg"] = drawn.into();
        tiles["def"]["svgLayer"] = group.into();
        let tiles = Map::read(&tiles).unwrap();
        assert_eq!(tiles.has_svg, drawn);
        for (y, inside) in [(1., false), (2.5, false), (8., true), (25., false)] {
            assert_eq!(tiles.indoors(at(5., y)).is_some(), inside, "{y} on tiles");
            assert_eq!(tiles.floor_for(at(5., y)), map.floor_for(at(5., y)));
        }
    }
    // Below the lowest floor and next to the house nothing changes.
    let same = (-40..0).map(|y| at(5., f64::from(y) / 2. - 3.01));
    for p in same.chain((-40..60).map(|y| at(20.5, f64::from(y) / 2.))) {
        assert_eq!(map.floor_for(p), published.floor_for(p), "{p:?}");
        assert_eq!(map.indoors(p), published.indoors(p), "{p:?}");
        for n in -1..3 {
            assert_eq!(map.visible(n, p), published.visible(n, p), "{p:?} on {n}");
        }
    }
    // A place without a height has no floor to look up.
    let flat = Place::read(&json!({"x":5,"z":0})).unwrap();
    assert_eq!(map.floor_for(flat), published.floor_for(flat));
    assert!(map.indoors(flat).is_none());
    for n in -1..3 {
        assert_eq!(map.visible(n, flat), published.visible(n, flat), "{n}");
    }
}

#[test]
fn a_plan_tells_the_storeys_around_measured_buildings() {
    let mut s = house();
    s["bundle"]["def"]["storeys"] = json!([
        {"area":[[-30,-30],[30,-30],[30,30],[-30,30]],"floors":[[-1,0],[1,5]]}
    ]);
    let map = Map::read(&s["bundle"]).unwrap();
    for (x, y, floor) in [(5., 4., 0), (5., 6., 0), (25., 4., -1), (25., 6., 1)] {
        let p = Place::read(&json!({"x":x,"y":y,"z":0})).unwrap();
        assert_eq!(map.floor_for(p), floor, "{x} {y}");
        for n in -1..3 {
            assert_eq!(map.visible(n, p), n == floor, "{x} {y} on {n}");
        }
    }
}

#[test]
fn only_the_rooms_of_a_plan_are_indoors() {
    let inside = |s: &Value, drawn: Option<Rect>| {
        let mut v = view(s, 400., 300.);
        enter(&mut v, drawn, NOW);
        v.indoors().then(|| v.span().round())
    };
    // On the second floor of a measured house, and next to it in a published
    // block, where the plan has a storey of its own.
    for (x, span) in [(5, 48.), (25, 156.)] {
        let mut s = house();
        s["player"] = json!({"x":x,"y":6,"z":0,"t":NOW});
        assert_eq!(inside(&s, None), Some(span), "{x} as published");
        s["bundle"]["def"]["storeys"] = json!([
            {"area":[[-30,-30],[30,-30],[30,30],[-30,30]],"floors":[[-1,0],[0,5]]}
        ]);
        assert_eq!(inside(&s, None), None, "{x}");
        assert_eq!(inside(&s, Some(HOUSE)), Some(36.), "{x}");
        // Satellite pictures do not show the plan.
        s["settings"]["style"] = "tile".into();
        assert_eq!(inside(&s, None), Some(span), "{x} on tiles");
    }
}

#[test]
fn places_with_a_top_show_on_every_floor_of_a_building_they_reach() {
    let mut s = house();
    let map = Map::read(&s["bundle"]).unwrap();
    let shown = |bottom: f64, top: f64| {
        let y = (bottom + top) / 2.;
        let p = Place::read(&json!({"x":5,"y":y,"z":0,"top":top,"bottom":bottom})).unwrap();
        (-1..3).filter(|&n| map.visible(n, p)).collect::<Vec<_>>()
    };
    assert_eq!(shown(1., 3.8), [-1]);
    assert_eq!(shown(1., 3.95), [-1, 0]);
    assert_eq!(shown(4., 9.), [0, 1]);
    assert_eq!(shown(-1., 30.), [-1, 0, 1, 2]);
    // The part below the lowest floor is in the published cellar.
    assert_eq!(shown(-9., 1.), [-1, 2]);
    assert_eq!(shown(-9., -4.), [2]);

    let task = |y: f64| {
        json!({"id":"t","name":"Cache","objectives":[
        {"id":"a","text":"Find it","points":[{"x":5,"y":y,"z":0}]}]})
    };
    for (y, off) in [(1.2, true), (4.2, true), (7.2, false)] {
        s["player"]["y"] = json!(8.6);
        s["quests"] = json!({"active":["t"],"done":[],"mapTasks":[task(y)]});
        let mut v = view(&s, 400., 300.);
        let f = frame(&mut v, NOW);
        assert_eq!(f.camera.unwrap().floor, 1);
        assert_eq!(marker(&f, "q:t:a:0").off_floor, off, "{y}");
    }

    // A label's heights are made for the published second floor of the block.
    s["bundle"]["def"]["labels"] = json!([{"text":"Upstairs","x":5,"z":0,"bottom":2,"top":3}]);
    let mut v = view(&s, 400., 300.);
    for (floor, off) in [(-1, true), (0, false), (1, true)] {
        v.set_floor(floor, false);
        assert_eq!(marker(&frame(&mut v, NOW), "pl:0").off_floor, off);
    }
}

#[test]
fn floors_that_come_after_the_player_are_chosen() {
    let mut s = state();
    s["player"]["y"] = json!(3);
    let layers = s["bundle"]["def"]["layers"].take();
    let mut v = view(&s, 400., 300.);
    assert_eq!(v.camera().unwrap().floor, -1);
    s["bundle"]["def"]["layers"] = layers;
    v.sync(&s, NOW);
    assert_eq!(v.camera().unwrap().floor, 0);
}

#[test]
fn svg_group_companions_tile_fallback_and_base_dimming() {
    let mut s = state();
    let mut v = view(&s, 340., 372.);
    let g = [
        ("ground", None),
        ("other", None),
        ("decals", Some("ground")),
        ("up", None),
        ("rails", Some("up")),
    ];
    assert_eq!(v.layers(&g).groups, [1., 0., 1., 0., 0.]);
    v.set_floor(0, false);
    let layers = v.layers(&g);
    assert_eq!(layers.groups, [0.45, 0., 0.45, 1., 1.]);
    assert!(layers.floor_tiles.is_none() && layers.base_tiles.is_none());
    let missing = v.layers(&g[0..3]);
    assert_eq!(missing.floor_tiles.as_deref(), Some("upper"));
    assert_eq!(missing.groups, [0.45, 0., 0.45]);
    let no_base = v.layers(&g[3..]);
    assert_eq!(no_base.groups, [1., 1.]);
    s["settings"]["style"] = json!("tile");
    v.sync(&s, NOW);
    let layers = v.layers(&[]);
    assert_eq!(layers.base_tiles.as_deref(), Some("base"));
    assert_eq!(layers.floor_tiles.as_deref(), Some("upper"));
    assert!(layers.dim_base);
    v.set_floor(-1, false);
    assert!(!v.layers(&[]).dim_base);
    s["bundle"]["def"]["tilePath"] = Value::Null;
    v.sync(&s, NOW);
    assert!(v.camera().unwrap().use_svg);
}

#[test]
fn a_narrow_beam_shows_that_the_player_is_aiming() {
    let cones = |marker: &str| {
        let mut s = state();
        s["settings"]["marker"] = marker.into();
        let mut v = view(&s, 340., 372.);
        v.live_facing(&json!([0, 0, 0, 1]));
        [false, true, false].map(|aiming| {
            v.set_aiming(aiming);
            frame(&mut v, NOW).paint.iter().find_map(|p| match p {
                Paint::Cone { half_angle, .. } => Some(*half_angle),
                _ => None,
            })
        })
    };
    let [wide, beam, after] = cones("dot");
    close(beam.unwrap(), 0.3 * wide.unwrap());
    assert_eq!(after, wide);
    assert_eq!(cones("arrow"), [None, beam, None]);
}

#[test]
fn rotating_camera_has_lookahead_and_exact_inverse() {
    let mut s = state();
    s["settings"]["rotate"] = json!(true);
    let mut v = view(&s, 340., 372.);
    close(v.ppm(), 1.7);
    v.live_position(14., 21., 5.);
    for yaw in [0_f64, 0.1, 1.3, PI, 5.9] {
        let a = yaw / 2.;
        v.live_facing(&json!([0, a.sin(), 0, a.cos()]));
        let cam = v.camera().unwrap();
        close(cam.anchor.y, 372. * 0.6);
        close(cam.theta + v.heading().unwrap(), -FRAC_PI_2);
        close(cam.screen_of(14., 21.).distance(cam.anchor), 0.);
        let visible = cam.visible_rect();
        for p in Rect::new(0., 0., 340., 372.).corners() {
            assert!(visible.contains(cam.to_map(p)));
            close(cam.to_screen(cam.to_map(p)).distance(p), 0.);
        }
        let f = frame(&mut v, NOW);
        assert!(f
            .paint
            .iter()
            .any(|p| matches!(p,Paint::Cone{angle,..} if (angle+FRAC_PI_2).abs()<1e-8)));
    }
}

#[test]
fn pan_uses_a_four_pixel_threshold_and_resumes_follow_in_raid_only() {
    let mut s = state();
    let mut v = view(&s, 400., 300.);
    v.pan_start(Point::new(20., 20.));
    assert!(!v.pan_to(Point::new(22., 22.), NOW));
    assert!(!v.pan_end());
    v.pan_start(Point::new(20., 20.));
    assert!(v.pan_to(Point::new(24., 20.), NOW));
    assert!(v.pan_end());
    assert!(!v.following());
    assert_eq!(v.take_follow_change(), None);
    close(v.camera().unwrap().center.x, -4. / 1.5);
    v.live_position(25., 20., 2.);
    assert!(!frame(&mut v, NOW + 7999).hud.follow);
    assert!(frame(&mut v, NOW + 8000).hud.follow);
    close(v.camera().unwrap().center.x, 25.);
    s["raid"]["endT"] = json!(NOW);
    v.sync(&s, NOW + 9000);
    v.center_on(30., 45., NOW + 9000);
    assert_eq!(v.take_follow_change(), Some(false));
    assert!(!frame(&mut v, NOW + 20000).hud.follow);
    s["settings"]["follow"] = json!(false);
    s["raid"]["startT"] = json!(NOW + 25000);
    s["raid"]["endT"] = Value::Null;
    v.sync(&s, NOW + 25000);
    assert!(v.following());
    assert_eq!(v.take_follow_change(), Some(true));
}

#[test]
fn browsing_a_different_map_preserves_the_original_pan_deadline() {
    let mut s = state();
    let mut v = view(&s, 400., 320.);
    v.center_on(30., 50., NOW);
    for (delta, key) in [(500, "woods"), (1000, "customs")] {
        s["map"]["key"] = key.into();
        s["bundle"]["key"] = key.into();
        v.sync(&s, NOW + delta);
        assert!(!v.following());
    }
    assert!(!frame(&mut v, NOW + 7999).hud.follow);
    assert!(frame(&mut v, NOW + 8000).hud.follow);
    v.center_on(30., 50., NOW + 9000);
    s["settings"]["autoZoom"] = false.into();
    v.sync(&s, NOW + 9500);
    s["settings"]["autoZoom"] = true.into();
    v.sync(&s, NOW + 10000);
    assert!(v.following());
}

#[test]
fn wheel_requires_actual_recent_pointer_motion_and_preserves_cursor_when_browsing() {
    let mut v = view(&state(), 400., 300.);
    let point = Point::new(40., 55.);
    assert_eq!(v.wheel(-120., point, NOW), None);
    v.pointer_moved(point, NOW);
    v.set_look(true);
    assert_eq!(v.wheel(-120., point, NOW), None);
    v.set_look(false);
    v.pointer_moved(point, NOW + 29_000);
    assert_eq!(v.wheel(-120., point, NOW + 30_000), None);
    v.pointer_moved(point.offset(1., 0.), NOW + 30_001);
    v.center_on(20., 20., NOW + 30_001);
    let before = v.camera().unwrap().to_map(point);
    let ppm = v.wheel(-120., point, NOW + 30_001).unwrap();
    close(ppm, 1.5 * 0.192_f64.exp());
    close(v.camera().unwrap().to_map(point).distance(before), 0.);
    close(v.zoom_by(200., None), 16.);
    close(v.zoom_by(0.00001, None), 0.6 * 0.96 * 0.3);
}

#[test]
fn raid_zoom_resets_saved_browsing_zoom_even_if_sized_after_load() {
    let mut s = state();
    s["settings"]["zoom"] = json!({"customs":4});
    s["settings"]["follow"] = json!(false);
    let mut v = MapView::default();
    v.sync(&s, NOW);
    v.resize(340., 372.);
    close(v.ppm(), 1.7);
    assert_eq!(v.take_follow_change(), Some(true));
    close(v.zoom_by(2., None), 3.4);
    v.reset_zoom();
    close(v.ppm(), 1.7);
    s["settings"]["raidView"] = json!(0);
    let v = view(&s, 340., 372.);
    close(v.ppm(), 4.);
}

#[test]
fn building_zoom_waits_for_three_votes_returns_to_the_own_zoom_and_defers_while_panned() {
    let mut v = view(&state(), 400., 300.);
    v.zoom_by(1.2, None);
    close(v.ppm(), 1.8);
    assert!(!v.indoor_check(Some(HOUSE), NOW));
    assert!(!v.indoor_check(None, NOW + 500));
    for n in 2..4 {
        assert!(!v.indoor_check(Some(HOUSE), NOW + n * 500));
    }
    assert!(v.indoor_check(Some(HOUSE), NOW + 2000));
    let f = frame(&mut v, NOW + 2225);
    assert!(f.animating && f.hud.indoor);
    close(f.hud.span, 36.);
    close(v.ppm(), (1.8 * 400_f64 / 48.).sqrt());
    let f = frame(&mut v, NOW + 2450);
    assert!(!f.animating);
    close(v.ppm(), 400. / 48.);
    v.center_on(30., 50., NOW + 2500);
    for n in 6..9 {
        v.indoor_check(None, NOW + n * 500);
    }
    frame(&mut v, NOW + 6000);
    close(v.ppm(), 400. / 48.);
    assert!(frame(&mut v, NOW + 10500).animating);
    frame(&mut v, NOW + 10950);
    close(v.ppm(), 1.8);
}

#[test]
fn satellite_ignores_svg_and_height_only_floors_for_indoor_zoom() {
    let mut s = state();
    s["settings"]["style"] = json!("tile");
    s["player"]["y"] = json!(-1);
    let mut v = view(&s, 400., 300.);
    for i in 0..3 {
        v.indoor_check(Some(HOUSE), NOW + i * 500);
    }
    assert!(!frame(&mut v, NOW + 1500).hud.indoor);
    s["player"]["y"] = json!(4);
    v.sync(&s, NOW + 1500);
    for i in 0..3 {
        v.indoor_check(None, NOW + 1500 + i * 500);
    }
    assert!(frame(&mut v, NOW + 3000).hud.indoor);
}

fn cross_threshold(v: &mut MapView, inside: bool, t: i64) {
    enter(v, inside.then_some(HOUSE), t);
}

fn enter(v: &mut MapView, house: Option<Rect>, t: i64) {
    assert!(!v.indoor_check(house, t));
    assert!(!v.indoor_check(house, t + 500));
    v.indoor_check(house, t + 1000);
    frame(v, t + 1450);
}

#[test]
fn independent_zoom_directions_survive_repeated_crossings_and_status_updates() {
    for enter in [true, false] {
        for leave in [true, false] {
            let mut s = state();
            s["settings"]["indoorZoom"] = enter.into();
            s["settings"]["outdoorZoom"] = leave.into();
            s["settings"]["raidView"] = "160".into();
            let mut v = view(&s, 400., 320.);
            assert_eq!(v.watching_buildings(), enter || leave);
            for t in [NOW, NOW + 4000] {
                cross_threshold(&mut v, true, t);
                close(v.ppm(), if enter { 400. / 48. } else { 2. });
                cross_threshold(&mut v, false, t + 2000);
                v.sync(&s, t + 3500);
                close(v.ppm(), if enter && !leave { 400. / 48. } else { 2. });
            }
        }
    }
}

#[test]
fn entry_only_does_not_compound_manual_zoom_or_cross_raid_boundaries() {
    let mut s = state();
    s["settings"]["outdoorZoom"] = false.into();
    let mut v = view(&s, 400., 320.);
    cross_threshold(&mut v, true, NOW);
    let closer = v.zoom_by(1.25, None);
    cross_threshold(&mut v, false, NOW + 2000);
    cross_threshold(&mut v, true, NOW + 4000);
    close(v.ppm(), closer);
    cross_threshold(&mut v, false, NOW + 6000);
    v.zoom_by(0.5, None);
    cross_threshold(&mut v, true, NOW + 8000);
    close(v.ppm(), 400. / 48.);
    s["raid"]["startT"] = (NOW + 10000).into();
    v.sync(&s, NOW + 10000);
    close(v.ppm(), 320. / 200.);
    assert!(v.zoom.inside.is_none());
    assert!(!v.indoor_check(Some(HOUSE), NOW + 10500));
    assert!(!v.indoor_check(Some(HOUSE), NOW + 11000));
    for name in ["map", "bundle", "raid"] {
        s[name]["key"] = "woods".into();
    }
    s["map"]["detectedKey"] = "woods".into();
    v.sync(&s, NOW + 11500);
    assert!(!v.indoor_check(Some(HOUSE), NOW + 11500));
    close(v.ppm(), 320. / 295.);
}

#[test]
fn stationary_overview_fits_the_whole_drawing_through_motion_and_resize() {
    let defs: Value =
        serde_json::from_str(include_str!("../../../data/maps.fallback.json")).unwrap();
    let mut checked = 0;
    for def in array(&defs)
        .iter()
        .flat_map(|group| array(&group["maps"]))
        .filter(|m| m["projection"] == "interactive")
    {
        for tile in [true, false] {
            let mut s = state();
            s["bundle"]["def"] = def.clone();
            s["bundle"]["def"]["hasSvg"] = true.into();
            s["bundle"]["def"]["tilePath"] = "base".into();
            s["settings"]["style"] = if tile { "tile" } else { "svg" }.into();
            s["settings"]["autoZoom"] = false.into();
            s["settings"]["rotate"] = true.into();
            s["settings"]["zoom"] = json!({"customs":4.2});
            let mut v = view(&s, 340., 322.);
            assert!(v.overview() && !v.watching_buildings() && !v.following());
            assert_eq!(v.take_follow_change(), None);
            v.live_position(140., 80., 2.);
            v.live_facing(&json!([0., 0.707, 0., 0.707]));
            for (w, h) in [(240., 190.), (300., 600.), (640., 240.), (340., 322.)] {
                v.resize(w, h);
                let c = v.camera().unwrap();
                assert_eq!(c.theta, 0.);
                assert_eq!(c.use_svg, !tile);
                let mut corners = c.map_rect.corners().to_vec();
                if !tile {
                    corners.extend(c.svg_rect.corners());
                }
                let rect = Rect::enclosing(corners).unwrap();
                close(c.center.distance(rect.center()), 0.);
                close(
                    (rect.width() * c.scale / w).max(rect.height() * c.scale / h),
                    0.96,
                );
                let manual = v.zoom_by(1.35, None);
                v.sync(&s, NOW + 500);
                close(v.ppm(), manual);
                v.center_on(30., 10., NOW + 1000);
                assert_eq!(v.take_follow_change(), None);
            }
            checked += 1;
        }
    }
    assert!(checked > 10);
}

#[test]
fn entering_a_small_building_can_override_a_fitted_start_and_fit_at_the_end() {
    let mut s = state();
    s["settings"]["zoomOnStart"] = false.into();
    s["settings"]["raidView"] = 80.into();
    let mut v = view(&s, 340., 320.);
    assert!(v.overview() && v.watching_buildings());
    let fitted = v.ppm();
    cross_threshold(&mut v, true, NOW);
    assert!(v.following());
    close(v.ppm(), 340. / 48.);
    cross_threshold(&mut v, false, NOW + 2000);
    close(v.ppm(), fitted);
    s["settings"]["zoomOnStart"] = true.into();
    v.sync(&s, NOW + 4000);
    assert!(!v.watching_buildings());
    close(v.ppm(), 4.);
    s["raid"]["endT"] = (NOW + 5000).into();
    v.sync(&s, NOW + 5000);
    assert!(!v.overview());
    s["settings"]["zoomOnEnd"] = true.into();
    v.sync(&s, NOW + 6000);
    close(v.ppm(), fitted);
    let manual = v.zoom_by(1.35, None);
    v.sync(&s, NOW + 7000);
    close(v.ppm(), manual);
}

fn on_screen(v: &MapView, r: Rect) -> Rect {
    let c = v.camera().unwrap();
    Rect::enclosing(r.corners().map(|p| c.to_screen(p))).unwrap()
}

#[test]
fn a_building_fits_the_window_and_stays_put_while_the_player_walks_through_it() {
    for rotate in [false, true] {
        for (w, h) in [(240., 190.), (340., 322.), (640., 240.), (300., 600.)] {
            for house in [
                Rect::new(-2., -3., 4., 3.),
                HOUSE,
                Rect::new(-10., -80., 20., 30.),
            ] {
                let mut s = state();
                s["settings"]["rotate"] = rotate.into();
                let mut v = view(&s, w, h);
                enter(&mut v, Some(house), NOW);
                let c = v.camera().unwrap();
                close(c.center.distance(house.center()), 0.);
                for a in [0., 1., 2.5] {
                    v.live_facing(&json!([0., f64::sin(a / 2.), 0., f64::cos(a / 2.)]));
                    let r = on_screen(&v, house);
                    assert!(r.x0 > 0. && r.y0 > 0. && r.x1 < w && r.y1 < v.viewport().y);
                }
                let size = v.viewport();
                let fits = on_screen(&v, house.expand(4.));
                if !rotate && house.height() > 20. {
                    close((fits.width() / size.x).max(fits.height() / size.y), 1.);
                }
                // The map's Y axis points the other way than the game's Z axis.
                for p in house.corners() {
                    v.live_position(p.x, -p.y, 1.);
                    frame(&mut v, NOW + 2000);
                    close(v.camera().unwrap().center.distance(house.center()), 0.);
                }
            }
        }
    }
}

#[test]
fn a_building_wider_than_the_view_outside_only_shows_whole_from_the_whole_map() {
    let mall = Rect::new(-150., -100., 150., 100.);
    let mut s = state();
    let mut v = view(&s, 400., 400.);
    enter(&mut v, Some(mall), NOW);
    close(v.ppm(), 2.);
    // Follow the player, but show no more than the edge of the building.
    for (x, center) in [(0., 0.), (30., 30.), (140., 54.), (-150., -54.)] {
        v.live_position(x, 0., 1.);
        close(v.camera().unwrap().center.x, center);
    }
    v.live_position(-190., 0., 1.);
    close(v.camera().unwrap().screen_of(-190., 0.).x, 8.);

    s["settings"]["zoomOnStart"] = false.into();
    let mut v = view(&s, 400., 400.);
    enter(&mut v, Some(mall), NOW);
    close(v.ppm(), 400. / 308.);
    v.live_position(140., 0., 1.);
    close(v.camera().unwrap().center.x, 0.);
}

#[test]
fn the_view_glides_between_the_whole_map_and_a_building() {
    let house = Rect::new(180., -140., 220., -120.);
    let mut s = state();
    s["settings"]["zoomOnStart"] = false.into();
    s["player"] = json!({"x":200,"y":1,"z":130,"t":NOW,"q":[0,0,0,1]});
    let mut v = view(&s, 340., 320.);
    let fitted = v.camera().unwrap();
    assert!(v.overview());
    for (house, t) in [(Some(house), NOW), (None, NOW + 5000)] {
        for n in 0..3 {
            assert_eq!(v.indoor_check(house, t + n * 500), n == 2);
        }
        let me = |v: &MapView| v.camera().unwrap().screen_of(200., 130.);
        let mut last = me(&v);
        let mut scale = v.ppm();
        for ms in (10..=450).step_by(10) {
            let f = frame(&mut v, t + 1000 + ms);
            assert_eq!(f.animating, ms < 450);
            assert!(me(&v).distance(last) < 8., "{ms}: {last:?} to {:?}", me(&v));
            assert!((v.ppm() > scale) == house.is_some() || ms < 20);
            (last, scale) = (me(&v), v.ppm());
        }
        assert_eq!(v.overview(), house.is_none());
    }
    close(v.ppm(), fitted.ppm());
    close(v.camera().unwrap().center.distance(fitted.center), 0.);

    // Dragging the map during the zoom keeps the place that was dragged to.
    let mut v = view(&state(), 340., 320.);
    for n in 0..3 {
        v.indoor_check(Some(HOUSE), NOW + n * 500);
    }
    v.center_on(60., 50., NOW + 1100);
    frame(&mut v, NOW + 1200);
    frame(&mut v, NOW + 1450);
    close(
        v.camera().unwrap().center.distance(Point::new(60., -50.)),
        0.,
    );
}

#[test]
fn an_own_zoom_lasts_from_floor_to_floor_and_small_differences_do_not_move_the_view() {
    let mut v = view(&state(), 400., 320.);
    v.zoom_by(1.5, None);
    let outside = v.ppm();
    enter(&mut v, Some(HOUSE), NOW);
    let nearly = Rect::new(-22., -9., 23., 12.);
    for n in 0..4 {
        assert!(!v.indoor_check(Some(nearly), NOW + 2000 + n * 500));
    }
    let upper = Rect::new(-20., -40., 20., 10.);
    enter(&mut v, Some(upper), NOW + 4000);
    close(v.ppm(), 320. / 58.);
    let own = v.zoom_by(1.5, None);
    enter(&mut v, Some(HOUSE), NOW + 6000);
    close(v.ppm(), 400. / 48.);
    let own = v.zoom_by(own / 4., None).max(v.zoom_by(8., None));
    enter(&mut v, Some(upper), NOW + 8000);
    close(v.ppm(), own);
    enter(&mut v, None, NOW + 10000);
    close(v.ppm(), outside);
    close(v.camera().unwrap().center.distance(Point::default()), 0.);
}

#[test]
fn changing_modes_or_manual_zoom_cancels_pending_camera_changes() {
    let mut s = state();
    let mut v = view(&s, 340., 320.);
    for n in 0..3 {
        v.indoor_check(Some(HOUSE), NOW + n * 500);
    }
    assert!(frame(&mut v, NOW + 1050).animating);
    s["settings"]["autoZoom"] = false.into();
    v.sync(&s, NOW + 1100);
    assert!(!frame(&mut v, NOW + 1200).animating);
    let fitted = v.ppm();
    v.sync(&s, NOW + 1400);
    close(v.ppm(), fitted);
    s["settings"]["autoZoom"] = true.into();
    s["settings"]["zoom"] = json!({"customs":3});
    s["settings"]["raidView"] = 0.into();
    v.sync(&s, NOW + 1800);
    close(v.ppm(), 3.);
    assert!(!v.watching_buildings());
    s["settings"]["raidView"] = "auto".into();
    v.sync(&s, NOW + 2000);
    close(v.ppm(), 1.6);
    v.center_on(50., 50., NOW + 2000);
    s["settings"]["raidView"] = 160.into();
    v.sync(&s, NOW + 2200);
    close(v.ppm(), 1.6);
    assert!(frame(&mut v, NOW + 10000).animating);
    v.resize(240., 440.);
    assert!(!frame(&mut v, NOW + 10200).animating);
    close(v.ppm(), 1.5);
    let manual = v.zoom_by(1.35, None);
    v.resize(340., 320.);
    close(v.ppm(), manual);
    v.set_reduced_motion(true);
    for n in 0..3 {
        v.indoor_check(Some(HOUSE), NOW + 11000 + n * 500);
    }
    assert!(!frame(&mut v, NOW + 12000).animating);
    close(v.ppm(), 340. / 48.);
}

#[test]
fn missing_fix_hints_show_only_usable_keys_and_explain_absent_squad_markers() {
    let mut s = state();
    s["player"] = Value::Null;
    s["maps"] = json!([{"key":"woods","name":"Forest"}]);
    s["status"]["autoShot"] = json!({"on":false,"key":"F12"});
    s["friends"] = json!([
        {"id":"a","name":"Ann","inRaid":true,"map":"customs"},
        {"id":"b","name":"Bob","inRaid":true,"map":"woods","x":45,"z":0},
        {"id":"c","name":"Carol","inRaid":false}
    ]);
    let mut v = view(&s, 340., 322.);
    let h = frame(&mut v, NOW).hud;
    assert!(h.hint.starts_with("Press F12 at spawn"));
    assert!(h
        .friends_tip
        .contains("Ann · on this map · waiting for position"));
    assert!(h.friends_tip.contains("Bob · Forest"));
    assert!(h.friends_tip.contains("Carol · no raid detected"));
    s["status"]["autoShot"]["consoleConflict"] = true.into();
    v.sync(&s, NOW);
    assert!(frame(&mut v, NOW)
        .hud
        .hint
        .starts_with("Take a Tarkov screenshot"));
    s["status"]["autoShot"] = json!({"on":true,"state":"unconfirmed","key":"F11"});
    v.sync(&s, NOW);
    let h = frame(&mut v, NOW).hud;
    assert!(h.hint_bad && h.hint.starts_with("F11 · No position received."));
}

#[test]
fn quest_filters_checked_places_and_negative_ties_use_saved_keys() {
    let mut s = quest_state();
    s["quests"]["checked"] = json!({"c":["-12:-12"]});
    s["quests"]["own"] = s["quests"]["checked"].clone();
    let mut v = view(&s, 400., 300.);
    let f = frame(&mut v, NOW);
    assert_eq!(f.hud.quest_count, 2);
    assert_eq!(v.target().unwrap().objective.as_deref(), Some("a"));
    assert!(marker(&f, "q:v:c:0").faded);
    assert!(text_shown(&f, "✓") && text_shown(&f, "?") && text_shown(&f, "▲"));
    assert!(!f.markers.iter().any(|m| m.id.contains("inactive")));
    s["settings"]["questFilter"] = json!({"loyalty":true});
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    assert_eq!(f.hud.quest_count, 2);
    assert!(!f.markers.iter().any(|m| m.id.starts_with("q:v:")));
    s["settings"]["questFilter"] = json!({"trader":"T"});
    v.sync(&s, NOW);
    assert!(v.target().is_none());
    s["settings"]["questFilter"] = Value::Null;
    s["quests"]["done"] = json!(["a"]);
    v.sync(&s, NOW);
    assert_eq!(v.target().unwrap().objective.as_deref(), Some("b"));
}

#[test]
fn pin_cycles_distinct_objectives_selects_nearest_point_and_resets_on_completion() {
    let mut s = quest_state();
    let mut v = view(&s, 400., 300.);
    assert_eq!(v.target().unwrap().id, "q:v:c:0");
    v.cycle_target();
    assert_eq!(v.pin(), Some("a"));
    v.cycle_target();
    assert_eq!(v.pin(), Some("b"));
    assert_eq!(v.target().unwrap().id, "q:t:b:0");
    v.live_position(-50., 0., 4.);
    assert_eq!(v.target().unwrap().id, "q:t:b:1");
    v.toggle_pin("b");
    assert!(v.pin().is_none());
    v.toggle_pin("a");
    assert_eq!(v.pin(), Some("a"));
    s["quests"]["done"] = json!(["a"]);
    v.sync(&s, NOW);
    assert!(v.pin().is_none());
    s["player"] = Value::Null;
    v.sync(&s, NOW);
    assert!(v.target().is_none());
    v.navigate("b");
    let cam = v.camera().unwrap();
    close(cam.center.x, 60.);
    close(cam.center.y, 0.);
}

#[test]
fn route_prioritizes_its_remaining_stop_then_ends_on_a_non_scav_exit() {
    let mut s = quest_state();
    s["bundle"]["extracts"] = json!([exit("a", "Bridge", -50., 20.)]);
    s["route"] = json!({
        "key":"customs","live":true,"quests":[{"id":"t","in":true},{"id":"v","in":false}],
        "stops":[{"x":-65,"z":0,"n":1,"objs":[{"id":"b","x":-65,"z":0}]},
                 {"x":25,"z":0,"n":2,"objs":[{"id":"a","x":25,"z":0}]}],
        "exit":{"id":"a","x":-50,"z":20}
    });
    let mut v = view(&s, 400., 300.);
    let f = frame(&mut v, NOW);
    assert!(marker(&f, "q:t:b:1").tracked);
    assert!(text_shown(&f, "1") && text_shown(&f, "2"));
    assert!(f.paint.iter().any(
        |p| matches!(p,Paint::Path {points,stroke:Some(Stroke{width:2.2,..}),..} if points.len()==3)
    ));
    v.set_pin(Some("a".into()));
    assert_eq!(v.target().unwrap().id, "q:t:a:0");
    v.set_pin(None);
    s["route"]["stops"][0]["done"] = json!(true);
    s["route"]["stops"][1]["done"] = json!(true);
    v.sync(&s, NOW);
    assert_eq!(v.target().unwrap().id, "ex:a");
    assert_eq!(v.target().unwrap().title, "Bridge");
    assert_eq!(v.target().unwrap().objective, None);
    s["settings"]["show"]["route"] = json!(false);
    v.sync(&s, NOW);
    assert_eq!(v.target().unwrap().id, "q:v:c:0");
    assert!(v.contents.route.is_empty());
}

#[test]
fn a_route_on_foot_starts_at_the_player_and_tells_what_is_left() {
    let mut s = quest_state();
    s["bundle"]["extracts"] = json!([exit("a", "Bridge", -50., 20.)]);
    s["status"]["motion"] = json!({"using":{"walk":2}});
    s["settings"]["locked"] = true.into();
    s["route"] = json!({
        "key":"customs","live":true,"walk":true,"quests":[{"id":"t","in":true}],
        "stops":[{"x":25,"z":0,"n":1,"way":[[-90,0],[25,0]],"objs":[{"id":"a","x":25,"z":0}]},
                 {"x":60,"z":0,"n":2,"way":[[25,0],[25,30],[60,30],[60,0]],"objs":[{"id":"b","x":60,"z":0}]}],
        "exit":{"id":"a","x":-50,"z":20,"way":[[60,0],[60,20],[-50,20]]}
    });
    // The way to the first stop goes around something.
    s["leg"] = json!({"key":"customs","n":1,"x":25,"z":0,"way":[[0,0],[0,40],[25,40],[25,0]]});
    let mut v = view(&s, 400., 300.);
    let way = |v: &MapView| -> Vec<[f64; 2]> { v.way().iter().map(|p| [p.x, p.y]).collect() };
    let drawn = |v: &mut MapView| {
        let paint = frame(v, NOW).paint;
        let line = |p: &&Paint| {
            matches!(
                p,
                Paint::Path {
                    stroke: Some(Stroke { width: 1.6, .. }),
                    ..
                }
            )
        };
        paint.iter().filter(line).count()
    };
    assert_eq!(way(&v)[..3], [[0., 0.], [0., 0.], [0., 40.]]);
    assert_eq!(way(&v).last(), Some(&[-50., 20.]));
    assert_eq!(drawn(&mut v), 0, "no other line to the same place");
    // 40 + 25 + 40, then 95 and 130.
    let f = frame(&mut v, NOW);
    assert_eq!(f.hud.way[0], "Stop 1 105 m · Exit 330 m · 3 min");
    assert!(text_shown(&f, "Stop 1 105 m · Exit 330 m · 3 min"));
    v.live_position(1., 30., 0.);
    assert_eq!(way(&v)[..3], [[1., 30.], [0., 30.], [0., 40.]]);
    assert!(frame(&mut v, NOW).hud.way[0].starts_with("Stop 1 76 m"));
    // Too narrow for all of it.
    v.resize(120., 300.);
    assert!(text_shown(&frame(&mut v, NOW), "1: 76 m"));
    v.resize(400., 300.);

    // A way to an earlier stop does not count for the next one.
    s["route"]["stops"][0]["passed"] = true.into();
    s["player"]["x"] = 26.into();
    v.sync(&s, NOW);
    assert_eq!(way(&v)[1..3], [[25., 0.], [25., 30.]]);
    v.set_pin(Some("a".into()));
    assert_eq!(drawn(&mut v), 1, "the player chose another place");
    v.set_pin(None);
    s["route"]["stops"][1]["passed"] = true.into();
    v.sync(&s, NOW);
    assert_eq!(v.target().unwrap().id, "ex:a");
    assert_eq!(way(&v).last(), Some(&[-50., 20.]));
    assert!(frame(&mut v, NOW).hud.way[0].starts_with("Exit "));
    assert_eq!(drawn(&mut v), 0);
    s["settings"]["show"]["route"] = false.into();
    v.sync(&s, NOW);
    assert!(way(&v).is_empty() && frame(&mut v, NOW).hud.way[0].is_empty());
}

/// A stash with two places as the first stop, and a note to find as the second.
fn stash_state() -> Value {
    let mut s = quest_state();
    s["bundle"]["extracts"] = json!([exit("a", "Bridge", -50., 20.)]);
    s["quests"]["mapTasks"][0]["objectives"][0] = json!({
        "id":"a","type":"plantItem","text":"Stash the present","count":1,
        "points":[{"x":25,"z":0,"y":1},{"x":35,"z":0,"y":1}]});
    s["route"] = json!({
        "key":"customs","live":true,"quests":[{"id":"t","in":true},{"id":"v","in":false}],
        "stops":[{"x":25,"z":0,"n":1,"objs":[{"id":"a","x":25,"z":0}]},
                 {"x":60,"z":0,"n":2,"objs":[{"id":"b","x":60,"z":0}]}],
        "exit":{"id":"a","x":-50,"z":20}
    });
    s
}

fn stashed(s: &mut Value) {
    s["quests"]["checked"] = json!({"a":["25:0"]});
    s["quests"]["passed"] = json!(["a"]);
    if s["route"].is_object() {
        s["route"]["stops"][0]["passed"] = json!(true);
    }
}

#[test]
fn the_arrow_goes_on_from_a_place_the_player_has_been_to() {
    const GREY: Color = 0xff9aa39f;
    let circle = |f: &Frame, id: &str| {
        let at = marker(f, id).center;
        f.paint.iter().find_map(|p| match p {
            Paint::Circle { center, fill, .. } if *center == at => *fill,
            _ => None,
        })
    };
    let mut s = stash_state();
    let mut v = view(&s, 400., 300.);
    v.set_pin(Some("a".into()));
    assert_eq!(v.target().unwrap().id, "q:t:a:0");
    assert_eq!(circle(&frame(&mut v, NOW), "q:t:a:0"), Some(QUEST));
    stashed(&mut s);
    s["player"]["x"] = json!(25);
    for route in [true, false] {
        // The other place of the stash is not the next one to go to.
        s["settings"]["show"]["route"] = route.into();
        v.sync(&s, NOW);
        assert_eq!(v.pin(), None);
        assert_eq!(v.target().unwrap().id, "q:t:b:0");
    }
    s["settings"]["show"]["route"] = true.into();
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    assert!(text_shown(&f, "1") && !text_shown(&f, "✓"));
    assert!(marker(&f, "q:t:a:1").faded);
    assert_eq!(circle(&f, "q:t:a:0").unwrap() & 0xffffff, GREY & 0xffffff);
    for _ in 0..3 {
        v.cycle_target();
        assert_ne!(v.pin(), Some("a"));
    }
    // The player can still go back there, also from far away.
    s["player"]["x"] = json!(-300);
    v.set_pin(Some("a".into()));
    v.sync(&s, NOW);
    assert_eq!(v.target().unwrap().id, "q:t:a:0");
    assert!(text_shown(&frame(&mut v, NOW), "325"));
    v.set_pin(None);
    s["route"]["stops"][1]["passed"] = json!(true);
    v.sync(&s, NOW);
    assert_eq!(v.target().unwrap().id, "ex:a");
    // After the raid it is a stop like any other.
    s["raid"]["endT"] = json!(NOW);
    s["route"]["live"] = false.into();
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    assert!(!marker(&f, "q:t:a:0").faded && !marker(&f, "q:t:a:1").faded);
}

#[test]
fn a_searched_place_leads_to_the_next_one_of_the_same_item() {
    let mut s = stash_state();
    let item = json!({"id":"a","type":"findQuestItem","text":"Find it","count":1,"anyOf":true,
        "points":[{"x":2,"z":0,"y":1},{"x":30,"z":0,"y":9}]});
    s["quests"]["mapTasks"][0]["objectives"][0] = item;
    s["quests"]["checked"] = json!({"a":["2:0"]});
    let mut v = view(&s, 400., 400.);
    v.set_pin(Some("a".into()));
    assert_eq!(v.target().unwrap().id, "q:t:a:1");
    let card = frame(&mut v, NOW).hud.card.join(" | ");
    assert!(card.contains("30 m · above"), "{card}");
    // Only a place that the player crossed off is struck through.
    let lines = |v: &mut MapView| {
        let paint = frame(v, NOW).paint;
        let line = |p: &&Paint| matches!(p, Paint::Path { points, .. } if points.len() == 2);
        paint.iter().filter(line).count()
    };
    let before = lines(&mut v);
    s["quests"]["own"] = s["quests"]["checked"].clone();
    v.sync(&s, NOW);
    assert_eq!(lines(&mut v), before + 1);
}

#[test]
fn the_hotkey_ticks_the_step_the_player_stands_at() {
    let hand = |v: &MapView| v.at_hand().map(|(id, _)| id);
    // Also with the alert off, or for a quest that is not on the route.
    for case in ["plain", "alert", "route", "live"] {
        for pin in [Some("a".to_owned()), None] {
            let mut s = stash_state();
            match case {
                "alert" => s["settings"]["nearAlert"] = false.into(),
                "route" => s["route"]["quests"][0]["in"] = false.into(),
                "live" => s["route"] = Value::Null,
                _ => {}
            }
            s["player"]["x"] = json!(25);
            let mut v = view(&s, 400., 400.);
            v.set_pin(pin);
            stashed(&mut s);
            for (x, expected) in [(25, Some("a")), (15, Some("a")), (-300, None)] {
                s["player"]["x"] = x.into();
                v.sync(&s, NOW);
                assert_eq!(
                    (v.pin(), hand(&v).as_deref()),
                    (None, expected),
                    "{case} {x}"
                );
            }
        }
    }
    // The card, the border and the key are for the same step: first the stash at
    // the player's feet, then the next one, and never one that lies behind.
    let mut s = stash_state();
    stashed(&mut s);
    let mut v = view(&s, 400., 400.);
    for (x, step, alert) in [(25, "a", false), (55, "b", true)] {
        s["player"]["x"] = x.into();
        v.sync(&s, NOW);
        let f = frame(&mut v, NOW);
        assert_eq!(hand(&v).as_deref(), Some(step));
        assert_eq!(
            (f.hud.near, f.hud.blink, f.alert.is_some()),
            (alert, alert, alert)
        );
        let what = if step == "a" {
            "Stash the present"
        } else {
            "Find the note"
        };
        assert!(f.hud.card.contains(&what.to_owned()), "{:?}", f.hud.card);
    }
    s["player"] = json!({"x":5,"z":0,"y":1});
    v.sync(&s, NOW);
    assert_eq!(hand(&v), None);
    v.set_pin(Some("c".into()));
    v.sync(&s, NOW);
    assert_eq!(hand(&v).as_deref(), Some("c"));
}

#[test]
fn near_alert_ignores_optional_points_blinks_then_holds_until_clear() {
    let mut s = quest_state();
    s["route"] = json!({"key":"customs","live":true,"quests":[{"id":"t","in":true},{"id":"v","in":true}],"stops":[]});
    s["quests"]["done"] = json!(["b"]);
    s["settings"]["show"]["route"] = json!(false);
    let mut v = view(&s, 300., 300.);
    let f = frame(&mut v, NOW);
    assert!(f.hud.near && f.hud.blink && f.animating);
    let dim = frame(&mut v, NOW + 450);
    assert_ne!(dim.alert.unwrap().color, QUEST);
    v.set_reduced_motion(true);
    let panel = v.frame(NOW + 450, true, None, measure);
    assert!(!panel.animating);
    assert_eq!(panel.alert, Some(Stroke::new(QUEST, 6.)));
    let border = panel.alert_border(Point::new(300., 350.)).unwrap();
    assert!(matches!(border, Paint::Rect {rect, ..} if rect == Rect::new(3.,3.,297.,347.)));
    v.live_position(-25., 0., 3.);
    let f = frame(&mut v, NOW + 12000);
    assert!(f.hud.near && !f.hud.blink && !f.animating);
    assert_eq!(f.alert, Some(Stroke::new(QUEST, 3.)));
    v.live_position(-28., 0., 3.);
    let f = frame(&mut v, NOW + 12001);
    assert!(!f.hud.near);
    assert!(f.alert.is_none());
    v.live_position(0., 0., 3.);
    assert!(frame(&mut v, NOW + 12002).hud.blink);
    s["settings"]["nearAlert"] = json!(false);
    v.sync(&s, NOW + 12003);
    assert!(!frame(&mut v, NOW + 12003).hud.near);
}

#[test]
fn route_preview_includes_spawn_all_stops_then_fits_selected_quest_only() {
    let s = state();
    let r = json!({"key":"customs","quests":[{"id":"q","objs":[
        {"points":[{"x":40,"z":30,"outline":[[40,30],[41,29],[42,30]]}]},
        {"optional":true,"points":[{"x":200,"z":100}]},
        {"done":true,"points":[{"x":50,"z":10}]}]}],
        "stops":[{"x":-100,"z":20,"n":1,"done":true},{"x":0,"z":10,"n":2}],
        "from":{"x":-200,"z":-50},"exit":{"name":"Gate","x":100,"z":300}});
    let mut v = MapView::default();
    v.resize(400., 200.);
    v.sync_mini(&s["bundle"], &r, None, "tile");
    let f = frame(&mut v, NOW);
    assert!(!f.camera.unwrap().use_svg);
    assert_eq!(f.camera.unwrap().center, Point::new(-50., -125.));
    assert!(f.hits.is_empty() && f.hud.panels.is_empty());
    assert!(text_shown(&f, "✓") && text_shown(&f, "2"));
    assert_eq!(v.contents.route.len(), 4);
    v.sync_mini(&s["bundle"], &r, Some("q"), "svg");
    let f = frame(&mut v, NOW);
    assert!(v.contents.dim);
    assert_eq!(f.camera.unwrap().center, Point::new(40., -30.));
    assert_eq!(
        f.markers.iter().filter(|m| m.id.starts_with('c')).count(),
        1
    );
    assert!(f
        .paint
        .iter()
        .any(|p| matches!(p,Paint::Path {closed:true,points,..} if points.len()==3)));
    v.resize(600., 240.);
    assert_eq!(v.camera().unwrap().center, Point::new(40., -30.));
}

#[test]
fn numbered_exits_respect_character_filters_chance_and_saved_order() {
    let mut s = state();
    let mut shared = exit("b", "River", -60., -20.);
    shared["faction"] = json!("shared");
    let mut scav = exit("a", "Scav gate", -50., 40.);
    scav["faction"] = json!("scav");
    s["bundle"]["extracts"] = json!([
        exit("a", "Gate", 50., 50.),
        shared,
        scav,
        exit("u", "Other", 20., 40.)
    ]);
    s["raid"]["numbers"] = json!({"a":1,"b":2});
    s["raid"]["needs"] = json!({"b":"coop"});
    s["raid"]["chance"] = json!({"b":30});
    let mut v = view(&s, 400., 300.);
    let f = frame(&mut v, NOW);
    assert_eq!(
        f.markers.iter().filter(|m| m.kind == Kind::Extract).count(),
        2
    );
    assert_eq!(marker(&f, "ex:a").text, "EX1");
    assert_eq!(marker(&f, "ex:b").text, "EX2");
    assert!(f.hud.exit_strip.is_empty());
    let hit = f.hit(marker(&f, "ex:b").center).unwrap();
    assert_eq!(hit.action, Action::Exit("b".into()));
    assert_eq!(hit.detail,"EXFIL02 (saved order) · Exit for PMCs and Scavs · needs a Scav and a PMC together · not open every raid (30 in 100)");
    s["settings"]["show"]["exitsExtra"] = json!(false);
    s["settings"]["show"]["exitsUnlisted"] = json!(true);
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    assert!(!f.markers.iter().any(|m| m.id == "ex:b"));
    assert_eq!(marker(&f, "ex:u").text, "Other");
    s["raid"]["side"] = json!("scav");
    s["raid"]["blocked"] = json!(["a"]);
    s["raid"]["listed"] = json!(true);
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    let hit = f.hit(marker(&f, "ex:a").center).unwrap();
    assert_eq!(hit.title, "Scav gate");
    assert_eq!(hit.action, Action::Info);
    assert_eq!(hit.detail, "EXFIL01 this raid · Scav exit");
    assert_eq!(f.hud.exits, "Scav · Exits read from game");
}

#[test]
fn unnumbered_exit_strip_prefers_unconditional_nearest_and_adapts_to_space() {
    let mut s = state();
    s["bundle"]["extracts"] = json!([
        exit("a", "Passage to Shoreline", 1000., 0.),
        exit("b", "Path to Shoreline", 25., 0.),
        exit("c", "Gate 3", 30., 0.),
        exit("d", "Gate 0", 50., 0.)
    ]);
    s["raid"]["needs"] = json!({"b":"paid"});
    s["settings"]["exitBox"] = json!(true);
    let mut v = view(&s, 240., 190.);
    let f = frame(&mut v, NOW);
    // The status takes 34 px below the strip in a small window.
    assert_eq!(f.hud.inset_bottom, 50.);
    assert_eq!(f.hud.exit_strip, ["Gate 3 30 m", "Gate 0 50 m"]);
    assert!(f.hud.exit_list.is_empty());
    assert!(v.frame(NOW, true, None, measure).hud.exit_strip.is_empty());
    v.resize(1000., 800.);
    let f = frame(&mut v, NOW);
    assert!(f.hud.exit_strip.is_empty());
    assert_eq!(f.hud.exit_list[0], "PMC · Spawn side unknown");
    assert_eq!(f.hud.exit_list[1], "Gate 330 m");
    assert_eq!(
        f.hud.exit_list.last().unwrap(),
        "Path to Shoreline · paid25 m"
    );
    assert!(f.hud.side_choice && f.hud.likely);
    assert!(f.hud.exits_tip.contains("Ctrl+Alt+E"));
    s["settings"]["locked"] = json!(true);
    s["settings"]["exitBox"] = json!(false);
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    assert_eq!(f.hud.inset_bottom, 16.);
    assert_eq!(
        f.hud.exit_strip,
        [
            "Gate 3 30 m",
            "Gate 0 50 m",
            "Shoreline Pass 1.0 km",
            "Shoreline 25 m"
        ]
    );
    assert_eq!(exit_label("Mira Ave (Flare)", "flare"), "Mira Ave (Flare)");
}

#[test]
fn clock_and_position_fix_obey_boundary_times_and_compact_lock() {
    let mut s = state();
    s["settings"]["locked"] = json!(true);
    s["settings"]["show"]["keys"] = json!(false);
    let mut v = view(&s, 340., 372.);
    for (sec, age, color, fix) in [
        (0, "0s ago", PMC, ""),
        (44, "44s ago", PMC, ""),
        (45, "45s ago", SCAV, "Fix 45s ago"),
        (60, "1m ago", SCAV, "Fix 1m 0s ago"),
        (180, "3m ago", BAD, "Fix 3m 0s ago"),
        (3610, "1h ago", BAD, "Fix 60m 10s ago"),
    ] {
        let f = frame(&mut v, NOW + sec * 1000);
        assert_eq!(f.hud.age, age);
        assert_eq!(f.hud.age_color, color);
        assert_eq!(f.hud.fix, fix);
    }
    for (sec, clock, color) in [
        (300, "10:00", TEXT),
        (301, "9:59", QUEST),
        (600, "5:00", QUEST),
        (601, "4:59", 0xffff6b5e),
        (959, "0:00", 0xffff6b5e),
        (960, "", TEXT),
    ] {
        let f = frame(&mut v, NOW + sec * 1000);
        assert_eq!(f.hud.clock, clock);
        assert_eq!(f.hud.clock_color, color);
    }
    v.live_position(22., -30., 10.);
    let f = frame(&mut v, NOW + 3000);
    assert_eq!(f.hud.fix, "Fix 3s ago · ring 10 m");
    assert!(f.hud.status_tip.contains("estimated, within about 10 m"));
    assert!(f.hud.panels.is_empty());
    s["settings"]["compact"] = json!(false);
    s["settings"]["show"]["clock"] = json!(false);
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW + 80000);
    assert!(f.hud.fix.is_empty() && f.hud.raid_info.is_none());
    assert_eq!(f.hud.panels.len(), 2);
}

#[test]
fn clock_repaints_on_the_second_after_late_wakes() {
    let mut s = state();
    s["raid"]["clockEnd"] = json!(NOW + 900_345);
    let mut v = view(&s, 340., 372.);
    let clock = |v: &mut MapView, t| frame(v, t).hud.clock;
    let mut now = NOW;
    for sec in (0..900).rev() {
        let due = now + v.next_second(now);
        assert_eq!(due, NOW + 900_345 - (sec + 1) * 1000 + 1);
        assert_ne!(clock(&mut v, due - 1), clock(&mut v, due));
        assert_eq!(clock(&mut v, due), format!("{}:{:02}", sec / 60, sec % 60));
        now = due + sec % 16;
    }
    s["settings"]["show"]["clock"] = json!(false);
    v.sync(&s, NOW);
    assert_eq!(v.next_second(NOW), 1000);
}

#[test]
fn hint_priority_loading_unknown_map_manual_browse_and_shot_failure() {
    let mut s = state();
    s["map"]["detectedKey"] = Value::Null;
    s["bundle"]["extracts"] = json!([exit("a", "Gate", 30., 20.)]);
    s["settings"]["locked"] = json!(true);
    s["settings"]["show"]["keys"] = json!(false);
    let mut v = view(&s, 240., 240.);
    let f = frame(&mut v, NOW);
    assert!(f.hud.waiting_for_map);
    assert!(f.hud.hint.starts_with("Raid map unknown"));
    assert!(f.camera.unwrap().height < 240.);
    assert!(f.markers.is_empty());
    assert!(f.hud.clock.is_empty() && f.hud.age.is_empty());
    s["map"]["auto"] = json!(false);
    s["map"]["detectedKey"] = json!("woods");
    s["maps"] = json!([{"key":"woods","name":"Woods"}]);
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    assert_eq!(
        f.hud.hint,
        "Browsing Customs. Your position shows on Woods."
    );
    assert_eq!(f.markers.len(), 1);
    s["status"]["data"] = json!({"has":false,"loading":true});
    v.sync(&s, NOW);
    assert_eq!(frame(&mut v, NOW).hud.hint, "Downloading map data…");
    s["status"]["data"] = json!({"has":false,"error":"offline"});
    v.sync(&s, NOW);
    assert!(frame(&mut v, NOW).hud.hint_bad);
    s["status"]["data"] = json!({"has":false,"offline":true});
    v.sync(&s, NOW);
    assert!(frame(&mut v, NOW).hud.hint.contains("without --offline"));
    s["status"]["data"] = json!({"has":true});
    s["map"]["detectedKey"] = json!("customs");
    s["status"]["autoShot"] = json!({"on":true,"state":"unconfirmed"});
    v.sync(&s, NOW);
    assert!(frame(&mut v, NOW)
        .hud
        .hint
        .starts_with("No position received."));
    s["status"]["autoShot"]["state"] = json!("waiting");
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    assert_eq!(f.camera.unwrap().height, 240.);
    assert!(f.hud.hint.is_empty());
}
#[test]
fn squads_keep_slot_colors_through_joins_leaves_and_map_changes() {
    let mut v = view(&state(), 420., 350.);
    let ann = peer("b", "Ann", 20., 20.);
    let ana = peer("a", "Ana", 40., 40.);
    v.update_friends(&json!({"friends":[ann]}), NOW);
    assert!(marker(&frame(&mut v, NOW), "b").text.starts_with("A1 Ann"));
    v.update_friends(&json!({"friends":[ann, ana]}), NOW);
    let f = frame(&mut v, NOW);
    assert_eq!(f.hud.friends, "2 friends");
    assert!(marker(&f, "a").text.starts_with("A2 Ana"));
    assert!(marker(&f, "b").text.starts_with("A1 Ann"));
    let mut away = ann.clone();
    away["map"] = json!("woods");
    v.update_friends(&json!({"friends":[away, ana]}), NOW);
    let f = frame(&mut v, NOW);
    assert!(f.hud.friends_tip.contains("Ann · woods"));
    assert!(marker(&f, "a").text.starts_with("A2 Ana"));
    v.update_friends(
        &json!({"friends":[ana, peer("c", "林木", 80., 40.), peer("d", "🎯", 80., -40.)]}),
        NOW,
    );
    let f = frame(&mut v, NOW);
    assert!(marker(&f, "c").text.starts_with("林1 林木"));
    assert!(marker(&f, "d").text.starts_with("#3 🎯"));
    v.update_friends(&json!({"friends":[]}), NOW);
    let f = frame(&mut v, NOW);
    assert_eq!(f.hud.friends, "no friend online");
    assert!(!f.markers.iter().any(|m| m.kind == Kind::Friend));
}

#[test]
fn height_requires_known_reference_and_more_than_three_meters() {
    let mut s = state();
    for (height, expected) in [
        (json!(4.1), "M1 Milo ▲ 40 m"),
        (json!(-2.1), "M1 Milo ▼ 40 m"),
        (json!(4), "M1 Milo 40 m"),
        (json!(-2), "M1 Milo 40 m"),
        (Value::Null, "M1 Milo 40 m"),
    ] {
        let mut f = peer("m", "Milo", 40., 0.);
        f["y"] = height;
        s["friends"] = json!([f]);
        let mut v = view(&s, 340., 372.);
        let frame = frame(&mut v, NOW);
        assert_eq!(marker(&frame, "m").text, expected);
        assert!(frame
            .paint
            .iter()
            .any(|p| matches!(p,Paint::Text{text,font,..} if text==expected && font.size==11.5)));
    }
    s["friends"][0]["y"] = json!(7);
    s["player"]["y"] = Value::Null;
    let mut v = view(&s, 340., 372.);
    assert_eq!(marker(&frame(&mut v, NOW), "m").text, "M1 Milo 40 m");
    s["player"]["y"] = json!(1);
    s["friends"][0]["x"] = json!(1250);
    let mut v = view(&s, 340., 372.);
    let f = frame(&mut v, NOW);
    assert_eq!(marker(&f, "m").edge_text, "M1▲ 1.3k");
    assert!(marker(&f, "m").label.is_none());
}

#[test]
fn glide_extrapolates_one_second_and_resets_after_staleness() {
    let mut s = state();
    let mut f = peer("a", "Ana", 39., 0.);
    f["vx"] = json!(4);
    s["friends"] = json!([f]);
    let mut v = view(&s, 400., 300.);
    let first = frame(&mut v, NOW);
    let origin = marker(&first, "a").center;
    assert!(first.animating);
    let mid = frame(&mut v, NOW + 500);
    assert_eq!(marker(&mid, "a").text, "A1 Ana 41 m");
    let font = mid
        .paint
        .iter()
        .find_map(|p| match p {
            Paint::Text { text, font, .. } if text == "A1 Ana 41 m" => Some(font),
            _ => None,
        })
        .unwrap();
    // At 300 px on the short side and below 2 px/m, labels shrink by 8%.
    close(font.size, 9.2);
    let last = frame(&mut v, NOW + 2000);
    assert!(!last.animating && !marker(&last, "a").faded);
    close(marker(&last, "a").center.x - origin.x, 4. * v.ppm());
    assert!(last.paint.iter().any(|p| matches!(
        p,
        Paint::Circle {
            stroke: Some(Stroke {
                dash: Some([3., 3.]),
                ..
            }),
            ..
        }
    )));
    let gone = frame(&mut v, NOW + 2001);
    assert_eq!(marker(&gone, "a").text, "A1 Ana 2s ago");
    assert!(marker(&gone, "a").faded);
    assert_eq!(marker(&gone, "a").center, origin);
    assert!(!gone.paint.iter().any(|p| matches!(
        p,
        Paint::Circle {
            stroke: Some(Stroke {
                dash: Some([3., 3.]),
                ..
            }),
            ..
        }
    )));
    f["seen"] = json!(NOW + 3000);
    f["at"] = json!(NOW + 3000);
    f["x"] = json!(12);
    v.update_friends(&json!({"friends":[f]}), NOW + 3000);
    let back = frame(&mut v, NOW + 3000);
    assert_eq!(marker(&back, "a").text, "A1 Ana 12 m");
}

#[test]
fn a_correction_eases_through_north_old_clients_ease_longer_and_teleports_snap() {
    let mut v = view(&state(), 400., 300.);
    let mut f = peer("a", "Ana", 0., 0.);
    f["yaw"] = json!(350);
    f["vx"] = json!(6);
    v.update_friends(&json!({"friends":[f]}), NOW);
    let before = frame(&mut v, NOW + 250);
    f["x"] = json!(1.2);
    f["yaw"] = json!(10);
    f["vx"] = json!(0);
    f["seen"] = json!(NOW + 250);
    f["at"] = json!(NOW + 250);
    v.update_friends(&json!({"friends":[f]}), NOW + 250);
    let after = frame(&mut v, NOW + 250);
    let cone = |frame: &Frame| {
        frame
            .paint
            .iter()
            .find_map(|p| match p {
                Paint::Path {
                    points,
                    closed: true,
                    ..
                } if points.len() == 14 => Some(points.clone()),
                _ => None,
            })
            .unwrap()
    };
    close(
        marker(&before, "a")
            .center
            .distance(marker(&after, "a").center),
        0.,
    );
    close(cone(&before)[1].distance(cone(&after)[1]), 0.);
    let settled = frame(&mut v, NOW + 1000);
    assert!(!settled.animating);
    assert!((marker(&settled, "a").center.x - 200. - 1.2 * v.ppm()).abs() < 0.001);
    f["vx"] = Value::Null;
    f["x"] = json!(4.2);
    f["seen"] = json!(NOW + 1000);
    f["at"] = json!(NOW + 1000);
    v.update_friends(&json!({"friends":[f]}), NOW + 1000);
    let older = frame(&mut v, NOW + 1200);
    close(
        marker(&older, "a").center.x,
        200. + (4.2 - 3. / std::f64::consts::E) * v.ppm(),
    );
    f["x"] = json!(100);
    f["seen"] = json!(NOW + 1300);
    f["at"] = json!(NOW + 1300);
    v.update_friends(&json!({"friends":[f]}), NOW + 1300);
    let moved = frame(&mut v, NOW + 1300);
    assert!(!moved.animating);
    assert_eq!(marker(&moved, "a").text, "A1 Ana 100 m");
}

#[test]
fn idle_reports_stay_current_twelve_seconds_then_show_the_older_timestamp() {
    let mut v = view(&state(), 340., 372.);
    let mut f = peer("p", "Pat", 21., 5.);
    f["seen"] = json!(NOW + 9000);
    v.update_friends(&json!({"friends":[f]}), NOW);
    assert!(!marker(&frame(&mut v, NOW + 12000), "p").faded);
    let old = frame(&mut v, NOW + 15000);
    assert_eq!(marker(&old, "p").text, "P1 Pat 15s ago");
    f["seen"] = Value::Null;
    f["at"] = Value::Null;
    f["x"] = json!(1600);
    v.update_friends(&json!({"friends":[f]}), NOW + 16000);
    let missing = frame(&mut v, NOW + 16000);
    assert_eq!(marker(&missing, "p").edge_text, "P1 age ?");
}

// A 240 × 190 frame with compact arrows can fit all sixteen of the old
// test's exits. Keep enough to exercise the required interior fallback.
const CROWDED_EXITS: usize = 22;

fn crowded() -> Value {
    let mut s = state();
    s["settings"]["locked"] = json!(true);
    s["settings"]["show"]["keys"] = json!(false);
    s["settings"]["compact"] = json!(false);
    s["player"]["r"] = json!(45);
    s["player"]["t"] = json!(NOW - 100000);
    let extracts: Vec<_> = (0..CROWDED_EXITS)
        .map(|i| {
            let id = format!("e{i}");
            s["raid"]["numbers"][&id] = json!(i + 1);
            exit(
                &id,
                &format!("Gate {i}"),
                500. + i as f64,
                40. - 5. * i as f64,
            )
        })
        .collect();
    s["bundle"]["extracts"] = Value::Array(extracts);
    let friends: Vec<_> = [(4., 2.), (3., 4.), (2000., 50.), (-45., 100.), (15., -18.)]
        .into_iter()
        .enumerate()
        .map(|(i, (x, z))| peer(&format!("s{i}"), &format!("Squad{i}"), x, z))
        .collect();
    s["friends"] = Value::Array(friends);
    s
}

#[test]
fn crowded_tags_use_free_interior_slots_and_clear_controls_even_while_panning() {
    for compact in [false, true] {
        for rotate in [false, true] {
            for pan in [false, true] {
                let mut s = crowded();
                s["settings"]["compact"] = json!(compact);
                s["settings"]["rotate"] = json!(rotate);
                let mut v = view(&s, 240., 190.);
                if pan {
                    v.center_on(-30., -35., NOW);
                }
                let f = frame(&mut v, NOW);
                let mut boxes = f.hud.panels.clone();
                assert_eq!(boxes.len(), if compact { 0 } else { 2 });
                boxes.push(f.hud.raid_info.unwrap());
                boxes.push(Rect::at(marker(&f, "player").center, 18. * 0.6, 18. * 0.6));
                let mut interior = 0;
                for m in f.markers.iter().filter(|m| m.kind != Kind::Player) {
                    assert!(
                        m.label.is_some() ^ m.edge.is_some(),
                        "missing or duplicated {}",
                        m.id
                    );
                    let b = m.label.or(m.edge).unwrap();
                    assert!(
                        b.x0 >= 0. && b.y0 >= 0. && b.x1 <= 240. && b.y1 <= 190.,
                        "{} {b:?}",
                        m.id
                    );
                    assert!(
                        !boxes.iter().any(|q| q.overlaps(b)),
                        "{} {b:?} touches {boxes:?}",
                        m.id
                    );
                    boxes.push(b);
                    if m.kind == Kind::Extract
                        && b.x0 > 6.001
                        && b.y0 > 23.001
                        && b.x1 < 233.999
                        && b.y1 < 183.999
                    {
                        interior += 1;
                    }
                }
                assert_eq!(boxes.len(), CROWDED_EXITS + if compact { 7 } else { 9 });
                if !compact {
                    assert!(interior >= 1);
                }
            }
        }
    }
}

#[test]
fn hidden_by_floor_or_lock_controls_migrates_to_an_arrow_until_controls_hide() {
    let mut s = state();
    s["settings"]["locked"] = json!(true);
    s["settings"]["show"]["keys"] = json!(false);
    s["settings"]["compact"] = json!(false);
    s["bundle"]["extracts"] = json!([exit("a", "A", -80., -80.), exit("b", "B", 80., -83.)]);
    s["raid"]["numbers"] = json!({"a":1,"b":2});
    let mut v = view(&s, 240., 200.);
    let f = frame(&mut v, NOW);
    for id in ["ex:a", "ex:b"] {
        let m = marker(&f, id);
        assert!(m.icon.is_some() && m.edge.is_some() && m.label.is_none());
        assert!(f.hud.panels.iter().any(|p| p.contains(m.center)));
    }
    s["settings"]["compact"] = json!(true);
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    assert!(f.hud.panels.is_empty());
    for id in ["ex:a", "ex:b"] {
        let m = marker(&f, id);
        assert!(m.label.is_some() && m.edge.is_none());
    }
}

#[test]
fn panning_keeps_tags_at_viewport_edge_and_arrows_point_from_player_not_frame() {
    let mut s = state();
    s["bundle"]["extracts"] = json!([exit("a", "Gate", 115., 0.), exit("b", "River", 600., 500.)]);
    s["raid"]["numbers"] = json!({"a":1,"b":2});
    let mut v = view(&s, 240., 200.);
    assert!(marker(&frame(&mut v, NOW), "ex:a").edge.is_some());
    v.center_on(0., -50., NOW);
    let f = frame(&mut v, NOW);
    assert!(marker(&f, "ex:a").label.is_some());
    let far = marker(&f, "ex:b");
    assert!(far.edge.is_some());
    let bearing = marker(&f, "player").center.angle_to(far.center);
    let arrow = f
        .paint
        .iter()
        .find_map(|p| match p {
            Paint::Path {
                points,
                closed: true,
                ..
            } if points.len() == 4 => Some(points[2].angle_to(points[0])),
            _ => None,
        })
        .unwrap();
    close(arrow, bearing);
}

#[test]
fn marker_actions_hover_and_spawn_expiry_are_in_map_coordinates() {
    let mut s = quest_state();
    s["pack"] = json!({"key":"customs","x":10,"z":45,"r":7,"t":NOW-2000,"pending":true});
    s["bundle"]["spawns"] = json!([{"x":-35,"z":40,"zone":"West"},{"x":-45,"z":35,"zone":"East"}]);
    s["bundle"]["bosses"] = json!([{"x":45,"z":40,"boss":"Boss","who":[{"chance":30,"after":90}]}]);
    s["bundle"]["transits"] = json!([{"id":"t","x":-40,"z":-40,"name":"Woods"}]);
    let mut v = view(&s, 400., 300.);
    let f = frame(&mut v, NOW);
    for (id, action, detail) in [
        (
            "q:t:a:0",
            Action::Pin("a".into(), None),
            "Visit the cache · 25 m",
        ),
        ("pack", Action::Pack, "within about 7 m"),
        ("sp:0", Action::Info, "West side"),
        ("boss:0", Action::Info, "30% on this map after 2 min"),
        ("tr:t", Action::Info, "Transit"),
    ] {
        let hit = f.hit(marker(&f, id).center).unwrap();
        assert_eq!(hit.action, action);
        assert!(hit.detail.contains(detail));
    }
    let point = marker(&f, "q:t:a:0").center;
    let tooltip = v.frame(NOW, false, Some(point), measure);
    assert!(text_shown(&tooltip, "Visit the cache · 25 m"));
    assert!(!text_shown(
        &v.frame(NOW, true, Some(point), measure),
        "Visit the cache · 25 m"
    ));
    v.pan_start(point);
    v.pan_to(point.offset(5., 0.), NOW);
    assert!(!text_shown(
        &v.frame(NOW, false, Some(point), measure),
        "Visit the cache · 25 m"
    ));
    v.pan_end();
    let expired = frame(&mut v, NOW + 179000);
    assert!(!expired.markers.iter().any(|m| m.kind == Kind::Spawn));
    assert_eq!(expired.hud.target.as_ref().unwrap().id, "q:v:c:0");
    assert!(marker(&expired, "q:v:c:0").tracked);
}

#[test]
fn wall_floor_radius_compensated_trail_estimated_tip_and_destination_strokes() {
    let mut s = quest_state();
    s["settings"]["show"]["walls"] = json!(true);
    s["wallLayer"] =
        json!({"key":"customs","x":0,"z":0,"y":1,"radius":16,"lines":[0,1,1,1,2,2,3,3]});
    s["trail"] = json!([[-5, 0], [0, 0]]);
    let mut v = view(&s, 400., 300.);
    let walls = |f: &Frame| {
        f.paint
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    Paint::Path {
                        stroke: Some(Stroke {
                            color: 0xcc77f1df,
                            ..
                        }),
                        ..
                    }
                )
            })
            .count()
    };
    let f = frame(&mut v, NOW);
    assert_eq!(walls(&f), 2);
    v.set_floor(0, false);
    assert_eq!(walls(&frame(&mut v, NOW)), 0);
    v.set_floor(-1, true);
    v.live_position(1., 0., 1.);
    v.live_position(1.2, 0., 1.);
    v.live_position(1.3, 0., 1.);
    let f = frame(&mut v, NOW);
    let stroke = |on: f64| {
        f.paint
            .iter()
            .find_map(|p| match p {
                Paint::Path {
                    points,
                    stroke:
                        Some(Stroke {
                            dash: Some([d, _]), ..
                        }),
                    ..
                } if *d == on => Some(points),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(stroke(1.).len(), 2);
    assert_eq!(stroke(2.).len(), 3);
    assert_eq!(stroke(2.).last().unwrap(), &marker(&f, "player").center);
    assert_eq!(stroke(7.).last().unwrap(), &marker(&f, "q:v:c:0").center);
    v.live_position(17., 0., 4.);
    assert_eq!(walls(&frame(&mut v, NOW)), 0);
    s["settings"]["show"]["trail"] = json!(false);
    s["wallLayer"]["key"] = json!("woods");
    v.sync(&s, NOW);
    v.live_position(3., 0., 2.);
    let f = frame(&mut v, NOW);
    assert_eq!(walls(&f), 0);
    assert!(!f.paint.iter().any(|p| matches!(
        p,
        Paint::Path {
            stroke: Some(Stroke {
                dash: Some([1. | 2., _]),
                ..
            }),
            ..
        }
    )));
}

#[test]
fn place_labels_wait_until_zoomed_and_labels_do_not_capture_map_clicks() {
    let mut s = state();
    s["bundle"]["def"]["labels"] = json!([{"text":"Dorms","x":35,"z":10}]);
    let mut v = view(&s, 340., 372.);
    assert!(marker(&frame(&mut v, NOW), "pl:0").label.is_none());
    v.zoom_by(2., None);
    let f = frame(&mut v, NOW);
    let label = marker(&f, "pl:0").label.unwrap();
    assert!(text_shown(&f, "Dorms"));
    assert!(f.hit(label.center()).is_none());
    s["settings"]["show"]["labels"] = json!(false);
    v.sync(&s, NOW);
    assert!(marker(&frame(&mut v, NOW), "pl:0").label.is_none());
}

#[test]
fn switching_map_clears_stale_floor_zoom_target_and_last_position() {
    let mut s = quest_state();
    let mut v = view(&s, 340., 372.);
    v.set_pin(Some("a".into()));
    v.set_floor(0, false);
    v.zoom_by(3., None);
    s["map"]["key"] = json!("woods");
    v.sync(&s, NOW);
    let blank = frame(&mut v, NOW);
    assert!(blank.camera.is_none() && blank.markers.is_empty() && blank.hits.is_empty());
    s["bundle"]["key"] = json!("woods");
    s["bundle"]["name"] = json!("Woods");
    s["quests"] = Value::Null;
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    assert!(v.pin().is_none() && v.target().is_none() && v.player_map().is_none());
    assert!(f.camera.unwrap().auto_floor);
    assert_eq!(f.camera.unwrap().floor, -1);
    close(v.ppm(), 0.3264);
    assert!(f.hud.hint.starts_with("Browsing Woods."));
}

#[test]
fn live_trail_keeps_turns_and_one_meter_samples_while_browsing() {
    let mut s = state();
    s["trail"] = json!([[-5, 0], [0, 0]]);
    let mut v = view(&s, 400., 300.);
    v.live_position(6., 0., 1.);
    v.live_position(6., 4., 1.);
    s["player"] = json!({"x":6,"z":4,"r":1,"t":NOW});
    s["map"]["key"] = json!("woods");
    s["bundle"]["key"] = json!("woods");
    v.sync(&s, NOW + 100);
    v.live_position(6., 4.5, 2.);
    v.live_position(6., 5., 2.);
    v.live_position(10., 5., 3.);
    v.live_position(10.25, 5., 3.);
    s["player"] = json!({"x":10.25,"z":5,"r":3,"t":NOW});
    v.sync(&s, NOW + 200);
    let away = frame(&mut v, NOW + 200);
    assert!(v.player_map().is_none());
    assert!(!away.paint.iter().any(|p| matches!(
        p,
        Paint::Path {
            stroke: Some(Stroke {
                dash: Some([1., 5.] | [2., 4.]),
                ..
            }),
            ..
        }
    )));
    s["map"]["key"] = json!("customs");
    s["bundle"]["key"] = json!("customs");
    v.sync(&s, NOW + 300);
    let back = frame(&mut v, NOW + 300);
    let camera = back.camera.unwrap();
    let expected = [
        (0., 0.),
        (6., 0.),
        (6., 4.),
        (6., 5.),
        (10., 5.),
        (10.25, 5.),
    ]
    .map(|(x, z)| camera.screen_of(x, z));
    assert!(back.paint.iter().any(|p| matches!(p, Paint::Path {
        points, stroke: Some(Stroke {dash: Some([2., 4.]), ..}), ..
    } if points.as_slice() == expected)));
}

#[test]
fn live_trail_resets_on_fix_or_raid_change_while_browsing() {
    let mut s = state();
    s["map"]["key"] = json!("woods");
    s["bundle"]["key"] = json!("woods");
    let mut v = view(&s, 400., 300.);
    for (field, value) in [
        ("player", json!({"x":1,"z":2,"t":NOW})),
        ("player", json!({"x":3,"z":4,"r":1,"t":NOW+100})),
        ("raid", json!({"key":"customs","startT":NOW+200})),
        ("map", json!({"key":"woods","detectedKey":"factory"})),
        ("player", Value::Null),
    ] {
        v.live_position(1., 2., 1.);
        assert_eq!(v.live, [Point::new(1., 2.)]);
        s[field] = value;
        v.sync(&s, NOW + 500);
        assert!(
            v.live.is_empty(),
            "retained a stale leg after changing {field}"
        );
    }
    v.live_position(8., 2., 1.);
    assert!(v.live.is_empty());
}

#[test]
fn same_timestamp_confirmed_fix_rechecks_bounded_floor_after_motion() {
    let mut s = state();
    s["player"]["y"] = json!(4);
    let mut v = view(&s, 340., 372.);
    assert_eq!(v.camera().unwrap().floor, 0);
    v.live_position(60., 0., 4.);
    assert_eq!(v.camera().unwrap().floor, 0);
    s["player"]["x"] = json!(60);
    v.sync(&s, NOW + 500);
    assert_eq!(v.camera().unwrap().floor, -1);
    assert!(v.live.is_empty());
}

#[test]
fn grid_tracks_vertical_markers_and_preserves_a_label_beside_overlapping_dots() {
    let mut s = state();
    s["bundle"]["def"]["grid"] = json!(true);
    let mut door = exit("e", "Gate", 60., 15.);
    door["y"] = json!(5);
    s["bundle"]["extracts"] = json!([door]);
    s["bundle"]["spawns"] = json!([{"x":60,"z":15}]);
    s["raid"]["numbers"] = json!({"e":1});
    let mut v = view(&s, 340., 372.);
    let f = frame(&mut v, NOW);
    let marker = marker(&f, "ex:e");
    assert!(text_shown(&f, "▲"));
    assert!(text_shown(&f, "EX1"));
    assert!(!marker
        .label
        .unwrap()
        .overlaps(Rect::at(marker.center, 12., 12.)));
}

#[test]
fn visible_dot_and_tag_do_not_claim_the_frame_when_edge_arrows_are_off() {
    let mut s = state();
    s["settings"]["show"]["edges"] = json!(false);
    s["bundle"]["extracts"] = json!([exit("a", "Gate", 115., 0.), exit("b", "River", 600., 500.)]);
    s["raid"]["numbers"] = json!({"a":1,"b":2});
    let mut v = view(&s, 240., 200.);
    let f = frame(&mut v, NOW);
    assert!(marker(&f, "ex:a").label.is_some());
    assert!(f.markers.iter().all(|m| m.edge.is_none()));
    assert!(marker(&f, "ex:b").label.is_none());
}

#[test]
fn marker_size_uses_the_shorter_map_side_and_recovers_between_two_and_four_ppm() {
    let mut camera = view(&state(), 340., 322.).camera().unwrap();
    for (w, h, ppm, icon) in [
        (340., 322., 1., 1.),
        (240., 500., 1., 0.68),
        (500., 240., 1., 0.68),
        (240., 190., 2., 0.6),
        (240., 110., 0.25, 0.6),
        (240., 240., 3., 0.84),
        (240., 240., 4., 1.),
        (800., 600., 0.25, 1.),
    ] {
        camera.width = w;
        camera.height = h;
        camera.scale = ppm / camera.projection.units_per_meter();
        let scale = paint::MarkerScale::new(&camera);
        close(scale.icon, icon);
        close(scale.symbol(""), icon);
        close(scale.symbol("2"), icon.max(0.75));
        close(scale.label, icon.max(0.9));
        close(camera.ppm(), ppm);
    }
}

#[test]
fn compact_icons_keep_glyphs_readable_click_targets_large_and_world_rings_to_scale() {
    let mut s = quest_state();
    s["pack"] = json!({"key":"customs","x":-30,"z":45,"r":7});
    s["bundle"]["extracts"] = json!([exit("a", "Gate", -80., 5.)]);
    s["raid"]["numbers"] = json!({"a":1});
    s["friends"] = json!([peer("f", "Kai", -35., -42.)]);
    s["settings"]["locked"] = json!(true);
    let mut v = view(&s, 240., 190.);
    v.toggle_pin("a");
    let f = frame(&mut v, NOW);
    for (id, width) in [
        ("player", 15.4 * 0.6),
        ("f", 13. * 0.6),
        ("pack", 14. * 0.6),
        ("ex:a", 9. * 0.6),
        ("q:t:a:0", 30. * 0.6),
        ("q:t:b:0", 15. * 0.75),
    ] {
        close(marker(&f, id).icon.unwrap().width(), width);
    }
    for (id, width) in [("pack", 16.), ("ex:a", 10.), ("q:t:b:0", 16.)] {
        let p = marker(&f, id).center;
        close(f.hit(p).unwrap().rect.width(), width);
        assert!(f.hit(p.offset(width / 2. - 0.1, 0.)).is_some());
    }
    let ex = marker(&f, "ex:a");
    let label = ex.label.unwrap();
    close(label.height(), 14. * 0.9);
    // The second quest point occupies the slot below this exit.
    let quest = marker(&f, "q:t:b:1").icon.unwrap();
    assert!(!label.overlaps(quest));
    close(ex.center.y - label.y1, 7. * 0.6);
    close(label.width(), (15. + 8.) * 0.9 + 4.);
    assert!(f
        .paint
        .iter()
        .any(|p| matches!(p, Paint::Text {text, font, ..}
        if text == "?" && font.size == 9. * 0.75)));
    assert!(f.paint.iter().any(|p| matches!(p, Paint::Cone {radius, ..}
        if *radius == 72.5 * 0.6)));
    assert!(f
        .paint
        .iter()
        .any(|p| matches!(p, Paint::Circle {center, radius, ..}
        if *center == marker(&f, "pack").center && *radius == 7. * v.ppm())));
}

#[test]
fn compact_name_tries_side_then_above_then_over_a_spawn_and_protects_the_destination() {
    let name = |spawn_x: i32, panels: &[Rect], tracked: bool| {
        let mut s = state();
        s["quests"] = json!({"active":["t"], "mapTasks":[{"id":"t","name":"Extraction",
            "objectives":[{"id":"a","points":[{"x":0,"z":-25}]}]}]});
        s["bundle"]["spawns"] = json!([{"x":spawn_x, "z":-35}]);
        let mut v = view(&s, 240., 190.);
        v.zoom_by(1. / v.ppm(), None);
        if !tracked {
            v.tracked = None;
        }
        let mut f = Frame::default();
        f.hud.panels.extend_from_slice(panels);
        labels::place(
            &v,
            v.map.as_ref().unwrap(),
            &v.camera().unwrap(),
            &[],
            &mut f,
            &mut measure,
        );
        let q = marker(&f, "q:t:a:0");
        q.label
            .map(|b| (b.center().x - q.center.x, b.y0 - q.center.y))
    };
    let shifted = name(25, &[], false).unwrap();
    close(shifted.0, -12.);
    close(shifted.1, 9. * 0.6);
    close(name(0, &[], false).unwrap().1, -(7. * 0.6 + 14. * 0.9));
    let above = Rect::new(90., 104., 150., 110.);
    let below = Rect::new(90., 125., 150., 150.);
    close(name(0, &[above], false).unwrap().1, 9. * 0.6);
    assert!(name(0, &[above, below], false).is_none());
    close(name(0, &[above, below], true).unwrap().1, 11. * 0.6);
}

#[test]
fn small_edge_arrows_use_a_twelve_pixel_inset_and_unscaled_distance_text() {
    let mut s = state();
    s["bundle"]["extracts"] = json!([exit("a", "Gate", 420., 0.)]);
    s["raid"]["numbers"] = json!({"a":1});
    let mut v = view(&s, 240., 190.);
    for (ppm, x, r, icon) in [(1., 228., 6., 0.6), (4., 225., 9., 1.)] {
        v.zoom_by(ppm / v.ppm(), None);
        let f = frame(&mut v, NOW);
        let edge = marker(&f, "ex:a").edge.unwrap();
        close(edge.height(), 2. * r);
        close(edge.x1, x + r);
        let tip = f
            .paint
            .iter()
            .find_map(|p| match p {
                Paint::Path {
                    points,
                    closed: true,
                    ..
                } if points.len() == 4 => Some(points[0]),
                _ => None,
            })
            .unwrap();
        close(tip.x, x + 8.5 * icon);
        let distance = f
            .paint
            .iter()
            .find_map(|p| match p {
                Paint::Text {
                    text, rect, font, ..
                } if text == "420" && font.size == 9. => Some(rect),
                _ => None,
            })
            .unwrap();
        close(distance.x1, x - r - 3.);
    }
}

#[test]
fn forced_pictures_know_about_buildings_without_moving_the_view() {
    let mut s = state();
    s["settings"]["autoZoom"] = false.into();
    let mut v = view(&s, 340., 320.);
    assert!(!v.watching_buildings());
    s["settings"]["autoShot"] = true.into();
    s["settings"]["forceShot"] = true.into();
    for auto in [false, true] {
        s["settings"]["autoZoom"] = auto.into();
        s["settings"]["indoorZoom"] = false.into();
        s["settings"]["outdoorZoom"] = false.into();
        v.sync(&s, NOW);
        assert!(v.watching_buildings() && !v.indoors());
        let own = v.zoom_by(1.35, None);
        for inside in [true, false] {
            for i in 0..3 {
                let drawn = inside.then_some(HOUSE);
                assert!(!v.indoor_check(drawn, NOW + i * 500));
            }
            assert_eq!(v.indoors(), inside);
            close(v.ppm(), own);
        }
    }
    s["raid"]["endT"] = NOW.into();
    v.sync(&s, NOW + 5000);
    assert!(!v.watching_buildings());
}

#[test]
fn listed_exits_show_their_name_on_request_and_their_number_without_room() {
    let mut s = state();
    s["bundle"]["extracts"] = json!([
        exit("a", "Old Gas Station Gate", 0., 60.),
        exit("b", "Railroad to Reserve", 900., 10.),
        exit("u", "Other", 20., 40.)
    ]);
    s["raid"]["numbers"] = json!({"a":1,"b":2});
    let mut v = view(&s, 400., 300.);
    let f = frame(&mut v, NOW);
    assert_eq!(marker(&f, "ex:a").text, "EX1");
    assert!(marker(&f, "ex:b").edge_text.starts_with("EX2 "));
    s["settings"]["exitLabel"] = "name".into();
    v.sync(&s, NOW);
    let f = frame(&mut v, NOW);
    let near = marker(&f, "ex:a");
    assert_eq!(near.text, "Old Gas Station Gate");
    assert!(near.label.is_some() && text_shown(&f, "Old Gas Station Gate"));
    // The number stays in the details.
    let hit = f.hit(near.center).unwrap();
    assert!(hit.detail.starts_with("EXFIL01"));
    let far = marker(&f, "ex:b");
    assert!(far.edge_text.starts_with("Rail to Reserve "));
    assert!(text_shown(&f, "Rail to Reserve") && !text_shown(&f, "EX2"));
    // Exits off the list are still left out.
    assert!(!f.markers.iter().any(|m| m.id == "ex:u"));

    // Many exits in a small window. Each keeps a label inside it.
    let many = (0..9).map(|i| {
        let (x, z) = (-20. + 20. * f64::from(i % 3), -20. + 20. * f64::from(i / 3));
        exit(
            &format!("m{i}"),
            &format!("A rather long exit name {i}"),
            x,
            z,
        )
    });
    s["bundle"]["extracts"] = many.collect();
    s["raid"]["numbers"] = (0..9).map(|i| (format!("m{i}"), json!(i + 1))).collect();
    let mut v = view(&s, 240., 190.);
    let f = frame(&mut v, NOW);
    let shown: Vec<_> = f
        .markers
        .iter()
        .filter(|m| m.kind == Kind::Extract)
        .collect();
    assert_eq!(shown.len(), 9);
    assert!(shown.iter().all(|m| m.label.is_some() || m.edge.is_some()));
    assert!(shown.iter().any(|m| m.text.starts_with("EX")));
    for m in &shown {
        if let Some(b) = m.label {
            assert!(b.x0 >= 0. && b.x1 <= 240.);
        }
    }
}

#[test]
fn arrival_card_says_what_to_do_and_ticks_the_nearest_objective() {
    let mut s = quest_state();
    s["quests"]["mapTasks"][0]["objectives"][0] = json!({
        "id":"a","type":"mark","text":"Mark the tanks","count":2,"plantTime":30,
        "bring":{"items":["ms"],"n":2,"keys":[["k"]]},
        "points":[{"x":25,"z":0,"y":9},{"x":30,"z":0,"y":1}]});
    s["quests"]["tally"] = json!({"a":1});
    s["status"]["hotkeys"] = json!({"done":"ok"});
    s["settings"]["hotkeys"] = json!({"done":"Ctrl+Alt+K"});
    s["route"] = json!({"key":"customs","live":true,"quests":[{"id":"t","in":true}],"stops":[],
        "items":{"ms":{"name":"Marker"},"k":{"name":"Gate key"}}});
    let mut v = view(&s, 400., 400.);
    let f = frame(&mut v, NOW);
    let card = f.hud.card.join(" | ");
    for part in [
        "Cache",
        "25 m · above",
        "Mark the tanks",
        "Use: Gate key, Marker",
        "Stay for 30 s",
        "1 of 2 done",
        "Ctrl+Alt+K: add one",
    ] {
        assert!(card.contains(part), "{part} missing from {card}");
    }
    let place = Some("25:0".to_owned());
    assert_eq!(v.at_hand(), Some(("a".into(), place.clone())));
    let hit = f
        .hits
        .iter()
        .find(|h| h.action == Action::Done("a".into(), place.clone()))
        .unwrap();
    assert!(hit.rect.y1 < 200. && hit.rect.x1 <= 400.);
    // Several kills can count in the same area, so it is never crossed off.
    let mut kills = s.clone();
    kills["quests"]["mapTasks"][0]["objectives"][0]["type"] = json!("shoot");
    v.sync(&kills, NOW);
    assert_eq!(v.at_hand(), Some(("a".into(), None)));
    // A place crossed off leaves the other one as the next.
    s["quests"]["checked"] = json!({"a":["25:0"]});
    s["quests"]["own"] = s["quests"]["checked"].clone();
    v.sync(&s, NOW);
    assert_eq!(v.at_hand(), Some(("a".into(), Some("30:0".into()))));
    // Standing there proves nothing, so the card and the hotkey still offer it.
    let mut stash = s.clone();
    stash["quests"]["mapTasks"][0]["objectives"][0]["type"] = json!("plantItem");
    stash["quests"]["own"] = Value::Null;
    stash["player"]["x"] = json!(25);
    v.sync(&stash, NOW);
    assert_eq!(v.at_hand(), Some(("a".into(), place.clone())));
    let f = frame(&mut v, NOW);
    assert!(!f.hud.card.is_empty() && !text_shown(&f, "✓"));
    assert!(f
        .hits
        .iter()
        .any(|h| h.action == Action::Pin("a".into(), place.clone())));
    // A right-click names the place also for a quest that is not on the route.
    stash["route"]["quests"][0]["in"] = false.into();
    v.sync(&stash, NOW);
    let f = frame(&mut v, NOW);
    assert!(f
        .hits
        .iter()
        .any(|h| h.action == Action::Pin("a".into(), place.clone())));
    stash["route"]["quests"][0]["in"] = true.into();
    stash["quests"]["own"] = json!({"a":["25:0"]});
    v.sync(&stash, NOW);
    assert_eq!(v.at_hand(), Some(("a".into(), Some("30:0".into()))));
    v.sync(&s, NOW);
    let panel = v.frame(NOW, true, None, measure);
    assert!(panel.hud.card.is_empty());
    v.resize(150., 120.);
    assert!(frame(&mut v, NOW).hud.card.is_empty());
    s["quests"]["done"] = json!(["a"]);
    v.sync(&s, NOW);
    assert_eq!(v.at_hand(), None);
    v.set_pin(Some("b".into()));
    assert_eq!(v.at_hand(), Some(("b".into(), None)));
}

/// A route to a place 250 m east of the player, then one 300 m west. Another
/// open place lies 100 m north of the route.
fn peek_state() -> Value {
    let mut s = state();
    let objective = |id: &str, x: i32, z: i32| json!({"id":id,"points":[{"x":x,"z":z}]});
    s["quests"] = json!({"active":["t"],"done":[],"mapTasks":[{"id":"t","name":"Cache",
        "objectives":[objective("west", -300, 0), objective("side", 0, 100),
            objective("east", 250, 0)]}]});
    s["route"] = json!({"key":"customs","live":true,"quests":[{"id":"t","in":true}],"stops":[
        {"x":250,"z":0,"n":1,"objs":[{"id":"east","x":250,"z":0}]},
        {"x":-300,"z":0,"n":2,"objs":[{"id":"west","x":-300,"z":0}]}]});
    s
}

/// In a building, zoomed in on it.
fn indoors(s: &Value) -> MapView {
    let mut v = view(s, 400., 300.);
    // A new raid turns following on. The second look keeps the setting.
    v.sync(s, NOW);
    enter(&mut v, Some(HOUSE), NOW);
    v
}

fn seen(v: &MapView, x: f64, z: f64) -> bool {
    let c = v.camera().unwrap();
    let p = c.screen_of(x, z);
    p.x > 0. && p.x < c.width && p.y > 0. && p.y < c.height
}

fn same_view(v: &MapView, before: Camera) {
    let c = v.camera().unwrap();
    close(c.scale, before.scale);
    close(c.center.distance(before.center), 0.);
    close(c.theta, before.theta);
}

/// Draw at `t` and again when a glide that starts there has ended.
fn settle(v: &mut MapView, t: i64) {
    frame(v, t);
    frame(v, t + 450);
}

const PRESS: i64 = NOW + 2000;

#[test]
fn one_press_in_a_building_shows_the_next_stop_for_eight_seconds() {
    for own_zoom in [1., 1.4] {
        let mut v = indoors(&peek_state());
        v.zoom_by(own_zoom, None);
        let before = v.camera().unwrap();
        assert!(!seen(&v, 250., 0.));
        v.show_next(PRESS);
        assert!(frame(&mut v, PRESS + 200).animating);
        settle(&mut v, PRESS + 450);
        assert!(seen(&v, 0., 0.) && seen(&v, 250., 0.));
        assert_eq!(v.target().unwrap().id, "q:t:east:0");
        assert!(!frame(&mut v, PRESS + 7999).animating);
        assert!(seen(&v, 250., 0.));
        assert!(frame(&mut v, PRESS + 8000).animating);
        settle(&mut v, PRESS + 8450);
        same_view(&v, before);
    }
}

#[test]
fn walking_three_metres_ends_the_look_at_the_next_stop() {
    let mut v = indoors(&peek_state());
    let before = v.camera().unwrap();
    v.show_next(PRESS);
    settle(&mut v, PRESS);
    v.live_position(2.9, 0., 1.);
    settle(&mut v, PRESS + 1000);
    assert!(seen(&v, 250., 0.));
    v.live_position(3.1, 0., 1.);
    settle(&mut v, PRESS + 2000);
    same_view(&v, before);
}

#[test]
fn another_press_shows_the_stop_after_and_starts_the_time_again() {
    let mut v = indoors(&peek_state());
    let before = v.camera().unwrap();
    v.show_next(PRESS);
    settle(&mut v, PRESS);
    v.show_next(PRESS + 5000);
    settle(&mut v, PRESS + 5000);
    assert_eq!(v.target().unwrap().id, "q:t:west:0");
    assert!(seen(&v, 0., 0.) && seen(&v, -300., 0.));
    settle(&mut v, PRESS + 12000);
    assert!(seen(&v, -300., 0.));
    settle(&mut v, PRESS + 13000);
    same_view(&v, before);
}

#[test]
fn the_key_goes_through_route_stops_by_number_then_the_other_places() {
    let mut s = peek_state();
    // Two things to do at the second stop count as one press.
    s["quests"]["mapTasks"][0]["objectives"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"also","points":[{"x":-301,"z":0}]}));
    s["route"]["stops"][1]["objs"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"also","x":-301,"z":0}));
    let mut v = view(&s, 400., 300.);
    let mut order = vec![v.target().unwrap().objective.clone().unwrap()];
    for _ in 0..3 {
        v.cycle_target();
        order.push(v.pin().unwrap().to_owned());
    }
    assert_eq!(order, ["east", "west", "side", "east"]);
    v.set_pin(Some("also".into()));
    v.cycle_target();
    assert_eq!(v.pin(), Some("side"));
}

#[test]
fn on_the_whole_map_the_key_only_changes_the_destination() {
    let mut s = peek_state();
    s["settings"]["zoomOnStart"] = false.into();
    let mut v = view(&s, 400., 300.);
    let before = v.camera().unwrap();
    v.show_next(PRESS);
    assert_eq!(v.target().unwrap().id, "q:t:west:0");
    assert!(!frame(&mut v, PRESS + 200).animating);
    same_view(&v, before);
}

#[test]
fn a_turning_map_keeps_the_player_and_the_stop_in_view() {
    let mut s = peek_state();
    s["settings"]["rotate"] = true.into();
    let mut v = indoors(&s);
    v.show_next(PRESS);
    settle(&mut v, PRESS);
    for a in [0., 0.8, 1.6, 2.4, 3.1, 4.7] {
        v.live_facing(&json!([0., f64::sin(a / 2.), 0., f64::cos(a / 2.)]));
        frame(&mut v, PRESS + 1000);
        assert!(seen(&v, 0., 0.) && seen(&v, 250., 0.), "{a}");
    }
}

#[test]
fn a_map_that_does_not_follow_returns_to_its_previous_view() {
    let mut s = peek_state();
    s["settings"]["follow"] = false.into();
    let mut v = indoors(&s);
    v.zoom_by(4., None);
    v.center_on(30., 40., NOW + 1500);
    let before = v.camera().unwrap();
    v.show_next(PRESS);
    settle(&mut v, PRESS);
    assert!(seen(&v, 0., 0.) && seen(&v, 250., 0.));
    settle(&mut v, PRESS + 8000);
    same_view(&v, before);
}

#[test]
fn zoom_keys_during_the_look_act_on_the_view_it_returns_to() {
    for follow in [true, false] {
        let mut s = peek_state();
        s["settings"]["follow"] = follow.into();
        let mut v = indoors(&s);
        v.zoom_by(1.2, None);
        let before = v.camera().unwrap();
        v.show_next(PRESS);
        settle(&mut v, PRESS);
        close(v.zoom_by(1.25, None), before.ppm() * 1.25);
        settle(&mut v, PRESS + 9000);
        close(v.ppm(), before.ppm() * 1.25);
        close(v.camera().unwrap().center.distance(before.center), 0.);
    }
}

#[test]
fn dragging_during_the_look_takes_over_and_the_own_scale_comes_back() {
    let mut s = peek_state();
    let mut v = indoors(&s);
    let before = v.camera().unwrap();
    v.show_next(PRESS);
    settle(&mut v, PRESS);
    let peek = v.camera().unwrap();
    v.pan_start(Point::new(10., 10.));
    assert!(v.pan_to(Point::new(40., 10.), PRESS + 1000));
    v.pan_end();
    let dragged = v.camera().unwrap().center;
    assert!(dragged.distance(peek.center) > 1.);
    settle(&mut v, PRESS + 8500);
    close(v.camera().unwrap().center.distance(dragged), 0.);
    settle(&mut v, PRESS + 9000);
    settle(&mut v, PRESS + 9450);
    same_view(&v, before);

    // Without a raid the map stops following, so the scale comes back at once.
    let mut v = indoors(&s);
    s["raid"]["endT"] = NOW.into();
    v.sync(&s, NOW + 1500);
    let own = v.zoom_by(8., None);
    v.show_next(PRESS);
    settle(&mut v, PRESS);
    v.center_on(30., 40., PRESS + 1000);
    close(v.ppm(), own);
    settle(&mut v, PRESS + 9000);
    close(v.ppm(), own);
    close(
        v.camera().unwrap().center.distance(Point::new(30., -40.)),
        0.,
    );
}

#[test]
fn leaving_the_building_during_the_look_ends_in_the_view_outside() {
    for follow in [true, false] {
        let mut s = peek_state();
        s["settings"]["follow"] = follow.into();
        let mut v = indoors(&s);
        v.zoom_by(3., None);
        let before = v.ppm();
        v.show_next(PRESS);
        settle(&mut v, PRESS);
        enter(&mut v, None, PRESS + 1000);
        let after = if follow { 1.5 } else { before };
        close(v.ppm(), after);
        settle(&mut v, PRESS + 9000);
        close(v.ppm(), after);
    }
    // An own zoom outside is still there afterwards.
    let mut v = view(&peek_state(), 400., 300.);
    v.zoom_by(3., None);
    let outside = v.ppm();
    enter(&mut v, Some(HOUSE), NOW);
    v.show_next(PRESS);
    settle(&mut v, PRESS);
    enter(&mut v, None, PRESS + 1000);
    close(v.ppm(), outside);
}

#[test]
fn a_new_raid_or_a_reset_ends_the_look() {
    let mut s = peek_state();
    let mut v = indoors(&s);
    let before = v.camera().unwrap();
    v.show_next(PRESS);
    settle(&mut v, PRESS);
    v.reset_zoom();
    same_view(&v, before);

    v.show_next(PRESS + 1000);
    settle(&mut v, PRESS + 1000);
    s["raid"]["startT"] = (NOW + 5000).into();
    v.sync(&s, NOW + 5000);
    close(v.ppm(), 1.5);
    close(v.camera().unwrap().center.distance(Point::default()), 0.);
}

#[test]
fn the_arrival_card_makes_room_for_the_look() {
    let mut s = peek_state();
    s["quests"]["mapTasks"][0]["objectives"][2]["points"][0]["x"] = 35.into();
    s["route"]["stops"][0] = json!({"x":35,"z":0,"n":1,"objs":[{"id":"east","x":35,"z":0}]});
    let mut v = indoors(&s);
    assert!(!frame(&mut v, PRESS).hud.card.is_empty());
    v.show_next(PRESS);
    assert!(frame(&mut v, PRESS + 450).hud.card.is_empty());
    assert!(!frame(&mut v, PRESS + 8000).hud.card.is_empty());
}

#[test]
fn the_look_leaves_out_a_stop_where_the_player_has_been() {
    let mut s = peek_state();
    s["quests"]["checked"] = json!({"east":["250:0"]});
    s["quests"]["passed"] = json!(["east"]);
    s["route"]["stops"][0]["passed"] = json!(true);
    let mut v = indoors(&s);
    v.show_next(PRESS);
    settle(&mut v, PRESS);
    assert_eq!(v.target().unwrap().id, "q:t:west:0");
    assert!(seen(&v, 0., 0.) && seen(&v, -300., 0.));
    assert!(v.pin().is_none());
    for next in ["side", "west", "side"] {
        v.show_next(PRESS + 1000);
        assert_eq!(v.pin(), Some(next));
    }
}

fn key_state() -> Value {
    let mut s = state();
    s["settings"]["locked"] = true.into();
    s["settings"]["hotkeys"] = crate::profile::defaults()["hotkeys"].clone();
    for (action, _) in s["settings"]["hotkeys"].clone().as_object().unwrap() {
        s["status"]["hotkeys"][action] = "ok".into();
    }
    s
}

/// The texts of the line with the keys, and where they are.
fn key_line(f: &Frame, size: Point) -> Vec<(String, Rect)> {
    let line = Rect::new(0., size.y - 16., size.x, size.y);
    f.paint
        .iter()
        .filter_map(|p| match p {
            Paint::Text { rect, text, .. } if line.contains(rect.center()) => {
                Some((text.clone(), *rect))
            }
            _ => None,
        })
        .collect()
}

fn keys_shown(s: &Value, w: f64) -> String {
    let size = Point::new(w, 372.);
    let mut v = view(s, size.x, size.y);
    let line = key_line(&frame(&mut v, NOW), size);
    for (_, r) in &line {
        assert!(r.x0 >= 0. && r.x1 <= w, "{line:?}");
    }
    for pair in line.windows(2) {
        assert!(pair[0].1.x1 <= pair[1].1.x0, "{line:?}");
    }
    let texts: Vec<_> = line.into_iter().map(|(text, _)| text).collect();
    texts.join(" ")
}

#[test]
fn the_locked_map_names_its_most_useful_keys_as_far_as_they_fit() {
    let mut s = key_state();
    for compact in [true, false] {
        s["settings"]["compact"] = compact.into();
        let most = "Alt+J next stop Ctrl+Alt+↑/↓ zoom";
        assert_eq!(keys_shown(&s, 200.), most);
        let most = format!("{most} Ctrl+Alt+L unlock");
        assert_eq!(keys_shown(&s, 340.), most);
        let all = format!("{most} Ctrl+Alt+K done Ctrl+Alt+M hide");
        assert_eq!(keys_shown(&s, 700.), all);
    }
    // Only keys that work, as the player set them.
    s["status"]["hotkeys"]["nextTarget"] = "failed".into();
    s["settings"]["hotkeys"]["lock"] = "F8".into();
    s["settings"]["hotkeys"]["zoomIn"] = "numadd".into();
    assert_eq!(
        keys_shown(&s, 340.),
        "Ctrl+Alt+↓ zoom out numadd zoom in F8 unlock Ctrl+Alt+K done"
    );
    s["settings"]["hotkeys"]["zoomIn"] = "".into();
    assert_eq!(keys_shown(&s, 200.), "Ctrl+Alt+↓ zoom out F8 unlock");
}

#[test]
fn a_lock_without_a_key_still_says_how_to_unlock() {
    let mut s = key_state();
    s["settings"]["compact"] = false.into();
    let tray = |s: &Value| text_shown(&frame(&mut view(s, 340., 372.), NOW), "tray icon");
    assert!(!tray(&s));
    s["status"]["hotkeys"]["lock"] = "failed".into();
    assert!(tray(&s));
}

#[test]
fn the_keys_take_no_room_when_they_are_not_needed() {
    let height = |s: &Value| {
        let mut v = view(s, 340., 372.);
        frame(&mut v, NOW).camera.unwrap().height
    };
    let mut s = key_state();
    assert_eq!(height(&s), 372. - 16.);
    s["settings"]["show"]["keys"] = false.into();
    assert_eq!(height(&s), 372.);
    s["settings"]["show"]["keys"] = true.into();
    s["settings"]["locked"] = false.into();
    assert_eq!(height(&s), 372.);
    s["settings"]["locked"] = true.into();
    s["status"]["hotkeys"] = json!({});
    assert_eq!(height(&s), 372.);
}

#[test]
fn a_hint_stays_above_the_keys_and_the_map_above_both() {
    let mut s = key_state();
    s["player"] = Value::Null;
    s["bundle"]["extracts"] = json!([exit("a", "Bridge", -50., 20.)]);
    let size = Point::new(340., 372.);
    let mut v = view(&s, size.x, size.y);
    let f = frame(&mut v, NOW);
    assert!(!f.hud.hint.is_empty());
    let hint = f.hud.panels[0];
    assert_eq!(hint.y1, size.y - 16.);
    assert_eq!(hint.y0, f.camera.unwrap().height);
    assert!(!key_line(&f, size).is_empty());
}

/// Windows from the smallest to one on a second screen.
const WINDOWS: [Point; 6] = [
    Point::new(240., 240.),
    Point::new(299., 240.),
    Point::new(340., 372.),
    Point::new(500., 300.),
    Point::new(760., 420.),
    Point::new(1400., 900.),
];

fn control(f: &Frame, wanted: Control) -> Option<&Part> {
    f.hud.controls.parts.iter().find(|p| p.control == wanted)
}

fn busy_state() -> Value {
    let mut s = quest_state();
    s["bundle"]["name"] = json!("Streets of Tarkov");
    s["raid"]["zone"] = json!("Warehouse 17 and harbour");
    s["raid"]["by"] = json!("near");
    s["player"]["y"] = json!(4);
    s["player"]["t"] = json!(NOW - 960_000);
    s["friends"] = json!([peer("b", "Ann", 20., 20.), peer("a", "Ana", 40., 40.)]);
    s
}

#[test]
fn controls_keep_apart_inside_every_window() {
    for size in WINDOWS {
        for raid in [false, true] {
            for party in [false, true] {
                let mut s = busy_state();
                s["status"]["party"]["on"] = json!(party);
                if !raid {
                    s["raid"] = Value::Null;
                }
                let f = frame(&mut view(&s, size.x, size.y), NOW);
                let c = &f.hud.controls;
                for (i, g) in c.groups.iter().enumerate() {
                    assert!(
                        g.x0 >= 6. && g.y0 >= 6. && g.x1 <= size.x - 6. && g.y1 <= size.y - 6.,
                        "{g:?} at {size:?}"
                    );
                    assert!(!c.groups[..i].iter().any(|b| b.overlaps(*g)), "{size:?}");
                }
                for (i, p) in c.parts.iter().enumerate() {
                    let r = p.rect;
                    for b in &c.parts[..i] {
                        let apart = !b.rect.expand(-0.001).overlaps(r);
                        assert!(apart, "{p:?} over {b:?} at {size:?}");
                    }
                    let inside = |g: &Rect| {
                        r.x0 >= g.x0 && r.x1 <= g.x1 + 0.001 && r.y0 >= g.y0 && r.y1 <= g.y1
                    };
                    assert!(
                        p.control == Control::Handle || c.groups.iter().any(inside),
                        "{p:?} at {size:?}"
                    );
                }
                // Whatever the names are, these stay within reach.
                for wanted in [
                    Control::Map,
                    Control::Settings,
                    Control::Follow,
                    Control::Age,
                ] {
                    assert!(control(&f, wanted).is_some(), "{wanted:?} at {size:?}");
                }
                assert_eq!(control(&f, Control::Clock).is_some(), raid);
                assert!(control(&f, Control::Handle).unwrap().rect.width() >= 27.9);
                assert!(f.hud.raid_info.is_none());
            }
        }
    }
}

#[test]
fn the_status_shortens_the_side_before_it_drops_the_floor_and_the_friends() {
    let mut s = busy_state();
    let status = |s: &Value, w: f64| {
        let f = frame(&mut view(s, w, 420.), NOW);
        let text = |c| control(&f, c).map_or("-".to_owned(), |p| p.text.clone());
        [
            Control::Floor,
            Control::Side,
            Control::Friends,
            Control::Age,
        ]
        .map(text)
    };
    let [floor, side, friends, age] = status(&s, 1400.);
    assert_eq!(floor, "Second");
    assert_eq!(side, "PvP · PMC · Warehouse 17 and harbour (likely)");
    assert_eq!((friends.as_str(), age.as_str()), ("2 friends", "16m ago"));
    let [floor, side, friends, age] = status(&s, 340.);
    assert_eq!(floor, "Second");
    assert!(side.starts_with("PMC") && side.ends_with('…'), "{side}");
    assert_eq!((friends.as_str(), age.as_str()), ("2 friends", "16m"));
    let [floor, side, friends, age] = status(&s, 240.);
    assert!(
        floor == "Second" && side.starts_with("PMC"),
        "{floor} {side}"
    );
    assert_eq!((friends.as_str(), age.as_str()), ("-", "16m"));
    s["raid"] = Value::Null;
    assert_eq!(status(&s, 340.)[1], "PvP");
}

#[test]
fn texts_markers_and_arrows_stay_clear_of_the_controls() {
    for size in WINDOWS {
        let mut s = crowded();
        s["settings"]["locked"] = json!(false);
        let f = frame(&mut view(&s, size.x, size.y), NOW);
        for m in &f.markers {
            for b in m.label.iter().chain(&m.edge) {
                assert!(
                    !f.hud.panels.iter().any(|p| p.overlaps(*b)),
                    "{} {b:?} at {size:?}",
                    m.id
                );
            }
        }
        // The hint, the arrival card and the strip with exits share the map with them.
        let mut hint = state();
        hint["player"] = Value::Null;
        let mut card = quest_state();
        card["route"] =
            json!({"key":"customs","live":true,"quests":[{"id":"t","in":true}],"stops":[]});
        for (s, shown) in [(hint, "hint"), (card, "card")] {
            let f = frame(&mut view(&s, size.x, size.y), NOW);
            assert_eq!(f.hud.hint.is_empty(), shown == "card");
            assert_eq!(f.hud.card.is_empty(), shown == "hint");
            for (i, p) in f.hud.panels.iter().enumerate() {
                assert!(p.x0 >= 0. && p.x1 <= size.x && p.y0 >= 0. && p.y1 <= size.y);
                assert!(
                    !f.hud.panels[..i].iter().any(|b| b.overlaps(*p)),
                    "{:?} at {size:?}",
                    f.hud.panels
                );
            }
        }
    }
}

#[test]
fn a_panel_hides_the_controls_under_it_and_leaves_the_rest() {
    let s = busy_state();
    let mut v = view(&s, 340., 372.);
    v.set_cover(Some(Rect::new(0., 0., 340., 372.)));
    let f = v.frame(NOW, true, None, measure);
    assert!(f.hud.controls.parts.is_empty() && f.hud.controls.groups.is_empty());
    v.set_cover(None);
    assert!(control(&frame(&mut v, NOW), Control::Lock).is_some());

    let beside = Rect::new(542., 8., 892., 592.);
    let mut v = view(&s, 900., 600.);
    v.set_cover(Some(beside));
    let f = frame(&mut v, NOW);
    assert!(f
        .hud
        .controls
        .parts
        .iter()
        .all(|p| !p.rect.overlaps(beside)));
    for (wanted, shown) in [
        (Control::Map, true),
        (Control::Handle, true),
        (Control::Floor, true),
        (Control::Lock, false),
        (Control::Settings, false),
        (Control::Follow, false),
    ] {
        assert_eq!(control(&f, wanted).is_some(), shown, "{wanted:?}");
    }
    for m in &f.markers {
        for b in m.label.iter().chain(&m.edge) {
            assert!(!beside.overlaps(*b), "{} {b:?}", m.id);
        }
    }
}

#[test]
fn a_marker_under_the_controls_neither_answers_nor_explains_itself() {
    let mut s = state();
    s["settings"]["follow"] = json!(false);
    s["bundle"]["bosses"] = json!([{"x":0,"z":0,"boss":"Boss","who":[{"chance":30}]}]);
    let mut v = view(&s, 340., 372.);
    let f = frame(&mut v, NOW);
    let boss = marker(&f, "boss:0").center;
    assert!(f.hit(boss).is_some());
    let button = control(&f, Control::Settings).unwrap().rect.center();
    let handle = control(&f, Control::Handle).unwrap().rect.center();
    for target in [button, handle] {
        let at = marker(&frame(&mut v, NOW), "boss:0").center;
        v.pan_start(at);
        v.pan_to(target, NOW);
        v.pan_end();
        let f = v.frame(NOW, false, Some(target), measure);
        let boss = marker(&f, "boss:0").center;
        assert!(boss.distance(target) < 1., "{boss:?} {target:?}");
        assert!(f.hits.iter().any(|h| h.rect.contains(target)));
        assert!(f.hit(target).is_none() && f.tooltip.is_empty());
    }
}

#[test]
fn corners_bend_as_a_squircle_and_cut_off_as_much_as_a_circle() {
    let rect = Rect::new(10., 20., 90., 52.);
    let radius = 8.;
    let points = squircle(rect, radius).unwrap();
    // More would leave the cache of the renderer.
    assert_eq!(points.len(), 40);
    for p in &points {
        assert!(rect.expand(1e-9).contains(*p));
        for q in [
            Point::new(rect.x0 + rect.x1 - p.x, p.y),
            Point::new(p.x, rect.y0 + rect.y1 - p.y),
        ] {
            assert!(points.iter().any(|r| r.distance(q) < 1e-9), "{q:?}");
        }
    }
    // It never turns back, so that the outline has no kinks.
    for i in 0..points.len() {
        let [a, b, c] = [0, 1, 2].map(|n| points[(i + n) % points.len()]);
        let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
        assert!(cross > -1e-9, "{a:?} {b:?} {c:?}");
    }
    let corner = Point::new(rect.x1, rect.y0);
    let nearest = |points: &[Point]| {
        points
            .windows(2)
            .map(|w| Point::new((w[0].x + w[1].x) / 2., (w[0].y + w[1].y) / 2.))
            .map(|p| p.distance(corner))
            .fold(f64::INFINITY, f64::min)
    };
    let circle = radius * (2_f64.sqrt() - 1.);
    assert!((nearest(&points) - circle).abs() < 0.15);
    // The bend starts sooner than that of the circle.
    let start = points.iter().filter(|p| p.y == rect.y0).map(|p| p.x);
    close(start.fold(0., f64::max), rect.x1 - 1.84 * radius);

    // The sides of a full one meet in their middle.
    let button = Rect::new(0., 0., 28., 28.);
    let full = squircle(button, full_corner(28.)).unwrap();
    assert!(full.iter().any(|p| p.distance(Point::new(14., 0.)) < 1e-9));
    for (shape, radius) in [
        (button, 0.),
        (button, 14.),
        (Rect::new(0., 0., 32., 18.), 9.),
    ] {
        assert!(squircle(shape, radius).is_none());
    }
}
