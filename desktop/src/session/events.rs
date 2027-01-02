use super::*;
use crate::tracking::{event_base, preset_for};

/// A location can refine the variant but must never substitute the standard
/// wall set when an unrecognized scene was explicitly recorded.
fn detect(data: &DataStore, event: &Value, previous: &Value, seen: bool) -> Option<Value> {
    let scene = event["kind"] == "scene";
    let path = text(&event["scene"]);
    let raw = if scene { preset_for(path) } else { None };
    let mut found = if scene {
        data.resolve_scene(path).or_else(|| {
            let preset = raw?;
            let base = path.rsplit(['/', '\\']).next()?;
            data.resolve_scene(&format!("maps/{base}"))
                .or_else(|| data.resolve_name_id(event_base(preset)?))
        })
    } else {
        data.resolve_name_id(text(&event["nameId"]))
    }?;
    let scene_preset = if scene {
        raw
    } else if key(previous) == key(&found) {
        previous["scenePreset"].as_str()
    } else {
        None
    };
    let preset = scene_preset.or_else(|| {
        if seen || scene {
            return None;
        }
        preset_for(text(
            &data.dataset("regular")?.maps[text(&found["apiMapId"])]["scenePath"],
        ))
    });
    found["preset"] = json!(preset);
    found["scenePreset"] = json!(scene_preset);
    found["t"] = if scene || previous.is_null() {
        &event["t"]
    } else {
        &previous["t"]
    }
    .clone();
    Some(found)
}

fn latest(data: &DataStore, events: &[Value]) -> Value {
    let scene = events.iter().rposition(|e| e["kind"] == "scene");
    let previous = scene
        .and_then(|i| detect(data, &events[i], &Value::Null, false))
        .unwrap_or_default();
    for ev in events[scene.map_or(0, |i| i + 1)..].iter().rev() {
        if ev["kind"] != "location"
            || scene.is_some_and(|i| stamp(&ev["t"]) < stamp(&events[i]["t"]))
        {
            continue;
        }
        if let Some(mut found) = detect(data, ev, &previous, scene.is_some()) {
            if let Some(i) = scene {
                found["t"] = events[i]["t"].clone();
            }
            return found;
        }
    }
    previous
}

impl Session {
    fn reset_tracking(&mut self) {
        self.tracker.reset();
        self.quests.reset_progress();
        self.last_fix = Value::Null;
        self.ui["player"] = Value::Null;
        self.ui["wallLayer"] = Value::Null;
        self.ui["leg"] = Value::Null;
        self.trail.clear();
    }

    pub(super) fn refresh_rules(&mut self) {
        let map = key(&self.detected);
        self.raid.rules = self
            .data
            .raid_rules(map, self.mode(), text(&self.detected["apiMapId"]))
            .unwrap_or_default();
        self.tracker.set_map(map, self.detected["preset"].as_str());
        self.raid.settle(&self.profile.quests);
    }

    /// Returns true if the displayed quests or route supplies need an update.
    pub fn replace_data(&mut self, mut data: DataStore) -> bool {
        data.floor_plans = self.data.floor_plans;
        if self.data.same_catalog(&data) {
            let items_changed = !self.data.same_items(&data);
            self.data = data;
            return items_changed;
        }
        self.data = data;
        self.bundle_id = None;
        self.detected_mode = self.quests.rebuild(&self.data, &self.history);
        let found = latest(&self.data, &self.history);
        if key(&self.detected) != key(&found) || self.detected["preset"] != found["preset"] {
            self.reset_tracking();
        }
        self.detected = found;
        self.refresh_rules();
        true
    }

    /// The current data, as if a download had failed. Stands in for a refresh that
    /// panicked.
    pub fn unrefreshed(&self) -> DataStore {
        let mut data = self.data.clone();
        data.lang = self.requested_language();
        // The catalogue comes first. Without the rest it is still up to date.
        if self.ui["status"]["data"]["loading"] == true {
            data.meta["error"] = "The download stopped".into();
        }
        data
    }

