//! Windows desktop shell. One UI thread owns mutable state, Direct2D, input
//! dispatch and all window changes. Workers wake it only when results arrive.
mod background;
mod chrome;
mod commands;
mod display;
mod driver;
mod graphics;
mod input;
mod keys;
mod options;
mod service;
mod system;
mod update;
mod window;

use crate::{
    crash,
    imagery::{scene::TrayBuildings, tiles::Cache, Downloads},
    layout::{MapView, Point, Rect},
    panels::{Panel, Panels},
    party::Party,
    profile,
    session::{Effect, Session},
    timings::{self, Step},
};
use background::{Background, Mail, Target, Watcher};
use display::{Display, Pointer};
use options::Options;
use serde_json::{json, Value};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use window::{Event, Window};
use windows::Win32::{
    System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
    UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
};

type AppResult<T> = Result<T, Box<dyn std::error::Error>>;
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// Keep deadlines and input samples on one steady timeline. Real file and
// log timestamps still use UTC, which can move during clock synchronization.
fn ticks() -> i64 {
    static START: std::sync::LazyLock<(Instant, i64)> =
        std::sync::LazyLock::new(|| (Instant::now(), now()));
    START.1 + START.0.elapsed().as_millis() as i64
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

struct App<'a> {
    options: &'a Options,
    display: Option<Display>,
    tray_buildings: Option<TrayBuildings>,
    window: Window,
    session: Session,
    view: MapView,
    panels: Panels,
    pointer: Pointer,
    cache: Cache,
    jobs: Mail<Background>,
    drawings: std::collections::HashSet<String>,
    /// Maps whose floor plan is up to date or could not be drawn.
    plans: std::collections::HashSet<String>,
    planning: Option<String>,
    logs: Watcher,
    screens: Option<Watcher>,
    walls: Option<Watcher>,
    wall_target: Target,
    /// What was started again after it died. It gets no third try.
    revived: std::collections::HashSet<&'static str>,
    party: Party,
    recycle: Vec<background::Recycle>,
    input: Option<input::Listener>,
    input_mask: u32,
    pressed: Option<std::thread::JoinHandle<()>>,
    program: Option<PathBuf>,
    update: Option<update::Update>,
    restart: Option<Restart>,
    notice: Option<(String, i64)>,
    caret_high: Option<u16>,
    timers: Timers,
    redraw: bool,
    quit: bool,
    failures: usize,
    /// When drawing failed the last two times.
    failed: [i64; 2],
    raid_shown: bool,
    was_moving: bool,
    rescan: bool,
    startup_pending: bool,
    refreshing: bool,
    prefetching: bool,
    pending_refresh: bool,
    report_refresh: bool,
    hover_shown: bool,
    frames: u64,
    zooms: u64,
}

/// A new version to start once the window has closed.
struct Restart {
    update: update::Update,
    visible: bool,
}

struct Timers {
    movement: i64,
    party: i64,
    indoor: i64,
    clock: i64,
    shot: i64,
    bind: i64,
    refresh: i64,
    update: i64,
    /// When a version that just replaced another one has proved that it works.
    trial: Option<i64>,
    flush: i64,
    animate: i64,
    placement: i64,
    zoom: Option<i64>,
}

impl Timers {
    fn new(t: i64) -> Self {
        Self {
            movement: t,
            party: t,
            indoor: t + 500,
            clock: t + 1000,
            shot: t + 1000,
            bind: t + 5000,
            refresh: t + 600_000,
            update: t,
            trial: None,
            flush: t + 2000,
            animate: i64::MAX,
            placement: i64::MAX,
            zoom: None,
        }
    }
}

/// This program, if it may replace itself with another version.
fn program(options: &Options) -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .filter(|exe| !options.offline && update::supported(exe))
}

