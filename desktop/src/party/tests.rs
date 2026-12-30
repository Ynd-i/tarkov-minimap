//! Synthetic equivalents of test/party.test.js. No test creates a public connection.
use super::*;
use std::collections::HashSet;
use std::sync::LazyLock;

const PLAIN: &str = "ABCDEFGHJKMN";
const T: i64 = 1_700_000_000_000;
static KEY: LazyLock<wire::Key> = LazyLock::new(|| wire::Key::derive(PLAIN).unwrap());

fn group(name: &str) -> Group {
    Group::new(KEY.clone(), name.to_owned()).unwrap()
}

fn here() -> Value {
    json!({"map":"woods","x":10.04,"y":1.26,"z":-20.5,"yaw":370,"r":3.4,"inRaid":true})
}

fn send(group: &mut Group, t: i64, bye: bool) -> Vec<u8> {
    let mut payload = vec![];
    group.publish(t, bye, |bytes| {
        payload.extend_from_slice(bytes);
        true
    });
    assert!(!payload.is_empty());
    payload
}

fn receive(group: &mut Group, message: Value, t: i64) -> Change {
    group.receive(&mut KEY.seal(&message).unwrap(), t)
}

fn report(n: i64, t: i64, x: i64) -> Value {
    json!({"v":1,"i":"ann","n":n,"t":t,"a":"Ann","g":1,"m":"woods","p":[x,0,0],"h":0,"r":1})
}

#[test]
fn invitations_and_actions_match_saved_settings() {
    let mut codes = HashSet::new();
    for _ in 0..200 {
        let code = wire::new_code().unwrap();
        assert_eq!(code.len(), 14);
        assert!(code.split('-').all(|section| section.len() == 4));
        assert!(!code.contains(['0', '1', 'O', 'I', 'L']));
        assert_eq!(
            wire::normalize_code(&code.to_lowercase()),
            Some(code.clone())
        );
        assert!(codes.insert(code));
    }
    for raw in [
        "abcd-efgh-jkmn",
        " abcd efgh jkmn ",
        PLAIN,
        "ab-cdef-ghjk-mn",
        "a_bc.de\tfgh-jkmn",
    ] {
        assert_eq!(wire::normalize_code(raw).as_deref(), Some("ABCD-EFGH-JKMN"));
    }
    for raw in [
        "",
        "ABCDEFGHJKM",
        "ABCDEFGHJKMNP",
        "ABCDEFGHJKM0",
        "ABCDEFGHJKML",
        "ABCDEFGHJKMO",
    ] {
        assert!(wire::normalize_code(raw).is_none());
    }
    let mut party = Party::default();
    let mut cfg = Value::Null;
    assert!(party.start(&mut cfg));
    assert!(party.active.is_none());
    cfg["code"] = json!("broken");
    assert!(!party.start(&mut cfg));
    assert_eq!(cfg["code"], "");
    assert_eq!(
        party.action(&mut cfg, "name", "  Bob the very long named one  "),
        json!({"ok":true,"code":""})
    );
    assert_eq!(cfg["name"], "Bob the very lon");
    assert_eq!(wire::display_name("   "), "Friend");
    assert_eq!(wire::name("12345678901234🎯X"), "12345678901234🎯");
    assert_eq!(party.action(&mut cfg, "ignored", ""), json!({"ok":false}));
    Party::configure(&mut cfg, "new", "").unwrap();
    assert!(wire::normalize_code(cfg["code"].as_str().unwrap()).is_some());
    Party::configure(&mut cfg, "join", "abcd efgh jkmn").unwrap();
    assert_eq!(cfg["code"], "ABCD-EFGH-JKMN");
    assert_eq!(
        party.action(&mut cfg, "join", "bad"),
        json!({"ok":false,"why":"code"})
    );
    assert_eq!(cfg["code"], "ABCD-EFGH-JKMN");
    assert_eq!(
        party.action(&mut cfg, "leave", ""),
        json!({"ok":true,"code":""})
    );
    assert!(party.active.is_none());
    assert_eq!(
        party.status(),
        json!({"on":false,"code":"","available":true})
    );
    party.update(&here());
    assert_eq!(party.peers(T), json!([]));
}