    pub fn replay(&mut self, events: Vec<Value>, now: i64) {
        self.detected_mode = self.quests.rebuild(&self.data, &events);
        let mut raid = Raid::default();
        let mut sensitivity = None;
        for ev in &events {
            let t = stamp(&ev["t"]);
            match text(&ev["kind"]) {
                "sens" if num(&ev["value"]) > 0. => sensitivity = ev["value"].as_f64(),
                "scene" => raid.scene(t),
                "selected" | "location" | "character" | "transit" => raid.character(ev),
                "start" => raid.data["startT"] = t.into(),
                "end" if raid.started() && t >= stamp(&raid.data["startT"]) => {
                    raid.data["endT"] = t.into()
                }
                "pos" if raid.started() => {
                    raid.note_spawn(ev);
                }
                "clock" if raid.data["endT"].is_null() && stamp(&ev["endT"]) > 0 => {
                    raid.data["clockEnd"] = ev["endT"].clone()
                }
                _ => {}
            }
        }
        // It was recorded at the time if the minimap was running.
        if let Some(t) = raid.overdue(now) {
            raid.data["endT"] = t.into();
        }
        if let Some(final_value) = sensitivity {
            self.tracker.set_sensitivity(final_value);
        }
        let found = latest(&self.data, &events);
        let changed = ["sceneT", "startT", "endT"]
            .iter()
            .any(|&k| raid.data[k] != self.raid.data[k])
            || key(&self.detected) != key(&found)
            || self.detected["preset"] != found["preset"];
        if changed {
            self.reset_tracking();
        }
        let previous = self
            .raid
            .snapshot()
            .filter(|v| v["startT"] == raid.data["startT"]);
        if raid.started() {
            if let Some(saved) = previous
                .or_else(|| profile::read_json(&self.profile.root.join("raid-now.json")).ok())
            {
                raid.restore(&saved);
            }
            if raid.data["firstPos"].is_object() {
                raid.note_start(&raid.data["firstPos"].clone());
            }
        }
        if self.raid.started() && !raid.started() {
            self.effects.push(Effect::RaidWindow(false));
        }
        self.history = events;
        self.raid = raid;
        self.begin_quests();
        self.detected = found;
        self.refresh_rules();
    }

    fn begin_quests(&mut self) {
        let start = stamp(&self.raid.data["startT"]);
        if self.raid.started() && content::forget_guesses(&mut self.profile.quests, start) {
            self.save_quests();
        }
    }

    /// End a raid whose end the game never logged. Returns true if there was one.
    pub fn end_overdue(&mut self, now: i64) -> bool {
        let Some(t) = self.raid.overdue(now) else {
            return false;
        };
        self.event(json!({"kind":"end","t":t}), now);
        true
    }

    pub fn event(&mut self, ev: Value, now: i64) {
        // Zone entry is transient diagnostic evidence. Never replay it as quest progress.
        if ev["kind"] == "markerZone" {
            if self.trace_markers {
                if let Some(record) = self.marker_trace(&ev) {
                    if let Err(e) =
                        profile::append(&self.profile.root, "marker-zones.jsonl", &record)
                    {
                        self.notice(format!("Could not save marker trace. {e}"), 6000);
                    }
                }
            }
            return;
        }
        self.apply_event(&ev, now);
        self.history.push(ev);
    }

