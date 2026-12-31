//! Timing and opt-in policy for the game's own screenshot binding.
//! All foreground, cursor and button checks happen again at the OS boundary.
use super::{num, stamp, text};
use crate::tracking::{sync_binding, Controls, Estimate, SHOT_LAG_MS};
use serde_json::{json, Value};

// The game shows the exit list by itself for a few seconds at the start of a
// raid. In recorded raids it was up from 2 to 7 seconds after the start, once
// not yet at 1.9 and never at 14. Ask twice in case the first was too early.
const OPENING_MS: [i64; 2] = [3000, 5500];
const OPENING_LAST_MS: i64 = 9000;
// After the exit key the heading slides in first and the rows follow. Live
// pictures 0.7 seconds after the key only ever showed the heading.
const PANEL_MS: [i64; 3] = [2000, 3500, 5000];

// Pictures ahead of the chosen interval, once the marker may be far off.
const FORCE_GAP_MS: i64 = 4000;
const FORCE_PER_MINUTE: usize = 8;
const AFTER_FIRE_MS: i64 = 1000;
/// Metres walked against a wall, and degrees the facing may be off. In 135
/// recorded stretches, 2 m against a wall came with a miss of more than 4 m
/// three times out of four. Facing doubt below 25 degrees said nothing.
const FORCE_INDOORS: [f64; 2] = [2., 25.];
const FORCE_OUTDOORS: [f64; 2] = [4., 35.];
/// A change of floor, in metres. The floor shown only follows a picture.
const CLIMBED: f64 = 2.;

/// What says how far off the marker may be.
#[derive(Clone, Copy, Debug, Default)]
pub struct Signs {
    pub est: Option<Estimate>,
    /// Degrees the facing may be off. 180 while turning is not measured yet.
    pub doubt: f64,
    pub near_peer: bool,
    pub moving: bool,
    pub aiming: bool,
    pub indoor: bool,
}

#[derive(Debug)]
pub struct Shots {
    pub info: Value,
    key: Option<u16>,
    // UTC for matching a file and the binding that requested it. Intervals
    // and timeouts use last, the corresponding monotonic press time.
    pressed: Option<(i64, u16)>,
    last: i64,
    unsure: i64,
    lags: Vec<i64>,
    pub panel_time: Option<i64>,
    panel_request: Option<(i64, bool)>,
    // The complete list of this raid is known.
    list_read: bool,
    /// Why the picture asked for now does not wait for the interval.
    why: Option<&'static str>,
    /// The reason for the picture on its way, and whether it was indoors.
    asked: Option<(Option<&'static str>, bool)>,
    indoor: bool,
    forced: Vec<i64>,
    /// No forced picture before this time.
    quiet: i64,
    /// A picture showed that the marker stands at the wall for real.
    at_wall: bool,
    /// How much of the way walked against walls was for real.
    known_stuck: f64,
    /// The walls gave a wrong floor. Leave stairs alone until then.
    level: i64,
}

impl Default for Shots {
    fn default() -> Self {
        Self {
            info: json!({"state":"off","taken":0}),
            key: None,
            pressed: None,
            last: 0,
            unsure: 0,
            lags: vec![],
            panel_time: None,
            panel_request: None,
            list_read: false,
            why: None,
            asked: None,
            indoor: false,
            forced: vec![],
            quiet: 0,
            at_wall: false,
            known_stuck: 0.,
            level: 0,
        }
    }
}

impl Shots {
    pub fn bind(&mut self, controls: Result<&Controls, &'static str>, settings: &Value) {
        let enabled = settings["autoShot"] == true;
        if !enabled && self.info["state"] != "off" {
            self.pressed = None;
            self.info = json!({"state":"off","taken":0});
        }
        let previous = self.key;
        sync_binding(
            &mut self.info,
            &mut self.key,
            controls,
            text(&settings["autoShotKey"]),
            enabled,
        );
        if previous != self.key {
            self.panel_request = None;
        }
    }

    pub fn begin(&mut self) {
        self.clear_panel();
        self.list_read = false;
        self.last = 0;
        self.unsure = 0;
        self.pressed = None;
        self.asked = None;
        self.forced.clear();
        self.at_wall = false;
        self.level = 0;
        self.info["forced"] = Value::Null;
        if self.info["state"] == "unconfirmed" {
            self.info["state"] = "waiting".into();
        }
    }

