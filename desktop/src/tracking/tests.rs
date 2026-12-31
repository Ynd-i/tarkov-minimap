use super::tgeo::tests::Fixture;
use super::*;
use std::fs;

const FORWARD: u32 = 1;
const BACK: u32 = 2;
const LEFT: u32 = 4;
const RIGHT: u32 = 8;
const SHIFT: u32 = 16;
const DUCK: u32 = 32;
const PRONE: u32 = 64;
const SLOW: u32 = 128;
const JUMP: u32 = 256;
const AIM: u32 = 2048;
const HANDS: u32 = 4096;
const RUN: u32 = FORWARD | SHIFT;

fn fix(t: i64, x: f64, z: f64) -> Fix {
    Fix { x, y: 0.0, z, t }
}
fn shot(m: &mut Tracker, at: i64, yaw: f64, x: f64, z: f64, lag: i64) -> Correction {
    m.screenshot(
        fix(at + lag, x, z),
        quat_of_yaw(yaw),
        lag,
        false,
        true,
        at + lag,
    )
}

pub(super) fn controls(toggle: bool) -> Controls {
    Controls::from_json(&json!({
        "MouseSensitivity":0.7,"MouseAimingSensitivity":0.5,
        "keyBindings":[
            {"keyName":"Sprint","pressType":if toggle {"Press"} else {"Continuous"}},
            {"keyName":"Duck","pressType":"Release"},{"keyName":"Prone","pressType":"Release"},
            {"keyName":"Walk","pressType":"Press"},{"keyName":"Aim","pressType":"Press"},
            {"keyName":"Jump","pressType":"Release"}
        ]
    }))
    .unwrap()
}

fn tracker(saved: &Value, toggle: bool) -> Tracker {
    let dir = Fixture::new();
    let mut m = Tracker::new(saved, &dir.0, &dir.0.join("client.exe"));
    m.set_controls(&controls(toggle));
    m
}

fn setup(toggle: bool) -> Tracker {
    let mut m = tracker(
        &json!({"facing":{"k":0.1},"motion":{"walk":3,"sprint":6}}),
        toggle,
    );
    shot(&mut m, 0, 0.0, 0.0, 0.0, 0);
    m
}

fn manual(toggle: bool, wall: f64) -> Tracker {
    let dir = Fixture::new();
    let bounds = json!({"maps":{"test":[{"x1":-2,"x2":2,"y1":0,"y2":2,"z1":wall,"z2":wall+0.1}]}});
    fs::write(dir.0.join("collisions.json"), bounds.to_string()).unwrap();
    let mut m = Tracker::new(
        &json!({"facing":{"k":0.1}}),
        &dir.0,
        &dir.0.join("client.exe"),
    );
    m.set_controls(&controls(toggle));
    m.set_map("test", None);
    shot(&mut m, 0, 0.0, 0.0, 0.0, 0);
    m
}

fn height_shot(m: &mut Tracker, at: i64, z: f64, lag: i64, ground: bool) -> Correction {
    let p = Fix {
        y: if ground { 0.0 } else { 4.0 },
        ..fix(at + lag, 0.0, z)
    };
    m.screenshot(p, quat_of_yaw(0.0), lag, false, true, p.t)
}

#[test]
fn partial_steps_and_late_turns_restore_capture_time() {
    let mut m = setup(false);
    m.keys(FORWARD, 0, false);
    m.tick(800);
    let c = shot(&mut m, 250, 90.0, 0.0, 0.75, 550);
    let check = c.check.unwrap();
    near(check.err.unwrap(), 0.0);
    near(check.moved, 0.75);
    near(check.parts.speed, 0.75 * 0.07);
    near(c.estimate.unwrap().x, 1.65);
    near(c.estimate.unwrap().z, 0.75);
    let c = shot(&mut m, 500, 90.0, 0.75, 0.75, 400);
    near(c.check.unwrap().err.unwrap(), 0.0);
    near(c.estimate.unwrap().x, 1.65);

    let mut m = setup(false);
    m.keys(FORWARD, 0, false);
    m.turn(900.0, 600);
    m.tick(900);
    let c = shot(&mut m, 300, 90.0, 0.0, 0.9, 600);
    near(c.turn.unwrap().off, 90.0);
    near(c.check.unwrap().err.unwrap(), 0.0);
    near(c.estimate.unwrap().x, 0.9);
    near(c.estimate.unwrap().z, 0.0);
    near(m.yaw().unwrap(), -180.0);
}

