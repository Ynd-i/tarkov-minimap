//! Single owner for a player's session. I/O workers hand observations to this
//! object, and the window consumes snapshots on logical changes. Movement
//! updates use the existing view's lightweight position and heading methods.
use crate::{
    content::{self, Answer, DataStore, Errand, Quests, RouteContext},
    ingest::Photo,
    profile::{self, Profile},
    raid::Raid,
    tracking::{self, Controls, DoubleTap, Fix, Tracker},
};
use serde_json::{json, Value};
use std::path::Path;

mod events;
mod movement;
mod shots;
#[cfg(test)]
mod tests;
pub use shots::{Shots, Signs};

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn stamp(v: &Value) -> i64 {
    v.as_i64().unwrap_or_default()
}
fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default()
}
fn key(v: &Value) -> &str {
    text(&v["key"])
}

#[derive(Debug)]
pub enum Effect {
    Notice(String, u32),
    LoadingMap,
    RaidWindow(bool),
    InspectPhoto {
        photo: Photo,
        read_panel: bool,
        own: bool,
    },
}

pub struct Session {
    pub profile: Profile,
    pub data: DataStore,
    pub quests: Quests,
    pub tracker: Tracker,
    pub raid: Raid,
    pub detected: Value,
    pub ui: Value,
    pub effects: Vec<Effect>,
    pub shots: Shots,
    pub controls: Controls,
    pub isolated: bool,
    pub trace_markers: bool,
    pub panel_busy: bool,
    pub listening: bool,
    pub last_fix: Value,
    pub trail: Vec<[f64; 2]>,
    pub history: Vec<Value>,
    detected_mode: String,
    pack_tap: DoubleTap,
    exits_tap: DoubleTap,
    keys: u32,
    gate_at: i64,
    settings_dirty: bool,
    quests_dirty: bool,
    saved_raid: Option<Value>,
    bundle_id: Option<(String, String, String)>,
    /// A way is being looked for in the background.
    searching: bool,
}

impl Session {
    pub fn new(profile: Profile, game_lang: &str, exe: &Path, isolated: bool) -> Self {
        let lang = profile::language(&profile.settings, game_lang);
        let mut data = DataStore::load_for_session(profile.root.join("mapdata"), &lang);
        data.floor_plans = profile.settings["floorPlans"] != false;
        let tracker = Tracker::new(&profile.settings, &profile.root, exe);
        let ui = json!({
            "maps":data.map_list(),"look":false,"friends":[],"ready":false,"errors":[],
            "player":null,"wallLayer":null,"bundle":null,"settings":profile.settings,
            "status":{"gameLang":game_lang,"paths":{},"logFolders":0,"hotkeys":{},
                "data":{"loading":false,"error":data.meta["error"]},
                "party":{"on":false,"code":"","available":true},
                "storage":data.cache_dir,"version":env!("CARGO_PKG_VERSION"),
                "facing":{"helper":"off"},"offline":{"tiles":0,"done":false}}
        });
        Self {
            profile,
            data,
            tracker,
            ui,
            isolated,
            trace_markers: false,
            quests: Quests::default(),
            raid: Raid::default(),
            detected: Value::Null,
            detected_mode: "Regular".into(),
            effects: vec![],
            history: vec![],
            trail: vec![],
            last_fix: Value::Null,
            shots: Shots::default(),
            controls: Controls::default(),
            panel_busy: false,
            listening: false,
            pack_tap: DoubleTap::new(None),
            exits_tap: DoubleTap::new(None),
            keys: 0,
            gate_at: 0,
            settings_dirty: false,
            quests_dirty: false,
            saved_raid: None,
            bundle_id: None,
            searching: false,
        }
    }

    pub fn requested_language(&self) -> String {
        profile::language(&self.profile.settings, text(&self.ui["status"]["gameLang"]))
    }

    pub fn needs_refresh(&self, now: i64) -> bool {
        self.data.lang != self.requested_language() || self.data.is_stale(now)
    }

    pub fn mode(&self) -> &str {
        match text(&self.profile.settings["modeOverride"]) {
            "" | "auto" => &self.detected_mode,
            v => v,
        }
    }

    pub fn map_key(&self) -> &str {
        let s = &self.profile.settings;
        let found = key(&self.detected);
        let valid = |id: &str| !id.is_empty() && self.data.def(id).is_some();
        let manual = text(&s["manualMap"]);
        if s["autoMap"] == true && valid(found) {
            return found;
        }
        if valid(manual) {
            return manual;
        }
        if valid(found) {
            return found;
        }
        if valid("customs") {
            return "customs";
        }
        self.data.map_defs.first().map_or("", key)
    }