    fn apply_event(&mut self, ev: &Value, now: i64) {
        let t = stamp(&ev["t"]);
        match text(&ev["kind"]) {
            "mode" => {
                self.detected_mode = text(&ev["mode"]).to_owned();
                self.refresh_rules();
            }
            "sens" => self.tracker.set_sensitivity(num(&ev["value"])),
            "start" => {
                self.raid.data["startT"] = t.into();
                self.begin_quests();
                self.raid.settle(&self.profile.quests);
                self.shots.begin();
                self.effects.push(Effect::RaidWindow(true));
            }
            "end" if self.raid.started() && t >= stamp(&self.raid.data["startT"]) => {
                self.raid.data["endT"] = t.into();
                let record = self
                    .raid
                    .end_record(&mut self.profile.quests, &self.last_fix, now);
                if !self.isolated {
                    let _ = profile::append(&self.profile.root, "raids.jsonl", &record);
                }
                self.tracker.reset();
                self.ui["wallLayer"] = Value::Null;
                self.quests.reset_progress();
                self.raid.pack = Value::Null;
                self.shots.clear_panel();
                content::unpack_used(&mut self.profile.quests);
                self.save_quests();
                self.effects.push(Effect::RaidWindow(false));
            }
            "pos" => self.position_event(ev, now),
            "clock" if self.raid.data["endT"].is_null() && stamp(&ev["endT"]) > 0 => {
                self.raid.data["clockEnd"] = ev["endT"].clone();
            }
            "selected" | "character" | "transit" => {
                self.raid.character(ev);
                self.raid.settle(&self.profile.quests);
            }
            "scene" | "location" => {
                let scene = ev["kind"] == "scene";
                if scene {
                    self.raid.scene(t);
                    self.reset_tracking();
                    self.shots.clear_panel();
                    self.ui["status"]["exitRead"]["last"] = Value::Null;
                } else {
                    if t < stamp(&self.raid.data["sceneT"]) {
                        return;
                    }
                    self.raid.character(ev);
                }
                let found = detect(
                    &self.data,
                    ev,
                    &self.detected,
                    stamp(&self.raid.data["sceneT"]) != 0,
                );
                if let Some(found) = found {
                    if !scene
                        && (key(&self.detected) != key(&found)
                            || self.detected["preset"] != found["preset"])
                    {
                        self.reset_tracking();
                    }
                    self.detected = found;
                    if scene {
                        if self.profile.settings["autoMap"] != true {
                            self.select(None);
                        }
                        self.effects.push(Effect::LoadingMap);
                    }
                } else if scene {
                    self.detected = Value::Null;
                }
                self.refresh_rules();
            }
            "quest" => {
                self.quests.apply(ev, &self.detected_mode);
            }
            _ => {}
        }
    }

    fn marker_trace(&self, ev: &Value) -> Option<Value> {
        let t = stamp(&ev["t"]);
        if !self.in_raid() || t < stamp(&self.raid.data["startT"]) {
            return None;
        }
        let zone = ev["zone"].as_str()?;
        let map = self.detected["apiMapId"].as_str()?;
        Some(json!({"t":t, "kind":"markerZone", "map":map, "zone":zone,
            "matches":self.data.marker_objectives(self.mode(), map, zone)}))
    }

    fn opening_fix(&mut self, pos: &Value) {
        self.raid.note_start(pos);
        if self.raid.note_spawn(pos) {
            self.raid.settle(&self.profile.quests);
        }
    }

    pub fn first_photo(&mut self, photo: &Photo) {
        if photo.t <= stamp(&self.raid.data["startT"]) + (content::exits::SPAWN_S * 1000.) as i64 {
            self.opening_fix(&json!(photo));
        }
    }

    fn position_event(&mut self, ev: &Value, now: i64) {
        let t = stamp(&ev["t"]);
        if !self.in_raid() || t < stamp(&self.raid.data["startT"]) {
            return;
        }
        self.opening_fix(ev);
        if stamp(&self.ui["player"]["t"]) >= t {
            return;
        }
        let fix = Fix {
            x: num(&ev["x"]),
            y: num(&ev["y"]),
            z: num(&ev["z"]),
            t,
        };
        let watched = self.watched();
        let Some(correction) =
            self.tracker
                .game_position(fix, text(&ev["state"]), ev["limit"].as_f64(), watched, now)
        else {
            return;
        };
        self.ui["player"] =
            json!({"x":fix.x,"y":fix.y,"z":fix.z,"q":self.ui["player"]["q"],"t":t,"file":null});
        self.correction(fix, correction);
    }