#[test]
fn first_photo_recovers_blind_steps_and_history_gaps_increase_doubt() {
    let mut m = tracker(&json!({}), false);
    m.keys(FORWARD, 0, false);
    assert!(m.tick(500).is_none());
    let c = shot(&mut m, 200, 90.0, 1.0, 2.0, 300);
    near(c.estimate.unwrap().x, 1.9);
    near(c.estimate.unwrap().parts.blind, 0.0);
    m.turn(500.0, 600);
    assert_eq!(m.heading(), None);
    near(m.doubt(), 180.0);
    let e = m.tick(1000).unwrap();
    near(e.parts.blind, 1.2);
    let e = m.tick(61000).unwrap();
    near(e.parts.blind, 181.2);
    assert!(m
        .game_position(fix(500, 1.0, 1.0), "Run", None, true, 61000)
        .is_none());
    assert!(m.estimate().unwrap().r > 100.0);
}

#[test]
fn log_confirmation_replays_only_the_later_part_and_honors_a_newer_tap() {
    let mut m = setup(true);
    m.keys(FORWARD, 0, false);
    m.tick(1000);
    let c = m
        .game_position(fix(400, 0.0, 1.2), "Sprint", Some(7.0), true, 1000)
        .unwrap();
    near(c.check.unwrap().err.unwrap(), 0.0);
    near(c.estimate.unwrap().z, 1.2 + 0.6 * 6.0);
    m.keys(RUN, 1100, false);
    m.keys(FORWARD, 1200, false);
    m.game_position(fix(900, 0.0, 4.2), "Sprint", Some(7.0), true, 1200)
        .unwrap();
    near(m.velocity()[1], 3.0);
    m.game_position(fix(1300, 0.0, 5.0), "ProneIdle", None, true, 1300)
        .unwrap();
    near(m.velocity()[1], 0.17 * 3.0);
    m.game_position(fix(1400, 0.0, 5.1), "Run", Some(4.0), true, 1400)
        .unwrap();
    near(m.velocity()[1], 3.0);
}

#[test]
fn sprint_delay_diagonal_velocity_and_flick_rate_agree() {
    for toggle in [true, false] {
        for (key, sign) in [(LEFT, -1.0), (RIGHT, 1.0)] {
            let mut m = setup(toggle);
            m.keys(RUN | key, 0, false);
            let [vx, vz] = m.velocity();
            near(vx.hypot(vz), 3.0);
            m.tick(150);
            let [x, z] = m.velocity();
            near(x.hypot(z), 6.0);
            near(x / z, sign * 0.4);
            let e = m.tick(1150).unwrap();
            near(e.x, x + vx * 0.15);
            near(e.z, z + vz * 0.15);
        }
        let mut m = setup(toggle);
        m.keys(RUN, 1000, false);
        near(m.turn(500.0, 1100).unwrap(), 50.0);
        m.keys(RUN | LEFT, 1200, false);
        near(m.turn(500.0, 1220).unwrap(), 75.0);
        near(m.turn(1500.0, 1500).unwrap(), 117.0);
        m.keys(0, 1510, false);
        near(m.turn(-500.0, 1520).unwrap(), 67.0);
    }
}

#[test]
fn stuck_tap_requires_walk_distance_and_replays_a_later_flick() {
    for (toggle, distance, ended) in [
        (true, 15.0, true),
        (false, 15.0, false),
        (true, 27.0, false),
        (true, 1.0, false),
    ] {
        let mut m = setup(toggle);
        m.keys(RUN, 0, false);
        if toggle {
            m.keys(FORWARD, 100, false);
        }
        for t in (500..=5500).step_by(500) {
            m.tick(t);
        }
        let c = shot(&mut m, 5000, 0.0, 0.0, distance, 500);
        let check = c.check.unwrap();
        assert_eq!(check.sprint_ended, ended);
        near(check.said, 0.15 * 3.0 + 4.85 * 6.0);
        near(c.estimate.unwrap().z, distance + 0.5 * m.velocity()[1]);
        near(m.turn(100.0, 5500).unwrap(), if ended { 10.0 } else { 5.0 });
    }
    let mut m = setup(true);
    m.keys(RUN, 0, false);
    for t in (500..=5000).step_by(500) {
        m.tick(t);
    }
    near(m.turn(900.0, 5200).unwrap(), 42.0);
    m.tick(5500);
    let c = shot(&mut m, 5000, 0.0, 0.0, 15.0, 500);
    assert!(c.check.unwrap().sprint_ended);
    near(c.estimate.unwrap().z, 15.6);
    near(c.estimate.unwrap().x, 0.9);
    near(m.yaw().unwrap(), 90.0);
    near(
        shot(&mut m, 6000, 90.0, 2.4, 15.6, 0).turn.unwrap().off,
        0.0,
    );
}

