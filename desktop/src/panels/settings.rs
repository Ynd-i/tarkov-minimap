//! Settings retain the installed profile's dotted keys. The shell applies
//! effects such as changing the game folder, URL opening and session edits.
use super::draw::*;
use super::*;
use crate::layout::Color;

const LANGUAGES: &[(&str, &str)] = &[
    ("auto", "Same as the game"),
    ("en", "English"),
    ("zh", "中文"),
    ("ru", "Русский"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("es", "Español"),
    ("pt", "Português"),
    ("it", "Italiano"),
    ("pl", "Polski"),
    ("cs", "Čeština"),
    ("hu", "Magyar"),
    ("sk", "Slovenčina"),
    ("tr", "Türkçe"),
    ("ro", "Română"),
    ("ja", "日本語"),
    ("ko", "한국어"),
];

const HOTKEYS: &[(&str, &str)] = &[
    ("toggle", "Show / hide"),
    ("lock", "Lock / unlock"),
    ("zoomIn", "Zoom in"),
    ("zoomOut", "Zoom out"),
    ("nextTarget", "Next quest place"),
    ("side", "Exits · switch spawn side"),
];

impl Ui<'_> {
    pub fn settings(&mut self) {
        let s = &self.state["settings"];
        let status = &self.state["status"];
        let header = self.row(22.);
        self.left(header, "OVERLAY", META, MUTED);
        self.opacity();
        self.toggle("Always on top", "alwaysOnTop");
        self.toggle(
            "Show and lock when a raid starts, unlock when it is over",
            "raidShow",
        );
        self.toggle("Locked map only (hide bars)", "compact");
        self.toggle("Start with Windows, hidden in the tray", "startWithWindows");
        self.toggle("Render the map on the CPU", "renderOnCpu");
        if s["renderOnCpu"] == true {
            if status["softwareRendering"] == false {
                self.note("CPU rendering is unavailable. Using the GPU.", BAD);
            } else {
                self.note("Uses more CPU to leave GPU time for the game. Windows still composites the overlay.", MUTED);
            }
        } else if status["softwareRendering"] == true {
            self.note("Hardware rendering is unavailable. Using the CPU.", MUTED);
        }
        self.action_row(
            "Click-through lock",
            "Lock now",
            Some(Op::command("windowAction", json!(["lock"]))),
        );
        let lock = text(&s["hotkeys"]["lock"]);
        if status["hotkeys"]["lock"] == "ok" && !lock.is_empty() {
            self.note(&format!("While locked the minimap ignores the mouse. Unlock with {lock} or from the tray icon."), MUTED);
        } else {
            self.note("While locked the minimap ignores the mouse. Unlock from the tray icon. The lock hotkey is unavailable.", MUTED);
        }

        self.section("Map");
        let automatic = self.state["map"]["auto"] == true;
        let current = if automatic {
            &self.state["map"]["key"]
        } else {
            &Value::Null
        };
        self.switch_row(
            "Follow the map the game loads",
            automatic,
            true,
            None,
            Op::command("selectMap", json!([current])),
        );
        self.setting_list(
            "Map style",
            "style",
            &[("svg", "Drawn"), ("tile", "Satellite")],
        );
        self.toggle("Keep the map centred on me", "follow");
        self.setting_list(
            "In a raid the window shows",
            "raidView",
            &[
                ("auto", "Auto (close on small maps, wider on big ones)"),
                ("80", "80 m across"),
                ("120", "120 m across"),
                ("160", "160 m across"),
                ("240", "240 m across"),
                ("400", "400 m across"),
                ("0", "my own zoom"),
            ],
        );
        self.toggle(
            "Time left in the raid, in the top right corner",
            "show.clock",
        );
        self.toggle("Move closer while I am inside a building", "indoorZoom");
        self.setting_list(
            "Me on the map",
            "marker",
            &[("dot", "Dot with view cone"), ("arrow", "Arrow")],
        );
        self.toggle("Turn the map with my view", "rotate");

        self.section("Facing");
        let controls = if status["customControls"] == true {
            "Control.ini (custom)"
        } else {
            "Control.ini"
        };
        let path = self.paragraph(controls, NORMAL, TEXT);
        self.tip(path, text(&status["controlsPath"]));
        self.dir_pair("controls", "Default");
        self.toggle(
            "Turn my marker with the mouse between screenshots",
            "liveFacing",
        );
        self.facing_status();
        self.toggle(
            "Move my marker with the movement keys between screenshots",
            "liveMove",
        );
        self.motion_status();
        self.corrections();
        self.toggle("Use local walls to guide my marker", "liveGeometry");
        self.toggle(
            "Draw wall outlines within 16 m of my last fix",
            "show.walls",
        );
        self.geometry_status();
        self.dir_pair("geometry", "Auto");
        self.note("Uses the last confirmed floor. The marker slides along walls and adjusts by up to 1.5 m. Doors, vaults and stairs can still fool it. A fresh screenshot resets the estimate.", MUTED);
        self.toggle("Take the screenshots for me while in a raid", "autoShot");
        self.toggle(
            "Only when my position or facing has become uncertain",
            "autoShotSmart",
        );
        self.setting_list(
            "At most",
            "autoShotSeconds",
            &[
                ("5", "every 5 s"),
                ("10", "every 10 s (recommended)"),
                ("15", "every 15 s"),
                ("30", "every 30 s"),
                ("60", "every minute"),
                ("120", "every 2 minutes"),
            ],
        );
        self.toggle(
            "Move the pictures it takes to the Recycle Bin once read",
            "autoShotTrash",
        );
        self.screenshot_status();
        self.note("Automatic screenshots simulate the game’s screenshot key. Anti-cheat can detect simulated presses and the game’s rules forbid macros. Use at your own risk. This is the only feature that sends input to the game. It runs only in raid with the game in front, the pointer hidden and the fire button up. A picture takes 8–13 MB and may briefly interrupt play.", AMBER);
        self.note("Each screenshot fixes your facing. Between shots the arrow follows horizontal mouse movement. Screenshots calibrate how far each step turns you. The game turns half as far while sprinting and slightly less than half while aiming. A magnifying scope or an interrupted sprint can cause drift until the next shot.", MUTED);
        self.note("Movement uses time spent going forward, back, left, right, sprinting, crouching, prone, walking slowly, jumping and aiming. The dashed ring uses recent errors. The actual position was inside roughly three times out of four. Corrections over 25° or outside the ring appear above with their time and likely cause.", MUTED);
        self.note("The minimap listens for mouse movement. With the game in front, it also follows the nine movement keys, aim and the drop backpack key if enabled. No other keys are tracked for movement. In two recorded raids, waiting for drift matched the accuracy of a shot every 10 s with 11–39% fewer shots. A minute without a shot typically means a 20 m error. A quick double tap can confuse toggle sprint. Hold to sprint gives a clearer signal.", MUTED);

        self.section("Shown on the map");
        self.toggle("PMC exits", "show.pmc");
        self.toggle("Scav exits", "show.scav");
        self.toggle("Exits for both PMCs and Scavs, co-op exits", "show.shared");
        self.toggle("Only the exits I can use this raid", "myExits");
        self.toggle(
            "Exits that ask for something (flare, a Scav, money, a switch, secret)",
            "show.exitsExtra",
        );
        self.toggle("Read my exits from the game’s own list. Press its exit key (O twice) and the minimap reads the screenshot file taken then", "exitRead");
        self.toggle(
            "Exits the game’s own list leaves out (co-op, secret), on maps with EX numbers",
            "show.exitsUnlisted",
        );
        self.toggle("Show exits without a number on one line at the bottom with arrow, short name and metres", "exitList");
        self.note("The minimap checks your character in the game logs. Correct it under Quests › Exits. As a PMC, take a screenshot in the first 20 seconds to identify your spawn. If the side is unclear, all sides stay visible. Click the side in the bottom line to change it.", MUTED);
        self.note("Scav exits are possibilities until you read this raid’s list. Press O twice and take a screenshot while the list is visible. A complete list overrides estimates and saved numbers. Hollow markers indicate extra requirements or uncertain availability.", MUTED);
        self.toggle("Transits to other maps", "show.transits");
        self.toggle("Places where PMCs can spawn", "show.spawns");
        self.setting_list(
            "Hidden again after",
            "spawnSeconds",
            &[
                ("60", "1 minute of raid"),
                ("120", "2 minutes"),
                ("180", "3 minutes"),
                ("300", "5 minutes"),
                ("600", "10 minutes"),
                ("0", "never"),
            ],
        );
        self.toggle("Places where bosses can spawn", "show.bosses");
        self.toggle("Mark where I drop my backpack", "packMark");
        self.pack_status();
        self.toggle("Tick quest requirements off by itself", "autoQuests");
        self.toggle("Exit names", "show.extractLabels");
        self.toggle("Quest names", "show.questLabels");
        self.toggle("Place names", "show.labels");
        self.toggle("Only when zoomed in", "placeZoom");
        self.toggle("My trail", "show.trail");
        self.toggle("Edge arrows to quest places", "show.edges");

        self.section("Ruta de misiones");
        self.toggle(
            "Mostrar la ruta y las paradas numeradas en el mapa",
            "show.route",
        );
        self.toggle(
            "Borde parpadeante al llegar cerca de una misión",
            "nearAlert",
        );
        self.setting_list(
            "Avisar a menos de",
            "nearMeters",
            &[
                ("20", "20 m"),
                ("30", "30 m"),
                ("40", "40 m"),
                ("60", "60 m"),
                ("80", "80 m"),
            ],
        );

        self.section("Friends");
        self.note("Match each friend’s tag, such as M1, to the arrow at the edge of your map. Numbers and colours are local to this PC. ▲ and ▼ show a height difference of more than 3 m.", MUTED);
        self.note("A hollow marker shows the last reported position and its age. It appears after 2 seconds without an update for a moving friend, or 12 seconds if stopped or speed is unknown.", MUTED);
        self.party();
        self.note("Enter the same invitation code on each minimap to share your own estimated position in raid. It comes from your screenshots and keys and can be a few metres off. Look before you shoot.", MUTED);
        self.note("Three public relays carry the updates (broker.emqx.io, broker.hivemq.com, test.mosquitto.org). The code encrypts positions. Anyone with the code can read them. Relays see your internet address. No position is sent until you create or join an invitation. Leave ends sharing.", MUTED);

        self.section("Character");
        let mode = match text(&status["detectedMode"]) {
            "Regular" => "PvP",
            "Pve" => "PvE",
            "PvpSeason" => "PvP season",
            "" => "?",
            other => other,
        };
        self.setting_list(
            "Quest progress for",
            "modeOverride",
            &[
                ("auto", &format!("Auto ({mode})")),
                ("Regular", "PvP"),
                ("Pve", "PvE"),
                ("PvpSeason", "PvP season"),
            ],
        );
        self.setting_list("Quest and map names", "language", LANGUAGES);
        if status["data"]["has"] == true
            && status["requestedLang"].is_string()
            && status["requestedLang"] != status["lang"]
        {
            let cached = text(&status["lang"]);
            let label = LANGUAGES
                .iter()
                .find(|(code, _)| *code == cached)
                .map_or(cached, |(_, label)| *label);
            self.note(
                &format!("Using saved {label} names until the next successful update."),
                MUTED,
            );
        }

        let paths = &status["paths"];
        self.section("Screenshots");
        self.path_row(text(&paths["screens"]), "Not set");
        let screens_ok = paths["screensOk"] == true;
        self.note(
            if screens_ok {
                "Watching for new screenshots"
            } else {
                "Folder not found"
            },
            if screens_ok { GOOD } else { BAD },
        );
        self.single_button(
            "Change folder",
            Op::command("chooseDir", json!(["screens"])),
        );
        self.toggle(
            "Move position screenshots to the Recycle Bin once read",
            "trashScreenshots",
        );
        self.section("Game logs");
        self.path_row(text(&paths["logs"]), "Game folder not found");
        if paths["logsOk"] == true {
            self.note(
                &format!("{} game sessions read", num(&status["logFolders"])),
                GOOD,
            );
        } else {
            self.note("Folder not found", BAD);
        }
        self.pair(
            ("Rescan", Op::command("rescanLogs", json!([]))),
            ("Change folder", Op::command("chooseDir", json!(["logs"]))),
        );

        self.section("Hotkeys");
        for &(name, label) in HOTKEYS {
            let key = text(&s["hotkeys"][name]);
            let failed = status["hotkeys"][name] == "failed";
            let capture = self.model.hotkey == Some(name);
            let value = if capture {
                "Press keys…"
            } else if key.is_empty() {
                "Off"
            } else {
                key
            };
            let width = (self.measure(value, NORMAL) + 16.).clamp(112., 165.);
            let r = self.labeled_field(label, width);
            self.panel(
                r,
                5.,
                RAISE,
                if capture {
                    ACCENT
                } else if failed {
                    BAD
                } else {
                    LINE
                },
            );
            self.center(
                r.expand(-4.),
                value,
                NORMAL,
                if failed {
                    BAD
                } else if key.is_empty() {
                    MUTED
                } else {
                    TEXT
                },
            );
            self.hit(r, label, Op::Hotkey(name));
            if failed {
                self.tip(
                    r,
                    "Windows refused this combination. Another program may be using it.",
                );
            }
        }
        self.note("Click a box and press the keys you want. Backspace turns a hotkey off. Escape cancels.", MUTED);

        let version = text(&status["version"]);
        self.section(&if version.is_empty() {
            "Data".into()
        } else {
            format!("Data · v{version}")
        });
        self.data_status();
        self.path_row(text(&status["storage"]), "Not set");
        self.note("Maps, exits, quests, PMC starts and boss spawns come from tarkov.dev. Updates run every six hours between raids. Saved data works offline. Boss markers show possible spawns for the selected mode. Your position comes from screenshot filenames and game logs.", MUTED);
    }

    fn opacity(&mut self) {
        let value = (num(&self.state["settings"]["opacity"]) * 100.)
            .round()
            .clamp(30., 100.) as u8;
        let row = self.row(28.);
        self.left(
            box_at(row.x0, row.y0, 51., row.height()),
            "Opacity",
            NORMAL,
            TEXT,
        );
        let width = (row.width() - 98.).min(135.);
        let slider = box_at(row.x1 - 42. - width, row.y0, width, row.height());
        let left = slider.x0 + 6.;
        let y = slider.center().y;
        let track = width - 12.;
        let fill = track * (value - 30) as f64 / 70.;
        self.block(box_at(left, y - 2., track, 4.), 2., LINE);
        self.block(box_at(left, y - 2., fill, 4.), 2., ACCENT);
        self.marker(Point::new(left + fill, y), 5.5, ACCENT);
        self.hit(slider, "Opacity", Op::Opacity(value));
        self.center(
            box_at(row.x1 - 39., row.y0, 39., row.height()),
            &format!("{value}%"),
            SMALL,
            MUTED,
        );
    }

    fn toggle(&mut self, label: &str, key: &str) {
        let s = &self.state["settings"];
        let active = key != "show.walls" || (s["liveMove"] == true && s["liveGeometry"] == true);
        let on = setting(self.state, key) == true;
        let dot = match key {
            "show.pmc" => Some(GOOD),
            "show.scav" => Some(AMBER),
            "show.shared" => Some(0xff6fbcff),
            "show.transits" => Some(0xffc9a6ff),
            "show.spawns" => Some(0xffff5d73),
            "show.bosses" => Some(0xffd58cff),
            _ => None,
        };
        self.switch_row(label, on, active, dot, Op::set(key, !on));
    }

    fn switch_row(&mut self, label: &str, on: bool, active: bool, dot: Option<Color>, op: Op) {
        let x = self.x + if dot.is_some() { 16. } else { 0. };
        let w = self.right - x - 42.;
        let lines = self.wrap(label, w, NORMAL);
        let h = lines.len() as f64 * LINE_H;
        let r = self.row((h + 8.).max(28.));
        if active && self.hovered(r) {
            self.block(r, 4., CHROME);
        }
        if let Some(color) = dot {
            let p = Point::new(r.x0 + 6., r.center().y);
            match color {
                0xffff5d73 | 0xffd58cff => self.diamond(p, color, color == 0xffff5d73),
                0xffc9a6ff => self.block(Rect::at(p, 9., 9.), 2., color),
                _ => self.marker(p, 4., color),
            }
        }
        self.lines(
            x,
            r.center().y - h / 2.,
            w,
            &lines,
            NORMAL,
            if active { TEXT } else { MUTED },
        );
        self.switch(Point::new(r.x1 - 16., r.center().y), on, active);
        if active {
            self.hit(r, label, op);
        } else {
            self.tip(r, "Enable movement tracking and local walls first.");
        }
    }

    fn setting_list(&mut self, label: &str, key: &str, items: &[(&str, &str)]) {
        let current = option_text(setting(self.state, key));
        let options = items
            .iter()
            .map(|&(id, name)| {
                let value = id.parse::<u32>().map_or_else(|_| json!(id), Value::from);
                Choice::new(name, id == current, Action::Set(key.into(), value))
            })
            .collect();
        self.select_row(label, options);
    }

    fn labeled_field(&mut self, label: &str, width: f64) -> Rect {
        let w = self.width() - width - 8.;
        if w < 86. {
            self.paragraph(label, NORMAL, TEXT);
            self.y += 3.;
            let r = self.row(25.);
            self.y += 5.;
            return r;
        }
        let lines = self.wrap(label, w, NORMAL);
        let h = lines.len() as f64 * LINE_H;
        let r = self.row(h.max(25.) + 5.);
        self.lines(r.x0, r.center().y - h / 2., w, &lines, NORMAL, TEXT);
        box_at(r.x1 - width, r.center().y - 12.5, width, 25.)
    }

    pub fn action_row(&mut self, label: &str, button: &str, action: Option<Op>) {
        let width = self.measure(button, BOLD) + 20.;
        let r = self.labeled_field(label, width);
        if let Some(op) = action {
            self.button(r, button, op);
        } else {
            self.panel(r, 5., CHROME, LINE);
            self.center(r, button, BOLD, MUTED);
        }
    }

    fn dir_pair(&mut self, key: &str, reset: &str) {
        self.pair(
            ("Choose folder", Op::command("chooseDir", json!([key]))),
            (
                reset,
                Op::command("chooseDir", json!([format!("{key}-default")])),
            ),
        );
    }

    fn pair(&mut self, left: (&str, Op), right: (&str, Op)) {
        let a = self.measure(left.0, BOLD) + 17.;
        let b = self.measure(right.0, BOLD) + 17.;
        if a + b + 5. > self.width() {
            self.single_button(left.0, left.1);
            self.single_button(right.0, right.1);
        } else {
            self.y += 3.;
            let r = self.row(25.);
            self.button(box_at(r.x0, r.y0, a, r.height()), left.0, left.1);
            self.button(box_at(r.x0 + a + 5., r.y0, b, r.height()), right.0, right.1);
            self.y += 5.;
        }
    }

    pub fn single_button(&mut self, label: &str, op: Op) {
        self.y += 2.;
        let r = self.row(25.);
        let w = (self.measure(label, BOLD) + 20.).min(r.width());
        self.button(box_at(r.x0, r.y0, w, r.height()), label, op);
        self.y += 5.;
    }

    fn path_row(&mut self, path: &str, fallback: &str) {
        let lines = self.wrap(
            if path.is_empty() { fallback } else { path },
            self.width() - 14.,
            SMALL,
        );
        let r = self.row(lines.len() as f64 * LINE_H + 8.);
        self.block(r, 5., RAISE);
        self.lines(r.x0 + 7., r.y0 + 4., r.width() - 14., &lines, SMALL, MUTED);
        if !path.is_empty() {
            self.hit(r, "Copy path", Op::Run(Action::Copy(path.into())));
            self.tip(r, "Copy path");
        }
        self.y += 3.;
    }

    fn party(&mut self) {
        let party = &self.state["status"]["party"];
        let label = "My name for the others";
        let r = self.labeled_field(label, 150.);
        self.input(
            r,
            label,
            Field::Name,
            text(&self.state["settings"]["party"]["name"]),
            "",
        );
        if party["on"] == true {
            let code = text(&party["code"]);
            self.paragraph(code, Font::new(15., 700), QUEST);
            self.pair(
                ("Copy", Op::Run(Action::Copy(code.into()))),
                ("Leave", Op::command("party", json!(["leave"]))),
            );
        } else {
            self.single_button("Create invitation", Op::command("party", json!(["new"])));
            let r = self.row(25.);
            self.input(
                Rect::new(r.x0, r.y0, r.x1 - 55., r.y1),
                "Invitation code",
                Field::Code,
                &self.model.code,
                "code from a friend",
            );
            self.button(box_at(r.x1 - 49., r.y0, 49., r.height()), "Join", Op::Join);
            self.y += 4.;
        }
        self.party_status();
    }
}