    /// The fire button is down. Forced pictures stay out of a fight.
    pub fn firing(&mut self, now: i64) {
        self.quiet = self.quiet.max(now + AFTER_FIRE_MS);
    }

    /// What a requested picture showed: how far off the marker was, and how
    /// far the player went up or down. Returns the reason if it was forced,
    /// and whether the player was indoors.
    pub fn outcome(
        &mut self,
        miss: Option<f64>,
        rise: f64,
        now: i64,
    ) -> Option<(Option<&'static str>, bool)> {
        let asked = self.asked.take()?;
        if let Some(why) = asked.0 {
            if why == "wall" && miss.is_some_and(|m| m < 2.) {
                self.at_wall = true;
            }
            if why == "floor" && rise.abs() < 1. {
                self.level = now + 30_000;
            }
            let n = stamp(&self.info["forced"]["n"]) + 1;
            self.info["forced"] =
                json!({"n":n,"why":why,"off":miss.map(|m| (m * 10.).round() / 10.)});
        }
        Some(asked)
    }

    pub fn uncertain(&mut self, t: i64) {
        if self.unsure <= self.last {
            self.unsure = t + 1500;
        }
    }

    pub fn pending(&self, t: i64) -> bool {
        self.pressed.is_some_and(|(p, _)| t >= p)
    }

    pub fn lag(&mut self, t: i64, observed: i64) -> (i64, bool) {
        if let Some((p, vk)) = self.pressed.filter(|(p, _)| t - *p > -100 && t - *p < 5000) {
            self.pressed = None;
            let ms = (t - p - 10).max(0);
            self.lags.push(ms);
            if self.lags.len() > 15 {
                self.lags.remove(0);
            }
            self.info["taken"] = (stamp(&self.info["taken"]) + 1).into();
            self.info["lag"] = ms.into();
            if self.key == Some(vk) {
                self.info["state"] = "confirmed".into();
            }
            return (ms, true);
        }
        if self.info["state"] == "unconfirmed" {
            self.info["state"] = "confirmed".into();
        }
        if self.pressed.is_none() {
            self.last = self.last.max(observed);
        }
        if self.lags.len() < 3 {
            return (SHOT_LAG_MS, false);
        }
        let mut sorted = self.lags.clone();
        sorted.sort_unstable();
        (sorted[sorted.len() / 2], false)
    }

    pub fn panel(&mut self, t: i64) {
        self.panel_time = Some(t);
        if self.key.is_some() {
            self.panel_request = Some((t + PANEL_MS[0], false));
        }
    }

    pub fn clear_panel(&mut self) {
        self.panel_time = None;
        self.panel_request = None;
    }

    /// A complete list was read. The exit key can still ask for a newer one.
    pub fn panel_read(&mut self) {
        self.clear_panel();
        self.list_read = true;
    }

    /// Whether a picture may show the list. Without a key to go by, any
    /// picture taken by hand can hold a newer one.
    pub fn wants_panel(
        &self,
        t: i64,
        raid_age: i64,
        own: bool,
        watched: bool,
        listed: bool,
    ) -> bool {
        self.panel_time
            .is_some_and(|at| t - at > -300 && t - at < 9000)
            || (!self.list_read && (0..15_000).contains(&raid_age))
            || (!own && (!watched || !listed))
    }

    // Ask once after each of the opening times unless a picture came since.
    fn opening(&self, settings: &Value, raid_age: i64, now: i64) -> bool {
        settings["exitRead"] != false
            && !self.list_read
            && raid_age < OPENING_LAST_MS
            && OPENING_MS
                .iter()
                .any(|at| raid_age >= *at && now - self.last > raid_age - at)
    }

    fn due(&mut self, settings: &Value, now: i64, signs: Signs) -> bool {
        let since = now - self.last;
        let interval = stamp(&settings["autoShotSeconds"]).clamp(5, 120) * 1000;
        if since < interval {
            return false;
        }
        if settings["autoShotSmart"] == false || (self.unsure > self.last && now >= self.unsure) {
            return true;
        }
        let Signs { doubt, .. } = signs;
        let Some(est) = signs.est else {
            return true;
        };
        self.info["ring"] = ((est.r * 10.).round() / 10.).into();
        self.info["doubt"] = doubt.round().into();
        est.r >= 8.
            || doubt >= 12.
            || signs.near_peer && (est.r >= 4. || est.moved >= 5. || doubt >= 8.)
            || since >= (2 * interval).max(60_000) && (est.moved > 0.5 || doubt > 4.2)
    }