#[test]
fn a_photo_puts_an_inverted_sprint_right_in_both_directions() {
    // Forward is held for 10 s with one or two taps. The photo at 9 s arrives
    // late, so the last second is replayed at the pace it revealed.
    let run = |taps: &[i64], went: f64| {
        let mut m = setup(true);
        m.keys(FORWARD, 0, false);
        for t in (50..=10000).step_by(50) {
            m.tick(t);
            if taps.contains(&t) {
                m.keys(RUN, t, false);
                m.keys(FORWARD, t, false);
            }
        }
        let c = shot(&mut m, 9000, 0.0, 0.0, went, 1000);
        let speed = m.velocity()[1];
        near(c.estimate.unwrap().z, went + speed);
        let check = c.check.unwrap();
        let turned = m.turn(100.0, 10000).unwrap();
        (check.sprint_ended, check.sprint_found, speed, turned)
    };
    // The game ignored the only tap.
    assert_eq!(run(&[1000], 9.0 * 3.0), (true, false, 3.0, 10.0));
    // It ignored the first, so the second did not stop the sprint but start it.
    assert_eq!(run(&[1000, 3000], 9.0 + 6.0 * 6.0), (false, true, 6.0, 5.0));
    // The taps were right. Nothing can be told from one just before the photo,
    // nor was there a sprint to find without any.
    for (taps, went) in [
        (&[1000][..], 50.0),
        (&[1000, 3000], 32.0),
        (&[1000, 7000], 54.0),
        (&[], 54.0),
    ] {
        let (ended, found, ..) = run(taps, went);
        assert!(!ended && !found, "{taps:?}");
    }
}

#[test]
fn a_sprint_bound_to_release_switches_when_the_key_goes_up() {
    let mut m = setup(true);
    m.set_controls(
        &Controls::from_json(&json!({"keyBindings":[{"keyName":"Sprint","pressType":"Release"}]}))
            .unwrap(),
    );
    m.keys(RUN, 0, false);
    m.tick(1000);
    near(m.velocity()[1], 3.0);
    for (t, speed) in [(1000, 6.0), (2000, 3.0)] {
        m.keys(RUN, t, false);
        m.keys(FORWARD, t + 100, false);
        m.tick(t + 500);
        near(m.velocity()[1], speed);
    }
}

#[test]
fn a_sprint_tap_after_a_jump_runs_on_and_the_next_one_stops() {
    let sprint_after = |taps: &[u32]| {
        let mut m = setup(true);
        let mut t = 0;
        m.keys(FORWARD, t, false);
        for bit in taps {
            t += 1000;
            m.keys(FORWARD | bit, t, false);
            m.keys(FORWARD, t + 100, false);
        }
        m.tick(t + 500);
        m.velocity()[1]
    };
    near(sprint_after(&[SHIFT, JUMP]), 6.0);
    near(sprint_after(&[SHIFT, SHIFT]), 3.0);
    near(sprint_after(&[SHIFT, JUMP, SHIFT]), 6.0);
    near(sprint_after(&[SHIFT, JUMP, SHIFT, SHIFT]), 3.0);
    // Only a jump made during this sprint counts.
    near(sprint_after(&[JUMP, SHIFT, SHIFT]), 3.0);
}