impl<'a> App<'a> {
    fn open(options: &'a Options) -> AppResult<Self> {
        let mut profile = options.profile()?;
        if options.has("timings") {
            timings::begin(&profile.root);
        }
        let exe = std::env::current_exe()?;
        let game = if options.isolated {
            "en".to_owned()
        } else {
            // A saved custom Control.ini location need not include Game.ini.
            // Only a command-line fixture overrides the game's settings folder.
            system::language(options.get("controls-dir").map(Path::new))
        };
        let window = Window::new(&profile.settings["window"], options.size())?;
        let subscribed = !options.isolated && profile.settings["startWithWindows"] == true;
        if subscribed {
            let _ = system::login_item(&exe, true);
        }
        let mut party = Party::default();
        if !options.offline && !party.start(&mut profile.settings["party"]) {
            profile.save_settings()?;
        }
        let mut session = Session::new(profile, &game, &exe, options.isolated);
        session.trace_markers = !options.isolated && options.has("marker-trace");
        session.ui["status"]["data"]["offline"] = options.offline.into();
        session.ui["status"]["party"] = party.status();
        let wake = window.wake();
        let jobs = Mail::new(wake.clone());
        let cache = Cache {
            dir: session.data.cache_dir.clone(),
            downloads: if options.offline {
                Downloads::default()
            } else {
                Downloads::online()
            },
        };
        let path = session.profile.settings["logsDir"]
            .as_str()
            .map(PathBuf::from);
        let logs = Watcher::logs(
            wake,
            path,
            session.profile.root.clone(),
            false,
            options.isolated,
        );
        let mut app = Self {
            options,
            display: None,
            tray_buildings: None,
            window,
            session,
            view: MapView::default(),
            panels: Panels::default(),
            pointer: Pointer::new(),
            cache,
            jobs,
            drawings: Default::default(),
            plans: Default::default(),
            planning: None,
            logs,
            screens: None,
            walls: None,
            wall_target: Default::default(),
            revived: Default::default(),
            party,
            recycle: vec![],
            input: None,
            input_mask: 0,
            pressed: None,
            program: program(options),
            update: None,
            restart: None,
            notice: None,
            caret_high: None,
            timers: Timers::new(ticks()),
            redraw: true,
            quit: false,
            failures: 0,
            failed: [0; 2],
            raid_shown: false,
            was_moving: false,
            rescan: false,
            startup_pending: !options.isolated,
            refreshing: false,
            prefetching: false,
            pending_refresh: false,
            report_refresh: false,
            hover_shown: false,
            frames: 0,
            zooms: 0,
        };
        app.view.set_reduced_motion(window::reduced_motion());
        app.window.style(&app.session.profile.settings);
        if !options.isolated {
            let tray = app.window.add_tray();
            app.hotkeys();
            if !options.has("hidden") || !tray {
                app.show(!options.has("no-focus"));
            }
        } else if options.bench.is_some() {
            app.window.show(false);
        }
        app.controls();
        app.watch_walls();
        app.updated();
        app.sync();
        if !options.offline {
            let update = !app.session.data.has_data()
                || (!options.has("no-refresh") && app.session.needs_refresh(now()));
            app.refresh(update);
        }
        Ok(app)
    }

    fn stage(&self) -> Rect {
        chrome::stage(self.window.dimensions(), &self.session.profile.settings)
    }

    fn sync(&mut self) {
        let timer = timings::start(Step::Sync);
        let size = self.stage();
        self.view.resize(size.width(), size.height());
        let reload = self.session.sync(self.panels.open() == Some(Panel::Quests));
        self.session.sync_view(&mut self.view, ticks());
        if reload || !self.view.watching_buildings() {
            self.tray_buildings = None;
        }
        if reload {
            if let Some(renderer) = self.display.as_mut() {
                renderer.reset_map(&self.window, &self.session.ui);
            }
        }
        self.redraw = true;
        timer.stop();
    }

    fn notify(&mut self, s: impl Into<String>, ms: u32) {
        self.notice = Some((s.into(), ticks() + ms as i64));
        self.redraw = true;
    }

    fn show(&mut self, focus: bool) {
        self.window.style(&self.session.profile.settings);
        self.window
            .show(focus && self.session.profile.settings["locked"] != true);
        self.redraw = true;
    }
    fn hide(&mut self) {
        self.cancel_drag();
        self.window.release_pointer();
        self.window.hide();
        if let Some(display) = self.display.take() {
            if self.view.watching_buildings() {
                self.tray_buildings = display.scene.take_buildings();
            }
        }
        self.timers.animate = i64::MAX;
        self.pointer = Pointer::new();
    }

    fn draw(&mut self, snapshot: Option<&Path>) -> AppResult<()> {
        self.redraw = false;
        if !self.window.visible() && self.options.capture.is_none() && snapshot.is_none() {
            return Ok(());
        }
        if let Some(k) = self.panels.route_key().filter(|k| {
            *k != self.session.map_key() && text(&self.session.ui["planRoute"]["key"]) != *k
        }) {
            self.session.preview_route(k);
        }
        if self.display.is_none() {
            self.tray_buildings = None;
            // A lost card draws again on the next try. One that fails twice in half a
            // minute leaves the map to the processor. Good frames in between say
            // nothing, because a new device starts without the map.
            let on_cpu = self.options.has("bench-warp") || ticks() - self.failed[0] < 30_000;
            let display = Display::new(&self.window, self.cache.clone(), &self.session.ui, on_cpu)?;
            self.session.ui["status"]["softwareRendering"] = display.device.software.into();
            timings::device(&display.device.adapter, display.device.software);
            self.display = Some(display);
        }
        let display = self.display.as_mut().unwrap();
        let t = ticks();
        let presented = display.draw(
            &self.window,
            &self.session,
            &mut self.view,
            &mut self.panels,
            display::Presentation {
                pointer: &self.pointer,
                notice: self.notice.as_ref().map(|n| n.0.as_str()),
                time: t,
                snapshot,
            },
        )?;
        self.timers.animate = if display.frame.animating {
            t + 16
        } else {
            i64::MAX
        };
        self.frames += u64::from(presented);
        for key in display.missing_drawings.drain(..) {
            if self.options.offline
                || self.session.ui["status"]["data"]["loading"] == true
                || !self
                    .session
                    .data
                    .def(&key)
                    .is_some_and(|d| d["svgPath"].is_string())
                || !self.drawings.insert(key.clone())
            {
                continue;
            }
            background::drawing(
                self.session.data.clone(),
                self.cache.clone(),
                key,
                self.jobs.post.clone(),
            );
        }
        Ok(())
    }