    /// Why the marker is likely too far off to wait for the interval. Indoors
    /// a few metres are the next room, so less is needed there.
    fn force(&mut self, settings: &Value, now: i64, signs: Signs) -> Option<&'static str> {
        let est = signs.est.filter(|_| settings["forceShot"] == true)?;
        // Walking on for 3 m means the player left the wall.
        self.at_wall &= est.moved - est.stuck < 3.;
        if self.at_wall || est.stuck < self.known_stuck {
            self.known_stuck = est.stuck;
        }
        self.forced.retain(|t| now - t < 60_000);
        let (ring, [stuck, doubt]) = if signs.indoor {
            (num(&settings["forceInside"]), FORCE_INDOORS)
        } else {
            (num(&settings["forceOutside"]), FORCE_OUTDOORS)
        };
        if ring <= 0.
            || signs.aiming
            || now < self.quiet
            || now - self.last < FORCE_GAP_MS
            || self.forced.len() >= FORCE_PER_MINUTE
        {
            return None;
        }
        if signs.indoor && est.climbed.abs() >= CLIMBED && now >= self.level {
            Some("floor")
        } else if est.stuck - self.known_stuck >= stuck {
            Some("wall")
        } else if signs.indoor && self.unsure > self.last && now >= self.unsure {
            Some("jump")
        } else if est.r >= ring && !self.at_wall {
            Some("ring")
        } else if signs.moving && (doubt..180.).contains(&signs.doubt) {
            Some("facing")
        } else {
            None
        }
    }

    pub fn next_panel(&self) -> Option<i64> {
        self.panel_request.map(|p| p.0)
    }

    /// At most one outstanding press. A missing file disables further
    /// attempts until a manual screenshot, corrected binding or new raid.
    pub fn request(
        &mut self,
        settings: &Value,
        raid_age: Option<i64>,
        now: i64,
        signs: Signs,
    ) -> Option<u16> {
        self.why = None;
        self.indoor = signs.indoor;
        if settings["autoShot"] != true {
            return None;
        }
        if let Some((_, vk)) = self.pressed.filter(|_| now - self.last >= 5000) {
            self.pressed = None;
            self.asked = None;
            if self.key == Some(vk) {
                self.info["state"] = "unconfirmed".into();
            }
        }
        if self.panel_time.is_some_and(|at| now - at >= 9000) {
            self.clear_panel();
        }
        if self.key.is_none() || self.info["state"] == "unconfirmed" {
            self.panel_request = None;
            return None;
        }
        if self.pressed.is_some() {
            self.panel_attempt(now, false);
            return None;
        }
        let vk = self.key?;
        let Some(age) = raid_age.filter(|age| (0..=75 * 60_000).contains(age)) else {
            self.info["state"] = "waiting".into();
            self.panel_request = None;
            return None;
        };
        let panel = self.panel_request.is_some_and(|(due, _)| now >= due);
        if panel || self.opening(settings, age, now) || self.due(settings, now, signs) {
            return Some(vk);
        }
        self.why = self.force(settings, now, signs);
        self.why.map(|_| vk)
    }

    // Try a refused press once more, then wait for the next picture. Reading
    // the complete list drops the ones that are left.
    fn panel_attempt(&mut self, now: i64, accepted: bool) {
        let Some((due, retried)) = self.panel_request.filter(|(due, _)| now >= *due) else {
            return;
        };
        self.panel_request = if !accepted && !retried && now - due < 500 {
            Some((now + 500, true))
        } else {
            let at = self.panel_time.unwrap_or(now);
            let mut left = PANEL_MS.iter().map(|ms| at + ms);
            left.find(|due| *due > now).map(|due| (due, false))
        };
    }

