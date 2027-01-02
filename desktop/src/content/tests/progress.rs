use super::*;
use crate::content::progress::{Evidence, Progress};

fn zone(x: i32, z: i32, half: f64, y: f64) -> Value {
    let (a, b) = (x as f64, z as f64);
    json!({"x":x,"y":y,"z":z,"top":y+2.5,"bottom":y-0.5,
        "outline":[[a-half,b-half],[a+half,b-half],[a+half,b+half],[a-half,b+half]]})
}

fn fix(x: f64, z: f64, t: i64) -> Value {
    json!({"x":x,"z":z,"y":0,"t":t,"slack":0,"real":true})
}

fn leg(points: &[Value]) -> Value {
    json!({"trusted":true,"watched":true,"err":0,"points":points})
}

fn still(x: f64, z: f64, t0: i64, t1: i64) -> Value {
    leg(&[fix(x, z, t0), fix(x, z, t1)])
}

fn evidence(p: &mut Progress, objs: &Value, leg: &Value) -> Vec<(String, Evidence, i64)> {
    p.leg(leg, array(objs).iter())
        .into_iter()
        .map(|e| (e.id.to_owned(), e.how, e.t))
        .collect()
}

#[test]
fn visits_use_depth_height_and_trusted_samples() {
    let objs = json!([
        {"id":"v","type":"visit","points":[zone(100,100,4.0,0.0)]},
        {"id":"up","type":"visit","points":[zone(100,100,4.0,8.0)]}
    ]);
    let mut p = Progress::default();
    assert!(evidence(&mut p, &objs, &leg(&[fix(106.0, 100.0, 1000)])).is_empty());
    assert_eq!(
        evidence(&mut p, &objs, &leg(&[fix(101.0, 99.0, 2000)])),
        [("v".into(), Evidence::Visited, 2000)]
    );
    let uncertain = json!({"real":false,"slack":4.5,"x":100,"y":0,"z":100,"t":2050});
    assert_eq!(
        evidence(&mut p, &objs, &leg(std::slice::from_ref(&uncertain))),
        [("v".into(), Evidence::Checked("100:100".into()), 2050)]
    );
    let mut untrusted = leg(&[uncertain.clone(), uncertain.clone()]);
    untrusted["trusted"] = false.into();
    assert!(evidence(&mut p, &objs, &untrusted).is_empty());
    assert_eq!(
        evidence(&mut p, &objs, &leg(&[uncertain, fix(100.0, 100.0, 2150)])),
        [("v".into(), Evidence::Visited, 2150)]
    );
}

#[test]
fn standing_as_long_as_planting_takes_only_checks_the_place() {
    for kind in ["plantItem", "plantQuestItem"] {
        let objs = json!([
            {"id":"known","type":kind,"points":[zone(0,0,1.5,0.0)],"plantTime":30},
            {"id":"missing","type":kind,"points":[zone(0,0,1.5,0.0)]}
        ]);
        let mut p = Progress::default();
        for start in [0, 10_000] {
            assert!(evidence(&mut p, &objs, &still(0.5, 0.0, start, start + 10_000)).is_empty());
        }
        assert_eq!(
            evidence(&mut p, &objs, &still(0.5, 0.0, 20_000, 30_000)),
            [
                ("known".into(), Evidence::Checked("0:0".into()), 30_000),
                ("missing".into(), Evidence::Checked("0:0".into()), 30_000)
            ]
        );
    }
}

#[test]
fn waiting_in_a_beacon_zone_does_not_mark_it() {
    let objs = json!([{"id":"third","type":"mark","plantTime":10,"points":[zone(0,0,1.5,0.0)]}]);
    assert!(evidence(&mut Progress::default(), &objs, &still(0.5, 0.0, 0, 35_000)).is_empty());
}

#[test]
fn movement_unwatched_keys_and_large_errors_break_standing_time() {
    let objs = json!([{"id":"p","type":"plantItem","plantTime":30,"points":[zone(0,0,1.5,0.0)]}]);
    let mut p = Progress::default();
    assert!(evidence(&mut p, &objs, &still(0.5, 0.0, 0, 20_000)).is_empty());
    let moved = leg(&[
        fix(0.5, 0.0, 20_000),
        fix(1.0, 0.0, 20_200),
        fix(0.5, 0.0, 20_400),
        fix(0.5, 0.0, 30_000),
    ]);
    assert!(evidence(&mut p, &objs, &moved).is_empty());
    assert!(evidence(&mut p, &objs, &still(0.5, 0.0, 30_000, 40_000)).is_empty());
    assert_eq!(
        evidence(&mut p, &objs, &still(0.5, 0.0, 40_000, 51_000)),
        [("p".into(), Evidence::Checked("0:0".into()), 51_000)]
    );
    for (field, val) in [("watched", json!(false)), ("err", json!(2.0))] {
        let mut input = still(0.0, 0.0, 51_000, 111_000);
        input[field] = val;
        assert!(evidence(&mut p, &objs, &input).is_empty());
        assert!(evidence(&mut p, &objs, &still(0.0, 0.0, 111_000, 112_000)).is_empty());
    }
    p.reset();
    assert!(evidence(&mut p, &objs, &still(0.0, 0.0, 112_000, 141_000)).is_empty());
}

#[test]
fn item_pickups_mark_the_nearby_place_only_after_stopping() {
    let objs = json!([{"id":"i","type":"findQuestItem","points":[
        {"x":10,"y":0,"z":10},{"x":10,"y":5,"z":11},{"x":80,"y":0,"z":10}
    ]}]);
    let mut p = Progress::default();
    assert!(evidence(&mut p, &objs, &still(11.0, 10.0, 0, 400)).is_empty());
    assert_eq!(
        evidence(&mut p, &objs, &still(11.0, 10.0, 1000, 4000)),
        [("i".into(), Evidence::Checked("10:10".into()), 1000)]
    );
    assert!(evidence(&mut p, &objs, &still(40.0, 10.0, 5000, 9000)).is_empty());
    let mut far = still(81.0, 10.0, 10_000, 12_000);
    far["points"][0]["slack"] = 2.into();
    assert!(evidence(&mut p, &objs, &far).is_empty());
}

#[test]
fn untick_rejects_old_evidence_and_unobservable_objectives_are_untouched() {
    let point = json!({"x":0,"z":0});
    let objs = json!([
        {"id":"v","type":"visit","points":[point]},
        {"id":"s","type":"shoot","points":[point]},
        {"id":"g","type":"giveItem","points":[]}
    ]);
    let mut p = Progress::default();
    p.forget("v", 5000);
    for t in [4000, 5000] {
        assert!(evidence(&mut p, &objs, &leg(&[fix(1.0, 0.0, t)])).is_empty());
    }
    assert!(evidence(&mut p, &objs, &leg(&[fix(2.1, 0.0, 5500)])).is_empty());
    assert_eq!(
        evidence(&mut p, &objs, &leg(&[fix(1.0, 0.0, 6000)])),
        [("v".into(), Evidence::Visited, 6000)]
    );
}
