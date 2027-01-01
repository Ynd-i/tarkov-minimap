use super::*;
use crate::layout::MapView;
use crate::tracking::{Estimate, Groups, EXITS_BIT, PACK_BIT};

/// Maps with next to nothing under the open sky.
const ALL_INDOORS: [&str; 3] = ["factory", "the-lab", "the-labyrinth"];

impl Session {
    pub fn bind_controls(&mut self, controls: Result<Controls, &'static str>, now: i64) -> Groups {
        let s = &self.profile.settings;
        self.shots.clear_panel();
        if !self.isolated {
            self.shots.bind(controls.as_ref().map_err(|e| *e), s);
        }
        self.controls = controls.unwrap_or_default();
        self.tracker.keys(0, now, true);
        self.tracker.set_controls(&self.controls);
        self.pack_tap = DoubleTap::new(self.controls.pack.as_ref());
        self.exits_tap = DoubleTap::new(self.controls.exits.as_ref());
        self.keys = 0;
        self.controls.groups(
            s["liveMove"] == true,
            s["packMark"] != false,
            s["exitRead"] != false,
        )
    }

    /// Whether the player has changed the controls in the game. A file that
    /// cannot be read, such as while the game writes it, changes nothing.
    pub fn controls_changed(&self, read: &Result<Controls, &'static str>) -> bool {
        read.as_ref().is_ok_and(|c| *c != self.controls)
    }

    pub fn watched(&self) -> bool {
        self.listening && self.profile.settings["liveMove"] == true
    }

    pub fn set_listening(&mut self, status: &str) {
        self.listening = status == "listening";
        self.ui["status"]["facing"]["helper"] = status.into();
    }

    /// Nothing reports the mouse and keys any more. A key that was down never
    /// comes up again, so let go of it, or the marker walks on for good.
    pub fn input_lost(&mut self, view: &mut MapView, t: i64) {
        self.foreground(view, false, t);
        self.tracker.keys(0, t, true);
        self.keys = 0;
        self.set_listening("failed");
    }

    pub fn foreground(&mut self, view: &mut MapView, on: bool, t: i64) {
        self.gate_at = t;
        if !on {
            self.tracker.lower(t);
        }
        self.ui["look"] = on.into();
        view.set_look(on);
    }

    fn mark_pack(&mut self, t: i64) {
        let player = &self.ui["player"];
        if player.is_null() {
            self.notice(
                "Backpack drop seen, but your position is not known yet".into(),
                4000,
            );
            return;
        }
        let est = self
            .tracker
            .estimate()
            .filter(|_| self.profile.settings["liveMove"] == true);
        let r = est.map_or_else(
            || (2. + (t - stamp(&player["t"])) as f64 * 0.003).min(60.),
            |p| p.r,
        );
        self.raid.pack = json!({"key":self.detected["key"],"t":t,"y":player["y"],
            "x":est.map_or_else(||num(&player["x"]),|p|p.x),"z":est.map_or_else(||num(&player["z"]),|p|p.z),
            "r":r.round(),"pending":true});
        self.notice("Backpack marked on the map".into(), 3000);
    }

    pub fn keys(&mut self, mask: u32, t: i64) -> bool {
        let pressed = mask & !self.keys;
        let released = self.keys & !mask;
        self.keys = mask;
        let pack = pressed & PACK_BIT != 0
            && self.profile.settings["packMark"] != false
            && self.pack_tap.press(t)
            && self.in_raid();
        if pack {
            self.mark_pack(t);
        }
        let on_release = self.controls.exits.as_ref().is_some_and(|k| k.release);
        let exits = if on_release { released } else { pressed };
        if exits & EXITS_BIT != 0
            && self.profile.settings["exitRead"] != false
            && self.exits_tap.press(t)
            && self.in_raid()
        {
            self.shots.panel(t);
        }
        if self
            .tracker
            .keys(mask & !(PACK_BIT | EXITS_BIT), t, t - self.gate_at < 80)
        {
            self.shots.uncertain(t);
        }
        pack
    }

    pub fn turn(&mut self, view: &mut MapView, counts: f64, t: i64) -> bool {
        let Some(yaw) = self.tracker.turn(counts, t) else {
            return false;
        };
        if self.ui["player"].is_null() {
            return false;
        }
        self.facing(view, tracking::quat_of_yaw(yaw));
        true
    }

