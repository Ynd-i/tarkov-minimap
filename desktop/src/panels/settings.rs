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

/// The left edge of the page, and how far the options stand in from it.
const MARGIN: f64 = 8.;
const INDENT: f64 = 20.;

const HOTKEYS: &[(&str, &str)] = &[
    ("toggle", "Show / hide"),
    ("lock", "Lock / unlock"),
    ("zoomIn", "Zoom in"),
    ("zoomOut", "Zoom out"),
    ("nextTarget", "Show next quest place"),
    ("done", "Quest place · mark done"),
    ("side", "Exits · switch spawn side"),
    ("aim", "Aiming · switch on / off"),
];

impl Ui<'_> {
    pub fn settings(&mut self) {
        match self.model.settings_tab {
            SettingsTab::Preferences => self.preferences(),
            SettingsTab::Map => self.map_settings(),
            SettingsTab::Ui => self.appearance(),
            SettingsTab::Advanced => self.advanced(),
        }
    }

    /// A heading that opens its options below it. What only explains them waits
    /// behind a question mark.
    fn group(&mut self, name: &'static str, initially_open: bool, help: &[&str]) -> bool {
        let open = initially_open != self.model.toggled_groups.contains(name);
        self.x = MARGIN;
        if !self.at_top() {
            self.y += 7.;
            self.rule();
        }
        let r = self.row(34.);
        let asks = open && !help.is_empty();
        let head = Rect::new(r.x0, r.y0, r.x1 - if asks { 30. } else { 0. }, r.y1);
        let hovered = self.hovered(head);
        let p = Point::new(r.x0 + 7., r.center().y);
        let arrow = if open {
            vec![p.offset(-4., -2.), p.offset(0., 2.), p.offset(4., -2.)]
        } else {
            vec![p.offset(-2., -4.), p.offset(2., 0.), p.offset(-2., 4.)]
        };
        self.path(arrow, if hovered { TEXT } else { MUTED }, 1.5);
        let label = Rect::new(r.x0 + INDENT, r.y0, head.x1, r.y1);
        let version = text(&self.state["status"]["version"]);
        if name == "Data" && !version.is_empty() {
            self.left(label, &format!("Data · v{version}"), TITLE, TEXT);
        } else {
            self.left(label, name, TITLE, TEXT);
        }
        self.hit(head, name, Op::Group(name));
        // A narrow panel needs the whole width for its options.
        if self.stage.width() >= 300. {
            self.x += INDENT;
        }
        if asks {
            let shown = self.model.explained.contains(name);
            let button = box_at(r.x1 - 28., r.center().y - 13., 26., 26.);
            self.question(button, shown);
            self.hit(button, &format!("Explain {name}"), Op::Help(name));
            self.tip(
                button,
                if shown {
                    "Hide the explanation"
                } else {
                    "What does this do?"
                },
            );
            if shown {
                for paragraph in help {
                    self.note(paragraph, MUTED);
                }
            }
        }
        open
    }

    fn question(&mut self, r: Rect, shown: bool) {
        let ink = if shown {
            self.marker(r.center(), 8., ON);
            INK
        } else {
            let color = if self.hovered(r) { TEXT } else { MUTED };
            self.panel(Rect::at(r.center(), 17., 17.), 8.5, BASE, color);
            color
        };
        self.center(r, "?", META, ink);
    }

    fn preferences(&mut self) {
        let zoom = self.zoom_state();
        if self.group("Raid zoom", true, &[zoom]) {
            self.raid_zoom();
        }
        if self.group("Map controls", true, &[]) {
            let map = &self.state["map"];
            let automatic = map["auto"] == true;
            let current = if automatic { &map["key"] } else { &Value::Null };
            self.switch_row(
                "Follow the map the game loads",
                automatic,
                None,
                None,
                Op::command("selectMap", json!([current])),
            );
            self.toggle("Keep the map centred on me", "follow");
            self.toggle("Turn the map with my view", "rotate");
        }
        if self.group("Movement speed", true, &["If your marker runs ahead of you, lower the speed. If it falls behind, raise it. Automatic speeds are measured from your screenshots."]) {
            self.movement_speed();
        }
        if self.group("Startup", false, &[]) {
            self.toggle(
                "Show and lock when a raid starts, unlock when it is over",
                "raidShow",
            );
            self.toggle("Start with Windows, hidden in the tray", "startWithWindows");
        }
        if self.group("Updates", false, &["New versions come from the minimap’s page on GitHub. It looks for one when it starts and every six hours, installs it between raids and opens again by itself."]) {
            self.toggle("Install new versions automatically", "autoUpdate");
            self.update_status();
        }
        if self.group("Character & language", false, &[]) {
            self.character();
        }
        if self.group("Friends", false, &[
            "Enter the same invitation code on each minimap to share your own estimated position in raid. It comes from your screenshots and keys and can be a few metres off. Look before you shoot.",
            "Match each friend’s tag, such as M1, to the arrow at the edge of your map. Numbers and colours are local to this PC. ▲ and ▼ show a height difference of more than 3 m.",
            "A hollow marker shows the last reported position and its age. It appears after 2 seconds without an update for a moving friend, or 12 seconds if stopped or speed is unknown.",
        ]) {
            self.party();
            self.note("Three public relays carry the updates (broker.emqx.io, broker.hivemq.com, test.mosquitto.org). The code encrypts positions. Anyone with the code can read them. Relays see your internet address. No position is sent until you create or join an invitation. Leave ends sharing.", MUTED);
        }
    }

    fn movement_speed(&mut self) {
        self.speed("Normal speed", "walk", "walkSpeed");
        self.speed("Sprint speed", "sprint", "sprintSpeed");
        let s = &self.state["settings"];
        if num(&s["walkSpeed"]) > 0. || num(&s["sprintSpeed"]) > 0. {
            self.single_button("Measure automatically", Op::command("autoSpeed", json!([])));
        }
        if self.state["status"]["motion"]["sprintToggles"] == true {
            self.note("Your game switches sprint on and off with each tap. If it ignores a tap, your marker moves at the wrong pace until the next screenshot puts it right. Set Sprint to Continuous in the game’s controls to avoid this.", MUTED);
        }
    }

    fn speed(&mut self, label: &str, id: &str, key: &str) {
        let motion = &self.state["status"]["motion"];
        let fixed = num(&self.state["settings"][key]);
        let now = if fixed > 0. {
            fixed
        } else {
            num(&motion["using"][id])
        };
        let shown = if fixed > 0. {
            format!("{fixed:.1} m/s")
        } else {
            format!("{now:.1} auto")
        };
        let [low, high] = crate::tracking::speed_range(id == "sprint");
        let step = |change: f64| (((now + change) * 10.).round() / 10.).clamp(low, high);
        self.stepper(
            label,
            key,
            (&shown, fixed > 0.),
            &[("−", "slower", step(-0.1))],
            &[("+", "faster", step(0.1))],
        );
    }

    fn turn_speeds(&mut self) {
        let s = &self.state["settings"];
        let [normal, prone, aim] = ["normalTurn", "proneTurn", "aimTurn"].map(|key| num(&s[key]));
        let upright = if normal > 0. { normal } else { 100. };
        let ratio = self.state["status"]["facing"]["aim"].as_f64();
        self.turn_speed("Normal turn speed", "normalTurn", normal, upright);
        self.turn_speed("Prone turn speed", "proneTurn", prone, upright);
        self.turn_speed(
            "Aiming multiplier",
            "aimTurn",
            aim,
            (100. * ratio.unwrap_or(1.)).round(),
        );
        if normal > 0. || prone > 0. || aim > 0. {
            self.single_button("Reset turn speeds", Op::command("autoTurn", json!([])));
        }
        if self.state["status"]["motion"]["aimToggles"] == true {
            self.note("Your game switches aiming on and off with each click, so the minimap has to count along. A narrow beam on the map shows that it takes you to be aiming. If that is the wrong way round, press the “Aiming” hotkey. Reloading, changing weapons and using items end the aim, and screenshots correct the rest. Set Aim to Continuous in the game’s controls to avoid this.", MUTED);
        }
        if s["liveMove"] != true {
            self.note("Prone and aiming need movement tracking. The minimap cannot tell either without it.", AMBER);
        }
    }

    fn turn_speed(&mut self, label: &str, key: &str, fixed: f64, auto: f64) {
        let now = if fixed > 0. { fixed } else { auto };
        let shown = if fixed > 0. {
            format!("{now:.0}%")
        } else {
            format!("{now:.0}% auto")
        };
        let [low, high] = crate::tracking::turn_range().map(|v| v as f64);
        let step = |change: f64| (now + change).clamp(low, high);
        self.stepper(
            label,
            key,
            (&shown, fixed > 0.),
            &[
                ("−10", "much slower", step(-10.)),
                ("−1", "slower", step(-1.)),
            ],
            &[
                ("+1", "faster", step(1.)),
                ("+10", "much faster", step(10.)),
            ],
        );
    }

    /// A value between buttons that set it to the given ones.
    fn stepper(
        &mut self,
        label: &str,
        key: &str,
        (shown, fixed): (&str, bool),
        down: &[(&str, &str, f64)],
        up: &[(&str, &str, f64)],
    ) {
        const GAP: f64 = 2.;
        let button = if down.len() > 1 { 31. } else { 26. };
        let side = |n: usize| n as f64 * (button + GAP) - GAP;
        let r = self.labeled_field(label, 74. + side(down.len()) + side(up.len()));
        self.center(
            r.expand(-4.),
            shown,
            NORMAL,
            if fixed { TEXT } else { MUTED },
        );
        for (from, steps) in [(r.x0, down), (r.x1 - side(up.len()), up)] {
            for (i, &(sign, name, value)) in steps.iter().enumerate() {
                self.step_button(
                    box_at(from + i as f64 * (button + GAP), r.y0, button, r.height()),
                    sign,
                    &format!("{label}: {name}"),
                    Op::set(key, value),
                );
            }
        }
    }

    fn step_button(&mut self, r: Rect, sign: &str, title: &str, op: Op) {
        let hovered = self.hovered(r);
        self.block(r, CORNER, if hovered { HOVER } else { RAISE });
        self.center(r, sign, BOLD, TEXT);
        self.hit(r, title, op);
    }

    fn raid_zoom(&mut self) {
        let s = &self.state["settings"];
        self.toggle("Auto zoom", "autoZoom");
        if s["autoZoom"] != false {
            self.setting_list(
                "Raid view",
                "raidView",
                &[
                    ("auto", "Auto by map"),
                    ("80", "80 m across"),
                    ("120", "120 m across"),
                    ("160", "160 m across"),
                    ("240", "240 m across"),
                    ("400", "400 m across"),
                    ("0", "Saved zoom"),
                ],
            );
            self.toggle("Zoom in at raid start", "zoomOnStart");
            self.toggle("Zoom in on entering a building", "indoorZoom");
            self.toggle("Zoom out on leaving a building", "outdoorZoom");
            self.toggle("Fit the whole map at raid end", "zoomOnEnd");
        }
        if self.view.overview() {
            self.single_button("Fit map now", Op::command("fit", json!([])));
        }
    }

    /// What the zoom options do together.
    fn zoom_state(&self) -> &'static str {
        let s = &self.state["settings"];
        let span = self.view.raid_span();
        let raid = &self.state["raid"];
        if s["autoZoom"] == false {
            "The map fits the window. Your marker moves and turns while the map stays still. You can zoom by hand."
        } else if s["zoomOnEnd"] == true
            && num(&raid["endT"]) > 0.
            && raid["key"] == self.state["map"]["key"]
        {
            "The raid has ended. The whole map fits the window."
        } else if s["zoomOnStart"] == false {
            if span > 0. && s["indoorZoom"] != false && s["outdoorZoom"] != false {
                "See the whole map outside, and the whole building when you enter one."
            } else {
                "Start with the whole map. You can zoom by hand."
            }
        } else if span == 0. {
            "Use the last manual zoom for each map. Building zoom is paused."
        } else if span <= 120. {
            "Already close indoors. Turn off zoom at raid start to see the whole map outside and fit each building."
        } else {
            "A building fits the window when you enter it. Turn off zoom at raid start to see the whole map outside."
        }
    }

    fn character(&mut self) {
        let status = &self.state["status"];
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
    }

    fn map_settings(&mut self) {
        if self.group("Markers", true, &[]) {
            self.toggle("Transits to other maps", "show.transits");
            self.toggle("PMC spawns", "show.spawns");
            self.setting_list(
                "Hide PMC spawns after",
                "spawnSeconds",
                &[
                    ("60", "1 minute"),
                    ("120", "2 minutes"),
                    ("180", "3 minutes"),
                    ("300", "5 minutes"),
                    ("600", "10 minutes"),
                    ("0", "never"),
                ],
            );
            self.toggle("Boss spawns", "show.bosses");
            self.toggle("Mark where I drop my backpack", "packMark");
            self.pack_status();
            self.toggle("My trail", "show.trail");
        }
        if self.group("Exits", false, &[
            "The minimap checks your character in the game logs. Correct it under Quests › Exits. As a PMC, take a screenshot in the first 20 seconds to identify your spawn. If the side is unclear, all sides stay visible. Click the side at the bottom of the map to change it.",
            "Scav exits are possibilities until you read this raid’s list. The game shows it when the raid starts and when you press its exit key (O twice by default). Automatic screenshots capture it; otherwise take one while the list is visible. A complete list overrides estimates and saved numbers. Hollow markers indicate extra requirements or uncertain availability.",
        ]) {
            self.toggle("PMC exits", "show.pmc");
            self.toggle("Scav exits", "show.scav");
            self.toggle("Shared and co-op exits", "show.shared");
            self.toggle("Only the exits I can use this raid", "myExits");
            self.toggle("Exits with extra requirements", "show.exitsExtra");
            self.toggle("Read the exit list from screenshots", "exitRead");
            self.toggle(
                "Include unlisted exits on maps with EX numbers",
                "show.exitsUnlisted",
            );
            self.toggle("List unnumbered exits at the bottom", "exitList");
        }
        if self.group("Quests & route", false, &[]) {
            self.toggle("Check off quest requirements automatically", "autoQuests");
            self.toggle("Show the route and numbered stops", "show.route");
            self.toggle("Edge arrows to quest places", "show.edges");
            self.toggle("Flash the border near a quest", "nearAlert");
            self.setting_list(
                "Alert distance",
                "nearMeters",
                &[
                    ("20", "20 m"),
                    ("30", "30 m"),
                    ("40", "40 m"),
                    ("60", "60 m"),
                    ("80", "80 m"),
                ],
            );
        }
    }

    fn appearance(&mut self) {
        if self.group("Window", true, &[]) {
            self.window_settings();
        }
        if self.group("Appearance", true, &[]) {
            self.setting_list(
                "Map style",
                "style",
                &[("svg", "Drawn"), ("tile", "Satellite")],
            );
            self.setting_list(
                "My marker",
                "marker",
                &[("dot", "Dot with view cone"), ("arrow", "Arrow")],
            );
            self.toggle("Raid clock", "show.clock");
        }
        if self.group("Labels", false, &["Exit numbers show once this raid's exit list was read or you set them under Quests › Exits. Until then exits show their name."]) {
            self.toggle("Exit labels", "show.extractLabels");
            self.setting_list(
                "Show exits by",
                "exitLabel",
                &[("number", "Number (EX2)"), ("name", "Name")],
            );
            self.toggle("Quest names", "show.questLabels");
            self.toggle("Place names", "show.labels");
            self.toggle("Place names only when zoomed in", "placeZoom");
        }
        if self.group("Hotkeys", false, &[]) {
            self.toggle("Show keys while locked", "show.keys");
            self.hotkeys();
        }
    }

    fn window_settings(&mut self) {
        let s = &self.state["settings"];
        let status = &self.state["status"];
        self.opacity();
        self.toggle("Always on top", "alwaysOnTop");
        self.toggle("Hide status when locked", "compact");
        if status["softwareRendering"] == true {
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
    }

    fn hotkeys(&mut self) {
        let s = &self.state["settings"];
        let status = &self.state["status"];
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
                CORNER,
                RAISE,
                if capture {
                    ON
                } else if failed {
                    BAD
                } else {
                    RAISE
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
    }

    fn advanced(&mut self) {
        let status = &self.state["status"];
        let paths = &status["paths"];
        if self.group("Game logs", false, &[]) {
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
        }
        if self.group("Screenshots", false, &[]) {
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
            self.screenshot_binding();
            self.toggle(
                "Move position screenshots to the Recycle Bin once read",
                "trashScreenshots",
            );
        }
        if self.group("Facing & movement", false, &[
            "Each screenshot fixes your facing. Between shots the arrow follows horizontal mouse movement. Screenshots calibrate how far each step turns you. The game turns half as far while sprinting and slightly less than half while aiming. A magnifying scope or an interrupted sprint can cause drift until the next shot.",
            "Movement uses time spent going forward, back, left, right, sprinting, crouching, prone, walking slowly, jumping and aiming. The dashed ring uses recent errors. The actual position was inside roughly three times out of four. Corrections over 25° or outside the ring appear below with their time and likely cause.",
            "The minimap listens for mouse movement. With the game in front, it also follows the nine movement keys, aim and the drop backpack key if enabled. If aiming switches with each click, it follows the keys for reloading, weapons, grenades and quick slots too, because they end it. No other keys are tracked for movement. In two recorded raids, waiting for drift matched the accuracy of a shot every 10 s with 11–39% fewer shots. A minute without a shot typically means a 20 m error. If you tap to sprint, a tap the game ignores can swap walking and sprinting until the next screenshot. Holding a key to sprint avoids this.",
        ]) {
            self.tracking();
        }
        if self.group("Turn speed", false, &[
            "100% is the speed measured from your screenshots. If the arrow turns further than you did, lower it. If it falls short, raise it. The arrow moves as you change it. Normal also covers crouching and sprinting. Prone follows Normal until you set it. While Normal is set by you, measuring is paused.",
            "While you aim, the speed of your stance is multiplied by the aiming one. With Prone at 50% and Aiming at 40% you turn at 20%. Automatic uses the sensitivities in the game’s settings. A magnifying scope may need less.",
        ]) {
            self.turn_speeds();
        }
        if self.group("Local walls", false, &["Walls and other large obstacles stop your marker. It slides along them and looks for a way round, such as a doorway. If there is none, it waits there until the next screenshot. Small objects and doors are ignored."]) {
            self.toggle("Use local walls to guide my marker", "liveGeometry");
            self.toggle(
                "Draw the walls that stop my marker, within 16 m of my last fix",
                "show.walls",
            );
            self.toggle(
                "Draw buildings and walls from the local files",
                "floorPlans",
            );
            let s = &self.state["settings"];
            if s["floorPlans"] != false && (s["liveMove"] != true || s["liveGeometry"] != true) {
                self.note("New maps are only drawn while movement tracking and the walls for your marker are on.", AMBER);
            }
            self.floor_plan_status();
            self.geometry_status();
            self.dir_pair("geometry", "Auto");
        }
        if self.group("Automatic screenshots", false, &["Extra pictures don't wait for the time you set. They also come when your marker is stuck at a wall or your direction is unclear, and indoors on stairs or after a jump. At most one every 4 s and 8 a minute, and none while you aim or shoot. More pictures mean more simulated key presses."]) {
            self.automatic_screenshots();
        }
        if self.group("Data", false, &["Maps, exits, quests, PMC starts and boss spawns come from tarkov.dev. Updates run every six hours between raids. Saved data works offline. Boss markers show possible spawns for the selected mode. Your position comes from screenshot filenames and game logs."]) {
            self.data_status();
            self.path_row(text(&status["storage"]), "Not set");
        }
    }

    fn tracking(&mut self) {
        let status = &self.state["status"];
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
    }

    fn automatic_screenshots(&mut self) {
        self.toggle("Take the screenshots for me while in a raid", "autoShot");
        self.screenshot_status();
        self.note("Automatic screenshots simulate the game’s screenshot key. Anti-cheat can detect simulated presses and the game’s rules forbid macros. Use at your own risk. This is the only feature that sends input to the game. It runs only in raid with the game in front, the pointer hidden and the fire button up. A picture takes 8–13 MB and may briefly interrupt play.", AMBER);
        if self.state["settings"]["autoShot"] == true {
            self.toggle(
                "Only when my position or facing has become uncertain",
                "autoShotSmart",
            );
            self.setting_list(
                "At most",
                "autoShotSeconds",
                &[
                    ("5", "every 5 s"),
                    ("10", "every 10 s"),
                    ("15", "every 15 s"),
                    ("30", "every 30 s"),
                    ("60", "every minute"),
                    ("120", "every 2 minutes"),
                ],
            );
            self.toggle(
                "Take an extra one when my marker may be far off",
                "forceShot",
            );
            if self.state["settings"]["forceShot"] == true {
                self.setting_list(
                    "Indoors",
                    "forceInside",
                    &[
                        ("3", "from 3 m off"),
                        ("4", "from 4 m off"),
                        ("5", "from 5 m off"),
                        ("6", "from 6 m off"),
                        ("8", "from 8 m off"),
                    ],
                );
                self.setting_list(
                    "Outdoors",
                    "forceOutside",
                    &[
                        ("8", "from 8 m off"),
                        ("10", "from 10 m off"),
                        ("12", "from 12 m off"),
                        ("15", "from 15 m off"),
                        ("20", "from 20 m off"),
                        ("0", "never"),
                    ],
                );
                self.forced_status();
                if self.state["settings"]["liveMove"] == false {
                    self.note("Turn on moving your marker with the movement keys. Without it the minimap can't tell how far off your marker is.", AMBER);
                }
            }
            self.toggle(
                "Move the pictures it takes to the Recycle Bin once read",
                "autoShotTrash",
            );
        }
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
        self.block(box_at(left, y - 2., fill, 4.), 2., ON);
        self.marker(Point::new(left + fill, y), 5.5, ON);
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
        let disabled = match key {
            "show.walls" if s["liveMove"] != true || s["liveGeometry"] != true => {
                Some("Enable movement tracking and local walls first.")
            }
            "follow" | "rotate" if s["autoZoom"] == false => {
                Some("Enable auto zoom to follow your position or heading.")
            }
            "indoorZoom" | "outdoorZoom" if s["raidView"] != "auto" => {
                let span = self.view.raid_span();
                if span == 0. {
                    Some("Choose a raid view to use building zoom.")
                } else if span <= 120. && s["zoomOnStart"] != false {
                    Some("Turn off zoom at raid start or choose a wider raid view.")
                } else {
                    None
                }
            }
            _ => None,
        };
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
        self.switch_row(label, on, disabled, dot, Op::set(key, !on));
    }

    fn switch_row(
        &mut self,
        label: &str,
        on: bool,
        disabled: Option<&str>,
        dot: Option<Color>,
        op: Op,
    ) {
        let active = disabled.is_none();
        let x = self.x + if dot.is_some() { 16. } else { 0. };
        let w = self.right - x - 44.;
        let lines = self.wrap(label, w, NORMAL);
        let h = lines.len() as f64 * LINE_H;
        let r = self.row((h + 12.).max(31.));
        if active && self.hovered(r) {
            self.block(r, CORNER, CARD);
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
        self.switch(Point::new(r.x1 - 18., r.center().y), on, active);
        if let Some(reason) = disabled {
            self.tip(r, reason);
        } else {
            self.hit(r, label, op);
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
        let r = self.row(h.max(25.) + 6.);
        self.lines(r.x0, r.center().y - h / 2., w, &lines, NORMAL, TEXT);
        box_at(r.x1 - width, r.center().y - 12.5, width, 25.)
    }

    pub fn action_row(&mut self, label: &str, button: &str, action: Option<Op>) {
        let width = self.measure(button, BOLD) + 20.;
        let r = self.labeled_field(label, width);
        if let Some(op) = action {
            self.button(r, button, op);
        } else {
            self.panel(r, CORNER, CARD, LINE);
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
        self.block(r, CORNER, RAISE);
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