#[test]
fn stance_walk_aim_quiet_keys_and_jump_signals_follow_bindings() {
    let mut m = setup(true);
    let mut t = 0;
    let tap = |m: &mut Tracker, bit: u32, t: &mut i64| {
        *t += 100;
        m.keys(FORWARD | bit, *t, false);
        *t += 100;
        m.keys(FORWARD, *t, false);
    };
    tap(&mut m, DUCK, &mut t);
    near(m.velocity()[1], 3.0 * 0.55);
    tap(&mut m, PRONE, &mut t);
    near(m.velocity()[1], 3.0 * 0.17);
    tap(&mut m, DUCK, &mut t);
    near(m.velocity()[1], 3.0 * 0.55);
    tap(&mut m, SLOW, &mut t);
    near(m.velocity()[1], 3.0 * 0.55 * 0.3);
    tap(&mut m, SHIFT, &mut t);
    m.tick(t + 50);
    near(m.velocity()[1], 6.0);
    assert!(m.take_unsure().is_none());
    tap(&mut m, SHIFT, &mut t);
    near(m.velocity()[1], 3.0);
    assert_eq!(m.take_unsure(), Some(("sprint", t - 100)));
    tap(&mut m, JUMP, &mut t);
    assert_eq!(m.take_unsure(), Some(("jump", t)));
    tap(&mut m, AIM, &mut t);
    near(m.velocity()[1], 3.0 * 0.59);
    m.lower(t);
    m.keys(FORWARD | AIM, t + 100, true);
    m.keys(FORWARD, t + 200, true);
    near(m.velocity()[1], 3.0);
    m.keys(FORWARD | BACK, t + 300, false);
    assert_eq!(m.velocity(), [0.0, 0.0]);
}

fn click(m: &mut Tracker, key: u32, t: i64) {
    m.keys(key, t, false);
    m.keys(0, t + 50, false);
}

#[test]
fn keys_that_lower_the_gun_end_a_toggled_aim() {
    let mut m = setup(true);
    click(&mut m, AIM, 1000);
    assert!(m.aiming());
    click(&mut m, HANDS, 2000);
    assert!(!m.aiming());
    // Clicks are repeated until the hands are free. All of them mean to aim.
    for t in [2500, 3500, 4900, 6000] {
        click(&mut m, AIM, t);
        assert!(m.aiming(), "{t}");
    }
    click(&mut m, AIM, 8000);
    assert!(!m.aiming());
    // Long after a reload each click counts again.
    click(&mut m, HANDS, 9000);
    for (t, on) in [(12500, true), (13000, false)] {
        click(&mut m, AIM, t);
        assert_eq!(m.aiming(), on);
    }
    // The key is only seen again when the window is back.
    click(&mut m, AIM, 14000);
    m.keys(HANDS, 15000, true);
    assert!(m.aiming());
}

const AIMED: f64 = 0.5 / 0.7 * 0.669;

#[test]
fn a_photo_puts_an_inverted_aim_right_in_both_directions() {
    // The game did not follow one of the clicks. The photo of 5000 arrives
    // half a second late, and the turns since are counted anew.
    for (clicks, aiming) in [(&[1000][..], false), (&[1000, 2000], true)] {
        let mut m = setup(true);
        for t in clicks {
            click(&mut m, AIM, *t);
        }
        assert_eq!(m.aiming(), !aiming);
        let real = if aiming { AIMED } else { 1.0 };
        m.turn(900.0, 3000);
        m.turn(100.0, 5200);
        let c = shot(&mut m, 5000, 90.0 * real, 0.0, 0.0, 500);
        assert_eq!(c.check.unwrap().aim_found, Some(aiming));
        assert_eq!(m.aiming(), aiming);
        near(m.yaw().unwrap(), 100.0 * real);
        near(m.turn(100.0, 5600).unwrap(), 110.0 * real);
        // The next click is read as usual again.
        click(&mut m, AIM, 6000);
        assert_eq!(m.aiming(), !aiming);
        let c = shot(&mut m, 7000, 110.0 * real, 0.0, 0.0, 0);
        assert_eq!(c.check.unwrap().aim_found, None);
    }
}

#[test]
fn an_inverted_aim_is_only_corrected_until_the_next_reset() {
    let mut m = setup(true);
    click(&mut m, AIM, 1000);
    m.turn(900.0, 3000);
    m.turn(100.0, 5100);
    m.lower(5200);
    m.turn(100.0, 5300);
    let c = shot(&mut m, 5000, 90.0, 0.0, 0.0, 500);
    assert_eq!(c.check.unwrap().aim_found, Some(false));
    assert!(!m.aiming());
    near(m.yaw().unwrap(), 110.0);
}

