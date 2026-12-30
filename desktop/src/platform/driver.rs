//! Test-only inputs enter the same session, map camera, draw and present path
//! as normal updates. The production path has no test timer or script runtime.
use super::*;
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;

enum Stage {
    Off,
    Prepare,
    Static,
    Pan,
    Reset,
    Move,
    Tray,
    End,
    Script,
}

pub(super) struct Driver {
    pub due: i64,
    stage: Stage,
    pilot: bool,
    output: PathBuf,
    script: VecDeque<Value>,
    poses: Vec<[f64; 3]>,
    original: Value,
    baseline: (u64, u64),
    motion_at: i64,
    updates: usize,
    turns: usize,
    worst: i64,
    late: usize,
}

impl Driver {
    pub fn new(options: &Options) -> AppResult<Self> {
        let mut d = Self {
            due: i64::MAX,
            stage: Stage::Off,
            pilot: false,
            output: PathBuf::new(),
            script: VecDeque::new(),
            poses: Vec::new(),
            original: Value::Null,
            baseline: (0, 0),
            motion_at: 0,
            updates: 0,
            turns: 0,
            worst: 0,
            late: 0,
        };
        if let Some(dir) = &options.bench {
            d.output = dir.clone();
            d.event(
                "start",
                format!(
                    "Rust Direct2D {}",
                    if cfg!(target_arch = "x86_64") {
                        "x64"
                    } else {
                        std::env::consts::ARCH
                    }
                ),
            )?;
            d.pilot = options.get("bench-mode") == Some("pilot");
            for line in fs::read_to_string("poses.tsv")?.lines() {
                let p = line
                    .split('\t')
                    .map(str::parse::<f64>)
                    .collect::<Result<Vec<_>, _>>()?;
                if p.len() != 3 || !p.iter().all(|n| n.is_finite()) {
                    return Err("Expected three finite coordinates per pose".into());
                }
                d.poses.push([p[0], p[1], p[2]]);
            }
            if d.poses.len() != 201 {
                return Err("A benchmark requires 201 poses".into());
            }
            d.stage = Stage::Prepare;
            d.due = 900;
        } else if let Some(out) = &options.capture {
            d.output = out.clone();
            if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)?;
            }
            if let Some(path) = options.get("test-steps") {
                d.script = serde_json::from_slice(&fs::read(path)?)?;
            }
            d.stage = Stage::Script;
            d.due = options
                .get("test-wait")
                .and_then(|s| s.parse().ok())
                .unwrap_or(500);
        }
        Ok(d)
    }

    fn event(&self, name: &str, details: impl AsRef<str>) -> AppResult<()> {
        let mut f = OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.output.join("events.tsv"))?;
        writeln!(f, "{}\t{}\t{}", now(), name, details.as_ref())?;
        Ok(())
    }

    fn save(&self, file: &str, v: &Value) -> AppResult<()> {
        profile::write_json(&self.output.join(file), v)?;
        Ok(())
    }

    fn begin_motion(&mut self, app: &App, mono: i64, name: &str) -> AppResult<()> {
        self.event(&format!("{name}-begin"), "")?;
        self.baseline = (app.frames, app.zooms);
        self.updates = 0;
        self.turns = 0;
        self.worst = 0;
        self.late = 0;
        self.motion_at = mono;
        self.due = mono + 50;
        Ok(())
    }

    fn motion(&mut self, app: &mut App, mono: i64) -> AppResult<bool> {
        let steps = if self.pilot { 200 } else { 400 };
        if self.updates < steps {
            let late = mono - self.due;
            self.worst = self.worst.max(late);
            self.late += usize::from(late > 50);
            let [x, z, a] = self.poses[1 + self.updates % 200];
            app.session
                .facing(&mut app.view, [0., (a / 2.).sin(), 0., (a / 2.).cos()]);
            self.turns += 1;
            app.session.position(&mut app.view, x, z, 6.);
            self.updates += 1;
            app.redraw = true;
            self.due = if self.updates == steps {
                mono + 130
            } else {
                self.motion_at + 50 * (self.updates as i64 + 1)
            };
            return Ok(false);
        }
        let name = if matches!(self.stage, Stage::Pan) {
            "pan"
        } else {
            "move"
        };
        let display = app.display.as_ref().ok_or("Overlay disappeared")?;
        let debug = display.debug(&app.session, &app.window);
        let x = debug["player"]["x"].as_f64().ok_or("Lost player X")?;
        let z = debug["player"]["z"].as_f64().ok_or("Lost player Z")?;
        let frames = app.frames - self.baseline.0;
        let zoom = app.zooms - self.baseline.1;
        self.event(
            &format!("{name}-end"),
            format!(
                "updates={} frames={frames} zoom={zoom} worstMs={} late={} x={x:.4} z={z:.4}",
                self.updates, self.worst, self.late
            ),
        )?;
        let counts = json!({"updates":self.updates,"turns":self.turns,"frames":frames,"zoom":zoom});
        self.save(
            &format!("{name}-state.json"),
            &json!({"counts":counts,"debug":debug}),
        )?;
        app.draw(Some(&self.output.join(format!("{name}.png"))))?;
        Ok(true)
    }

    pub fn tick(&mut self, app: &mut App, mono: i64) -> AppResult<()> {
        if mono < self.due {
            return Ok(());
        }
        let start = Instant::now();
        let elapsed = || mono + start.elapsed().as_millis() as i64;
        match self.stage {
            Stage::Off => {}
            Stage::Prepare | Stage::Script => {
                if app.session.ui["ready"] != true
                    || !app.display.as_ref().is_some_and(Display::ready)
                    || app.session.panel_busy
                {
                    if mono > 45000 {
                        return Err("Timed out waiting for the map or background workers".into());
                    }
                    self.due = mono + 25;
                    return Ok(());
                }
                if matches!(self.stage, Stage::Script) {
                    return self.step(app, mono);
                }
                self.original = app.session.ui["player"].clone();
                let display = app.display.as_ref().unwrap();
                let engine = display.engine();
                let debug = display.debug(&app.session, &app.window);
                self.save("engine.json", &engine)?;
                self.event(
                    "adapter",
                    format!(
                        "{} width={} height={} markers={} exits={}",
                        text(&engine["adapter"]),
                        app.window.width,
                        app.window.height,
                        debug["items"],
                        debug["exits"].as_array().map_or(0, Vec::len)
                    ),
                )?;
                self.save("initial-state.json", &debug)?;
                if self.original.is_null()
                    || !app.window.visible()
                    || !app.session.in_raid()
                    || display.device.software != app.options.has("bench-warp")
                    || display.device.software
                        != (app.session.profile.settings["renderOnCpu"] == true)
                {
                    return Err("Missing visible raid state or unexpected rendering adapter".into());
                }
                app.draw(Some(&self.output.join("static.png")))?;
                self.due = elapsed() + if self.pilot { 2000 } else { 4500 };
                self.stage = Stage::Static;
            }
            Stage::Static => {
                self.event("static-begin", format!("visible={}", app.window.visible()))?;
                self.due = mono + if self.pilot { 6000 } else { 14000 };
                self.stage = Stage::Pan;
                self.motion_at = 0;
            }
            Stage::Pan if self.motion_at == 0 => {
                self.event("static-end", format!("visible={}", app.window.visible()))?;
                self.begin_motion(app, mono, "pan")?;
            }
            Stage::Pan => {
                if self.motion(app, mono)? {
                    self.stage = Stage::Reset;
                    self.due = elapsed() + 500;
                }
            }
            Stage::Reset => {
                app.session.ui["player"] = self.original.clone();
                app.session.ui["live"] = json!([]);
                app.session.trail.clear();
                app.session.profile.settings["indoorZoom"] = true.into();
                app.session.profile.settings["outdoorZoom"] = true.into();
                app.sync();
                app.session.ui["live"] = Value::Null;
                self.stage = Stage::Move;
                self.motion_at = 0;
                self.due = elapsed() + 1200;
            }
            Stage::Move if self.motion_at == 0 => self.begin_motion(app, mono, "move")?,
            Stage::Move => {
                if self.motion(app, mono)? {
                    app.hide();
                    self.stage = Stage::Tray;
                    self.due = elapsed() + if self.pilot { 2500 } else { 6000 };
                }
            }
            Stage::Tray => {
                let renderer = if app.display.is_some() {
                    "retained"
                } else {
                    "released"
                };
                self.event(
                    "tray-begin",
                    format!("visible={} renderer={renderer}", app.window.visible()),
                )?;
                self.due = mono + if self.pilot { 6000 } else { 16000 };
                self.stage = Stage::End;
            }
            Stage::End => {
                self.event("tray-end", format!("visible={}", app.window.visible()))?;
                self.save("end.json",&json!({"blocked":app.cache.downloads.blocked(),"visible":app.window.visible()}))?;
                self.event("done", "ok")?;
                app.quit = true;
            }
        }
        Ok(())
    }

    fn capture(&self, app: &mut App, path: &Path) -> AppResult<()> {
        app.draw(Some(path))?;
        let display = app.display.as_ref().unwrap();
        let mut debug = display.debug(&app.session, &app.window);
        debug["engine"] = display.engine();
        debug["markers"] = json!(display.frame.markers);
        debug["hits"] = json!(display.frame.hits);
        debug["panelHits"] = json!(display.panels.hits);
        debug["panel"] = json!(app.panels.open());
        debug["camera"] = json!(display.frame.camera);
        debug["following"] = app.view.following().into();
        debug["blocked"] = app.cache.downloads.blocked().into();
        profile::write_json(&path.with_extension("json"), &debug)?;
        Ok(())
    }

    /// JSON actions only, with all side effects confined to the test profile.
    fn step(&mut self, app: &mut App, mono: i64) -> AppResult<()> {
        let Some(op) = self.script.pop_front() else {
            self.capture(app, &self.output)?;
            app.quit = true;
            return Ok(());
        };
        let name = text(&op["name"]);
        let p = Point::new(
            op["x"].as_f64().unwrap_or_default(),
            op["y"].as_f64().unwrap_or_default(),
        );
        let delta = op["delta"].as_f64().unwrap_or_default();
        let t = ticks();
        match text(&op["type"]) {
            "capture"
                if !name.is_empty()
                    && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') =>
            {
                self.capture(app, &self.output.with_file_name(format!("{name}.png")))?;
            }
            "command" => app.command(name, &op["args"]),
            "set" => app.set(name, op["value"].clone()),
            "down" => app.event(Event::Down(p), t),
            "cancel" => app.event(Event::Cancel, t),
            "reducedMotion" => {
                app.view.set_reduced_motion(op["value"] == true);
                app.redraw = true;
            }
            "click" => {
                app.event(Event::Down(p), t);
                app.event(Event::Up(p), t);
            }
            "right" => app.event(Event::Right(p), t),
            "hover" => app.event(Event::Hover(Some(p)), t),
            "wheel" => app.event(Event::Wheel(p, delta), t),
            "key" => app.event(
                Event::Key(
                    op["vk"].as_u64().unwrap_or_default() as u16,
                    op["ctrl"] == true,
                    op["alt"] == true,
                    op["shift"] == true,
                ),
                t,
            ),
            "text" => {
                for c in text(&op["value"]).encode_utf16() {
                    app.event(Event::Char(c), t);
                }
            }
            "samples" => {
                for event in op["value"].as_array().ok_or("Expected input samples")? {
                    let mut sample = input::Sample::default();
                    sample.active = event["active"] != false;
                    sample.mask = event["mask"].as_u64().unwrap_or_default() as u32;
                    sample.dx = event["dx"].as_i64().unwrap_or_default();
                    let ago = event["ago"].as_i64().unwrap_or_default().clamp(0, 30000);
                    app.apply_input(t - ago, sample);
                }
            }
            "photo" => {
                let photo = crate::ingest::Photo::parse(text(&op["file"]), t)
                    .ok_or("Invalid screenshot name")?;
                app.session.photo(photo, false, t);
                app.sync();
            }
            "input" => {
                app.session
                    .keys(op["mask"].as_u64().unwrap_or_default() as u32, t);
                app.session.turn(&mut app.view, delta, t);
                app.sync();
            }
            "event" => {
                let mut event = op["value"].clone();
                if event["t"].is_null() {
                    event["t"] = t.into();
                }
                app.session.event(event, t);
                app.sync();
            }
            "friends" => {
                let mut peers = op["value"].clone();
                for f in peers.as_array_mut().ok_or("Expected an array of peers")? {
                    f["seen"] = (t - f["ago"].as_i64().unwrap_or_default()).into();
                }
                app.session.ui["status"]["party"]["on"] = true.into();
                app.session.ui["friends"] = peers;
                app.sync();
            }
            "wait" => {}
            _ => return Err(format!("Unknown test step {op}").into()),
        }
        self.due = mono + op["wait"].as_i64().unwrap_or(45).clamp(1, 30000);
        Ok(())
    }
}