    pub fn in_raid(&self) -> bool {
        self.detected.is_object() && self.raid.started()
    }

    pub fn select(&mut self, choice: Option<&str>) -> bool {
        if let Some(id) = choice {
            if self.data.def(id).is_none() {
                return false;
            }
            self.profile.settings["manualMap"] = id.into();
        }
        self.profile.settings["autoMap"] = choice.is_none().into();
        self.save_settings();
        true
    }

    pub fn set(&mut self, path: &str, value: Value) -> bool {
        if path == "autoShotKey"
            && !self.shots.info["keys"]
                .as_array()
                .is_some_and(|keys| keys.contains(&value))
        {
            return false;
        }
        if !self.profile.set(path, value) {
            return false;
        }
        if matches!(
            path,
            "liveMove"
                | "liveGeometry"
                | "liveFacing"
                | "show.walls"
                | "walkSpeed"
                | "sprintSpeed"
                | "normalTurn"
                | "proneTurn"
                | "aimTurn"
        ) {
            self.tracker.configure(&self.profile.settings);
            if path == "show.walls" && self.profile.settings["show"]["walls"] == false {
                self.ui["wallLayer"] = Value::Null;
            }
        }
        if path == "floorPlans" {
            self.data.floor_plans = self.profile.settings["floorPlans"] != false;
            self.reload_map();
        }
        if path == "packMark" && self.profile.settings["packMark"] == false {
            self.raid.pack = Value::Null;
        }
        if path == "exitRead" && self.profile.settings["exitRead"] == false {
            self.shots.clear_panel();
        }
        if path == "modeOverride" {
            self.refresh_rules();
        }
        self.save_settings();
        true
    }

    /// Bind the preference to the map at input time. Only the disk write
    /// may be deferred, since another map can be selected in the meantime.
    pub fn remember_zoom(&mut self, ppm: f64) {
        let map = self.map_key().to_owned();
        if map.is_empty() || !ppm.is_finite() || ppm <= 0. {
            return;
        }
        let value = (ppm * 1000.).round() / 1000.;
        self.profile.settings["zoom"][&map] = value.into();
        self.ui["settings"]["zoom"][map] = value.into();
    }

    pub fn sync_view(&mut self, view: &mut crate::layout::MapView, t: i64) {
        view.sync(&self.ui, t);
        if let Some(follow) = view.take_follow_change() {
            self.ui["settings"]["follow"] = follow.into();
            if self.profile.set("follow", follow.into()) {
                self.save_settings();
            }
        }
    }

    pub fn save_settings(&mut self) {
        match self.profile.save_settings() {
            Ok(()) => self.settings_dirty = false,
            Err(e) if !self.settings_dirty => {
                self.settings_dirty = true;
                self.notice(format!("Could not save settings. {e}"), 6000);
            }
            Err(_) => {}
        }
    }

    pub fn save_quests(&mut self) {
        match self.profile.save_quests() {
            Ok(()) => self.quests_dirty = false,
            Err(e) if !self.quests_dirty => {
                self.quests_dirty = true;
                self.notice(format!("Could not save quest history. {e}"), 6000);
            }
            Err(_) => {}
        }
    }

    pub fn flush(&mut self) {
        // Always collect new measurements before retrying an earlier write.
        if self.tracker.save_into(&mut self.profile.settings) || self.settings_dirty {
            self.save_settings();
        }
        if self.quests_dirty {
            self.save_quests();
        }
        if let Some(next) = self.raid.snapshot() {
            if self.saved_raid.as_ref() != Some(&next)
                && profile::write_json(&self.profile.root.join("raid-now.json"), &next).is_ok()
            {
                self.saved_raid = Some(next);
            }
        }
    }

    fn notice(&mut self, msg: String, ms: u32) {
        self.effects.push(Effect::Notice(msg, ms));
    }

    pub fn startup_report(&self) -> Value {
        let mut status = self.ui["status"].clone();
        if let Some(party) = status["party"].as_object_mut() {
            party.remove("code");
            party.remove("name");
        }
        let mut raid = self.ui["raid"].clone();
        let iso = |at: chrono::DateTime<chrono::Utc>| {
            at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        };
        raid["started"] = json!(self.raid.data["startT"]
            .as_i64()
            .filter(|&t| t > 0)
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(iso));
        json!({"at":iso(chrono::Utc::now()), "map":self.ui["map"], "status":status,
               "raid":raid, "quests":self.quests.summary()})
    }