#[test]
fn opens_node_v1_fixture_and_rejects_changes_or_other_codes() {
    // Produced by src/party.js seal(keyOf('ABCDEFGHJKMN'), expected).
    let hex = concat!(
        "385ec02bca5b2ab4b7da2056e9c3bdc21892fe5fb2ebf873235267daeb79b50f",
        "5e1429e70f449568c98d72c411f4230b4ca8bb1f68625ae7e6bb792c8ff93b80",
        "428e75a5a0eb4daa4c40e15329ef189daea441c3d8f2a2ee363d0722665d88b5",
        "6a77c8caf5f2524ddc15777e1b9eb24dd0d4af3c376210f3db056c4af3c5a47a",
        "a77992e8c076a81980887fdfc70469b4077c0a"
    );
    let mut data: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|pos| u8::from_str_radix(&hex[pos..pos + 2], 16).unwrap())
        .collect();
    let expected = json!({"v":1,"i":"1234abcd","n":7,"t":T,"a":"Ann","g":1,"m":"woods","p":[10,1.3,-20.5],"h":10,"r":3,"s":[3,-1.5]});
    assert_eq!(wire::topic(PLAIN), "tkmm/ed3a9a476110d4415d8a109fa634cf42");
    assert_ne!(wire::topic(PLAIN), wire::topic("ABCDEFGHJKMP"));
    assert!(!data.windows(3).any(|s| s == b"Ann"));
    assert_eq!(KEY.open(&mut data), Some(expected.clone()));
    let sealed = KEY.seal(&expected).unwrap();
    assert_eq!(
        sealed.len(),
        serde_json::to_vec(&expected).unwrap().len() + 28
    );
    assert_ne!(sealed, KEY.seal(&expected).unwrap());
    assert_eq!(KEY.open(&mut sealed.clone()), Some(expected));
    let other = wire::Key::derive("ABCDEFGHJKMP").unwrap();
    assert!(other.open(&mut sealed.clone()).is_none());
    for place in [0, 14, sealed.len() - 1] {
        let mut changed = sealed.clone();
        changed[place] ^= 1;
        assert!(KEY.open(&mut changed).is_none());
    }
    assert!(KEY.open(&mut [0; 15]).is_none());
}

#[test]
fn mqtt_framing_qos_and_length_limits() {
    assert_eq!(
        mqtt::connect("ab"),
        [0x10, 14, 0, 4, 77, 81, 84, 84, 4, 2, 0, 30, 0, 2, 97, 98]
    );
    assert_eq!(
        mqtt::subscribe("t/x"),
        [0x82, 8, 0, 1, 0, 3, 116, 47, 120, 0]
    );
    assert_eq!(mqtt::publish("t", &[9, 8]), [0x30, 5, 0, 1, 116, 9, 8]);
    assert_eq!(mqtt::PING, [0xc0, 0]);
    assert_eq!(mqtt::DISCONNECT, [0xe0, 0]);
    let big = mqtt::publish("t", &[1; 200]);
    assert_eq!((&big[1..3], big.len()), (&[0xcb, 1][..], 206));
    let huge = mqtt::publish("t", &vec![1; 16390]);
    assert_eq!((&huge[1..4], huge.len()), (&[0x89, 0x80, 1][..], 16397));
    let one = mqtt::publish("room", &[7; 300]);
    let two = mqtt::publish("room", b"hi");
    let mut reader = mqtt::Reader::default();
    for fragment in [&one[..1], &one[1..2], &one[2..150]] {
        assert!(reader.push(fragment).unwrap().is_empty());
    }
    let out = reader.push(&[&one[150..], &two, &[0xc0]].concat()).unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].payload("room"), Some(&[7; 300][..]));
    assert_eq!(out[1].payload("room"), Some(&b"hi"[..]));
    assert!(out[0].payload("wrong").is_none());
    assert_eq!(reader.push(&[0]).unwrap()[0].first, 0xc0);
    let mut total = 0;
    for byte in one.iter().chain(&two) {
        total += reader.push(&[*byte]).unwrap().len();
    }
    assert_eq!(total, 2);
    assert_eq!(
        reader.push(&[0x32, 7, 0, 1, 116, 0, 5, 9, 8]).unwrap()[0].payload("t"),
        Some(&[9, 8][..])
    );
    for bad in [
        &[0x30, 0xff, 0xff, 0xff, 0xff, 0xff][..],
        &[0x30, 0x81, 0x80, 4],
    ] {
        assert!(mqtt::Reader::default().push(bad).is_none());
    }
    assert!(
        mqtt::Reader::default().push(&[0x32, 3, 0, 1, 116]).unwrap()[0]
            .payload("t")
            .is_none()
    );
}

