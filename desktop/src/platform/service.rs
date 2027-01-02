use super::background::{Files, Inspection, Wanted};
use super::*;
use crate::{
    ocr,
    tracking::{preset_of, read_controls, Controls},
};

const UPDATE_EVERY: i64 = 6 * 3_600_000;
/// How long a new version has to run before the previous one is deleted.
const TRIAL: i64 = 60_000;

impl App<'_> {
    pub(super) fn refresh(&mut self, update: bool) {
        if self.options.offline {
            return;
        }
        if self.refreshing {
            self.pending_refresh |= update;
            return;
        }
        self.refreshing = true;
        self.session.ui["status"]["data"]["loading"] = true.into();
        if !self.session.data.has_data() {
            self.session.sync_view(&mut self.view, ticks());
        }
        let mut data = self.session.data.clone();
        data.lang = self.session.requested_language();
        background::refresh(
            data,
            self.cache.clone(),
            self.session.map_key().to_string(),
            update,
            update || !self.options.has("no-refresh"),
            self.jobs.post.clone(),
        );
        self.redraw = true;
    }

    pub(super) fn rescan_logs(&mut self) {
        self.rescan = true;
        self.start_logs();
    }

    fn start_logs(&mut self) {
        let dir = self.session.profile.settings["logsDir"]
            .as_str()
            .map(PathBuf::from);
        self.logs = Watcher::logs(
            self.window.wake(),
            dir,
            self.session.profile.root.clone(),
            self.rescan,
            self.options.isolated,
        );
    }

    pub(super) fn start_screens(&mut self) {
        let dir = self.session.profile.settings["screenshotsDir"]
            .as_str()
            .map(PathBuf::from)
            .or_else(|| {
                if self.options.isolated {
                    None
                } else {
                    system::default_screens().ok()
                }
            })
            .unwrap_or_else(|| self.session.profile.root.join("Screenshots"));
        self.session.ui["status"]["paths"]["screens"] = json!(dir);
        let start = if self.session.raid.started() {
            self.session.raid.data["startT"].as_i64()
        } else {
            None
        };
        self.screens = Some(Watcher::screens(self.window.wake(), dir, start));
    }

    fn files(&mut self, event: Files, t: i64) {
        match event {
            Files::Replay { dir, count, events } => {
                let known = dir.as_ref().is_some_and(|p| p.is_dir());
                self.session.ui["status"]["paths"]["logs"] = json!(dir);
                self.session.ui["status"]["paths"]["logsOk"] = known.into();
                self.session.ui["status"]["logFolders"] = count.into();
                let previous = self.session.raid.data["startT"].clone();
                self.session.replay(events, now());
                if self.screens.is_none() || previous != self.session.raid.data["startT"] {
                    self.start_screens();
                }
                if self.rescan {
                    self.rescan = false;
                    let summary = self.session.quests.summary();
                    let current = &summary[self.session.mode()];
                    let message = if current.is_object() {
                        format!(
                            "Logs read again. {} quests in progress, {} completed",
                            current["active"], current["completed"]
                        )
                    } else {
                        "Logs read again".to_owned()
                    };
                    self.notify(message, 3000);
                }
            }
            Files::Logs { events, count } => {
                self.session.ui["status"]["logFolders"] = count.into();
                for ev in events {
                    self.session.event(ev, t);
                }
            }
            Files::Screens {
                valid,
                first,
                latest,
            } => {
                self.session.ui["status"]["paths"]["screensOk"] = valid.into();
                if let Some(first) = first {
                    self.session.first_photo(&first);
                }
                if let Some(latest) = latest {
                    self.session.photo(latest, true, t);
                }
                let initial = self.session.ui["ready"] != true;
                self.session.ui["ready"] = true.into();
                if initial && self.session.in_raid() {
                    self.raid_window(true);
                }
            }
            Files::Photo(photo) => self.session.photo(photo, false, t),
            Files::Preparing(done, total) => {
                self.session.ui["status"]["wallSetup"] = json!({"done":done,"total":total});
            }
            Files::Walls(ready) => {
                self.session.ui["status"]["wallSetup"] = Value::Null;
                if let Some(count) = ready {
                    self.session.ui["status"]["wallError"] = Value::Null;
                    self.reload_walls();
                    if count > 0 {
                        self.notify("Walls loaded".to_owned(), 3000);
                    }
                }
            }
            Files::Reading(map, done, total) => {
                self.session.ui["status"]["wallSetup"] =
                    json!({"map":map,"done":done,"total":total});
            }
            Files::Unreadable(map, unknown) => {
                self.session.ui["status"]["wallSetup"] = Value::Null;
                self.session.ui["status"]["wallError"] = json!({"map":map,"unknown":unknown});
            }
        }
    }

    /// Follow the folders that can hold walls while they are switched on.
    pub(super) fn watch_walls(&mut self) {
        self.session.ui["status"]["wallSetup"] = Value::Null;
        self.walls =
            self.session.tracker.wall_folders().map(|folders| {
                Watcher::walls(self.window.wake(), folders, self.wall_target.clone())
            });
    }

    /// Get walls for the map of the raid first, then for the one on screen.
    pub(super) fn want_walls(&mut self) {
        let status = &self.session.ui["status"];
        let logs = status["paths"]["logs"].as_str().map(Path::new);
        let mut maps = vec![];
        let shown = preset_of(self.session.map_key());
        for map in [self.session.detected["preset"].as_str(), Some(shown)] {
            maps.extend(map.filter(|m| !m.is_empty()).map(str::to_owned));
        }
        maps.dedup();
        let game = logs.and_then(crate::extract::data_folder);
        let mut target = self.wall_target.lock().unwrap();
        let wanted = Wanted { game, maps };
        if *target != wanted {
            *target = wanted;
        }
    }

    pub(super) fn reload_walls(&mut self) {
        self.session
            .tracker
            .reload_geometry(&self.session.profile.settings);
        self.session.ui["wallLayer"] = Value::Null;
        self.view.set_walls(&Value::Null);
        self.plans.clear();
    }

    fn panel_identity(&self) -> Value {
        json!([
            self.session.raid.data["sceneT"],
            self.session.raid.data["startT"],
            self.session.detected["apiMapId"],
            self.session.raid.side(),
            self.session.mode()
        ])
    }

    // Another picture of the list that was asked for is still to come.
    fn more(&self, job: &Inspection) -> bool {
        job.asked && self.session.shots.next_panel().is_some()
    }

    fn panel_result(&mut self, mut job: Inspection, t: i64) {
        if let Some(recycle) = job.recycle.take() {
            self.recycle.push(recycle);
        }
        let Some(result) = job.result.take() else {
            return;
        };
        self.session.panel_busy = false;
        if !self.session.in_raid()
            || self.panel_identity() != job.identity
            || self.session.profile.settings["exitRead"] == false
        {
            return;
        }
        let (state, message) = match result {
            Err(e) => (
                "failed",
                format!(
                    "Could not read the exit list. {}",
                    e.chars().take(80).collect::<String>()
                ),
            ),
            Ok(lines) if !ocr::looks_like_panel(&lines) => (
                "none",
                if job.asked {
                    "No exit list in that picture. Show the list in the game and take the picture while it is up.".to_owned()
                } else {
                    String::new()
                },
            ),
            Ok(lines) => {
                let rr = &self.session.raid.rules;
                if rr.is_null() {
                    return;
                }
                let rows = ocr::parse_panel(&lines);
                let found = ocr::match_panel(
                    &rows["rows"],
                    &rr["extracts"],
                    &rr["transits"],
                    self.session.raid.side(),
                );
                let exits = found["exits"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                // The rows can still be coming in. The transits are the last
                // ones, so they tell that the list is complete.
                let complete = found["transitsSure"] == true || job.asked && !self.more(&job);
                let known = self.session.raid.data["listed"]
                    .as_object()
                    .map_or(0, |ids| ids.len());
                if !complete && exits.len() < known {
                    return;
                }
                if found["sure"] == true
                    && self.session.raid.apply_list(
                        &mut self.session.profile.quests,
                        text(&found["faction"]),
                        exits,
                        t,
                    )
                {
                    if complete {
                        self.session.shots.panel_read();
                    }
                    self.session.save_quests();
                    self.sync();
                    (
                        "read",
                        exits
                            .iter()
                            .filter(|e| e["uncertain"] != true)
                            .map(|e| format!("EX{} {}", e["n"], text(&e["name"])))
                            .collect::<Vec<_>>()
                            .join(" · "),
                    )
                } else {
                    ("unsure","Could not match the full list. Your exits are unchanged. Check your character and try another screenshot.".to_owned())
                }
            }
        };
        if self.more(&job) {
            return;
        }
        self.session.ui["status"]["exitRead"]["last"] = json!({"t":t,"state":state,"text":message});
        if !message.is_empty() && (job.asked || state == "read") {
            self.notify(message, 7000);
        }
    }

    fn attach_drawings(&mut self, t: i64) {
        let key = self.session.map_key().to_owned();
        if self
            .session
            .data
            .attach_drawing(&mut self.session.ui["bundle"], &key)
        {
            self.tray_buildings = None;
            self.session.sync_view(&mut self.view, t);
            self.redraw = true;
            if let Some(display) = self.display.as_mut() {
                display.reset_map(&self.window, &self.session.ui);
            }
        } else if let Some(display) = self.display.as_mut() {
            self.redraw |= display.preview_drawing(&self.session, &self.window);
        }
    }

    /// Keep the floor plan of the current map up to date, one map at a time.
    pub(super) fn floor_plan(&mut self) {
        let key = self.session.map_key();
        let Some(root) = self.session.ui["status"]["geometry"]["root"].as_str() else {
            return;
        };
        if !self.session.data.floor_plans || self.planning.is_some() || self.plans.contains(key) {
            return;
        }
        let Some(def) = self.session.data.def(key) else {
            return;
        };
        self.planning = Some(key.to_owned());
        self.plans.insert(key.to_owned());
        background::plan(
            root.into(),
            self.session.data.cache_dir.clone(),
            def.clone(),
            self.jobs.post.clone(),
        );
        self.session.ui["status"]["floorPlan"] = "drawing".into();
    }

    /// Look for the way on foot, again after the player has left it.
    fn find_way(&mut self) {
        if let Some(errand) = self.session.errand() {
            background::way(errand, self.paths.clone(), self.jobs.post.clone());
        } else if !self.session.in_raid() {
            self.paths.clear();
        }
    }

    fn plan_result(&mut self, result: std::io::Result<bool>) {
        let Some(key) = self.planning.take() else {
            return;
        };
        self.session.ui["status"]["floorPlan"] = match &result {
            Ok(_) => Value::Null,
            // The export does not have every map.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
            Err(e) => {
                eprintln!("Could not draw the floor plan of {key}: {e}");
                "failed".into()
            }
        };
        if result.is_ok_and(|new| new) && key == self.session.map_key() {
            self.session.reload_map();
            self.sync();
        }
        self.redraw |= self.panels.open() == Some(Panel::Settings);
    }

    /// Say how the last update went, and clean up after it.
    pub(super) fn updated(&mut self) {
        let Some(exe) = &self.program else {
            self.session.ui["status"]["update"] = json!({"state":"off"});
            return;
        };
        let version = env!("CARGO_PKG_VERSION");
        update::clear_staged(exe);
        if update::on_trial(exe, version) {
            self.timers.trial = Some(ticks() + TRIAL);
        } else {
            update::tidy(exe, version);
        }
        if let Some(failed) = self.options.get("update-failed") {
            let error = format!("Version {failed} did not work, so you still have {version}.");
            self.session.ui["status"]["update"] = json!({"state":"failed","error":error});
            self.notify(error, 8000);
        } else if self.options.has("updated") {
            self.session.ui["status"]["update"] = json!({"state":"current"});
            self.notify(format!("Updated to version {version}"), 6000);
        } else {
            return;
        }
        // Whatever the release contains, it can't restart the app in a loop.
        self.timers.update = ticks() + UPDATE_EVERY;
    }

    /// A new version that ran for a while, or that the player closed, works.
    pub(super) fn proven(&mut self) {
        if let (Some(_), Some(exe)) = (self.timers.trial.take(), &self.program) {
            update::tidy(exe, env!("CARGO_PKG_VERSION"));
        }
    }

    pub(super) fn check_update(&mut self) {
        let status = &mut self.session.ui["status"]["update"];
        let Some(exe) = self
            .program
            .clone()
            .filter(|_| status["state"] != "checking")
        else {
            return;
        };
        *status = json!({"state":"checking"});
        self.update = None;
        self.timers.update = ticks() + UPDATE_EVERY;
        background::find_update(exe, self.jobs.post.clone());
        self.redraw |= self.panels.open() == Some(Panel::Settings);
    }

    fn update_result(&mut self, result: Result<Option<update::Update>, String>) {
        self.session.ui["status"]["update"] = match &result {
            Ok(Some(update)) => {
                json!({"state":"ready","version":update.version,"failed":update.failed})
            }
            Ok(None) => json!({"state":"current"}),
            Err(error) => {
                self.timers.update = ticks() + 1_800_000;
                json!({"state":"failed","error":error})
            }
        };
        self.update = result.ok().flatten();
        self.redraw |= self.panels.open() == Some(Panel::Settings);
    }

    /// Close this version and start the new one.
    pub(super) fn install_update(&mut self) {
        if let Some(update) = self.update.take() {
            self.restart = Some(Restart {
                update,
                visible: self.window.visible(),
            });
            self.quit = true;
        }
    }

    /// From the loading screen to the end of the raid. A raid that never
    /// starts, such as cancelled matching, stops counting after a while.
    fn raiding(&self) -> bool {
        let raid = &self.session.raid;
        let loading = raid.data["sceneT"].as_i64().unwrap_or_default() + 900_000;
        raid.started() || raid.data["startT"].is_null() && now() < loading
    }

    /// Update between raids, and never while the player is using the window. A
    /// version that failed here before waits for the player or for the next one.
    fn update_tick(&mut self, t: i64) {
        if self.session.profile.settings["autoUpdate"] != true
            || self.session.ui["ready"] != true
            || self.raiding()
        {
            return;
        }
        if self.update.as_ref().is_some_and(|update| !update.failed) {
            let busy = self.panels.open().is_some()
                || self.pointer.map_down
                || self.pressed.is_some()
                || self.refreshing
                // The player has not read yet that a damaged file was replaced.
                || self.session.profile.restored.is_some()
                || self.notice.is_some();
            if !busy {
                self.install_update();
            }
        } else if self.program.is_some() && t >= self.timers.update {
            self.check_update();
        }
    }

    fn results(&mut self, t: i64) {
        let mut changed = false;
        while let Ok(event) = self.logs.read.try_recv() {
            self.files(event, t);
            changed = true;
        }
        while let Some(event) = self.screens.as_ref().and_then(|w| w.read.try_recv().ok()) {
            self.files(event, t);
            changed = true;
        }
        while let Some(event) = self.walls.as_ref().and_then(|w| w.read.try_recv().ok()) {
            // Progress is one line in Settings. A big map reports it hundreds of times.
            if matches!(event, Files::Preparing(..) | Files::Reading(..)) {
                self.redraw |= self.panels.open() == Some(Panel::Settings);
            } else {
                changed = true;
            }
            self.files(event, t);
        }
        if changed {
            self.sync();
        }
        for _ in 0..16 {
            let Ok(result) = self.jobs.read.try_recv() else {
                break;
            };
            match result {
                Background::Data { store, complete } => {
                    let store = store.unwrap_or_else(|| self.session.unrefreshed());
                    let wanted = self.session.requested_language();
                    if wanted == store.lang {
                        if !complete
                            && !self.prefetching
                            && self.session.ui["status"]["offline"]["done"] != true
                        {
                            self.prefetching = true;
                            background::prefetch(
                                self.cache.clone(),
                                store.map_defs.clone(),
                                self.jobs.post.clone(),
                            );
                        }
                        self.session.ui["status"]["data"]["error"] = store.meta["error"].clone();
                        self.session.ui["status"]["data"]["loading"] = false.into();
                        let had_map = self.session.detected.is_object();
                        if !self.pending_refresh && std::mem::take(&mut self.report_refresh) {
                            let message = if store.has_data() && store.meta["error"].is_null() {
                                "Map and quest data updated"
                            } else {
                                "Update failed. Check your connection."
                            };
                            self.notify(message, 3000);
                        }
                        if store.has_data()
                            && store.meta["lang"] == store.lang
                            && self.session.replace_data(store)
                        {
                            self.plans.clear();
                            self.sync();
                            if !had_map && self.session.in_raid() {
                                self.start_screens();
                                self.raid_window(true);
                            }
                        } else {
                            self.session.refresh_status();
                            if !self.session.data.has_data() {
                                self.session.sync_view(&mut self.view, t);
                                self.redraw = true;
                            }
                        }
                        self.redraw |= self.panels.open() == Some(Panel::Settings);
                        self.attach_drawings(t);
                    }
                    if complete {
                        self.refreshing = false;
                        if std::mem::take(&mut self.pending_refresh) {
                            self.refresh(true);
                        }
                    }
                }
                Background::Panel(job) => {
                    self.panel_result(job, t);
                    self.redraw |= self.panels.open().is_some();
                }
                Background::Retry(item) => self.recycle.push(item),
                Background::Drawing(key) => {
                    self.drawings.remove(&key);
                    self.attach_drawings(t);
                }
                Background::Plan(result) => self.plan_result(result),
                // After a panic there is no other search.
                Background::Way(None) => {}
                Background::Way(Some(answer)) => {
                    if self.session.answer(answer) {
                        self.sync();
                    } else {
                        self.session.sync_view(&mut self.view, t);
                        self.redraw = true;
                    }
                }
                Background::Update(result) => self.update_result(result),
                Background::Offline { tiles, done } => {
                    self.prefetching = false;
                    self.session.ui["status"]["offline"] = json!({"tiles":tiles,"done":done})
                }
            }
        }
        if self.startup_pending
            && self.session.ui["ready"] == true
            && (self.session.data.has_data()
                || self.session.ui["status"]["data"]["loading"] != true)
        {
            self.startup_pending = false;
            let _ = profile::write_json(
                &self.session.profile.root.join("last-start.json"),
                &self.session.startup_report(),
            );
        }
    }

    /// Start what panicked once more. The reason can still be there, so the second
    /// time it stays off.
    fn revive(&mut self, t: i64) {
        if self.logs.died() {
            if self.retry("the game's logs") {
                self.start_logs();
            } else {
                self.rescan = false;
                if self.screens.is_none() {
                    // Without them the app never gets ready, not even for an update.
                    self.start_screens();
                }
            }
        }
        if self.screens.as_mut().is_some_and(Watcher::died) {
            if self.retry("your screenshots") {
                self.start_screens();
            } else {
                self.session.ui["ready"] = true.into();
                self.sync();
            }
        }
        if self.walls.as_mut().is_some_and(Watcher::died) {
            if self.retry("the walls") {
                self.watch_walls();
            } else {
                self.session.ui["status"]["wallSetup"] = Value::Null;
            }
        }
        if self.input.as_mut().is_some_and(input::Listener::died) {
            if self.retry("your mouse and keys") {
                self.controls();
            } else {
                self.input = None;
                self.input_mask = 0;
                self.session.input_lost(&mut self.view, t);
            }
            self.sync();
        }
    }

    /// Tell the player what stopped. True if it gets another try.
    fn retry(&mut self, what: &'static str) -> bool {
        let first = self.revived.insert(what);
        if first {
            self.notify(format!("Could not read {what}. Trying again."), 5000);
        } else {
            self.notify(
                format!("Could not read {what}. Restart the minimap to try again."),
                10_000,
            );
        }
        first
    }

    fn control_file(&self) -> PathBuf {
        self.session.profile.settings["controlsDir"]
            .as_str()
            .map(PathBuf::from)
            .or_else(|| {
                if self.options.isolated {
                    None
                } else {
                    system::default_settings().ok()
                }
            })
            .unwrap_or_else(|| self.session.profile.root.clone())
            .join("Control.ini")
    }

    pub(super) fn controls(&mut self) {
        let path = self.control_file();
        self.session.ui["status"]["controlsPath"] = json!(path);
        let mut controls = read_controls(&path);
        if self.options.isolated && controls.is_err() {
            controls = Controls::from_json(
                &json!({"MouseSensitivity":0.7,"MouseAimingSensitivity":0.5,
                "keyBindings":[{"keyName":"Sprint","pressType":if self.options.has("test-sprint-toggle"){"Press"}else{"Continuous"}},
                {"keyName":"Duck","pressType":"Release"},{"keyName":"Prone","pressType":"Release"},
                {"keyName":"Walk","pressType":"Press"},{"keyName":"Aim","pressType":"Press","variants":[{"keyCode":["Mouse1"]}]}]}),
            );
        }
        self.input = None;
        let groups = self.session.bind_controls(controls, ticks());
        self.input_mask = 0;
        self.session.foreground(&mut self.view, false, ticks());
        let s = &self.session.profile.settings;
        let want = ["liveFacing", "liveMove", "packMark", "exitRead"]
            .iter()
            .any(|&k| s[k] == true);
        let enabled = want && !self.options.isolated;
        if enabled {
            self.input =
                input::Listener::start(groups, s["liveFacing"] == true, self.window.wake());
        }
        let fake = self.options.isolated && self.options.has("test-mouse");
        self.session.set_listening(if self.input.is_some() || fake {
            "listening"
        } else if enabled {
            "failed"
        } else {
            "off"
        });
    }

    pub(super) fn apply_input(&mut self, t: i64, sample: input::Sample) {
        if sample.active != (self.session.ui["look"] == true) {
            self.session.foreground(&mut self.view, sample.active, t);
            self.redraw |= self.panels.open().is_some();
        }
        if sample.dx != 0 {
            self.redraw |= self.session.turn(&mut self.view, sample.dx as f64, t);
        }
        if sample.mask != self.input_mask {
            self.input_mask = sample.mask;
            if self.session.keys(sample.mask, t) {
                self.sync();
            }
            if self.session.tracker.moving() && !self.was_moving {
                // A down/up pair can be queued during one slow frame. Keep
                // the final movement tick even if both drain before service.
                self.was_moving = true;
                self.timers.movement = t + 50;
            }
        }
    }

    pub(super) fn refresh_binding(&mut self) {
        self.timers.bind = ticks() + 5000;
        let controls = read_controls(&self.control_file());
        if self.session.controls_changed(&controls) {
            self.controls();
            self.notify("New controls read from the game", 3000);
            self.sync();
        } else if !self.options.isolated {
            self.session.shots.bind(
                controls.as_ref().map_err(|e| *e),
                &self.session.profile.settings,
            );
        }
    }

    fn auto_shot(&mut self, t: i64) {
        let force = self.session.profile.settings["forceShot"] == true && self.session.in_raid();
        if force && self.session.ui["look"] == true && input::fire_down() {
            self.session.shots.firing(t);
        }
        if t < self.timers.shot && self.session.shots.next_panel().is_none_or(|due| due > t) {
            return;
        }
        // A sprint covers 6 m in a second. Look more often when that matters.
        self.timers.shot = t + if force { 250 } else { 1000 };
        let indoor = self.view.indoors();
        if self.pressed.is_none() && self.session.shot_request(t, now(), indoor).is_some() {
            // Re-read immediately before using the binding. A failed parse or
            // an unsupported chord must never fall back to a previously saved key.
            self.refresh_binding();
            if let Some(vk) = self.session.shot_request(ticks(), now(), indoor) {
                let result = input::ScreenshotPress::begin(vk).and_then(|key| {
                    let at = now();
                    self.pressed = Some(input::release_after_frame(key).map_err(|_| "key")?);
                    Ok(at)
                });
                if result.is_err() {
                    self.timers.shot = t + 1000;
                }
                // Register the press on this thread before the next drain
                // of the file watcher, even if the image arrived immediately.
                self.session.shots.result(ticks(), result);
            }
        }
    }

    fn party_tick(&mut self, t: i64) {
        let active = self.session.in_raid();
        self.timers.party = t + if active { 50 } else { 500 };
        self.party.update(&self.session.self_position(t));
        if self.party.poll() {
            self.session.ui["status"]["party"] = self.party.status();
            self.session.ui["friends"] = self.party.peers(t);
            self.view.update_friends(&self.session.ui, t);
            self.redraw = true;
        }
    }

    pub(super) fn service(&mut self, t: i64) {
        if self.pressed.as_ref().is_some_and(|task| task.is_finished()) {
            if let Some(task) = self.pressed.take() {
                let _ = task.join();
            }
        }
        while let Some((at, sample)) = self.input.as_ref().and_then(input::Listener::next) {
            self.apply_input(at, sample);
        }
        self.results(t);
        self.revive(t);
        self.redraw |= self.session.show_aim(&mut self.view);
        let moving = self.session.tracker.moving();
        if (moving || self.was_moving) && t >= self.timers.movement {
            self.redraw |= self.session.tick(&mut self.view, t);
            self.timers.movement = t + 50;
            self.was_moving = moving;
        } else if moving {
            self.was_moving = true;
        }
        if self.session.ui["status"]["party"]["on"] == true && t >= self.timers.party {
            self.party_tick(t);
        }
        let automatic = self.session.profile.settings["autoShot"] == true;
        // Manual mode still displays the current key and console warning.
        let due = t >= self.timers.bind;
        if due {
            self.refresh_binding();
        }
        if !self.options.isolated && (due || automatic) {
            if automatic {
                self.auto_shot(t);
            }
            let previous = &self.session.ui["status"]["autoShot"];
            if ["state", "key", "keys", "consoleConflict", "bindingError"]
                .iter()
                .any(|&k| previous[k] != self.session.shots.info[k])
            {
                self.sync();
            }
        }
        if t >= self.timers.indoor {
            self.timers.indoor = t + 500;
            if self.view.watching_buildings() {
                let hit = if let Some(display) = &self.display {
                    Some(display.scene.building(&self.view))
                } else if self.view.camera().is_some_and(|c| c.use_svg) && !self.window.visible() {
                    self.tray_buildings
                        .get_or_insert_with(|| TrayBuildings::load(&self.session.ui["bundle"]))
                        .sample(&self.view)
                } else {
                    Some(None)
                };
                if hit.is_some_and(|building| self.view.indoor_check(building, t)) {
                    self.zooms += 1;
                    self.redraw = true;
                }
            }
            self.redraw |= self.session.update_walls(&mut self.view);
            self.floor_plan();
            self.find_way();
            self.want_walls();
        }
        if t >= self.timers.clock {
            self.timers.clock = t + self.view.next_second(t);
            let settings = &self.session.profile.settings;
            for item in std::mem::take(&mut self.recycle) {
                if settings["trashScreenshots"] != true
                    && (!item.own || settings["autoShotTrash"] == false)
                {
                    continue;
                }
                if t >= item.due {
                    item.launch(self.jobs.post.clone());
                } else {
                    self.recycle.push(item);
                }
            }
            if self.panels.open() == Some(Panel::Settings) {
                self.session.refresh_status();
            }
            self.redraw |= self.display.as_ref().is_some_and(|d| {
                d.frame.hud.in_raid
                    || self.panels.open().is_some()
                    || !d.frame.hud.age.is_empty()
                    || self.session.ui["friends"]
                        .as_array()
                        .is_some_and(|v| !v.is_empty())
            });
        }
        if t >= self.timers.flush {
            self.timers.flush = t + 2000;
            if self.session.end_overdue(now()) {
                self.sync();
            }
            if !self.options.isolated {
                self.session.flush();
            }
        }
        if t >= self.timers.refresh {
            self.timers.refresh = t + 600_000;
            if !self.options.has("no-refresh")
                && !self.session.in_raid()
                && self.session.needs_refresh(now())
            {
                self.refresh(true);
            }
        }
        if self.timers.trial.is_some_and(|due| t >= due) {
            self.proven();
        }
        self.update_tick(t);
        if self.notice.as_ref().is_some_and(|(_, due)| t >= *due) {
            self.notice = None;
            self.redraw = true;
        }
        if t >= self.timers.placement {
            self.save_placement();
        }
        if self.timers.zoom.is_some_and(|due| t >= due) {
            self.timers.zoom = None;
            self.session.save_settings();
        }
        if t >= self.timers.animate {
            self.redraw = true;
        }
        if !self.hover_shown && self.pointer.at.is_some() && t - self.pointer.since >= 500 {
            self.hover_shown = true;
            self.redraw = true;
        }
    }

    pub(super) fn next_wake(&self, t: i64) -> i64 {
        if self.redraw {
            return 0;
        }
        let a = &self.timers;
        let mut at = a
            .clock
            .min(a.indoor)
            .min(a.animate)
            .min(a.flush)
            .min(a.placement);
        if self.was_moving || self.session.tracker.moving() {
            at = at.min(a.movement);
        }
        if self.session.ui["status"]["party"]["on"] == true {
            at = at.min(a.party);
        }
        if !self.options.isolated && self.session.profile.settings["autoShot"] == true {
            at = at.min(a.shot);
            if let Some(panel) = self.session.shots.next_panel().filter(|due| *due > t) {
                at = at.min(panel);
            }
        }
        if let Some(due) = a.zoom {
            at = at.min(due);
        }
        if let Some((_, due)) = &self.notice {
            at = at.min(*due);
        }
        if self.pointer.at.is_some() && !self.hover_shown {
            at = at.min(self.pointer.since + 500);
        }
        at - t
    }

    pub(super) fn effects(&mut self) {
        for effect in std::mem::take(&mut self.session.effects) {
            match effect {
                Effect::Notice(message, ms) => self.notify(message, ms),
                Effect::LoadingMap => {
                    if !self.options.isolated
                        && self.session.profile.settings["raidShow"] != false
                        && !self.window.visible()
                    {
                        self.raid_shown = true;
                        self.show(false);
                    }
                }
                Effect::RaidWindow(start) => self.raid_window(start),
                Effect::InspectPhoto {
                    photo,
                    read_panel,
                    own,
                } => {
                    let s = &self.session.profile.settings;
                    let discard = !self.options.isolated
                        && (s["trashScreenshots"] == true || own && s["autoShotTrash"] != false);
                    let read = read_panel
                        && (!self.options.isolated || self.options.has("test-exit-read"));
                    if read_panel && !read {
                        self.session.panel_busy = false;
                    }
                    if read || discard {
                        let file = Path::new(text(&self.session.ui["status"]["paths"]["screens"]))
                            .join(photo.file);
                        background::inspect(
                            file,
                            read,
                            own,
                            discard,
                            self.session.shots.panel_time.is_some(),
                            self.panel_identity(),
                            self.jobs.post.clone(),
                        );
                    }
                }
            }
        }
        // The minimap often starts hidden right after a power cut, so this waits
        // until the player can see it.
        if self.notice.is_none() && self.window.visible() {
            if let Some(message) = self.session.profile.restored.take() {
                self.notify(message, 10_000);
            }
        }
    }

    pub(super) fn save_placement(&mut self) {
        self.timers.placement = i64::MAX;
        if !self.options.isolated {
            if let Some(bounds) = self.window.placement() {
                if self.session.profile.settings["window"] != bounds {
                    self.session.profile.settings["window"] = bounds;
                    self.session.save_settings();
                }
            }
        }
    }
}
