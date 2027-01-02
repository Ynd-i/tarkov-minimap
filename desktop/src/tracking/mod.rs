//! Device-independent tracking from timestamped mouse counts, keys and true positions.
mod aiming;
mod controls;
mod diagnostics;
mod facing;
mod floorplan;
#[cfg_attr(not(test), allow(dead_code))]
mod geometry;
mod learning;
mod library;
#[cfg_attr(not(test), allow(dead_code))]
mod low_prop;
mod motion;
#[cfg_attr(not(test), allow(dead_code))]
mod overhead;
mod solid;
mod tgeo;
mod track;
mod walls;

pub use controls::{
    read_controls, sync_binding, Binding, Controls, DoubleTap, Groups, EXITS_BIT, PACK_BIT,
};
pub use facing::{quat_of_yaw, turn_range, yaw_of, Turn, SHOT_LAG_MS};
pub use floorplan::{
    floorplan, source as floorplan_source, Floor, Plan, Search, Spot, Toll, Ways,
    VERSION as FLOORPLAN_VERSION,
};
pub use learning::speed_range;
pub use library::Library;
pub use motion::{Check, Estimate, Parts};
pub use track::{extend_trail, Leg, Point};
pub use walls::{
    bundle_for, catalog, event_base, preset_for, preset_of, Catalog, MapRow, WallLayer,
};

use diagnostics::Diagnostics;
use motion::Motion;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use track::{Look, Track};
use walls::Walls;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Fix {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub t: i64,
}

impl Fix {
    fn position(self) -> Xz {
        Xz::new(self.x, self.z)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
struct Xz {
    x: f64,
    z: f64,
}

impl Xz {
    const fn new(x: f64, z: f64) -> Self {
        Self { x, z }
    }
    fn length(self) -> f64 {
        self.x.hypot(self.z)
    }
    fn dot(self, v: Self) -> f64 {
        self.x * v.x + self.z * v.z
    }
    fn cross(self, v: Self) -> f64 {
        self.x * v.z - self.z * v.x
    }
    fn normal(self) -> Self {
        Self::new(-self.z, self.x)
    }
    fn point(self) -> [f64; 2] {
        [self.x, self.z]
    }
}
impl std::ops::Add for Xz {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self::new(self.x + b.x, self.z + b.z)
    }
}
impl std::ops::Sub for Xz {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self::new(self.x - b.x, self.z - b.z)
    }
}
impl std::ops::Mul<f64> for Xz {
    type Output = Self;
    fn mul(self, m: f64) -> Self {
        Self::new(self.x * m, self.z * m)
    }
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

// JS Math.round ties go toward +infinity, including west/south coordinates.
fn round(n: f64) -> f64 {
    let floor = n.floor();
    if n - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

#[cfg(test)]
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-7, "{a} expected {b}");
}

#[derive(Clone, Debug)]
pub struct Correction {
    pub leg: Leg,
    pub estimate: Option<Estimate>,
    pub check: Option<Check>,
    pub turn: Option<Turn>,
    /// The caller appends a present record as one line in accuracy.jsonl.
    pub record: Option<Value>,
}

pub struct Tracker {
    motion: Motion,
    track: Track,
    diagnostics: Diagnostics,
    live_move: bool,
    live_facing: bool,
    sensitivity: Option<f64>,
    unsure: Option<(&'static str, i64)>,
}

impl Tracker {
    pub fn new(settings: &Value, user_data: &Path, exe: &Path) -> Self {
        let walls = Walls::new(user_data, exe, settings);
        Self {
            motion: Motion::new(settings, walls),
            track: Track::default(),
            diagnostics: Diagnostics::default(),
            live_move: settings["liveMove"] != false,
            live_facing: settings["liveFacing"] != false,
            sensitivity: settings["facing"]["sens"].as_f64().filter(|v| *v > 0.0),
            unsure: None,
        }
    }

