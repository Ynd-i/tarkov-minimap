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
        let speed = |id: &str, assumed: f64| {
            let v = num(&m["speeds"][id]);
            if v > 0. {
                format!("{v:.1} m/s")
            } else {
                format!("{assumed:.1} m/s (assumed)")
            }
        };
        let mut line = format!(
            "Running {} · sprinting {}",
            speed("walk", 3.),
            speed("sprint", 6.5)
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

    pub fn geometry_status(&mut self) {
        let s = &self.state["settings"];
        let g = &self.state["status"]["geometry"];
        let n = num(&g["count"]) as u64;
        let count = format!("{n} {}", if n == 1 { "layout" } else { "layouts" });
        let preset = text(&g["preset"]);
        let name = if preset.is_empty() {
            "this scene".into()
        } else {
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
        let (message, color) = match text(&g["state"]) {
            _ if s["liveMove"] != true => ("Movement tracking is off".into(), MUTED),
            "manual" => ("Using custom walls from collisions.json".into(), MUTED),
            _ if s["liveGeometry"] != true => ("Local geometry is off".into(), MUTED),
            _ if n == 0 => (
                if text(&s["geometryDir"]).is_empty() {
                    "No indexed geometry found"
                } else {
                    "Check the selected geometry folder"
                }
                .into(),
                MUTED,
            ),
            "error" => (format!("Rebuild the index for {name}"), BAD),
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

    pub fn screenshot_status(&mut self) {
        let a = &self.state["status"]["autoShot"];
        if a["on"] != true {
            self.note("Off", MUTED);
            return;
        }
        let (message, color) = match text(&a["state"]) {
            "missing" => ("Control.ini not found. Save your controls in Tarkov.", BAD),
            "invalid" => ("Cannot parse Control.ini. Save your controls again in Tarkov.", BAD),
            "unreadable" => ("Cannot read Tarkov Control.ini. Check file access.", BAD),
            "no key" => ("Bind Screenshot to one keyboard key in Tarkov.", BAD),
            "failed" => ("Could not start the screenshot listener.", BAD),
            "key" => ("Could not press the screenshot key.", BAD),
            "unconfirmed" => ("No position received. Check the Screenshots folder and take one manual screenshot in raid to resume.", BAD),
            "waiting" => ("Ready for a raid", MUTED),
            "pressing" => ("Waiting for a screenshot", MUTED),
            "confirmed" => ("Position received", MUTED),
            "front" => ("Paused because the game is not in front", MUTED),
            "pointer" => ("Paused while inventory or menu is open", MUTED),
            "firing" => ("Paused while firing", MUTED),
            other => (other, MUTED),
        };
        let key = text(&a["key"]);
        let mut line = if key.is_empty() {
            message.to_owned()
        } else {
            format!("{key} – {message}")
        };
        let n = num(&a["taken"]);
        if n > 0. {
            line.push_str(&format!(" · {n} taken"));
        }
        self.note(&line, color);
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
                "Connected ({open} of {} relays{delay}) · ",
                num(&party["relays"])
            );
            let friends = array(&self.state["friends"]);
            if friends.is_empty() {
                line.push_str("nobody else online yet");
            } else {
                let names = friends
                    .iter()
                    .map(|f| text(&f["name"]))
                    .collect::<Vec<_>>()
                    .join(", ");
                line.push_str(&format!(
                    "{} {} online · {names}",
                    friends.len(),
                    if friends.len() == 1 {
                        "friend"
                    } else {
                        "friends"
                    }
                ));
            }
            if party["clock"] == true || num(&party["clock"]) > 0. {
                line.push_str(" · a friend’s PC clock is far off, so their position is hidden");
            }
            self.note(&line, GOOD);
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