    fn run(&mut self) -> AppResult<()> {
        let mut driver = driver::Driver::new(self.options)?;
        let epoch = ticks();
        let mut wait = 0;
        while !self.quit {
            let events = window::messages(wait);
            let timer = timings::start(Step::Pass);
            let tick = ticks();
            let mono = tick - epoch;
            for event in events {
                self.event(event, tick);
            }
            self.service(tick);
            self.effects();
            timer.stop();
            driver.tick(self, mono)?;
            if self.redraw && !self.quit {
                if let Err(e) = self.draw(None) {
                    // Direct2D invalidates all target resources after device loss.
                    self.display = None;
                    self.session.ui["errors"]
                        .as_array_mut()
                        .unwrap()
                        .push(e.to_string().into());
                    self.failed = [self.failed[1], tick];
                    self.failures += 1;
                    if self.options.isolated || self.failures > 2 {
                        return Err(e);
                    }
                    self.timers.animate = tick + 250;
                } else {
                    self.failures = 0;
                }
            }
            timings::between_passes(self.session.in_raid());
            let after_draw = ticks();
            wait = self
                .next_wake(after_draw)
                .min(driver.due - (after_draw - epoch))
                .clamp(0, 1000) as u32;
        }
        self.proven();
        Ok(())
    }

    fn shutdown(&mut self) {
        if let Some(release) = self.pressed.take() {
            let _ = release.join();
        }
        let pending = self.panels.close();
        self.actions(pending);
        self.input = None;
        self.party.leave();
        if !self.options.isolated {
            if self.timers.placement != i64::MAX {
                self.save_placement();
            }
            if self.timers.zoom.is_some() {
                self.session.save_settings();
            }
            self.session.flush();
        }
        timings::write();
    }
}

fn launch(options: &Options) -> AppResult<Option<Restart>> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    let result = (|| {
        if options.has("probe") {
            let seconds = options
                .get("probe")
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|s| (1..=3600).contains(s))
                .ok_or("Use --probe=SECONDS (1 to 3600)")?;
            input::probe(seconds)?;
            return Ok(None);
        }
        let instance = if options.isolated {
            None
        } else {
            let Some(instance) = window::Instance::first()? else {
                return Ok(None);
            };
            Some(instance)
        };
        // Before anything that could fail in a broken version.
        if let Some(exe) = program(options) {
            let version = env!("CARGO_PKG_VERSION");
            if options.has("updated") {
                update::set_tried(&exe, version);
            } else if !options.has("update-failed") {
                if let Some(failed) = update::go_back(&exe, version) {
                    // A power cut can end the first run too. The previous version
                    // may be one that can't start with a damaged file, so repair it.
                    let _ = options.profile();
                    drop(instance);
                    let visible = !options.has("hidden");
                    let args = update::arguments(std::env::args_os().skip(1), visible);
                    failed.start_previous(args)?;
                    return Ok(None);
                }
            }
        }
        let mut app = App::open(options)?;
        let result = app.run();
        app.shutdown();
        result.map(|()| app.restart.take())
    })();
    unsafe {
        CoUninitialize();
    }
    result
}

/// What the player reads after a panic on the window thread.
fn closed(log: Option<PathBuf>) -> String {
    let mut text =
        "The minimap had to close because of an error. You can open it again.".to_owned();
    if let Some(log) = log.filter(|log| log.exists()) {
        text += "\n\nIf it happens again, open an issue on GitHub and attach this file:\n";
        text += &log.to_string_lossy();
    }
    text
}

pub fn run() -> i32 {
    let opts = Options::parse();
    // The probe writes no files.
    let root = opts.root().ok().filter(|_| !opts.has("probe"));
    let log = root.map(|root| crash::install(&root));
    let begun = Instant::now();
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        // The window and the instance lock are gone by now, so the new version can start.
        launch(&opts).and_then(|restart| {
            if let Some(Restart { update, visible }) = restart {
                update.restart(update::arguments(std::env::args_os().skip(1), visible))?;
            }
            Ok(())
        })
    }));
    match result.unwrap_or_else(|_| Err(closed(log).into())) {
        Ok(()) => 0,
        Err(e) => {
            // The version before an update still watches this one start. It comes
            // back if this one ends, but not while a message waits for a click.
            let watched = opts.has("updated") && begun.elapsed() < Duration::from_secs(2);
            if !watched {
                opts.failure(&e.to_string());
            }
            1
        }
    }
}
