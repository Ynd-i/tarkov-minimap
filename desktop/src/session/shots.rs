//! Timing and opt-in policy for the game's own screenshot binding.
//! All foreground, cursor and button checks happen again at the OS boundary.
use super::{num, stamp, text};
use crate::tracking::{sync_binding, Controls, Estimate, SHOT_LAG_MS};
use serde_json::{json, Value};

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
            self.panel_request = Some((t + 700, false));
        }
    }

    pub fn clear_panel(&mut self) {
        self.panel_time = None;
        self.panel_request = None;
    }

    pub fn wants_panel(&self, t: i64, own: bool, watched: bool, listed: bool) -> bool {
        self.panel_time
            .is_some_and(|at| t - at > -300 && t - at < 9000)
            || (!own && !watched && !listed)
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
        if self.key.is_none() || self.info["state"] == "unconfirmed" || self.pressed.is_some() {
            self.panel_attempt(now, false);
            return None;
        }
        let vk = self.key?;
        if !raid_age.is_some_and(|age| (0..=75 * 60_000).contains(&age)) {
            self.info["state"] = "waiting".into();
            self.panel_request = None;
            return None;
        }
        let panel = self.panel_request.is_some_and(|(due, _)| now >= due);
        if panel || self.due(settings, now, est, doubt, near_peer) {
            Some(vk)
        } else {
            None
        }
    }

    fn panel_attempt(&mut self, now: i64, accepted: bool) {
        if let Some((due, retried)) = self.panel_request {
            if now >= due {
                self.panel_request =
                    (!accepted && !retried && now - due < 500).then_some((now + 500, true));
            }
        }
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
            a.request(&settings, Some(50000), 100800, None, 0., false),
            None
        );
        assert_eq!(a.next_panel(), Some(101300));
        assert_eq!(
            a.request(&settings, Some(50000), 101300, None, 0., false),
            None
        );
        assert!(a.next_panel().is_none());
        assert_eq!(
            a.request(&settings, Some(50000), 105000, None, 0., false),
            None
        );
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
    fn calibrated_latency_and_panel_window() {
        let mut a = bound();
        for (i, ms) in [300, 410, 80].into_iter().enumerate() {
            let at = 100000 + i as i64 * 10000;
            a.result(at, Ok(at));
            assert_eq!(a.lag(at + ms + 10, at + ms + 50), (ms, true));
        }
        assert_eq!(a.lag(145000, 145000), (300, false));
        a.panel(146000);
        assert!(a.wants_panel(146750, true, true, false));
        assert!(!a.wants_panel(155000, true, true, false));
        assert_eq!(a.next_panel(), Some(146700));
        a.result(146700, Err("pointer"));
        assert_eq!(a.next_panel(), Some(147200));
        a.result(147200, Err("pointer"));
        assert!(a.next_panel().is_none());
    }
}
