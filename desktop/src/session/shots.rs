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
        if self.info["state"] == "unconfirmed" {
            self.info["state"] = "waiting".into();
        }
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

    fn due(
        &mut self,
        settings: &Value,
        now: i64,
        est: Option<Estimate>,
        doubt: f64,
        near_peer: bool,
    ) -> bool {
        let since = now - self.last;
        let interval = stamp(&settings["autoShotSeconds"]).clamp(5, 120) * 1000;
        if since < interval {
            return false;
        }
        if settings["autoShotSmart"] == false || (self.unsure > self.last && now >= self.unsure) {
            return true;
        }
        let Some(est) = est else {
            return true;
        };
        self.info["ring"] = ((est.r * 10.).round() / 10.).into();
        self.info["doubt"] = doubt.round().into();
        est.r >= 8.
            || doubt >= 12.
            || near_peer && (est.r >= 4. || est.moved >= 5. || doubt >= 8.)
            || since >= (2 * interval).max(60_000) && (est.moved > 0.5 || doubt > 4.2)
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
        est: Option<Estimate>,
        doubt: f64,
        near_peer: bool,
    ) -> Option<u16> {
        if settings["autoShot"] != true {
            return None;
        }
        if let Some((_, vk)) = self.pressed.filter(|_| now - self.last >= 5000) {
            self.pressed = None;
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
        if panel
            || self.opening(settings, age, now)
            || self.due(settings, now, est, doubt, near_peer)
        {
            Some(vk)
        } else {
            None
        }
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
        assert_eq!(a.request(&json!({}), start, 20000, None, 0., false), None);
        assert_eq!(a.request(&enabled, None, 20000, None, 0., false), None);
        assert_eq!(a.request(&enabled, start, 20000, None, 0., false), Some(44));
        a.result(20000, Ok(20000));
        assert_eq!(a.request(&enabled, start, 35000, None, 0., false), None);
        assert_eq!(a.info["state"], "unconfirmed");
        assert_eq!(a.lag(40000, 40000), (SHOT_LAG_MS, false));
        assert_eq!(a.request(&enabled, start, 51000, None, 0., false), Some(44));
        a.bind(Err("missing"), &enabled);
        assert_eq!(a.request(&enabled, start, 55000, None, 0., false), None);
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
        assert_eq!(a.request(&settings, raid, 25000, None, 0., false), None);
        assert_eq!(a.info["state"], "waiting");
        assert_eq!(
            a.request(&settings, raid, 30000, None, 0., false),
            Some(123)
        );
        a.result(30000, Ok(30000));
        assert_eq!(a.lag(30000, 30000), (0, true));
        assert_eq!(a.request(&settings, raid, 35000, None, 0., false), None);
        assert_eq!(a.info["state"], "confirmed");
        assert_eq!(a.info["taken"], 1);
        a.bind(Ok(&c), &json!({"autoShot":false,"autoShotKey":"F12"}));
        assert_eq!(a.info["key"], "F12");
        assert_eq!(a.info["state"], "off");
        assert_eq!(a.info["taken"], 0);
        a.panel(40000);
        assert_eq!(a.next_panel(), None);
        assert_eq!(a.request(&settings, raid, 50000, None, 0., false), None);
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
            a.request(&settings, Some(50000), 102200, None, 0., false),
            None
        );
        assert_eq!(a.next_panel(), Some(102700));
        assert_eq!(
            a.request(&settings, Some(50000), 102700, None, 0., false),
            None
        );
        assert_eq!(a.next_panel(), Some(103600));
        assert_eq!(
            a.request(&settings, Some(50000), 105000, None, 0., false),
            None
        );
        assert!(a.next_panel().is_none());
        assert_eq!(a.info["state"], "unconfirmed");
        a.lag(110000, 110000);
        assert_eq!(
            a.request(&settings, Some(50000), 110100, None, 0., false),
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
            a.request(&settings, Some(10000), 221000, None, 0., false),
            None
        );
        assert_eq!(a.lag(161100, 221200), (1090, true));
        assert_eq!(
            a.request(&settings, Some(11000), 222000, None, 0., false),
            None
        );
        assert_eq!(
            a.request(&settings, Some(70000), 280000, None, 0., false),
            Some(44)
        );
        // A later adjustment forward may not hide a missing file.
        a.result(280000, Ok(350000));
        assert_eq!(
            a.request(&settings, Some(75000), 285000, None, 0., false),
            None
        );
        assert_eq!(a.info["state"], "unconfirmed");
        a.lag(355100, 285200);
        assert_eq!(
            a.request(&settings, Some(135200), 345200, None, 0., false),
            Some(44)
        );
        for age in [-1, 75 * 60_000 + 1] {
            assert_eq!(
                a.request(&settings, Some(age), 345200, None, 0., false),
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
                .request(&settings, Some(age), now, None, 0., false)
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
}