#[test]
fn rounding_and_diagonal_distance_match_the_legacy_sender() {
    let position = |value| json!(Position::clean(&value));
    assert_eq!(
        position(here()),
        json!({"map":"woods","x":10.0,"y":1.3,"z":-20.5,"yaw":10.0,"vx":null,"vz":null,"r":3.0,"inRaid":true})
    );
    let spot = position(json!({"x":-1.25,"z":1.25,"vx":1.234,"vz":-5.06,"r":-1,"yaw":-0.4}));
    assert_eq!(
        [
            &spot["x"],
            &spot["z"],
            &spot["vx"],
            &spot["vz"],
            &spot["r"],
            &spot["yaw"]
        ],
        [-1.2, 1.3, 1.2, -5.1, 0., 360.]
    );
    let missing = position(json!({"x":0,"yaw":20,"r":1,"vx":1,"vz":1}));
    assert_eq!(missing, position(Value::Null));
    let mut g = group("Ann");
    g.update(Position::clean(&json!({"x":0,"z":0,"yaw":359})));
    send(&mut g, T, false);
    g.update(Position::clean(&json!({"x":0.3,"z":0.3,"yaw":0})));
    assert!(!g.due(T + 50));
    // A diagonal displacement under half a metre can still require an urgent correction.
    assert!(g.due(T + 100));
    g.update(Position::clean(&json!({"x":0,"z":0,"yaw":2})));
    assert!(!g.due(T + 100));
    assert!(g.due(T + 500));
}

#[test]
fn movement_steady_walk_urgent_changes_and_idle_heartbeat() {
    let run = json!({"map":"woods","x":0,"z":0,"yaw":90,"vx":6.5,"vz":0,"inRaid":true});
    for next in [
        json!({"vx":0}),
        json!({"vx":3}),
        json!({"yaw":100}),
        json!({"vx":0,"vz":6.5}),
        json!({"x":12}),
        json!({"inRaid":false}),
    ] {
        let mut g = group("Ann");
        g.update(Position::clean(&run));
        send(&mut g, T, false);
        let mut change = run.clone();
        change["x"] = json!(0.3);
        change
            .as_object_mut()
            .unwrap()
            .extend(next.as_object().unwrap().clone());
        g.update(Position::clean(&change));
        assert!(!g.due(T + 50));
        assert!(g.due(T + 100));
    }
    let mut g = group("Ann");
    let mut p = run;
    g.update(Position::clean(&p));
    send(&mut g, T, false);
    let mut count = 0;
    for elapsed in (50..=5000).step_by(50) {
        p["x"] = json!(6.5 * elapsed as f64 / 1000.);
        g.update(Position::clean(&p));
        if g.due(T + elapsed) {
            send(&mut g, T + elapsed, false);
            count += 1;
        }
    }
    assert_eq!(count, 10);
    p["vx"] = json!(0);
    g.update(Position::clean(&p));
    assert!(g.due(T + 5100));
    g.publish(T + 5100, false, |_| false);
    assert!(g.due(T + 5100), "busy relay did not mark a fix as sent");
    send(&mut g, T + 5100, false);
    assert!(!g.due(T + 10099));
    assert!(g.due(T + 10100));
    assert!(g.due(T - 1));
    let mut count = 0;
    for elapsed in (50..=10_000).step_by(50) {
        p["x"] = json!((elapsed * 7) % 90);
        p["yaw"] = json!(elapsed % 360);
        g.update(Position::clean(&p));
        if g.due(T + 5100 + elapsed) {
            send(&mut g, T + 5100 + elapsed, false);
            count += 1;
        }
    }
    assert!(count <= 100);
}