#[test]
fn a_photo_leaves_the_aim_alone_without_clear_evidence() {
    for (raw, yaw, pressed) in [
        // As it was read.
        (900.0, 90.0 * AIMED, "Press"),
        // Too little turning.
        (60.0, 6.0, "Press"),
        // Neither way.
        (900.0, 170.0, "Press"),
    ] {
        let mut m = setup(true);
        click(&mut m, AIM, 1000);
        m.turn(raw, 3000);
        let c = shot(&mut m, 5000, yaw, 0.0, 0.0, 0);
        assert_eq!(c.check.unwrap().aim_found, None, "{pressed} {raw} {yaw}");
        assert!(m.aiming());
    }
    // Small turns add up over several photos.
    let mut m = setup(true);
    click(&mut m, AIM, 1000);
    let mut yaw = 0.0;
    let found = (1..=8).find(|i| {
        m.turn(150.0, i * 5000 - 2000);
        yaw += 15.0;
        let c = shot(&mut m, i * 5000, yaw, 0.0, 0.0, 0);
        c.check.unwrap().aim_found.is_some()
    });
    assert!(found.is_some_and(|i| i > 1), "{found:?}");
    assert!(!m.aiming());
}

#[test]
fn the_player_can_switch_the_aim_and_the_arrow_follows() {
    let mut m = setup(true);
    m.turn(100.0, 500);
    click(&mut m, AIM, 1000);
    m.turn(500.0, 2000);
    near(m.yaw().unwrap(), 10.0 + 50.0 * AIMED);
    assert_eq!(m.flip_aim(2500), Some(false));
    near(m.yaw().unwrap(), 60.0);
    // The photo agrees, so nothing is switched back.
    let c = shot(&mut m, 3000, 60.0, 0.0, 0.0, 0);
    assert_eq!(c.check.unwrap().aim_found, None);
    assert_eq!(m.flip_aim(4000), Some(true));
    near(m.yaw().unwrap(), 60.0);
    assert!(m.aiming());
}

#[test]
fn release_or_second_tap_rearms_sprint_after_manual_wall_contact() {
    let mut m = manual(true, 1.0);
    m.keys(RUN, 0, false);
    m.keys(FORWARD, 100, false);
    let e = m.tick(300).unwrap();
    near(e.z, 0.7);
    assert!(e.blocked);
    assert_eq!(m.velocity(), [0.0, 0.0]);
    m.keys(FORWARD | RIGHT, 300, false);
    let [x, z] = m.velocity();
    near(x, 3.0 / std::f64::consts::SQRT_2);
    near(z, 0.0);
    near(m.turn(1800.0, 400).unwrap(), -180.0);
    m.keys(RUN, 400, false);
    near(m.tick(800).unwrap().z, 0.7 - 0.45 - 0.25 * 6.5);
    m.reset();
    m.set_map("other", None);
    shot(&mut m, 800, 0.0, 0.0, 0.0, 0);
    m.keys(FORWARD, 800, false);
    near(m.tick(1800).unwrap().z, 3.0);
}

#[test]
fn clipped_steps_split_on_the_old_floor_then_replay_on_the_new_one() {
    let mut m = manual(false, 1.0);
    m.keys(FORWARD, 0, false);
    m.tick(1000);
    let before = height_shot(&mut m, 100, 0.3, 900, true);
    let check = before.check.unwrap();
    near(check.err.unwrap(), 0.0);
    near(check.moved, 0.3);
    assert!(!check.collided);
    near(before.estimate.unwrap().z, 0.7);
    let after = height_shot(&mut m, 600, 0.8, 400, false);
    let check = after.check.unwrap();
    near(check.err.unwrap(), 0.1);
    near(check.moved, 0.4);
    assert!(check.collided);
    near(after.estimate.unwrap().z, 2.0);
    assert!(height_shot(&mut m, 500, 0.0, 0, true).check.is_none());
    near(m.tick(1500).unwrap().z, 3.5);
}

#[test]
fn delayed_contact_changes_do_not_reclassify_another_sprint() {
    fn route(first_ground: bool, delay: i64) -> [f64; 3] {
        let mut m = manual(false, 1.0);
        height_shot(&mut m, 1, 0.0, 0, first_ground);
        m.keys(RUN, 1, false);
        for t in (50..=500).step_by(50) {
            if t == 300 || t == 450 {
                m.turn(100.0, t);
            } else {
                m.tick(t);
            }
            if t == 400 {
                m.keys(FORWARD, t, false);
            }
            if t == 100 + delay {
                height_shot(&mut m, 100, 0.3, delay, !first_ground);
            }
        }
        let e = m.estimate().unwrap();
        [e.x, e.z, m.yaw().unwrap()]
    }
    for from in [true, false] {
        let now = route(from, 0);
        let late = route(from, 400);
        for (a, b) in now.into_iter().zip(late) {
            near(a, b);
        }
    }
}