    pub fn refresh_status(&mut self) {
        let mut tracking = self.tracker.status();
        if self.ui["status"]["facing"]["calibrated"] == false
            && tracking["facing"]["calibrated"] == true
        {
            self.notice(
                "Facing measured: the arrow now turns with your mouse".into(),
                4000,
            );
        }
        let s = &self.profile.settings;
        let mode = self.mode().to_owned();
        let helper = self.ui["status"]["facing"]["helper"].take();
        let look = self.ui["look"].clone();
        let ready = self.ui["ready"].clone();
        let requested = self.requested_language();
        let status = &mut self.ui["status"];
        for k in ["facing", "motion", "corrections", "geometry"] {
            status[k] = tracking[k].take();
        }
        status["mode"] = mode.as_str().into();
        status["detectedMode"] = self.detected_mode.as_str().into();
        status["modeOverride"] = s["modeOverride"].clone();
        status["customControls"] = s["controlsDir"].is_string().into();
        status["lang"] = self.data.lang.as_str().into();
        status["requestedLang"] = requested.into();
        status["ready"] = ready;
        status["data"]["has"] = self.data.has_data().into();
        status["data"]["fetchedAt"] = self.data.meta["fetchedAt"].clone();
        status["data"]["seasonError"] = if content::data_mode(&mode) == "pvp-season" {
            self.data.meta["seasonError"].clone()
        } else {
            Value::Null
        };
        status["facing"]["helper"] = helper;
        status["facing"]["turning"] = look;
        status["autoShot"] = self.shots.status(s);
        let pack = self
            .controls
            .pack
            .as_ref()
            .filter(|_| s["packMark"] != false);
        status["pack"] = json!({"on":s["packMark"]!=false,"key":pack.map(|p|&p.name),"double":pack.is_none_or(|p|p.double)});
        let exits = self
            .controls
            .exits
            .as_ref()
            .filter(|_| self.listening && s["exitRead"] != false);
        status["exitRead"] = json!({"on":s["exitRead"]!=false,"key":exits.map(|p|&p.name),
            "double":exits.is_none_or(|p|p.double),"shots":s["autoShot"],"last":status["exitRead"]["last"]});
    }

    /// Read the drawing again with the next sync.
    pub fn reload_map(&mut self) {
        self.bundle_id = None;
    }

    /// The map bundle and quest index are large. Rebuild them only when their
    /// identity changes or after a successful reference-data refresh.
    pub fn sync(&mut self, planning: bool) -> bool {
        let id = self.map_key().to_owned();
        let mode = self.mode().to_owned();
        let api = if key(&self.detected) == id {
            text(&self.detected["apiMapId"])
        } else {
            ""
        };
        let identity = (id.clone(), mode.clone(), api.to_owned());
        let reload = self.bundle_id.as_ref() != Some(&identity);
        if reload {
            self.ui["bundle"] = self.data.map_bundle(&id, &mode, api);
            self.ui["maps"] = self.data.map_list();
            self.ui["index"] = Value::Null;
            self.bundle_id = Some(identity);
        }
        self.ui["settings"] = self.profile.settings.clone();
        self.ui["map"] = json!({"key":id,"detectedKey":self.detected["key"],"auto":self.profile.settings["autoMap"]});
        self.ui["trail"] = json!(self.trail);
        self.ui["pack"] = self.raid.pack.clone();
        self.ui["raid"] = self.raid.info(&self.detected["key"], &self.profile.quests);
        // A newer game event or a profile wipe can prune old manual marks
        // during payload construction. Persist those removals across restarts.
        let marks = |user: &Value| {
            ["manual", "done", "auto", "checked", "tally"].map(|name| {
                user[name][&mode]
                    .as_object()
                    .map_or(0, serde_json::Map::len)
            })
        };
        let before = marks(&self.profile.quests);
        self.ui["quests"] = self
            .quests
            .payload(&self.data, &mut self.profile.quests, &mode, &id);
        if marks(&self.profile.quests) != before {
            self.save_quests();
        }
        let exits = content::route_exits(
            &self.raid.rules["extracts"],
            &self.ui["raid"],
            &self.profile.settings["show"],
        );
        let mut ctx = RouteContext {
            raid: &mut self.raid.data,
            info: &self.ui["raid"],
            player: &self.ui["player"],
            exits: &exits,
        };
        let route = self
            .quests
            .route(&self.data, &mut self.profile.quests, &mode, &id, &mut ctx);
        if planning {
            self.ui["plan"] =
                self.quests
                    .plan(&self.data, &mut self.profile.quests, &mode, &mut ctx);
            self.ui["traders"] = self
                .quests
                .traders(&self.data, &mut self.profile.quests, &mode);
            if self.ui["index"].is_null() {
                self.ui["index"] = self.data.quest_index(&mode);
            }
        } else {
            self.ui["plan"] = Value::Null;
            if let Some(ui) = self.ui.as_object_mut() {
                ui.shift_remove("traders");
            }
            self.ui["index"] = Value::Null;
        }
        self.ui["route"] = route;
        self.ui["planRoute"] = Value::Null;
        self.refresh_status();
        reload
    }