    pub fn configure(&mut self, settings: &Value) {
        self.live_move = settings["liveMove"] != false;
        self.live_facing = settings["liveFacing"] != false;
        self.motion.configure(settings);
    }

    /// Explicit folder selection also retries a repaired export at the same path.
    pub fn reload_geometry(&mut self, settings: &Value) {
        self.motion.configure_geometry(settings, true);
    }

    /// The folders that can hold an export, or none while walls are off.
    pub fn wall_folders(&self) -> Option<Vec<PathBuf>> {
        let walls = &self.motion.walls;
        walls.enabled().then(|| walls.sources().to_vec())
    }

    pub fn set_controls(&mut self, controls: &Controls) {
        self.motion.set_controls(controls.behavior);
        let ratio = controls
            .sensitivity
            .filter(|s| *s > 0.0)
            .zip(controls.aiming_sensitivity)
            .map(|(s, a)| a / s);
        self.motion.facing.set_aim(ratio);
    }

    pub fn set_map(&mut self, key: &str, preset: Option<&str>) {
        self.motion.walls.set_map(key, preset);
    }

    /// Keep learned speeds and sensitivity, discard the previous raid's path.
    pub fn reset(&mut self) {
        self.motion.reset();
        self.track = Track::default();
        self.unsure = None;
    }

    pub fn set_sensitivity(&mut self, sensitivity: f64) {
        if !(sensitivity > 0.0 && sensitivity.is_finite()) {
            return;
        }
        let previous = self.sensitivity.replace(sensitivity);
        if self.motion.facing.k.is_some() && previous != Some(sensitivity) {
            if let Some(old) = previous {
                self.motion.facing.rescale(sensitivity / old);
            }
            self.motion.facing.dirty = true;
        }
    }

    pub fn clear_calibration(&mut self) {
        self.motion.facing.clear_calibration();
    }

    /// Apply only changes made since the last save. Preserves unrelated settings.
    pub fn save_into(&mut self, settings: &mut Value) -> bool {
        let changed = self.motion.learning.save_into(settings);
        if !self.motion.facing.dirty {
            return changed;
        }
        let k = self.motion.facing.k;
        settings["facing"] = json!({"k":k,"sens":k.and(self.sensitivity)});
        self.motion.facing.dirty = false;
        true
    }

    pub fn turn(&mut self, counts: f64, t: i64) -> Option<f64> {
        if !self.live_facing || !counts.is_finite() {
            return None;
        }
        self.motion.turn(counts, t, self.live_move);
        self.yaw()
    }

    /// Quiet changes occur while the game loses focus or displays its pointer.
    /// They update held keys without firing tap actions.
    pub fn keys(&mut self, mask: u32, t: i64, quiet: bool) -> bool {
        if !self.live_move {
            return false;
        }
        if let Some(why) = self.motion.keys(mask, t, quiet) {
            self.unsure = Some((why, t));
            return true;
        }
        false
    }

    pub fn take_unsure(&mut self) -> Option<(&'static str, i64)> {
        self.unsure.take()
    }
    pub fn lower(&mut self, t: i64) {
        self.motion.lower(t);
    }
    pub fn moving(&self) -> bool {
        self.live_move && self.motion.moving()
    }
    pub fn aiming(&self) -> bool {
        self.live_move && self.motion.aiming()
    }
    /// The player says that the aim is the other way round. Returns what it is
    /// now, or nothing if the button itself shows it.
    pub fn flip_aim(&mut self, t: i64) -> Option<bool> {
        (self.live_move && self.motion.flip_aim(t)).then(|| self.motion.aiming())
    }
    pub fn estimate(&self) -> Option<Estimate> {
        self.motion.estimate()
    }
    pub fn yaw(&self) -> Option<f64> {
        self.motion.facing.yaw()
    }
    pub fn heading(&self) -> Option<f64> {
        self.motion.facing.heading(self.motion.facing.counts)
    }
    pub fn doubt(&self) -> f64 {
        self.motion.facing.doubt(self.motion.facing.counts)
    }
    pub fn velocity(&mut self) -> [f64; 2] {
        self.motion.velocity()
    }
    pub fn wall_layer(&mut self) -> Option<&WallLayer> {
        self.motion.walls.layer()
    }
    pub fn start_leg(&mut self, fix: Fix) {
        self.track.start(fix);
    }