#[test]
fn collisions_and_winded_runs_cannot_train_speed() {
    let mut m = manual(false, 12.3);
    m.keys(FORWARD, 0, false);
    for t in (500..=6000).step_by(500) {
        m.tick(t);
    }
    let check = shot(&mut m, 6000, 0.0, 0.0, 12.0, 0).check.unwrap();
    near(check.err.unwrap(), 0.0);
    near(check.moved, 12.0);
    assert!(check.collided);
    assert!(m.status()["motion"]["speeds"]["walk"].is_null());
    let mut m = tracker(&json!({"facing":{"k":0.1}}), false);
    shot(&mut m, 0, 0.0, 0.0, 0.0, 0);
    m.keys(RUN, 0, false);
    for t in (500..=20000).step_by(500) {
        m.tick(t);
    }
    assert!(m.estimate().unwrap().parts.breath > 0.0);
    shot(&mut m, 20000, 0.0, 0.0, 125.0, 0);
    assert!(m.status()["motion"]["speeds"]["sprint"].is_null());
}

#[test]
fn low_speed_needs_confirmation_and_calibration_survives_restart() {
    let mut settings =
        json!({"motion":{"walk":1.5},"facing":{"k":0.1,"sens":0.7},"other":"unchanged"});
    let mut m = tracker(&settings, false);
    shot(&mut m, 0, 0.0, 0.0, 0.0, 0);
    m.keys(FORWARD, 0, false);
    for i in 1..=16 {
        m.tick(i * 1000);
        if i % 8 == 0 {
            shot(&mut m, i * 1000, 0.0, 0.0, 1.5 * i as f64, 0);
        }
        near(m.velocity()[1], if i < 16 { 3.0 } else { 1.5 });
    }
    m.turn(600.0, 16500);
    m.set_sensitivity(0.35);
    near(m.yaw().unwrap(), 60.0);
    near(m.turn(600.0, 16600).unwrap(), 90.0);
    assert!(m.save_into(&mut settings));
    assert!(!m.save_into(&mut settings));
    assert_eq!(settings["other"], "unchanged");
    assert_eq!(settings["motion"]["walkConfirmed"], true);
    near(settings["facing"]["k"].as_f64().unwrap(), 0.05);
    let mut fresh = tracker(&settings, false);
    near(
        fresh.status()["motion"]["speeds"]["walk"].as_f64().unwrap(),
        1.5,
    );
    fresh.clear_calibration();
    fresh.save_into(&mut settings);
    assert_eq!(settings["facing"], json!({"k":null,"sens":null}));
}

#[test]
fn manual_contacts_override_log_pace_and_rounded_fixes_stay_blocked() {
    let mut m = manual(true, 1.0);
    m.keys(FORWARD, 0, false);
    m.tick(100);
    m.game_position(fix(100, 0.0, 0.3), "Sprint", Some(7.0), true, 100);
    near(m.turn(100.0, 200).unwrap(), 10.0);
    near(m.estimate().unwrap().z, 0.7);
    let mut m = manual(false, 1.2);
    shot(&mut m, 100, 0.0, 0.0, 0.9, 0);
    m.keys(FORWARD, 100, false);
    let e = m.tick(600).unwrap();
    near(e.z, 0.9);
    near(m.velocity()[1], 0.0);
    assert!(e.r > 0.0);
}

#[test]
fn walls_hold_the_marker_for_as_long_as_it_takes_without_stopping_a_sprint() {
    let f = Fixture::new();
    f.factory();
    let mut m = Tracker::new(
        &json!({"facing":{"k":0.1},"geometryDir":f.0}),
        &f.0,
        &f.0.join("app.exe"),
    );
    m.set_map("factory", Some("factory"));
    let p = Fix {
        y: 1.55,
        ..Fix::default()
    };
    m.screenshot(p, quat_of_yaw(0.0), 0, false, true, 0);
    m.keys(RUN, 0, false);
    for t in (50..=15000).step_by(50) {
        let e = m.tick(t).unwrap();
        if t >= 250 {
            near(e.z, 0.75);
            assert!(e.blocked && e.moved > 1.0);
            near(m.velocity()[1], 0.0);
            // What was walked beyond the wall tells that something is off.
            assert!((e.moved - e.stuck - 0.75).abs() < 0.2, "{e:?}");
            near(e.climbed, 0.0);
        }
    }
    let before = m
        .game_position(fix(300, 0.0, 0.75), "Run", None, true, 15000)
        .unwrap();
    let check = before.check.unwrap();
    assert!(check.assisted && !check.collided);
    near(check.err.unwrap(), 0.0);
}