#[test]
fn a_raid_without_a_fix_reports_the_map_without_a_phantom_dot() {
    let mut ann = group("Ann");
    let mut bob = group("Bob");
    ann.update(Position::clean(&json!({"map":"woods", "inRaid":true})));
    assert_eq!(
        bob.receive(&mut send(&mut ann, T, false), T),
        Change::Visible
    );
    let waiting = &bob.snapshot()[0];
    assert_eq!(waiting["map"], "woods");
    assert_eq!(waiting["inRaid"], true);
    assert!(waiting["x"].is_null() && waiting["z"].is_null());

    ann.update(Position::clean(&here()));
    assert_eq!(
        bob.receive(&mut send(&mut ann, T + 100, false), T + 100),
        Change::Visible
    );
    assert_eq!(bob.snapshot()[0]["x"], 10.);
    assert_eq!(bob.snapshot().len(), 1);
}

#[test]
fn a_session_has_a_fresh_identity_and_relay_echoes_never_draw_self() {
    let mut ann = group("Ann");
    let mut bob = group("Bob");
    let mut first = send(&mut ann, T, false);
    let first_id = KEY.open(&mut first.clone()).unwrap()["i"].clone();
    let mut other = send(&mut group("Ann"), T, false);
    assert_ne!(first_id, KEY.open(&mut other).unwrap()["i"]);
    assert_eq!(bob.receive(&mut first.clone(), T), Change::Visible);
    assert_eq!(bob.snapshot()[0]["name"], "Ann");
    assert!(bob.snapshot()[0]["x"].is_null());
    assert_eq!(bob.snapshot()[0]["inRaid"], false);
    ann.receive(&mut first.clone(), T + 100);
    ann.receive(&mut first, T + 300);
    assert_eq!(ann.delay(), Some(100));
    assert!(ann.snapshot().is_empty());
    ann.update(Position::clean(&here()));
    let mut data = send(&mut ann, T + 100, false);
    assert_eq!(bob.receive(&mut data.clone(), T + 100), Change::Visible);
    assert_eq!(bob.receive(&mut data.clone(), T + 200), Change::None);
    assert_eq!(bob.receive(&mut data.clone(), T + 300), Change::None);
    assert_eq!(bob.snapshot().len(), 1);
    let p = &bob.snapshot()[0];
    assert_eq!(p["x"], 10.);
    assert_eq!(p["seen"], T + 100);
    assert_eq!(p["at"], T + 50);
    ann.receive(&mut data, T + 400);
    assert_eq!(ann.delay(), Some(120));
    let mut beat = send(&mut ann, T + 5100, false);
    assert_eq!(bob.receive(&mut beat, T + 5100), Change::Heard);
    assert_eq!(bob.snapshot()[0]["seen"], T + 5100);
    assert!(!bob.expire(T + 65100));
    assert!(bob.expire(T + 65101));
    assert!(bob.snapshot().is_empty());
    assert_eq!(
        bob.receive(&mut send(&mut ann, T + 65200, false), T + 65200),
        Change::Visible
    );
    let mut bye = send(&mut ann, T + 65300, true);
    let msg = KEY.open(&mut bye.clone()).unwrap();
    assert!(msg.get("p").is_none() && msg.get("m").is_none());
    assert_eq!(bob.receive(&mut bye, T + 65300), Change::Visible);
    assert!(bob.snapshot().is_empty());
}

