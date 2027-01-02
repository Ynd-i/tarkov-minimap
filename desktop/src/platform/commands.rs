use super::*;
use crate::{
    layout::{Action as MapAction, Control},
    panels::Action,
    tracking,
};

impl App<'_> {
    pub(super) fn hotkeys(&mut self) {
        if self.options.isolated {
            return;
        }
        let (status, changed) =
            keys::register(self.window.hwnd, &mut self.session.profile.settings);
        self.session.ui["status"]["hotkeys"] = status;
        if changed {
            self.session.save_settings();
        }
    }

    pub(super) fn set(&mut self, name: &str, value: Value) {
        if name == "locked" && value == true {
            self.cancel_drag();
            self.window.release_pointer();
            if self.panels.open().is_some() {
                let actions = self.panels.close();
                self.actions(actions);
            }
        }
        if !self.session.set(name, value) {
            return;
        }
        match name {
            "locked" | "alwaysOnTop" | "opacity" => {
                self.window.style(&self.session.profile.settings)
            }
            "startWithWindows" if !self.options.isolated => {
                let on = self.session.profile.settings["startWithWindows"] == true;
                if std::env::current_exe()
                    .ok()
                    .is_none_or(|exe| system::login_item(&exe, on).is_err())
                {
                    self.session.set(name, (!on).into());
                    self.notify("Windows could not change the startup setting.", 5000);
                }
            }
            "language" if self.options.offline => {
                if self.session.requested_language() != self.session.data.lang {
                    self.notify(
                        "Saved. Names will change after the next online update.",
                        4000,
                    );
                }
            }
            "language" => self.refresh(true),
            "autoShot" | "autoShotKey" => self.refresh_binding(),
            "liveMove" => {
                self.controls();
                self.watch_walls();
            }
            "liveGeometry" => self.watch_walls(),
            "normalTurn" | "proneTurn" | "aimTurn" => self.session.refresh_facing(&mut self.view),
            "liveFacing" | "packMark" | "exitRead" => self.controls(),
            k if k.starts_with("hotkeys.") => self.hotkeys(),
            _ => {}
        }
        self.sync();
    }

    fn toggle(&mut self, name: &str) {
        self.set(name, (self.session.profile.settings[name] != true).into());
    }
    fn visibility(&mut self) {
        if self.window.visible() {
            self.hide();
        } else {
            self.show(false);
        }
    }

    pub(super) fn raid_window(&mut self, start: bool) {
        if self.options.isolated || self.session.profile.settings["raidShow"] == false {
            return;
        }
        if start && !self.window.visible() {
            self.raid_shown = true;
            self.show(false);
        }
        if self.session.profile.raid_lock(start) {
            self.set("locked", start.into());
        }
        if !start && std::mem::take(&mut self.raid_shown) && self.window.visible() {
            self.hide();
        }
    }

    fn choose(&mut self, kind: &str) {
        if self.options.isolated {
            return;
        }
        let s = &self.session.ui["status"];
        let (field, title, base) = match kind.trim_end_matches("-default") {
            "geometry" => (
                "geometryDir",
                "Choose where to keep the walls",
                s["geometry"]["root"].as_str().map(PathBuf::from),
            ),
            "controls" => (
                "controlsDir",
                "Choose the Tarkov Settings folder containing Control.ini",
                Path::new(text(&s["controlsPath"]))
                    .parent()
                    .map(PathBuf::from),
            ),
            "screens" => (
                "screenshotsDir",
                "Choose the Tarkov Screenshots folder",
                s["paths"]["screens"].as_str().map(PathBuf::from),
            ),
            "logs" => (
                "logsDir",
                "Choose the Tarkov Logs folder",
                s["paths"]["logs"].as_str().map(PathBuf::from),
            ),
            _ => return,
        };
        let next = if kind.ends_with("-default") {
            Value::Null
        } else {
            let Ok(dir) = system::choose(self.window.hwnd, title, base.as_deref()) else {
                return;
            };
            if kind == "controls" && tracking::read_controls(&dir.join("Control.ini")).is_err() {
                self.notify(
                    "Choose a folder containing a readable Tarkov Control.ini.",
                    6000,
                );
                return;
            }
            json!(dir)
        };
        self.session.profile.settings[field] = next;
        self.session.save_settings();
        match field {
            "geometryDir" => {
                self.reload_walls();
                self.watch_walls();
            }
            "controlsDir" => self.controls(),
            "screenshotsDir" => self.start_screens(),
            "logsDir" => self.rescan_logs(),
            _ => {}
        }
        self.sync();
    }

    fn panel(&mut self, panel: Panel) {
        let actions = self.panels.toggle(panel);
        self.actions(actions);
        self.sync();
    }

    pub(super) fn actions(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Set(name, v) => self.set(&name, v),
                Action::Command(name, args) => self.command(name, &args),
                Action::Copy(value) if !self.options.isolated => {
                    if system::copy(self.window.hwnd, &value).is_ok() {
                        self.notify("Copied", 1800);
                    } else {
                        self.notify("Could not copy to the clipboard.", 3000);
                    }
                }
                Action::Paste if !self.options.isolated => {
                    if let Ok(value) = system::paste(self.window.hwnd) {
                        self.panels.input(&value);
                    }
                }
                _ => {}
            }
        }
        self.redraw = true;
    }

    pub(super) fn command(&mut self, name: &str, args: &Value) {
        let id = text(&args[0]);
        match name {
            "selectMap" => {
                self.session.select(args[0].as_str());
            }
            "setFloor" => {
                self.view
                    .set_floor(args[0].as_i64().unwrap_or(-1) as i32, args[1] == true);
            }
            "windowAction" => match id {
                "lock" => self.set("locked", true.into()),
                "unlock" => self.set("locked", false.into()),
                "quit" => self.quit = true,
                "hide" => self.hide(),
                _ => {}
            },
            "autoSpeed" => {
                self.set("walkSpeed", 0.into());
                self.set("sprintSpeed", 0.into());
            }
            "autoTurn" => {
                self.set("normalTurn", 0.into());
                self.set("proneTurn", 0.into());
                self.set("aimTurn", 0.into());
            }
            "navigate" => self.view.navigate(id),
            "fit" => self.view.fit(),
            "open" if !self.options.isolated => system::open_link(self.window.hwnd, id),
            "chooseDir" => self.choose(id),
            "refreshData" if self.options.offline => {
                self.notify("Updates are disabled in offline mode.", 3000)
            }
            "refreshData" => {
                self.report_refresh = true;
                self.refresh(true);
            }
            "checkUpdate" => self.check_update(),
            "installUpdate" => self.install_update(),
            "rescanLogs" if !self.rescan => self.rescan_logs(),
            "party" => {
                if self.options.offline {
                    self.notify("Sharing is disabled in offline mode.", 3000);
                    return;
                }
                let response = self.party.action(
                    &mut self.session.profile.settings["party"],
                    id,
                    text(&args[1]),
                );
                if response["ok"] == true {
                    self.session.save_settings();
                    if id == "new" {
                        self.notify(
                            format!(
                                "Invitation {} · Give this code to your friends",
                                text(&response["code"])
                            ),
                            6000,
                        );
                    }
                } else {
                    self.notify("Enter an invitation code with 12 letters and digits.", 4000);
                }
                self.session.ui["status"]["party"] = self.party.status();
                self.session.ui["friends"] = self.party.peers(now());
            }
            _ => {
                let action = match name {
                    "questActive" => "quest-active",
                    "objectiveDone" => "objective-done",
                    "objectiveCount" => "objective-count",
                    "placeChecked" => "place-checked",
                    "questDone" => "quest-done",
                    "routeTrader" => "route-trader",
                    // Enter or blur may arrive before the first frame in a new mode.
                    "plantTime" if args[2] == self.session.mode() => "plant-time",
                    "exitCharacter" => "exit-character",
                    "exitNumber" => "exit-number",
                    "packed" => "packed",
                    "routeHere" => "route-here",
                    "routePick" => "route-pick",
                    "facingReset" => "facing-reset",
                    "packClear" => "pack-clear",
                    "exitNotMine" => "exit-not-mine",
                    "exitSide" => "exit-side",
                    _ => return,
                };
                let result = self.session.edit(action, id, &args[1], now());
                if result["ok"] == true {
                    match name {
                        "exitSide" => self.notify(
                            result["zone"].as_str().map_or_else(
                                || "Showing all spawn sides".to_owned(),
                                |v| format!("Exits for the {v} spawn side"),
                            ),
                            2500,
                        ),
                        "exitNotMine" => self.notify(
                            result["zone"].as_str().map_or_else(
                                || "Hidden for this raid.".to_owned(),
                                |v| format!("Exits switched to the {v} side."),
                            ),
                            4000,
                        ),
                        _ => {}
                    }
                }
            }
        }
        self.sync();
    }

    /// Tick off one part of an objective without opening the panel.
    fn mark(&mut self, id: &str, place: Value) {
        if self.session.edit("objective-step", id, &place, now()) != true {
            return;
        }
        self.sync();
        let quests = &self.session.ui["quests"];
        let obj = quests["mapTasks"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|t| t["objectives"].as_array().into_iter().flatten())
            .find(|o| o["id"] == id);
        let label = obj.map_or("", |o| text(&o["text"]));
        let message = match quests["tally"][id].as_i64() {
            Some(n) => format!(
                "{n} of {} · {label}",
                obj.map_or(&Value::Null, |o| &o["count"])
            ),
            None => format!("Done · {label}. If that is wrong, untick it under Quests."),
        };
        self.notify(message, 3500);
    }

    fn button(&mut self, button: Control) {
        let edits = self.panels.blur();
        self.actions(edits);
        match button {
            Control::Map => self.panel(Panel::Map),
            Control::Floor => self.panel(Panel::Floor),
            Control::Quests => self.panel(Panel::Quests),
            Control::Settings => self.panel(Panel::Settings),
            Control::Follow | Control::Rotate if self.view.overview() => {}
            Control::Follow => self.toggle("follow"),
            Control::Rotate => self.toggle("rotate"),
            Control::Lock => {
                if self.session.ui["status"]["hotkeys"]["lock"] != "ok" {
                    self.notify("Locked. Unlock from the tray icon.", 4000);
                }
                self.set("locked", true.into());
            }
            Control::Hide => self.hide(),
            Control::Close => self.quit = true,
            Control::Side => self.command("exitSide", &json!([])),
            _ => {}
        }
    }

    fn zoom(&mut self, by: f64, t: i64) {
        let ppm = self.view.zoom_by(by, None);
        self.session.remember_zoom(ppm);
        self.timers.zoom = Some(t + 400);
        self.redraw = true;
    }

    fn hotkey(&mut self, name: &str, t: i64) {
        match name {
            "toggle" => self.visibility(),
            "lock" => self.toggle("locked"),
            "zoomIn" => self.zoom(1.35, t),
            "zoomOut" => self.zoom(1. / 1.35, t),
            "nextTarget" => {
                self.view.show_next(t);
                self.redraw = true;
            }
            "done" => match self.view.at_hand() {
                Some((id, place)) => self.mark(&id, place.into()),
                None => self.notify(
                    "No objective near you. Move closer to one or choose it on the map.",
                    3000,
                ),
            },
            "side" => self.command("exitSide", &json!([])),
            "aim" => {
                self.session.flip_aim(&mut self.view, t);
                self.redraw = true;
            }
            _ => {}
        }
    }

    fn tray(&mut self, menu: bool) {
        if !menu {
            self.visibility();
            return;
        }
        match self
            .window
            .tray_menu(&self.session.profile.settings)
            .unwrap_or_default()
        {
            1 => self.visibility(),
            2 => self.toggle("locked"),
            3 => self.toggle("alwaysOnTop"),
            4 => {
                self.window.reset();
                self.show(true);
            }
            5 => self.quit = true,
            _ => {}
        }
    }

    fn map_click(&mut self, p: Point, right: bool) {
        let action = self
            .display
            .as_ref()
            .and_then(|d| d.frame.hit(p))
            .map(|h| h.action.clone());
        match (action, right) {
            (Some(MapAction::Pin(id, place)), true) => self.mark(&id, place.into()),
            (Some(MapAction::Done(id, place)), false) => self.mark(&id, place.into()),
            (Some(MapAction::Pin(id, _)), false) => self.view.toggle_pin(&id),
            (Some(MapAction::Exit(id)), true) => self.command("exitNotMine", &json!([id])),
            (Some(MapAction::Pack), true) => self.command("packClear", &json!([])),
            _ => {}
        }
        self.redraw = true;
    }

    pub(super) fn cancel_drag(&mut self) {
        self.redraw |= self.pointer.panel_down || self.pointer.map_down;
        self.pointer.panel_down = false;
        self.pointer.map_down = false;
        self.panels.release();
        self.view.pan_end();
    }

    pub(super) fn event(&mut self, event: Event, t: i64) {
        // Where the open panel is, and a point as it sees it.
        let size = self.window.dimensions();
        let area = self.panels.open().map(|p| p.area(size)).unwrap_or_default();
        let local = |p: Point| p.offset(-area.x0, -area.y0);
        let locked = self.session.profile.settings["locked"] == true;
        // Back to the button, for whoever closed the panel with a key.
        let settings_open =
            self.panels.open() == Some(Panel::Settings) && matches!(event, Event::Key(..));
        match event {
            Event::Quit => self.quit = true,
            Event::Show => self.show(true),
            Event::Paint => {
                // Windows may need the same pixels again after a restore.
                if let Some(display) = &mut self.display {
                    display.invalidate();
                }
                self.redraw = true;
            }
            Event::SettingsChanged => {
                self.view.set_reduced_motion(window::reduced_motion());
                self.redraw = true;
            }
            Event::Move => self.timers.placement = t + 400,
            Event::Resize => {
                if self.window.resize() {
                    self.display = None;
                    self.redraw = true;
                }
                self.timers.placement = t + 400;
            }
            Event::Tray(menu) => self.tray(menu),
            Event::AddTray if !self.options.isolated => {
                self.window.add_tray();
            }
            Event::Hotkey(id) => {
                if let Some(action) = keys::action(id) {
                    self.hotkey(action, t);
                }
            }
            Event::Cancel => self.cancel_drag(),
            _ if locked => {}
            Event::Down(p) => {
                if let Some(d) = self.display.as_mut() {
                    d.chrome.focus = None;
                }
                let button = self.display.as_ref().and_then(|d| d.chrome.hit(p));
                if self.panels.contains(local(p)) {
                    self.pointer.panel_down = true;
                    let actions = self.panels.click(local(p));
                    self.actions(actions);
                } else if let Some(b) = button {
                    self.button(b);
                } else if matches!(self.panels.open(), Some(Panel::Map | Panel::Floor)) {
                    let actions = self.panels.close();
                    self.actions(actions);
                } else {
                    let actions = self.panels.blur();
                    self.actions(actions);
                    // The space between the buttons does nothing.
                    let covered = self
                        .display
                        .as_ref()
                        .is_some_and(|d| d.frame.hud.controls.cover(p));
                    if !covered {
                        self.pointer.map_down = true;
                        self.view.pan_start(p);
                    }
                }
            }
            Event::Up(p) => {
                if self.pointer.panel_down {
                    self.pointer.panel_down = false;
                    self.panels.release();
                }
                if self.pointer.map_down {
                    self.pointer.map_down = false;
                    if !self.view.pan_end() {
                        self.map_click(p, false);
                    }
                }
                self.redraw = true;
            }
            Event::Right(p) if !self.panels.contains(local(p)) => self.map_click(p, true),
            Event::Hover(p) => {
                if self.pointer.at == p {
                    return;
                }
                self.pointer.at = p;
                self.pointer.since = t;
                self.hover_shown = false;
                if let Some(p) = p {
                    self.view.pointer_moved(p, t);
                    if self.pointer.map_down && self.view.pan_to(p, t) {
                        if let Some(follow) = self.view.take_follow_change() {
                            self.set("follow", follow.into());
                        }
                    }
                    if self.pointer.panel_down {
                        let actions = self.panels.drag(local(p));
                        self.actions(actions);
                    }
                }
                self.redraw = true;
            }
            Event::Wheel(p, delta) => {
                if self.panels.contains(local(p)) {
                    self.panels.wheel(delta / 3.);
                } else if let Some(ppm) = self.view.wheel(delta, p, t) {
                    self.session.remember_zoom(ppm);
                    self.timers.zoom = Some(t + 400);
                }
                self.redraw = true;
            }
            Event::Key(vk, ctrl, alt, shift) => {
                if self.panels.open().is_some()
                    && !(matches!(vk, 187 | 107 | 189 | 109) && self.panels.allows_map_zoom())
                {
                    let actions = self.panels.key(&keys::code(vk), ctrl, alt, shift);
                    self.actions(actions);
                } else {
                    match vk {
                        9 => {
                            if let Some(d) = self.display.as_mut() {
                                d.chrome.tab(shift);
                            }
                            self.redraw = true;
                        }
                        27 => {
                            if let Some(d) = self.display.as_mut() {
                                d.chrome.focus = None;
                            }
                            self.redraw = true;
                        }
                        13 | 32 => {
                            if let Some(active) = self.display.as_ref().and_then(|d| d.chrome.focus)
                            {
                                self.button(active);
                            }
                        }
                        187 | 107 => self.zoom(1.3, t),
                        189 | 109 => self.zoom(1. / 1.3, t),
                        _ => {}
                    }
                }
            }
            Event::Char(unit) if self.panels.editing() && unit >= 32 => {
                if (0xd800..=0xdbff).contains(&unit) {
                    self.caret_high = Some(unit);
                    return;
                }
                let value = if let Some(high) = self.caret_high.take() {
                    String::from_utf16_lossy(&[high, unit])
                } else {
                    String::from_utf16_lossy(&[unit])
                };
                self.panels.input(&value);
                self.redraw = true;
            }
            _ => {}
        }
        if settings_open && self.panels.open().is_none() {
            if let Some(d) = self.display.as_mut() {
                d.chrome.focus = Some(Control::Settings);
            }
        }
    }
}