    pub fn result(&mut self, now: i64, response: Result<i64, &str>) {
        let Some(vk) = self.key else { return };
        self.panel_attempt(now, response.is_ok());
        match response {
            Ok(t) => {
                self.last = now;
                self.pressed = Some((t, vk));
                self.asked = Some((self.why, self.indoor));
                self.forced.extend(self.why.map(|_| now));
                self.info["state"] = "pressing".into();
            }
            Err(state) => self.info["state"] = state.into(),
        }
    }

    pub fn status(&self, settings: &Value) -> Value {
        let mut info = self.info.clone();
        info["on"] = (settings["autoShot"] == true).into();
        info["seconds"] = num(&settings["autoShotSeconds"]).into();
        info["smart"] = (settings["autoShotSmart"] != false).into();
        info
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bound() -> Shots {
        let mut a = Shots::default();
        let c = Controls::from_json(&json!({"keyBindings":[
            {"keyName":"Screenshot","variants":[{"keyCode":"PrintScreen"}]}
        ]}))
        .unwrap();
        a.bind(Ok(&c), &json!({"autoShot":true}));
        a
    }

    #[test]
    fn disabled_no_raid_and_unconfirmed_never_press() {
        let mut a = bound();
        let enabled = json!({"autoShot":true,"autoShotSeconds":10});
        let start = Some(9000);
        assert_eq!(a.request(&json!({}), start, 20000, Signs::default()), None);
        assert_eq!(a.request(&enabled, None, 20000, Signs::default()), None);
        assert_eq!(
            a.request(&enabled, start, 20000, Signs::default()),
            Some(44)
        );
        a.result(20000, Ok(20000));
        assert_eq!(a.request(&enabled, start, 35000, Signs::default()), None);
        assert_eq!(a.info["state"], "unconfirmed");
        assert_eq!(a.lag(40000, 40000), (SHOT_LAG_MS, false));
        assert_eq!(
            a.request(&enabled, start, 51000, Signs::default()),
            Some(44)
        );
        a.bind(Err("missing"), &enabled);
        assert_eq!(a.request(&enabled, start, 55000, Signs::default()), None);
    }

    #[test]
    fn changing_binding_during_a_press_cannot_pause_the_new_key() {
        let mut a = bound();
        let settings = json!({"autoShot":true,"autoShotSeconds":10,"autoShotKey":"F12"});
        let c = Controls::from_json(&json!({"keyBindings":[
            {"keyName":"MakeScreenshot","variants":[{"keyCode":"PrintScreen"},{"keyCode":"F12"}]}
        ]}))
        .unwrap();
        let raid = Some(9000);
        a.result(20000, Ok(20000));
        a.bind(Ok(&c), &settings);
        assert_eq!(a.request(&settings, raid, 25000, Signs::default()), None);
        assert_eq!(a.info["state"], "waiting");
        assert_eq!(
            a.request(&settings, raid, 30000, Signs::default()),
            Some(123)
        );
        a.result(30000, Ok(30000));
        assert_eq!(a.lag(30000, 30000), (0, true));
        assert_eq!(a.request(&settings, raid, 35000, Signs::default()), None);
        assert_eq!(a.info["state"], "confirmed");
        assert_eq!(a.info["taken"], 1);
        a.bind(Ok(&c), &json!({"autoShot":false,"autoShotKey":"F12"}));
        assert_eq!(a.info["key"], "F12");
        assert_eq!(a.info["state"], "off");
        assert_eq!(a.info["taken"], 0);
        a.panel(40000);
        assert_eq!(a.next_panel(), None);
        assert_eq!(a.request(&settings, raid, 50000, Signs::default()), None);
    }

    #[test]
    fn a_delayed_file_does_not_hide_a_new_binding_error() {
        let mut a = bound();
        a.result(20000, Ok(20000));
        a.bind(Err("invalid"), &json!({"autoShot":true}));
        assert_eq!(a.lag(20200, 20200), (190, true));
        assert_eq!(a.info["state"], "invalid");
        assert!(a.key.is_none());
    }

    #[test]
    fn blocked_exit_request_expires_before_manual_recovery() {
        let mut a = bound();
        let settings = json!({"autoShot":true,"autoShotSeconds":60});
        a.result(100000, Ok(100000));
        a.panel(100100);
        assert_eq!(
            a.request(&settings, Some(50000), 102200, Signs::default()),
            None
        );
        assert_eq!(a.next_panel(), Some(102700));
        assert_eq!(
            a.request(&settings, Some(50000), 102700, Signs::default()),
            None
        );
        assert_eq!(a.next_panel(), Some(103600));
        assert_eq!(
            a.request(&settings, Some(50000), 105000, Signs::default()),
            None
        );
        assert!(a.next_panel().is_none());
        assert_eq!(a.info["state"], "unconfirmed");
        a.lag(110000, 110000);
        assert_eq!(
            a.request(&settings, Some(50000), 110100, Signs::default()),
            None
        );
        assert_eq!(a.info["state"], "confirmed");
        a.panel(200000);
        a.begin();
        assert!(a.next_panel().is_none());
    }

    #[test]
    fn clock_corrections_neither_repeat_presses_nor_extend_the_timeout() {
        let mut a = bound();
        let settings = json!({"autoShot":true,"autoShotSeconds":60,"autoShotSmart":false});
        // The wall clock moved back a minute before this press.
        a.result(220000, Ok(160000));
        assert_eq!(
            a.request(&settings, Some(10000), 221000, Signs::default()),
            None
        );
        assert_eq!(a.lag(161100, 221200), (1090, true));
        assert_eq!(
            a.request(&settings, Some(11000), 222000, Signs::default()),
            None
        );
        assert_eq!(
            a.request(&settings, Some(70000), 280000, Signs::default()),
            Some(44)
        );
        // A later adjustment forward may not hide a missing file.
        a.result(280000, Ok(350000));
        assert_eq!(
            a.request(&settings, Some(75000), 285000, Signs::default()),
            None
        );
        assert_eq!(a.info["state"], "unconfirmed");
        a.lag(355100, 285200);
        assert_eq!(
            a.request(&settings, Some(135200), 345200, Signs::default()),
            Some(44)
        );
        for age in [-1, 75 * 60_000 + 1] {
            assert_eq!(
                a.request(&settings, Some(age), 345200, Signs::default()),
                None
            );
        }
    }

    #[test]
    fn the_list_at_the_start_of_a_raid_is_asked_for_until_it_is_read() {
        let mut a = bound();
        let settings = json!({"autoShot":true,"autoShotSeconds":60});
        let mut ask = |a: &mut Shots, age: i64| {
            let now = 100_000 + age;
            let due = a
                .request(&settings, Some(age), now, Signs::default())
                .is_some();
            if due {
                a.result(now, Ok(now));
                a.lag(now + 400, now + 400);
            }
            due
        };
        let asked = |a: &mut Shots, ask: &mut dyn FnMut(&mut Shots, i64) -> bool| {
            (0..30)
                .map(|i| i * 500)
                .filter(|age| ask(a, *age))
                .collect::<Vec<_>>()
        };
        a.begin();
        // The first picture places the player, usually before the list is up.
        assert_eq!(asked(&mut a, &mut ask), [0, 3000, 5500]);
        a.begin();
        assert!(ask(&mut a, 500));
        assert!(a.wants_panel(102_000, 2000, true, true, false));
        a.panel_read();
        assert!(!a.wants_panel(103_000, 3000, true, true, true));
        assert_eq!(asked(&mut a, &mut ask), [0i64; 0]);
        // Showing the list later asks for a newer one.
        a.panel(130_000);
        assert!(a.wants_panel(130_700, 30_700, true, true, true));
        // A picture taken by hand counts unless the key says there is no list.
        assert!(a.wants_panel(150_000, 50_000, false, true, false));
        assert!(!a.wants_panel(150_000, 50_000, false, true, true));
        assert!(a.wants_panel(150_000, 50_000, false, false, true));
        a.begin();
        assert!(!a.opening(&json!({"exitRead":false}), 4000, 104_000));
    }

    #[test]
    fn calibrated_latency_and_panel_window() {
        let mut a = bound();
        for (i, ms) in [300, 410, 80].into_iter().enumerate() {
            let at = 100000 + i as i64 * 10000;
            a.result(at, Ok(at));
            assert_eq!(a.lag(at + ms + 10, at + ms + 50), (ms, true));
        }
        assert_eq!(a.lag(145000, 145000), (300, false));
        a.panel(146000);
        assert!(a.wants_panel(146750, 60000, true, true, false));
        assert!(!a.wants_panel(155000, 60000, true, true, false));
        assert_eq!(a.next_panel(), Some(148000));
        a.result(148000, Err("pointer"));
        assert_eq!(a.next_panel(), Some(148500));
        a.result(148500, Err("pointer"));
        assert_eq!(a.next_panel(), Some(149500));
        a.result(149500, Ok(149500));
        a.lag(150000, 150000);
        assert_eq!(a.next_panel(), Some(151000));
        a.result(151000, Ok(151000));
        assert!(a.next_panel().is_none());
        // Reading the list drops the pictures that are left.
        a.panel(200000);
        a.result(202000, Ok(202000));
        assert_eq!(a.next_panel(), Some(203500));
        a.panel_read();
        assert!(a.next_panel().is_none());
    }

    /// Ask at a time, answer a press half a second later and return why it came.
    fn force(a: &mut Shots, settings: &Value, now: i64, signs: Signs) -> Option<&'static str> {
        a.request(settings, Some(60_000), now, signs)?;
        a.result(now, Ok(now));
        a.lag(now + 500, now + 500);
        a.outcome(Some(5.), 0., now + 500)?.0
    }

