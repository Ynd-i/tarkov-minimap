//! Live explanatory rows. Keep missing or not-yet-measured data distinct from
//! failures, and distinguish detected values from estimates and overrides.
use super::draw::*;
use super::*;
use chrono::{Local, TimeZone};

fn cause(why: &str) -> &str {
    match why {
        "sprint-off" => "the keys said sprinting but the view turned as if you were not (out of breath or held up)",
        "sprint-on" => "the view turned at half speed, as when sprinting, though the keys did not show it",
        "aim" => "the view turned slowly, as when aiming, though the keys did not show it",
        "aim-off" => "the keys said aiming but the view turned as if you were not",
        "timing" => "you were turning fast while the picture was taken",
        "gap" => "too long without a screenshot",
        "direction" => "the facing was off, so the steps went the wrong way",
        "slower" => "you covered less ground than the keys said (something in the way, aiming or out of breath)",
        "faster" => "you covered more ground than the keys said",
        "unknown" => "cause not found",
        other => other,
    }
}

fn ago(now: i64, time: f64) -> String {
    let mins = ((now as f64 - time) / 60_000.).round() as i64;
    match mins {
        ..=0 => "just now".into(),
        1..=59 => format!("{mins} min ago"),
        60..=2879 => format!("{} h ago", (mins + 30) / 60),
        _ => format!("{} days ago", (mins + 720) / 1440),
    }
}