    /// Turn the arrow to where a changed turning speed puts it.
    pub fn refresh_facing(&mut self, view: &mut MapView) {
        let on = self.profile.settings["liveFacing"] == true && !self.ui["player"].is_null();
        if let Some(yaw) = self.tracker.yaw().filter(|_| on) {
            self.facing(view, tracking::quat_of_yaw(yaw));
        }
    }

    /// Show on the map whether the player is taken to be aiming.
    pub fn show_aim(&mut self, view: &mut MapView) -> bool {
        let on = self.tracker.aiming();
        if self.ui["aiming"] == on {
            return false;
        }
        self.ui["aiming"] = on.into();
        view.set_aiming(on);
        true
    }

    pub fn flip_aim(&mut self, view: &mut MapView, t: i64) {
        let text = match self.tracker.flip_aim(t) {
            Some(true) => "Aiming",
            Some(false) => "Not aiming",
            None => "Only needed while the game switches aiming with each click",
        };
        self.refresh_facing(view);
        self.notice(text.into(), 2000);
    }

    pub fn facing(&mut self, view: &mut MapView, q: [f64; 4]) {
        self.ui["player"]["q"] = json!(q);
        view.live_facing(&self.ui["player"]["q"]);
    }

    pub(super) fn set_estimate(&mut self, est: Estimate) {
        let player = &mut self.ui["player"];
        player["x"] = est.x.into();
        player["z"] = est.z.into();
        player["r"] = est.r.into();
    }

    pub fn position(&mut self, view: &mut MapView, x: f64, z: f64, r: f64) {
        let player = &mut self.ui["player"];
        player["x"] = x.into();
        player["z"] = z.into();
        player["r"] = r.into();
        view.live_position(x, z, r);
    }

    pub fn tick(&mut self, view: &mut MapView, now: i64) -> bool {
        let Some(est) = self.tracker.tick(now) else {
            return false;
        };
        if self.ui["player"].is_null() {
            return false;
        }
        self.position(view, est.x, est.z, est.r);
        true
    }

    pub fn update_walls(&mut self, view: &mut MapView) -> bool {
        let layer = if self.profile.settings["show"]["walls"] == true {
            self.tracker
                .wall_layer()
                .map(|layer| json!(layer))
                .unwrap_or_default()
        } else {
            Value::Null
        };
        if self.ui["wallLayer"] == layer {
            return false;
        }
        view.set_walls(&layer);
        self.ui["wallLayer"] = layer;
        true
    }

    pub fn self_position(&mut self, now: i64) -> Value {
        let p = &self.ui["player"];
        if !self.in_raid() {
            return json!({"inRaid":false});
        }
        if p.is_null() {
            return json!({"inRaid":true,"map":self.detected["key"]});
        }
        let watched = self.watched();
        let r = p["r"]
            .as_f64()
            .filter(|_| watched)
            .unwrap_or_else(|| (2. + (now - stamp(&p["t"])).max(0) as f64 * 0.003).min(150.));
        let v = watched.then(|| self.tracker.velocity());
        let yaw = serde_json::from_value::<[f64; 4]>(p["q"].clone())
            .ok()
            .and_then(tracking::yaw_of);
        json!({"map":self.detected["key"],"x":p["x"],"y":p["y"],"z":p["z"],"yaw":yaw,
            "vx":v.map(|a|a[0]),"vz":v.map(|a|a[1]),"r":r,"inRaid":true})
    }

    /// `indoor` is what the map drawing says about the player's position.
    pub fn shot_request(&mut self, tick: i64, wall_time: i64, indoor: bool) -> Option<u16> {
        if self.isolated {
            return None;
        }
        let raid_age = self
            .in_raid()
            .then(|| wall_time.saturating_sub(stamp(&self.raid.data["startT"])));
        let est = self
            .tracker
            .estimate()
            .filter(|_| self.watched() && self.ui["player"].is_object());
        let doubt = if self.profile.settings["liveFacing"] == true {
            self.tracker.doubt()
        } else {
            0.
        };
        let friend = self.ui["friends"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|f| {
                f["inRaid"] == true && f["map"] == self.detected["key"] && stamp(&f["age"]) < 12000
            });
        let signs = Signs {
            est,
            doubt,
            near_peer: friend,
            moving: self.tracker.moving(),
            aiming: self.tracker.aiming(),
            indoor: indoor || ALL_INDOORS.contains(&text(&self.detected["key"])),
        };
        self.shots
            .request(&self.profile.settings, raid_age, tick, signs)
    }
}