#[test]
fn speed_is_optional_and_delay_uses_the_fastest_sample() {
    let mut bob = group("Bob");
    let mut echo = send(&mut bob, T, false);
    bob.receive(&mut echo, T);
    assert_eq!(bob.delay(), Some(0));
    let mut base = report(1, T, 5);
    base["s"] = json!([3, -1.5]);
    receive(&mut bob, base, T);
    assert_eq!(bob.snapshot()[0]["vx"], 3.);
    assert_eq!(bob.snapshot()[0]["vz"], -1.5);
    assert_eq!(bob.snapshot()[0]["at"], T);
    for (i, speed) in [
        Value::Null,
        json!([12, 0]),
        json!([900, 0]),
        json!("fast"),
        json!([1]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut msg = report(i as i64 + 2, T, 5);
        msg["s"] = speed;
        receive(&mut bob, msg, T + 300);
        let p = &bob.snapshot()[0];
        assert_eq!(p["at"], T);
        assert!(p["vx"].is_null() && p["vz"].is_null());
    }
}

#[test]
fn expired_peers_cannot_be_revived_by_old_copies() {
    let mut g = group("Bob");
    receive(&mut g, report(5, T, 1), T);
    let removed = T + 60_001;
    assert!(g.expire(removed));
    assert_eq!(
        receive(&mut g, report(4, removed, 2), removed),
        Change::None
    );
    let later = removed + 600_000;
    g.expire(later);
    assert_eq!(receive(&mut g, report(5, later, 3), later), Change::None);
    g.expire(later + 1);
    assert_eq!(
        receive(&mut g, report(1, later, 4), later + 1),
        Change::Visible
    );
}

#[test]
fn clock_offset_age_replays_and_malformed_messages() {
    let mut bob = group("Bob");
    let offset = -180_000;
    receive(&mut bob, report(1, T + offset, 1), T);
    receive(&mut bob, report(2, T + offset + 2000, 2), T + 2000);
    let now = T + 32000;
    let stamp = now + offset;
    for ignored in [
        report(1, stamp, 99),
        report(2, stamp, 99),
        report(3, stamp - 20_500, 3),
        json!({"v":2,"i":"zed","n":1,"t":now}),
        json!({"v":1,"i":"zed","n":0,"t":now}),
        json!({"v":1,"i":"zed","n":1}),
        json!({"v":1,"i":"zed","n":1.5,"t":now}),
        json!({"v":1,"i":"x".repeat(33),"n":1,"t":now}),
        json!([1, 2, 3]),
    ] {
        assert_eq!(receive(&mut bob, ignored, now), Change::None);
    }
    assert_eq!(bob.snapshot().len(), 1);
    assert_eq!(bob.snapshot()[0]["x"], 2.);
    receive(&mut bob, report(4, stamp - 1000, 4), now);
    assert_eq!(bob.snapshot()[0]["x"], 4.);
    let mut invalid = report(5, stamp, 0);
    invalid["p"][0] = json!("east");
    receive(&mut bob, invalid, now);
    assert!(bob.snapshot()[0]["x"].is_null());
    let mut bye = report(6, stamp, 0);
    bye["bye"] = json!(1);
    receive(&mut bob, bye, now);
    receive(&mut bob, report(4, stamp, 4), now);
    assert!(bob.snapshot().is_empty());
    receive(&mut bob, report(7, stamp, 7), now);
    assert_eq!(bob.snapshot()[0]["x"], 7.);
    assert!(!bob.clock_off);
    let mut far = report(1, now - 321000, 1);
    far["i"] = json!("carl");
    assert_eq!(receive(&mut bob, far.clone(), now), Change::Visible);
    assert_eq!(receive(&mut bob, far, now), Change::None);
    assert!(bob.clock_off);
    assert_eq!(bob.snapshot().len(), 1);
}

#[tokio::test]
async fn worker_fanout_status_refresh_rejoin_and_shutdown_are_local() {
    let group = group("Ann");
    time::timeout(Duration::from_secs(3), async {
        let (local,positions) = watch::channel(Position::default());
        let (reports,view) = watch::channel(View {
            links:[State::Connecting;3], clock:false, delay:None, peers:vec![]
        });
        let mut changes = view.clone();
        let mut party = Party {
            active: Some(Active {
                code:"ABCD-EFGH-JKMN".into(), name:"Ann".into(), local, view,
                refreshed:Instant::now()
            }),
            ..Party::default()
        };
        let (events,inbox) = mpsc::channel(16);
        let writers = std::array::from_fn(|_| watch::channel(None).0);
        let mut relays = writers.each_ref().map(watch::Sender::subscribe);
        party.update(&here());
        let task = tokio::spawn(share(group,positions,reports,inbox,writers));
        for i in 0..3 {
            events.send(Event::Link(i,State::Open)).await.unwrap();
        }
        drop(changes.wait_for(|v| v.links == [State::Open;3]).await.unwrap());
        let latest = relays.each_mut().map(|r| r.borrow_and_update().clone().unwrap());
        assert_eq!(latest[0],latest[1]);
        assert_eq!(latest[1],latest[2]);
        let msg = KEY.open(&mut latest[0].clone()).unwrap();
        assert_eq!(msg["n"],3);
        assert_eq!(msg["m"],"woods");
        assert_eq!(msg["p"][0],10.);
        assert!(party.poll());
        assert!(!party.poll());
        assert_eq!(party.status(),json!({"on":true,"code":"ABCD-EFGH-JKMN","name":"Ann","open":3,"relays":3,"clock":false,"delay":null}));
        let bob = KEY.seal(&report(1,now_ms(),4)).unwrap();
        for _ in 0..3 {
            events.send(Event::Payload(bob.clone())).await.unwrap();
        }
        drop(changes.wait_for(|v| !v.peers.is_empty()).await.unwrap());
        assert!(party.poll());
        let peers = party.peers(now_ms());
        assert_eq!(peers.as_array().unwrap().len(),1);
        let seen = peers[0]["seen"].as_i64().unwrap();
        assert_eq!(party.peers(seen+999)[0]["age"],999);
        assert_eq!(party.peers(seen-1)[0]["age"],0);
        party.active.as_mut().unwrap().refreshed = Instant::now()-REFRESH;
        assert!(party.poll());
        for i in 0..3 {
            events.send(Event::Link(i,State::Closed)).await.unwrap();
        }
        drop(changes.wait_for(|v| v.links == [State::Closed;3]).await.unwrap());
        assert_eq!(party.status()["open"],0);
        // Even a stale caller's coordinates cannot escape when the character is out of raid.
        party.update(&json!({"map":"woods","x":1,"z":2,"inRaid":false,"account":"private"}));
        events.send(Event::Link(2,State::Open)).await.unwrap();
        relays[2].changed().await.unwrap();
        assert_eq!(party.status()["open"],1);
        let outside = KEY.open(&mut relays[2].borrow_and_update().clone().unwrap()).unwrap();
        assert_eq!(outside["g"],0);
        for key in ["p","m","h","r","s","account"] {
            assert!(outside.get(key).is_none());
        }
        assert!(!relays[0].has_changed().unwrap() && !relays[1].has_changed().unwrap());
        drop(changes);
        party.leave();
        task.await.unwrap();
        assert!(party.poll());
        assert_eq!(party.status()["on"],false);
        assert_eq!(party.peers(now_ms()),json!([]));
        relays[2].changed().await.unwrap();
        let goodbye = KEY.open(&mut relays[2].borrow_and_update().clone().unwrap()).unwrap();
        assert_eq!(goodbye["bye"],1);
        for mut relay in relays {
            assert!(relay.changed().await.is_err());
        }
    }).await.expect("worker did not shut down");
}