#[test]
fn the_estimate_notices_a_change_of_floor_between_pictures() {
    let f = Fixture::new();
    fs::write(f.0.join("manifest.json"), r#"{"format":"TGEO","version":1,"synthetic":false,"maps":{"factory":{"vertices":8,"triangles":6,"status":"partial"}}}"#).unwrap();
    // The ground, a ramp from it to 3 m, and the floor up there.
    f.write(
        "factory",
        &[
            [-20., 0., -20.],
            [20., 0., -20.],
            [20., 0., 1.],
            [-20., 0., 1.],
            [20., 3., 7.],
            [-20., 3., 7.],
            [20., 3., 40.],
            [-20., 3., 40.],
        ],
        &[
            [0, 1, 2],
            [0, 2, 3],
            [3, 2, 4],
            [3, 4, 5],
            [5, 4, 6],
            [5, 6, 7],
        ],
        &[(u32::MAX, vec![0, 1, 2, 3, 4, 5])],
    );
    let mut m = Tracker::new(
        &json!({"facing":{"k":0.1},"geometryDir":f.0}),
        &f.0,
        &f.0.join("app.exe"),
    );
    m.set_map("factory", Some("factory"));
    let from = |y, z, t| Fix {
        y,
        z,
        t,
        ..Fix::default()
    };
    m.screenshot(from(1.55, 0.0, 0), quat_of_yaw(0.0), 0, false, true, 0);
    m.keys(FORWARD, 0, false);
    let up = |m: &mut Tracker, to: i64| m.tick(to).unwrap().climbed;
    let climbed = (50..=4000)
        .step_by(50)
        .map(|t| up(&mut m, t))
        .collect::<Vec<_>>();
    assert!(
        climbed.windows(2).all(|c| c[1] >= c[0] - 0.05),
        "{climbed:.2?}"
    );
    assert!((climbed[79] - 3.0).abs() < 0.1, "{climbed:?}");
    // The next picture is the new start.
    m.screenshot(
        from(4.55, 12.0, 4000),
        quat_of_yaw(0.0),
        0,
        false,
        true,
        4000,
    );
    assert!(up(&mut m, 4500).abs() < 0.1);
}

#[test]
fn a_speed_set_by_hand_applies_at_once_and_late_fixes_still_line_up() {
    let mut m = setup(false);
    m.keys(FORWARD, 0, false);
    near(m.tick(1000).unwrap().z, 3.0);
    m.configure(&json!({"walkSpeed":2.0}));
    near(m.velocity()[1], 2.0);
    near(m.tick(2000).unwrap().z, 5.0);
    let c = m
        .game_position(fix(1000, 0.0, 3.0), "Run", None, true, 2000)
        .unwrap();
    near(c.check.unwrap().err.unwrap(), 0.0);
    near(c.estimate.unwrap().z, 5.0);
    assert_eq!(m.status()["motion"]["using"]["walk"], 2.0);
}

#[test]
fn lying_down_turns_at_its_own_speed_until_the_player_gets_up() {
    let mut m = setup(false);
    m.configure(&json!({"proneTurn":60}));
    near(m.turn(100.0, 100).unwrap(), 10.0);
    // Prone is read on release here.
    m.keys(PRONE, 200, false);
    m.keys(0, 250, false);
    near(m.turn(100.0, 300).unwrap(), 16.0);
    m.keys(DUCK, 400, false);
    m.keys(0, 450, false);
    near(m.turn(100.0, 500).unwrap(), 26.0);
    m.configure(&json!({"proneTurn":80,"normalTurn":90}));
    near(m.yaw().unwrap(), 26.0);
    m.configure(&json!({"proneTurn":0}));
    near(m.yaw().unwrap(), 30.0);
    // The keys are not followed, so lying down cannot be told apart.
    m.keys(PRONE, 600, false);
    m.keys(0, 650, false);
    m.configure(&json!({"proneTurn":60,"liveMove":false}));
    let before = m.yaw().unwrap();
    near(m.turn(100.0, 700).unwrap(), before + 10.0);
}

#[test]
fn aiming_slows_the_turn_of_either_stance_by_the_same_share() {
    let mut m = setup(false);
    let auto = m.status()["facing"]["aim"].as_f64().unwrap();
    near(auto, 0.5 / 0.7 * 0.669);
    m.configure(&json!({"proneTurn":30}));
    // Aim is toggled here.
    m.keys(AIM, 100, false);
    m.keys(0, 150, false);
    near(m.turn(100.0, 200).unwrap(), 10.0 * auto);
    m.configure(&json!({"proneTurn":30,"aimTurn":40}));
    near(m.yaw().unwrap(), 4.0);
    m.keys(PRONE, 300, false);
    m.keys(0, 350, false);
    near(m.turn(100.0, 400).unwrap(), 4.0 + 1.2);
    m.keys(AIM, 500, false);
    m.keys(0, 550, false);
    near(m.turn(100.0, 600).unwrap(), 4.0 + 1.2 + 3.0);
}

#[test]
fn reselecting_a_repaired_export_reloads_guidance_without_resetting_motion() {
    let f = Fixture::new();
    f.factory();
    let manifest = f.0.join("manifest.json");
    let mut broken: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    broken["maps"]["factory"]["triangles"] = json!(4);
    fs::write(manifest, broken.to_string()).unwrap();
    let mut settings = json!({"geometryDir":f.0,"show":{"walls":true},"facing":{"k":0.1}});
    let mut m = Tracker::new(&settings, &f.0, &f.0.join("app.exe"));
    m.set_map("factory", Some("factory"));
    let photo = |m: &mut Tracker, t| {
        let p = Fix {
            y: 1.55,
            ..fix(t, 0.0, 0.0)
        };
        m.screenshot(p, quat_of_yaw(0.0), 0, false, true, t);
    };
    photo(&mut m, 0);
    assert_eq!(m.status()["geometry"]["state"], "error");
    f.factory();
    settings["opacity"] = json!(0.8);
    m.configure(&settings);
    photo(&mut m, 100);
    assert_eq!(m.status()["geometry"]["state"], "error");

    m.reload_geometry(&settings);
    assert_eq!(m.status()["geometry"]["state"], "ready");
    photo(&mut m, 200);
    assert_eq!(m.status()["geometry"]["state"], "active");
    m.keys(FORWARD, 200, false);
    for t in (250..=500).step_by(50) {
        m.tick(t);
    }
    m.configure(&settings);
    near(m.estimate().unwrap().z, 0.75);
    m.reload_geometry(&settings);
    assert!(m.wall_layer().is_none());
    near(m.estimate().unwrap().z, 0.9);
    let fix = m
        .game_position(fix(500, 0.0, 0.9), "Run", None, true, 500)
        .unwrap();
    assert!(!fix.check.unwrap().assisted);
}

#[test]
fn records_only_meaningful_checks_and_preserves_learned_state_across_reset() {
    let mut m = setup(false);
    assert!(shot(&mut m, 200, 0.0, 0.0, 0.0, 0).record.is_none());
    m.keys(FORWARD, 200, false);
    for i in 1..=5 {
        m.tick(200 + 1000 * i);
    }
    let c = m.screenshot(fix(5450, 0.0, 2.0), quat_of_yaw(0.0), 250, true, true, 5460);
    let record = c.record.unwrap();
    assert_eq!(record["source"], "own screenshot");
    assert_eq!(record["lag"], 250);
    assert_eq!(record["whyPos"], "slower");
    near(record["off"].as_f64().unwrap(), 13.0);
    assert_eq!(m.status()["corrections"]["causes"]["position:slower"], 1);
    m.reset();
    assert!(m.estimate().is_none());
    assert_eq!(m.status()["checks"], 1);
    assert_eq!(m.status()["facing"]["calibrated"], true);
    m.configure(&json!({"liveMove":false,"liveFacing":false}));
    assert!(m.turn(200.0, 6000).is_none());
    assert!(!m.keys(FORWARD, 6200, false));
    assert!(!m.moving());
    assert!(m.tick(6300).is_none());
}