    fn forcing() -> (Shots, Value) {
        let mut a = bound();
        a.result(100_000, Ok(100_000));
        a.lag(100_400, 100_400);
        (
            a,
            json!({"autoShot":true,"autoShotSeconds":60,"forceShot":true,"forceInside":5,"forceOutside":12}),
        )
    }

    fn signs(indoor: bool, est: Estimate) -> Signs {
        Signs {
            est: Some(est),
            moving: true,
            indoor,
            ..Signs::default()
        }
    }

    #[test]
    fn a_marker_far_off_does_not_wait_for_the_interval_and_indoors_less_is_enough() {
        let ring = |r| Estimate {
            r,
            moved: 20.,
            ..Estimate::default()
        };
        for (indoor, r, due) in [
            (true, 4.9, false),
            (true, 5., true),
            (false, 5., false),
            (false, 11.9, false),
            (false, 12., true),
        ] {
            let (mut a, mut s) = forcing();
            let signs = signs(indoor, ring(r));
            assert_eq!(force(&mut a, &s, 103_900, signs), None);
            s["forceShot"] = false.into();
            assert_eq!(force(&mut a, &s, 104_000, signs), None);
            s["forceShot"] = true.into();
            let why = force(&mut a, &s, 104_000, signs);
            assert_eq!(why, due.then_some("ring"), "{indoor} {r}");
            assert_eq!(
                a.info["forced"]["n"],
                if due { json!(1) } else { Value::Null }
            );
        }
        // Zero switches it off outdoors only.
        let (mut a, mut s) = forcing();
        s["forceOutside"] = 0.into();
        assert_eq!(force(&mut a, &s, 104_000, signs(false, ring(50.))), None);
        assert!(force(&mut a, &s, 104_000, signs(true, ring(50.))).is_some());
        // Without an estimate only the interval counts.
        let blind = Signs {
            indoor: true,
            ..Signs::default()
        };
        assert_eq!(a.request(&s, Some(60_000), 120_000, blind), None);
    }