    pub fn photo(&mut self, photo: Photo, initial: bool, now: i64) {
        let t = photo.t;
        if t < stamp(&self.detected["t"]) || (initial && t < stamp(&self.raid.data["sceneT"])) {
            return;
        }
        let pos = json!(photo);
        if t < stamp(&self.ui["player"]["t"]) {
            if self.raid.note_spawn(&pos) {
                self.raid.settle(&self.profile.quests);
            }
            return;
        }
        self.ui["player"] = pos.clone();
        let fresh = (!initial || self.shots.pending(t)) && self.raid.data["endT"].is_null();
        let mut own = false;
        if fresh {
            let (lag, requested) = self.shots.lag(t, now);
            own = requested;
            let mut fix = Fix {
                x: photo.x,
                y: photo.y,
                z: photo.z,
                t,
            };
            let watched = self.watched();
            let mut correction = self
                .tracker
                .screenshot(fix, photo.q, lag, own, watched, now);
            if own {
                let miss = correction.check.and_then(|c| c.err);
                let rise = self.last_fix["y"].as_f64().map_or(0., |y| photo.y - y);
                if let Some((why, indoor)) = self.shots.outcome(miss, rise, now) {
                    tag_record(&mut correction.record, why, indoor, miss, now);
                }
            }
            if let Some(yaw) = self.tracker.yaw() {
                self.ui["player"]["q"] = json!(tracking::quat_of_yaw(yaw));
            }
            fix.t -= lag;
            self.correction(fix, correction);
        } else {
            tracking::extend_trail(&mut self.trail, &[[photo.x, photo.z]]);
        }
        self.opening_fix(&pos);
        if fresh {
            let read_panel = self.profile.settings["exitRead"] != false
                && self.in_raid()
                && !self.panel_busy
                && self.shots.wants_panel(
                    now,
                    t - stamp(&self.raid.data["startT"]),
                    own,
                    self.listening && self.controls.exits.is_some(),
                    self.raid.info(&self.detected["key"], &self.profile.quests)["listed"] == true,
                );
            if read_panel {
                self.panel_busy = true;
            }
            self.effects.push(Effect::InspectPhoto {
                photo,
                read_panel,
                own,
            });
        }
    }

    fn correction(&mut self, fix: Fix, adjusted: tracking::Correction) {
        self.last_fix = json!(fix);
        if let Some(record) = adjusted.record {
            if !self.isolated {
                let _ = profile::append(&self.profile.root, "accuracy.jsonl", &record);
            }
        }
        if let Some(est) = adjusted.estimate {
            self.set_estimate(est);
        }
        if !self.in_raid() {
            self.tracker.start_leg(fix);
            tracking::extend_trail(&mut self.trail, &[[fix.x, fix.z]]);
            return;
        }
        let leg = adjusted.leg;
        leg.extend_trail(&mut self.trail);
        let pack = &mut self.raid.pack;
        let t = stamp(&pack["t"]);
        if pack["pending"] == true && t <= leg.t1 {
            if leg.trusted || !leg.watched {
                if let Some(p) = leg.at(t) {
                    pack["x"] = p.x.into();
                    pack["z"] = p.z.into();
                    if let Some(y) = p.y {
                        pack["y"] = y.into();
                    }
                    pack["r"] = ((p.slack * 10.).round() / 10. + 1.).into();
                }
            }
            pack["pending"] = false.into();
        }
        // The quests belong to the PMC. A Scav can't do anything for them.
        if self.profile.settings["autoQuests"] != false && self.raid.side() != "scav" {
            let mode = self.mode().to_owned();
            if let Some(note) = self.quests.on_leg(
                &self.data,
                &mut self.profile.quests,
                &mode,
                key(&self.detected),
                &json!(leg),
            ) {
                self.save_quests();
                if !note.is_empty() {
                    self.notice(note, 6000);
                }
            }
        }
    }
}

/// Note in accuracy.jsonl why a picture was forced and whether it was taken
/// indoors. A forced one is kept even if the marker hardly moved, so that
/// needless pictures show up.
pub(super) fn tag_record(
    record: &mut Option<Value>,
    why: Option<&str>,
    indoor: bool,
    miss: Option<f64>,
    now: i64,
) {
    if why.is_some() && record.is_none() {
        *record = Some(json!({"t":now,"source":"own screenshot"}));
    }
    let Some(record) = record else { return };
    record["indoor"] = indoor.into();
    if let Some(why) = why {
        record["forced"] = why.into();
        if record["off"].is_null() {
            record["off"] = json!(miss.map(|m| (m * 10.).round() / 10.));
        }
    }
}