    pub fn preview_route(&mut self, map: &str) {
        let mode = self.mode().to_owned();
        let exits = content::route_exits(
            &self.raid.rules["extracts"],
            &self.ui["raid"],
            &self.profile.settings["show"],
        );
        let mut ctx = RouteContext {
            raid: &mut self.raid.data,
            info: &self.ui["raid"],
            player: &self.ui["player"],
            exits: &exits,
        };
        self.ui["planRoute"] =
            self.quests
                .route(&self.data, &mut self.profile.quests, &mode, map, &mut ctx);
    }

    /// The next way to look for in the background, one at a time: the whole
    /// route, then from the player to the next stop.
    pub fn errand(&mut self) -> Option<Errand> {
        let route = &self.ui["route"];
        if self.searching
            || !self.in_raid()
            || route["live"] != true
            || self.profile.settings["show"]["route"] == false
        {
            return None;
        }
        let map = key(route).to_owned();
        let errand = if route["walk"] == true {
            let user = &self.profile.quests;
            Errand::leg(
                &self.data.cache_dir,
                self.data.def(&map)?,
                || content::conditions(&self.raid.rules, &user["packed"]),
                [route, &self.ui["player"], &self.ui["leg"]],
            )
        } else {
            let mode = self.mode().to_owned();
            let show = &self.profile.settings["show"];
            let rules = &self.raid.rules;
            let exits = content::route_exits(&rules["extracts"], &self.ui["raid"], show);
            let ctx = RouteContext {
                raid: &mut self.raid.data,
                info: &self.ui["raid"],
                player: &self.ui["player"],
                exits: &exits,
            };
            let user = &mut self.profile.quests;
            self.quests
                .errand(&self.data, user, &mode, &map, &ctx, rules)
        };
        self.searching = errand.is_some();
        errand
    }

    /// Take over a way that was found. Returns whether the route is another one.
    pub fn answer(&mut self, answer: Answer) -> bool {
        self.searching = false;
        let raid = &mut self.raid.data;
        match answer {
            Answer::Leg(leg) => self.ui["leg"] = leg,
            // Quests or exits can change during the search. Then it starts over.
            Answer::Route(base, found) if raid["route"] == base => {
                if let Some(route) = found {
                    raid["route"] = route;
                    return true;
                }
                raid["route"]["walk"] = false.into();
            }
            Answer::Route(..) => {}
        }
        false
    }

    pub fn edit(&mut self, action: &str, id: &str, value: &Value, now: i64) -> Value {
        let mode = self.mode().to_owned();
        let user = &mut self.profile.quests;
        let result = match action {
            "exit-number" => json!({"ok":self.raid.number(user,id,stamp(value))}),
            "exit-character" => {
                json!(self.in_raid() && self.raid.set_character(id, &self.profile.quests))
            }
            "exit-not-mine" => self.raid.hide_exit(user, id, now),
            "exit-side" => self.raid.cycle(user, now),
            "pack-clear" => {
                self.raid.pack = Value::Null;
                return json!(true);
            }
            "route-here" => {
                let ok = content::route_here(&mut self.raid.data, &self.ui["player"]);
                if ok {
                    self.notice("New route from your position".into(), 2600);
                }
                return json!(ok);
            }
            "facing-reset" => {
                self.tracker.clear_calibration();
                self.profile.settings["facing"] = json!({"k":null,"sens":null});
                // It was a share of the speed that is now measured again.
                self.profile.settings["normalTurn"] = json!(0);
                self.tracker.configure(&self.profile.settings);
                self.save_settings();
                let message = if self.profile.settings["autoShot"] == true
                    && crate::layout::shot_error(text(&self.shots.info["state"])).is_none()
                {
                    "Measuring your turning again from the next screenshots"
                } else {
                    "Take two screenshots a few seconds apart with a quarter turn in between"
                };
                self.notice(message.into(), 4000);
                return json!(true);
            }
            _ => json!(self
                .quests
                .edit(&self.data, user, &mode, action, id, value, now)),
        };
        if result == true || result["ok"] == true {
            self.save_quests();
        }
        result
    }
}