    #[test]
    fn forced_pictures_stay_out_of_a_fight_and_are_limited_per_minute() {
        let (mut a, s) = forcing();
        let lost = signs(
            true,
            Estimate {
                r: 30.,
                moved: 50.,
                ..Estimate::default()
            },
        );
        let aiming = Signs {
            aiming: true,
            ..lost
        };
        assert_eq!(force(&mut a, &s, 104_000, aiming), None);
        a.firing(104_100);
        assert_eq!(force(&mut a, &s, 105_000, lost), None);
        assert_eq!(force(&mut a, &s, 105_100, lost), Some("ring"));
        let taken = (0..240)
            .map(|i| 105_350 + i * 250)
            .filter(|t| force(&mut a, &s, *t, lost).is_some())
            .collect::<Vec<_>>();
        assert!(taken.windows(2).all(|t| t[1] - t[0] >= 4000));
        assert_eq!(taken.iter().filter(|t| **t < 165_100).count(), 7);
        assert!(taken.iter().any(|t| *t >= 165_100));
    }

    #[test]
    fn a_wall_that_is_really_there_asks_only_once() {
        let (mut a, s) = forcing();
        let at = |moved, stuck, r| {
            signs(
                true,
                Estimate {
                    r,
                    moved,
                    stuck,
                    ..Estimate::default()
                },
            )
        };
        assert_eq!(force(&mut a, &s, 104_000, at(3., 1.9, 2.)), None);
        // The marker was 5 m off, so the next wall counts as well.
        assert_eq!(force(&mut a, &s, 104_000, at(3., 2., 2.)), Some("wall"));
        assert!(a.request(&s, Some(1), 109_000, at(3., 2., 2.)).is_some());
        a.result(109_000, Ok(109_000));
        a.lag(109_400, 109_400);
        a.outcome(Some(0.4), 0., 109_400);
        // Still pushing. The ring grows, but the player gets nowhere.
        assert_eq!(force(&mut a, &s, 120_000, at(20., 18., 6.)), None);
        // Away from the wall, what was pushed before no longer counts.
        assert_eq!(force(&mut a, &s, 121_000, at(21., 18., 4.)), None);
        assert_eq!(force(&mut a, &s, 121_250, at(21., 18., 6.)), Some("ring"));
        assert_eq!(force(&mut a, &s, 122_000, at(0., 0., 0.)), None);
        assert_eq!(force(&mut a, &s, 126_000, at(4., 3., 2.)), Some("wall"));
        // Outdoors it takes twice as much.
        let outside = Signs {
            indoor: false,
            ..at(4., 3.9, 2.)
        };
        assert_eq!(force(&mut a, &s, 131_000, outside), None);
    }