    fn sample(&mut self, t: i64) -> Option<Estimate> {
        let est = self.estimate()?;
        self.track
            .add(Xz::new(est.x, est.z), t, self.motion.facing.counts.travel());
        Some(est)
    }

    /// Call on the movement timer, including its final tick after a stop.
    pub fn tick(&mut self, t: i64) -> Option<Estimate> {
        if !self.live_move {
            return None;
        }
        self.motion.advance(t);
        self.sample(t)
    }

    /// A fresh photo. Its file timestamp is later than capture by lag ms.
    pub fn screenshot(
        &mut self,
        fix: Fix,
        q: [f64; 4],
        lag: i64,
        own: bool,
        watched: bool,
        now: i64,
    ) -> Correction {
        let lag = if lag < 0 { SHOT_LAG_MS } else { lag };
        let at = Fix {
            t: fix.t.saturating_sub(lag),
            ..fix
        };
        self.motion.advance(at.t);
        let before = self.motion.facing.base_travel();
        let yaw = yaw_of(q);
        let turn = yaw.and_then(|y| self.motion.facing.shot(y, fix.t, lag));
        let check = self.motion.fix(at, yaw.is_some(), true);
        let source = if own { "own screenshot" } else { "screenshot" };
        let record = self
            .diagnostics
            .record(now, source, check, turn, own.then_some(lag));
        let look =
            turn.zip(before)
                .zip(self.motion.facing.base_travel())
                .map(|((turn, a0), a1)| Look {
                    off: turn.off,
                    a0,
                    a1,
                });
        let leg = self.track.close(at, watched, look);
        let estimate = if check.is_some() && watched {
            self.sample(now)
        } else {
            None
        };
        Correction {
            leg,
            estimate,
            check,
            turn,
            record,
        }
    }

    /// The caller filters positions from other raids and older observations.
    /// Older log events can still be used when the movement history covers them.
    pub fn game_position(
        &mut self,
        fix: Fix,
        state: &str,
        limit: Option<f64>,
        watched: bool,
        now: i64,
    ) -> Option<Correction> {
        let check = if self.live_move {
            self.motion.sync(state, limit, fix.t);
            self.motion.fix(fix, false, false)
        } else {
            None
        };
        if check.is_none() && now.saturating_sub(fix.t) > 5000 {
            return None;
        }
        let leg = self.track.close(fix, watched, None);
        let estimate = check.and_then(|_| self.estimate());
        let record = self.diagnostics.record(now, "game log", check, None, None);
        Some(Correction {
            leg,
            estimate,
            check,
            turn: None,
            record,
        })
    }

    pub fn status(&self) -> Value {
        let d = &self.diagnostics;
        json!({
            "facing":{"on":self.live_facing,"calibrated":self.motion.facing.k.is_some(),
                "lastError":self.motion.facing.last_error,"k":self.motion.facing.k,"sens":self.sensitivity,
                "aim":self.motion.facing.aim_ratio()},
            "motion":{"on":self.live_move,"speeds":self.motion.learning.measured(),
                "using":{"walk":self.motion.learning.speed(0),"sprint":self.motion.learning.speed(1)},
                "ring":self.motion.learning.scale,"check":d.last_check,
                "sprintToggles":self.motion.sprint_toggles(),
                "aimToggles":self.motion.aim_toggles()},
            "geometry":self.motion.walls.status(),
            "corrections":{"last":d.big,"causes":d.whys,"checks":d.checks},
            "checks":d.checks,"big":d.big,"whys":d.whys,
        })
    }
}
#[cfg(test)]
mod replay_tests;
#[cfg(test)]
mod tests;