impl Ui<'_> {
    pub fn facing_status(&mut self) {
        let f = &self.state["status"]["facing"];
        let enabled = f["on"] == true;
        let calibrated = f["calibrated"] == true;
        if !enabled {
            self.note("Off", MUTED);
        } else if f["helper"] == "failed" {
            self.note("The mouse listener could not start", BAD);
        } else if f["helper"] != "listening" {
            self.note("Starting…", MUTED);
        } else if !calibrated {
            self.note(
                "Take two screenshots with a quarter turn between them",
                MUTED,
            );
        } else if f["lastError"].is_null() {
            self.note("Measured · arrow follows your mouse", GOOD);
        } else {
            self.note(
                &format!(
                    "Measured · last heading correction {:.1}°",
                    num(&f["lastError"])
                ),
                GOOD,
            );
        }
        if enabled && calibrated {
            self.single_button("Measure again", Op::command("facingReset", json!([])));
        } else {
            let r = self.row(25.);
            self.left(r, "Measure again", BOLD, MUTED);
        }
    }

    pub fn motion_status(&mut self) {
        let m = &self.state["status"]["motion"];
        if m["on"] != true {
            self.note("Off", MUTED);
            return;
        }
        let s = &self.state["settings"];
        let speed = |id: &str, key: &str, assumed: f64| {
            let (fixed, v) = (num(&s[key]), num(&m["speeds"][id]));
            if fixed > 0. {
                format!("{fixed:.1} m/s (set by you)")
            } else if v > 0. {
                format!("{v:.1} m/s")
            } else {
                format!("{assumed:.1} m/s (assumed)")
            }
        };
        let mut line = format!(
            "Running {} · sprinting {}",
            speed("walk", "walkSpeed", 3.),
            speed("sprint", "sprintSpeed", 6.5)
        );
        let check = &m["check"];
        if check.is_object() {
            line.push_str(&format!(
                " · last check {} m off after {} m",
                num(&check["off"]).round(),
                num(&check["moved"]).round()
            ));
        }
        let ring = num(&m["ring"]);
        if ring > 0. && (ring - 1.).abs() > 0.02 {
            line.push_str(&format!(
                " · ring at {}% of the cautious size, from recent checks",
                (100. * ring).round()
            ));
        }
        self.note(&line, MUTED);
    }

    pub fn corrections(&mut self) {
        let c = &self.state["status"]["corrections"];
        let n = num(&c["checks"]) as u64;
        let checks = format!("{n} {}", if n == 1 { "check" } else { "checks" });
        let mut causes: Vec<_> = c["causes"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k, num(v) as usize))
            .collect();
        causes.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let last = &c["last"];
        let line = if last.is_object() {
            let mut parts = vec![];
            if let Some(why) = last["why"].as_str().filter(|s| !s.is_empty()) {
                parts.push(format!(
                    "facing {}° off, {}",
                    num(&last["facingOff"]).abs().round(),
                    cause(why)
                ));
            }
            if let Some(why) = last["whyPos"].as_str().filter(|s| !s.is_empty()) {
                parts.push(format!(
                    "position {} m off, {}",
                    num(&last["off"]).round(),
                    cause(why)
                ));
            }
            let time = Local
                .timestamp_millis_opt(num(&last["t"]) as i64)
                .single()
                .map(|t| t.format("%H:%M").to_string())
                .unwrap_or_else(|| "--:--".into());
            let total = causes.iter().map(|(_, n)| *n).sum::<usize>();
            format!(
                "Last big correction {time} – {} · {total} in {checks}",
                parts.join(" · ")
            )
        } else if n == 0 {
            "Big corrections are listed here with their cause".into()
        } else {
            format!("No big correction in {checks}")
        };
        let r = self.paragraph(&line, SMALL, MUTED);
        if !causes.is_empty() && self.hovered(r) {
            let tip = causes
                .into_iter()
                .map(|(key, n)| {
                    let (kind, why) = key.split_once(':').unwrap_or((key.as_str(), key.as_str()));
                    format!("{n} × {kind} · {}", cause(why))
                })
                .collect::<Vec<_>>()
                .join("\n");
            self.tip(r, tip);
        }
        self.y += 4.;
    }

    pub fn floor_plan_status(&mut self) {
        let (message, color) = match text(&self.state["status"]["floorPlan"]) {
            "drawing" => ("Drawing this map. This takes a few seconds.", MUTED),
            "failed" => ("Could not draw this map. Showing the published one.", BAD),
            _ => return,
        };
        self.paragraph(message, SMALL, color);
    }

    pub fn geometry_status(&mut self) {
        let s = &self.state["settings"];
        let g = &self.state["status"]["geometry"];
        let setup = &self.state["status"]["wallSetup"];
        let failed = &self.state["status"]["wallError"];
        let n = num(&g["count"]) as u64;
        let count = format!("{n} {}", if n == 1 { "layout" } else { "layouts" });
        let title = |preset: &str| {
            preset
                .split('-')
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let mut chars = s.chars();
                    let first = chars.next().unwrap();
                    format!("{}{}", first.to_uppercase(), chars.as_str())
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        let preset = text(&g["preset"]);
        let name = if preset.is_empty() {
            "this scene".into()
        } else {
            title(preset)
        };
        let (message, color) = match text(&g["state"]) {
            _ if s["liveMove"] != true => ("Movement tracking is off".into(), MUTED),
            "manual" => ("Using custom walls from collisions.json".into(), MUTED),
            _ if s["liveGeometry"] != true => ("Local geometry is off".into(), MUTED),
            _ if setup["map"].is_string() => (
                format!(
                    "Getting the walls of {} from your game · {:.0}%",
                    title(text(&setup["map"])),
                    100. * num(&setup["done"]) / num(&setup["total"]).max(1.)
                ),
                MUTED,
            ),
            _ if !setup.is_null() => (
                format!(
                    "Preparing walls · {} of {}",
                    num(&setup["done"]) + 1.,
                    num(&setup["total"])
                ),
                MUTED,
            ),
            _ if failed["unknown"] == true => (
                "The game changed its files. Walls need a newer version of the minimap.".into(),
                BAD,
            ),
            _ if failed["map"].is_string() && (n == 0 || failed["map"] == g["preset"]) => (
                format!(
                    "Could not read the walls of {} from your game",
                    title(text(&failed["map"]))
                ),
                BAD,
            ),
            _ if n == 0 => (
                if self.state["status"]["paths"]["logsOk"] == true {
                    "Walls come from your game once you play or open a map"
                } else {
                    "Choose your game folder above to get walls"
                }
                .into(),
                MUTED,
            ),
            "error" => (format!("The walls of {name} are damaged"), BAD),
            "uncertain" => (
                format!("Waiting for a clear floor position on {name}"),
                MUTED,
            ),
            "missing" => (format!("No local geometry for {name}"), MUTED),
            "active" => (
                format!(
                    "Loaded {name}{} · {count}",
                    if g["partial"] == true {
                        " (partial)"
                    } else {
                        ""
                    }
                ),
                GOOD,
            ),
            _ => (format!("{count} ready · waiting for a position"), MUTED),
        };
        let r = self.paragraph(&message, SMALL, color);
        let root = text(&g["root"]);
        self.tip(
            r,
            if root.is_empty() {
                text(&s["geometryDir"])
            } else {
                root
            },
        );
    }

    fn raid_detected(&self) -> bool {
        !text(&self.state["map"]["detectedKey"]).is_empty()
            && num(&self.state["raid"]["startT"]) > 0.
            && num(&self.state["raid"]["endT"]) == 0.
    }

    pub fn screenshot_binding(&mut self) {
        let a = &self.state["status"]["autoShot"];
        let key = text(&a["key"]);
        let keys = array(&a["keys"]);
        if keys.len() >= 2 {
            let options = keys
                .iter()
                .map(|name| {
                    Choice::new(
                        text(name),
                        text(name) == key,
                        Action::Set("autoShotKey".into(), name.clone()),
                    )
                })
                .collect();
            self.select_row("Screenshot key", options);
        } else if key.is_empty() {
            if let Some(message) = crate::layout::shot_error(text(&a["bindingError"])) {
                self.note(message, BAD);
            } else {
                self.note("Reading screenshot key…", MUTED);
            }
        } else {
            self.note(&format!("Screenshot key · {key}"), MUTED);
        }
        if !key.is_empty() && a["consoleConflict"] == true {
            self.note(
                &format!("{key} also opens the Tarkov console. Check your controls."),
                BAD,
            );
        }
    }

    /// How many extra pictures this raid took, and what the last one showed.
    pub fn forced_status(&mut self) {
        let f = &self.state["status"]["autoShot"]["forced"];
        let n = num(&f["n"]);
        if n < 1. {
            return;
        }
        let why = match text(&f["why"]) {
            "floor" => "you changed floors",
            "wall" => "your marker was stuck at a wall",
            "jump" => "a jump or sprint was unclear",
            "facing" => "your direction was unclear",
            _ => "you had moved far enough",
        };
        let mut line = format!("{n} extra this raid. Last one: {why}");
        if let Some(off) = f["off"].as_f64() {
            line.push_str(&format!(", marker {off:.1} m off"));
        }
        self.note(&line, MUTED);
    }

    pub fn screenshot_status(&mut self) {
        let a = &self.state["status"]["autoShot"];
        let state = text(&a["state"]);
        let error = crate::layout::shot_error(state);
        let mut line = if self.state["settings"]["autoShot"] != true {
            format!(
                "Automatic screenshots off. {} in raid to update your position.",
                crate::layout::screenshot_action(a)
            )
        } else if a["on"] != true || state == "off" {
            "Starting…".into()
        } else if !text(&a["bindingError"]).is_empty() {
            "Automatic screenshots paused".into()
        } else {
            let message = error.unwrap_or(match state {
                "waiting" if self.raid_detected() => "Ready",
                "waiting" => "Waiting for a raid in the game logs",
                "pressing" => "Waiting for a screenshot",
                "confirmed" => "Position received",
                "front" => "Paused while Tarkov is in the background",
                "pointer" => "Paused while a menu is open",
                "firing" => "Paused while firing",
                other => other,
            });
            let key = text(&a["key"]);
            let mut line = if key.is_empty() {
                message.to_owned()
            } else {
                format!("{key} · {message}")
            };
            let n = num(&a["taken"]);
            if n > 0. {
                line.push_str(&format!(" · {n} taken"));
            }
            line
        };
        let player = &self.state["player"];
        if self.raid_detected() && !text(&player["file"]).is_empty() {
            if let Some(time) = Local
                .timestamp_millis_opt(num(&player["t"]) as i64)
                .single()
            {
                line.push_str(&format!(" · Last screenshot {}", time.format("%H:%M:%S")));
            }
        }
        self.note(
            &line,
            if a["on"] == true && error.is_some() {
                BAD
            } else {
                MUTED
            },
        );
    }

    pub fn pack_status(&mut self) {
        let st = &self.state["status"];
        let pack = &st["pack"];
        let key = text(&pack["key"]);
        if pack["on"] != true {
            self.note("Off", MUTED);
        } else if key.is_empty() {
            self.note("The game’s drop backpack key must be one plain key", MUTED);
        } else if st["facing"].is_object() && st["facing"]["helper"] != "listening" {
            self.note("Starting…", MUTED);
        } else {
            self.note(
                &format!(
                    "Listening for {key}{} while you are in a raid",
                    if pack["double"] == true {
                        " pressed twice"
                    } else {
                        ""
                    }
                ),
                MUTED,
            );
        }
    }

    pub fn party_status(&mut self) {
        let party = &self.state["status"]["party"];
        let open = num(&party["open"]);
        if party["on"] != true {
            self.note(
                if party["available"] == false {
                    "Not available in this build"
                } else {
                    "Not in a group"
                },
                MUTED,
            );
        } else if open == 0. {
            self.note("Connecting…", MUTED);
        } else {
            let delay = if party["delay"].is_null() {
                String::new()
            } else {
                format!(", {} ms", num(&party["delay"]))
            };
            let mut line = format!(
                "Connected ({open} of {} relays{delay})",
                num(&party["relays"])
            );
            if party["clock"] == true || num(&party["clock"]) > 0. {
                line.push_str(" · a friend’s PC clock is far off, so their position is hidden");
            }
            self.note(&line, GOOD);
            let own = if !self.raid_detected() {
                "No raid detected. If in raid, check Game logs.".into()
            } else if self.state["player"].is_object() {
                let key = text(&self.state["map"]["detectedKey"]);
                format!("Sharing your position on {}", map_name(self.state, key))
            } else {
                let action = crate::layout::screenshot_action(&self.state["status"]["autoShot"]);
                format!("Waiting for your position. {action} in raid.")
            };
            self.note(&own, MUTED);
            let friends = array(&self.state["friends"]);
            if friends.is_empty() {
                self.note("No friends online yet", MUTED);
            }
            for friend in friends {
                self.note(&crate::layout::friend_status(self.state, friend), MUTED);
            }
        }
    }

    pub fn update_status(&mut self) {
        let status = &self.state["status"];
        let update = &status["update"];
        let current = text(&status["version"]);
        let next = text(&update["version"]);
        match text(&update["state"]) {
            "off" => {
                let line = format!("Version {current}. This copy does not update itself.");
                self.note(&line, MUTED);
            }
            "checking" => self.note("Looking for a new version…", MUTED),
            "ready" => {
                let (line, color) = if update["failed"] == true {
                    (format!("Version {next} did not work here before, so it does not install by itself."), BAD)
                } else if self.state["settings"]["autoUpdate"] == true {
                    (format!("Version {next} is ready. It installs between raids, once you close this panel."), GOOD)
                } else {
                    (format!("Version {next} is ready"), GOOD)
                };
                self.note(&line, color);
                self.single_button("Update now", Op::command("installUpdate", json!([])));
            }
            state => {
                let failed = state == "failed";
                if failed {
                    let line = format!("Could not update. {}", text(&update["error"]));
                    self.note(&line, BAD);
                } else if state == "current" {
                    self.note(&format!("Version {current} is the latest"), GOOD);
                } else {
                    self.note(&format!("Version {current}"), MUTED);
                }
                self.single_button("Check for updates", Op::command("checkUpdate", json!([])));
                if failed {
                    self.single_button(
                        "Open the download page",
                        Op::command("open", json!([RELEASES])),
                    );
                }
            }
        }
    }

    pub fn data_status(&mut self) {
        let data = &self.state["status"]["data"];
        let loading = data["loading"] == true;
        let error = data["error"] == true || !text(&data["error"]).is_empty();
        let season = text(&data["seasonError"]);
        let fetched = num(&data["fetchedAt"]);
        let mut status = if loading {
            "Updating…".into()
        } else if error && data["has"] != true {
            "Download failed".into()
        } else if fetched > 0. {
            format!(
                "Updated {}{}",
                ago(self.now, fetched),
                if error { " (last try failed)" } else { "" }
            )
        } else {
            "Not downloaded yet".into()
        };
        if !loading && !season.is_empty() {
            status.push_str(&format!(" · {season}"));
        }
        self.note(
            &status,
            if data["has"] == true && !error && season.is_empty() {
                MUTED
            } else {
                BAD
            },
        );
        if loading {
            let r = self.row(25.);
            self.left(r, "Update now", BOLD, MUTED);
        } else {
            self.single_button("Update now", Op::command("refreshData", json!([])));
        }
    }
}