    #[test]
    fn stairs_and_jumps_count_indoors_and_facing_only_while_moving() {
        let up = |climbed| Estimate {
            r: 2.,
            moved: 4.,
            climbed,
            ..Estimate::default()
        };
        let (mut a, s) = forcing();
        assert_eq!(force(&mut a, &s, 104_000, signs(false, up(3.))), None);
        assert_eq!(force(&mut a, &s, 104_000, signs(true, up(1.9))), None);
        // The picture showed the same height, so the walls gave a wrong floor.
        assert_eq!(
            force(&mut a, &s, 104_000, signs(true, up(-2.5))),
            Some("floor")
        );
        assert_eq!(force(&mut a, &s, 134_400, signs(true, up(3.))), None);
        assert_eq!(
            force(&mut a, &s, 134_500, signs(true, up(3.))),
            Some("floor")
        );

        let (mut a, s) = forcing();
        a.uncertain(104_000);
        assert_eq!(force(&mut a, &s, 105_400, signs(true, up(0.))), None);
        assert_eq!(force(&mut a, &s, 105_500, signs(false, up(0.))), None);
        assert_eq!(
            force(&mut a, &s, 105_500, signs(true, up(0.))),
            Some("jump")
        );

        let (mut a, s) = forcing();
        let turned = |indoor, moving, doubt| Signs {
            doubt,
            moving,
            ..signs(indoor, up(0.))
        };
        // 180 means that the turning speed was never measured.
        for signs in [
            turned(true, true, 24.),
            turned(true, false, 60.),
            turned(true, true, 180.),
            turned(false, true, 34.),
        ] {
            assert_eq!(force(&mut a, &s, 104_000, signs), None);
        }
        assert_eq!(
            force(&mut a, &s, 104_000, turned(true, true, 25.)),
            Some("facing")
        );
        assert_eq!(
            force(&mut a, &s, 109_000, turned(false, true, 35.)),
            Some("facing")
        );
        a.begin();
        assert!(a.info["forced"].is_null() && a.forced.is_empty());
    }

    #[test]
    fn a_forced_picture_that_never_arrives_stops_the_presses() {
        let (mut a, s) = forcing();
        let lost = signs(
            true,
            Estimate {
                r: 30.,
                ..Estimate::default()
            },
        );
        assert!(a.request(&s, Some(1), 104_000, lost).is_some());
        a.result(104_000, Ok(104_000));
        assert_eq!(a.request(&s, Some(1), 109_000, lost), None);
        assert_eq!(a.info["state"], "unconfirmed");
        assert_eq!(a.request(&s, Some(1), 130_000, lost), None);
        // A late file says nothing about the reason any more.
        assert!(a.outcome(Some(9.), 0., 130_000).is_none());
    }
}
