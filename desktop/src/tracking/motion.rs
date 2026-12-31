//! Integrate timestamped input. A late position rewinds the complete steps
//! after capture, splits a straddling step and replays against the new fix.
use super::aiming::{Aiming, Kind};
use super::controls::{Action, Behavior, AIM, HANDS};
use super::facing::{Counts, Facing, Leg, Mode};
use super::learning::{Learning, Portion, CROUCH, SPRINT, WALK};
use super::solid::Assist;
use super::walls::Walls;
use super::{Fix, Xz};
use serde::Serialize;
use serde_json::Value;
use std::collections::VecDeque;

const FORWARD: u32 = 1;
const BACK: u32 = 2;
const LEFT: u32 = 4;
const RIGHT: u32 = 8;
const SHIFT: u32 = 16;
const DUCK: u32 = 32;
const PRONE: u32 = 64;
const SLOW: u32 = 128;
const JUMP: u32 = 256;
const SPRINT_DELAY_MS: i64 = 150;
const SPRINT_SIDE: f64 = 0.4;
const HISTORY_MS: i64 = 20000;
const VAULT_MS: i64 = 1500;
/// A photo sooner than this after a tap says little about the present pace.
const SETTLED_MS: i64 = 4000;
/// Aiming slows walking to this.
const AIM_PACE: f64 = 0.59;
/// Clicks this soon after a reload, a weapon change or an item are often
/// ignored and repeated, so they are read as wanting to aim.
const BUSY_MS: i64 = 3000;
const REPEAT_MS: i64 = 1500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Parts {
    pub speed: f64,
    pub turn: f64,
    pub breath: f64,
    pub stance: f64,
    pub blind: f64,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Estimate {
    pub x: f64,
    pub z: f64,
    pub r: f64,
    pub r0: f64,
    pub moved: f64,
    pub blocked: bool,
    /// Metres walked against a wall without getting anywhere.
    pub stuck: f64,
    /// Metres the floor went up or down since the last known position.
    pub climbed: f64,
    pub parts: Parts,
}

#[derive(Clone, Copy, Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub moved: f64,
    pub err: Option<f64>,
    pub r: f64,
    pub secs: f64,
    pub said: f64,
    pub went: f64,
    pub bend: Option<f64>,
    pub parts: Parts,
    pub collided: bool,
    pub assisted: bool,
    /// The photo showed that the toggled sprint was the other way round.
    pub sprint_ended: bool,
    pub sprint_found: bool,
    /// The photo showed that the toggled aim was the other way round. This is
    /// whether the player was aiming.
    pub aim_found: Option<bool>,
}

#[derive(Default)]
struct Run {
    portions: [Portion; 2],
    length: f64,
    contacts: i32,
    parts: Parts,
    winded: f64,
    odd: f64,
    assist: Option<Assist>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Stance {
    #[default]
    Stand,
    Crouch,
    Prone,
}

#[derive(Clone, Copy)]
struct Sprint {
    serial: u64,
    at: i64,
    stop: Option<i64>,
}

#[derive(Clone, Copy)]
struct Hit {
    before: Xz,
    distance: f64,
}

#[derive(Default, Clone, Copy)]
struct Step {
    t: i64,
    dt: f64,
    kind: usize,
    pace: f64,
    next_kind: Option<usize>,
    next_pace: Option<f64>,
    forward: f64,
    side: f64,
    jump: bool,
    jumped_at: Option<i64>,
    sprint: Option<Sprint>,
    counts: Counts,
    yaw: f64,
    unit: Xz,
    // Kept so that a step is undone at the speed it was made with.
    speed: f64,
    turn: f64,
    blind: bool,
    extra: f64,
    winded: bool,
    before_assist: Option<Assist>,
    hit: Option<Hit>,
}

fn axes(mask: u32) -> (f64, f64) {
    let pressed = |key| if mask & key != 0 { 1.0 } else { 0.0 };
    (
        pressed(FORWARD) - pressed(BACK),
        pressed(RIGHT) - pressed(LEFT),
    )
}

fn displacement(yaw: f64, forward: f64, side: f64, kind: usize, distance: f64) -> Xz {
    let side = if kind == SPRINT {
        side * SPRINT_SIDE
    } else {
        side
    };
    let (sin, cos) = (yaw * std::f64::consts::PI / 180.0).sin_cos();
    let scale = distance / (forward * forward + side * side).sqrt();
    Xz::new(sin * forward + cos * side, cos * forward - sin * side) * scale
}

impl Step {
    fn orient(&mut self, facing: &Facing) {
        let Some(yaw) = facing.heading(self.counts) else {
            self.blind = true;
            return;
        };
        self.blind = false;
        self.yaw = yaw;
        self.unit = displacement(yaw, self.forward, self.side, self.kind, self.dt * self.pace);
        let doubt = facing.doubt(self.counts).clamp(0.0, 180.0);
        self.turn = 2.0 * (doubt * std::f64::consts::PI / 360.0).sin();
    }

    fn fraction(mut self, f: f64) -> Self {
        self.dt *= f;
        self.unit = self.unit * f;
        self.extra *= f;
        self
    }

    fn end_sprint(&mut self, pace: f64) {
        self.next_kind = Some(WALK);
        self.next_pace = Some(pace);
        self.winded = false;
        self.extra = 0.0;
    }
}

pub(super) struct Motion {
    pub facing: Facing,
    pub learning: Learning,
    pub walls: Walls,
    controls: Behavior,
    stance: Stance,
    slow: bool,
    aim_on: bool,
    aim: Aiming,
    /// Until when the game may ignore a click because the hands are busy.
    busy_until: i64,
    pose_set_at: i64,
    sprint_on: bool,
    sprint: Option<Sprint>,
    sprint_serial: u64,
    sprint_set_at: i64,
    /// Taps since forward was pressed. The player walks until the first one,
    /// so a toggled sprint can only be misread from there on.
    taps: Vec<i64>,
    armed_at: Option<i64>,
    breath: f64,
    keys: u32,
    jumped_at: Option<i64>,
    last: Option<i64>,
    hist_from: Option<i64>,
    steps: VecDeque<Step>,
    anchor: Option<Fix>,
    pos: Option<Xz>,
    run: Run,
}

impl Motion {
    pub fn new(saved: &Value, walls: Walls) -> Self {
        let mut learning = Learning::new(&saved["motion"]);
        learning.configure(saved);
        let mut facing = Facing::new(saved["facing"]["k"].as_f64());
        facing.configure(saved);
        Self {
            facing,
            learning,
            walls,
            controls: Behavior::default(),
            stance: Stance::Stand,
            slow: false,
            aim_on: false,
            aim: Aiming::default(),
            busy_until: 0,
            pose_set_at: 0,
            sprint_on: false,
            sprint: None,
            sprint_serial: 0,
            sprint_set_at: 0,
            taps: Vec::new(),
            armed_at: None,
            breath: 0.0,
            keys: 0,
            jumped_at: None,
            last: None,
            hist_from: None,
            steps: VecDeque::new(),
            anchor: None,
            pos: None,
            run: Run::default(),
        }
    }

    pub fn reset(&mut self) {
        self.facing.reset();
        self.walls.reset();
        self.anchor = None;
        self.pos = None;
        self.run = Run::default();
        self.steps.clear();
        self.learning.slow_sample = None;
        self.jumped_at = None;
        self.sprint_on = false;
        self.taps.clear();
        self.armed_at = None;
        self.breath = 0.0;
        self.sprint = None;
        self.stance = Stance::Stand;
        self.slow = false;
        self.aim_on = false;
        self.aim.reset();
        self.busy_until = 0;
    }

    pub fn configure(&mut self, settings: &Value) {
        if settings["liveMove"] == false && self.keys != 0 {
            self.keys(0, self.last.unwrap_or_default(), false);
        }
        self.learning.configure(settings);
        self.facing.configure(settings);
        self.configure_geometry(settings, false);
    }

    pub fn configure_geometry(&mut self, settings: &Value, force: bool) {
        if self.walls.configure(settings, force) {
            self.run.assist = None;
        }
    }

    pub fn set_controls(&mut self, c: Behavior) {
        if self.controls.sprint != c.sprint {
            self.sprint_on = false;
            self.taps.clear();
            self.sprint = None;
        }
        if self.controls.aim != c.aim {
            self.aim_on = false;
            self.aim.reset();
        }
        self.controls = c;
    }

    pub fn sprint_toggles(&self) -> bool {
        self.controls.sprint_toggles()
    }

    pub fn aim_toggles(&self) -> bool {
        self.controls.aim_toggles()
    }

    pub fn moving(&self) -> bool {
        self.keys & (FORWARD | BACK | LEFT | RIGHT) != 0
    }
    fn forward(&self) -> bool {
        self.keys & (FORWARD | BACK) == FORWARD
    }
    fn sprinting(&self) -> bool {
        self.forward()
            && self.sprint.is_none_or(|s| s.stop.is_none())
            && if self.controls.sprint_toggles() {
                self.sprint_on
            } else {
                self.keys & SHIFT != 0
            }
    }
    fn at_sprint_pace(&self, t: i64) -> bool {
        self.sprinting() && self.sprint.is_none_or(|s| t >= s.at)
    }
    pub fn aiming(&self) -> bool {
        !self.sprinting()
            && if self.controls.aim == Action::Hold {
                self.keys & AIM != 0
            } else {
                self.aim_on
            }
    }
    fn pace(&self, kind: usize) -> f64 {
        if kind == SPRINT {
            return 1.0;
        }
        let stance = match self.stance {
            Stance::Stand => 1.0,
            Stance::Crouch => CROUCH,
            Stance::Prone => 0.17,
        };
        stance
            * if self.slow {
                0.3
            } else if self.aiming() {
                AIM_PACE
            } else {
                1.0
            }
    }

    pub fn turn(&mut self, counts: f64, t: i64, movement: bool) {
        if movement && self.moving() {
            self.advance(t);
        }
        let mode = if movement && self.at_sprint_pace(t) {
            Mode::Sprint
        } else if movement && self.aiming() {
            Mode::Aim
        } else {
            Mode::Normal
        };
        self.facing.prone = movement && self.stance == Stance::Prone;
        self.facing.turn(counts, t, mode, 1.0);
    }

    pub fn lower(&mut self, t: i64) {
        if self.aim_on {
            self.advance(t);
        }
        self.set_aim(t, Kind::Reset, false);
    }

    fn set_aim(&mut self, t: i64, kind: Kind, on: bool) {
        if self.controls.aim_toggles() {
            self.aim.mark(t, kind, self.aim_on, on);
        }
        self.aim_on = on;
    }

    /// The player corrects a toggled aim that is the wrong way round. It has
    /// been so at least since the last key that had to do with it.
    pub fn flip_aim(&mut self, t: i64) -> bool {
        if !self.controls.aim_toggles() {
            return false;
        }
        self.advance(t);
        let since = self.aim.flip().or(self.facing.since()).unwrap_or(t);
        let steps = self.steps.iter_mut().map(|s| (s.t, &mut s.counts));
        self.facing.switch_aim(since, t, steps);
        self.aim_on = !self.aim_on;
        true
    }

    fn start_sprint(&mut self, at: i64) {
        self.sprint_serial = self.sprint_serial.wrapping_add(1);
        self.sprint = Some(Sprint {
            serial: self.sprint_serial,
            at,
            stop: None,
        });
    }

    // Stopping a sprint is shared by the affected steps. A second press
    // starts a distinct sprint even if both are replayed by one late photo.
    fn set_stop(
        active: &mut Option<Sprint>,
        steps: &mut VecDeque<Step>,
        serial: u64,
        stop: Option<i64>,
    ) {
        if let Some(s) = active.as_mut().filter(|s| s.serial == serial) {
            s.stop = stop;
        }
        for step in steps {
            if let Some(s) = step.sprint.as_mut().filter(|s| s.serial == serial) {
                s.stop = stop;
            }
        }
    }

    pub fn keys(&mut self, mask: u32, t: i64, quiet: bool) -> Option<&'static str> {
        self.advance(t);
        let was_sprinting = self.sprinting();
        let was = self.keys;
        self.keys = mask & (511 | AIM | HANDS);
        let ctl = self.controls;
        let toggles = ctl.sprint_toggles();
        if !toggles && self.keys & SHIFT == 0 {
            self.sprint = None;
        }
        let (stance, slow) = (self.stance, self.slow);
        let mut unsure = None;
        if !quiet {
            if ctl.duck.fired(was, self.keys, DUCK) {
                self.stance = if self.stance == Stance::Crouch {
                    Stance::Stand
                } else {
                    Stance::Crouch
                };
            }
            if ctl.prone.fired(was, self.keys, PRONE) {
                self.stance = if self.stance == Stance::Prone {
                    Stance::Stand
                } else {
                    Stance::Prone
                };
            }
            if ctl.jump.fired(was, self.keys, JUMP) {
                self.stance = Stance::Stand;
                self.jumped_at = Some(t);
                unsure = Some("jump");
            }
            if ctl.walk.fired(was, self.keys, SLOW) {
                self.slow = !self.slow;
            }
            if self.keys & !was & HANDS != 0 {
                self.set_aim(t, Kind::Down, false);
                self.busy_until = t.saturating_add(BUSY_MS);
            }
            if ctl.aim.fired(was, self.keys, AIM) {
                if t < self.busy_until {
                    self.busy_until = self.busy_until.max(t.saturating_add(REPEAT_MS));
                    self.set_aim(t, Kind::BusyClick, true);
                } else {
                    self.set_aim(t, Kind::Click, !self.aim_on);
                }
                if self.aim_on && toggles {
                    self.sprint_on = false;
                    self.sprint = None;
                }
            }
            if self.sprinting() && ctl.sprint.fired(was, self.keys, SHIFT) {
                unsure.get_or_insert("sprint");
            }
        }
        if ctl.duck == Action::Hold && (self.keys ^ was) & DUCK != 0 && self.stance != Stance::Prone
        {
            self.stance = if self.keys & DUCK != 0 {
                Stance::Crouch
            } else {
                Stance::Stand
            };
        }
        if ctl.walk == Action::Hold {
            self.slow = self.keys & SLOW != 0;
        }
        if toggles {
            self.sprint_keys(was, t, quiet);
        }
        if !self.sprinting() {
            if self.sprint.is_none_or(|s| s.stop.is_none()) {
                self.sprint = None;
            }
        } else if !was_sprinting {
            self.start_sprint(t.saturating_add(SPRINT_DELAY_MS));
        }
        if self.sprinting() {
            self.stance = Stance::Stand;
            if self.aim_on || !was_sprinting {
                self.set_aim(t, Kind::Reset, false);
            }
            self.slow = false;
        }
        if self.stance != stance || self.slow != slow {
            self.pose_set_at = t;
        }
        unsure
    }

    fn sprint_keys(&mut self, was: u32, t: i64, quiet: bool) {
        let forward = self.forward();
        let tapped = !quiet && self.controls.sprint.fired(was, self.keys, SHIFT);
        if (!forward || tapped) && self.sprint.is_some_and(|s| s.stop.is_some()) {
            self.sprint_on = false;
            self.sprint = None;
        }
        let before = self.sprint_on;
        if !forward {
            self.sprint_on = false;
            if tapped {
                self.armed_at = Some(t);
            }
        } else if tapped {
            // A jump can end the sprint, but often does not. A tap after one
            // is made to run on: reading it as a stop left the sprint inverted
            // until forward was released. In the recorded raids this improved
            // several positions and made none worse.
            let again = self.sprint_on
                && self
                    .jumped_at
                    .zip(self.sprint)
                    .is_some_and(|(jump, s)| jump > s.at.saturating_sub(SPRINT_DELAY_MS));
            if again {
                self.start_sprint(t.saturating_add(SPRINT_DELAY_MS));
            }
            self.sprint_on = again || !self.sprint_on;
            self.armed_at = None;
        } else if let Some(armed) = self.armed_at.take() {
            if t.saturating_sub(armed) <= 400 {
                self.sprint_on = true;
            }
        }
        if tapped || self.sprint_on != before {
            self.sprint_set_at = t;
        }
        if !forward {
            self.taps.clear();
        } else if tapped || self.sprint_on && self.taps.is_empty() {
            self.taps.push(t);
        }
    }

    /// Apply log-confirmed pace to subsequent steps, never to the part of
    /// the old run used for measuring the correction.
    pub fn sync(&mut self, state: &str, limit: Option<f64>, t: i64) {
        let kind = match state {
            "Sprint" => Some(SPRINT),
            "Run" => Some(WALK),
            _ => None,
        };
        if let Some(kind) = kind {
            self.learning.set_limit(kind, limit);
        }
        if self.pose_set_at <= t {
            let stance = if state.contains("Prone") && state != "Prone2Stand" {
                Stance::Prone
            } else if self.stance == Stance::Prone && kind.is_some() {
                Stance::Stand
            } else {
                self.stance
            };
            if self.stance != stance {
                self.stance = stance;
                let pace = self.pace(WALK);
                for s in &mut self.steps {
                    if s.t > t && s.kind == WALK {
                        s.next_pace = Some(pace);
                    }
                }
            }
        }
        let Some(kind) = kind.filter(|_| self.controls.sprint_toggles() && self.sprint_set_at <= t)
        else {
            return;
        };
        self.sprint_on = kind == SPRINT && self.forward();
        if self.sprint_on {
            self.start_sprint(t);
            self.stance = Stance::Stand;
        } else {
            self.sprint = None;
        }
        let pace = self.pace(kind);
        for s in &mut self.steps {
            if s.t > t && s.forward > 0.0 {
                s.sprint = self.sprint;
                s.next_kind = Some(kind);
                s.next_pace = Some(pace);
            }
        }
    }

    pub fn advance(&mut self, t: i64) {
        let Some(mut last) = self.last else {
            self.last = Some(t);
            self.hist_from = Some(t);
            return;
        };
        if let Some(s) = self
            .sprint
            .filter(|s| t.saturating_sub(last) <= 1000 && last < s.at && s.at < t)
        {
            self.advance(s.at);
            last = s.at;
        }
        let dt = t.saturating_sub(last) as f64 / 1000.0;
        if dt <= 0.0 {
            return;
        }
        let kind = if self.at_sprint_pace(last) {
            SPRINT
        } else {
            WALK
        };
        self.last = Some(t);
        if kind == WALK {
            self.breath = (self.breath - dt).max(0.0);
        }
        if dt > 1.0 {
            if self.moving() {
                self.hist_from = Some(t);
                self.steps.clear();
                if self.pos.is_some() {
                    self.run.parts.blind += self.learning.speed(kind) * dt.min(60.0);
                }
            }
            return;
        }
        let (forward, side) = axes(self.keys);
        if forward == 0.0 && side == 0.0 {
            return;
        }
        let mut step = Step {
            t,
            dt,
            kind,
            pace: self.pace(kind),
            forward,
            side,
            jump: self.keys & JUMP != 0,
            jumped_at: self.jumped_at,
            sprint: if forward > 0.0 { self.sprint } else { None },
            counts: self.facing.counts,
            ..Step::default()
        };
        step.orient(&self.facing);
        if kind == SPRINT {
            self.breath += dt;
            if self.breath > 15.0 {
                step.winded = true;
                step.extra = (self.learning.speed(SPRINT) - self.learning.speed(WALK)) * dt;
            }
        }
        while self
            .steps
            .front()
            .is_some_and(|s| s.t < t.saturating_sub(HISTORY_MS))
        {
            self.hist_from = self.steps.pop_front().map(|s| s.t);
        }
        if self.pos.is_some() {
            self.apply(&mut step, false);
            if let Some(sprint) = step
                .sprint
                .filter(|s| s.stop.is_none() && step.hit.is_some())
            {
                Self::set_stop(&mut self.sprint, &mut self.steps, sprint.serial, Some(t));
                step.sprint = self.sprint;
            }
        }
        self.steps.push_back(step);
    }

    /// The player may be up on or over something low.
    fn jumping(t: i64, jump: bool, jumped_at: Option<i64>) -> bool {
        jump || jumped_at.is_some_and(|at| (0..=VAULT_MS).contains(&t.saturating_sub(at)))
    }

    fn apply(&mut self, step: &mut Step, undo: bool) {
        let Some(pos) = self.pos else {
            return;
        };
        let sign = if undo { -1.0 } else { 1.0 };
        if !undo {
            step.speed = self.learning.speed(step.kind);
        }
        let speed = step.speed;
        let distance = sign * speed * step.dt * step.pace;
        if step.pace < 1.0 {
            self.run.odd += sign * step.dt;
            self.run.parts.stance += sign * speed * step.dt * (1.0 - step.pace);
        }
        if step.blind {
            self.run.parts.blind += distance;
        } else {
            let delta = step.unit * speed;
            if !undo {
                let end = if self.walls.guided() {
                    step.before_assist = self.run.assist;
                    let jumping = Self::jumping(step.t, step.jump, step.jumped_at);
                    self.run.assist = self.walls.guide(pos, delta, self.run.assist, jumping);
                    None
                } else {
                    self.walls.constrain(pos, delta)
                };
                step.hit = end.map(|p| Hit {
                    before: pos,
                    distance: (p - pos).length(),
                });
                self.pos = Some(end.unwrap_or(pos + delta));
            } else if let Some(hit) = step.hit {
                self.pos = Some(hit.before);
            } else {
                if self.walls.guided() {
                    self.run.assist = step.before_assist;
                }
                self.pos = Some(pos - delta);
            }
            if let Some(hit) = step.hit {
                self.run.contacts += if undo { -1 } else { 1 };
                self.run.length += sign * hit.distance;
            } else {
                self.run.length += distance;
            }
            let portion = &mut self.run.portions[step.kind];
            portion.unit = portion.unit + step.unit * sign;
            portion.time += sign * step.dt;
            self.run.parts.speed += distance * self.learning.share(step.kind);
            self.run.parts.turn += distance * step.turn;
            self.run.parts.breath += sign * step.extra;
        }
        if step.winded {
            self.run.winded += sign * step.dt;
        }
    }

    pub fn estimate(&self) -> Option<Estimate> {
        let pos = self.pos?;
        let run = &self.run;
        let p = run.parts;
        let r0 = if run.length + p.blind > 0.5 || run.contacts != 0 {
            (2.0 + p.speed + 0.5 * p.turn + p.blind).min(400.0)
        } else {
            0.0
        };
        let r = if r0 != 0.0 {
            (self.learning.scale * r0).max(1.5)
        } else {
            0.0
        };
        let assist = run.assist.filter(|_| self.walls.guided());
        let climbed = assist
            .zip(self.walls.floor())
            .map_or(0.0, |(a, from)| a.floor - from);
        let offset = assist.unwrap_or_default();
        let blocked =
            self.moving() && (self.steps.back().is_some_and(|s| s.hit.is_some()) || offset.blocked);
        Some(Estimate {
            x: pos.x + offset.offset.x,
            z: pos.z + offset.offset.z,
            r,
            r0,
            moved: run.length,
            blocked,
            stuck: offset.lost,
            climbed,
            parts: p,
        })
    }

    pub fn velocity(&mut self) -> [f64; 2] {
        let Some(yaw) = self.facing.heading(self.facing.counts) else {
            return [0.0; 2];
        };
        let (forward, side) = axes(self.keys);
        if forward == 0.0 && side == 0.0 {
            return [0.0; 2];
        }
        let kind = if self.at_sprint_pace(self.last.unwrap_or(0)) {
            SPRINT
        } else {
            WALK
        };
        let v = displacement(
            yaw,
            forward,
            side,
            kind,
            self.learning.speed(kind) * self.pace(kind),
        );
        let Some(pos) = self.pos else {
            return v.point();
        };
        // Check a millisecond of travel so a marker slows only at contact.
        if self.walls.guided() {
            let before = self.run.assist;
            let jumping = Self::jumping(
                self.last.unwrap_or_default(),
                self.keys & JUMP != 0,
                self.jumped_at,
            );
            return match self.walls.guide(pos, v * 0.001, before, jumping) {
                Some(after) => {
                    let was = before.unwrap_or_default().offset;
                    (v + (after.offset - was) * 1000.0).point()
                }
                None => v.point(),
            };
        }
        self.walls
            .constrain(pos, v * 0.001)
            .map_or(v, |end| (end - pos) * 1000.0)
            .point()
    }

    fn rewind(&mut self, t: i64) -> VecDeque<Step> {
        let first = self.steps.partition_point(|s| s.t <= t);
        let mut late = self.steps.split_off(first);
        if self.pos.is_some() {
            for step in late.iter_mut().rev() {
                self.apply(step, true);
            }
        }
        // Split the original input, not a displacement already clipped by
        // contact. Otherwise a photo in mid-step moves contact too early.
        if let Some(edge) = late.front().copied() {
            let elapsed = edge.t.saturating_sub(t) as f64;
            if elapsed < edge.dt * 1000.0 {
                let fraction = elapsed / (edge.dt * 1000.0);
                late[0] = edge.fraction(fraction);
                if self.pos.is_some() {
                    let mut prefix = edge.fraction(1.0 - fraction);
                    self.apply(&mut prefix, false);
                    if let Some(s) = prefix
                        .sprint
                        .filter(|s| prefix.hit.is_some() && s.stop == Some(edge.t))
                    {
                        Self::set_stop(&mut self.sprint, &mut late, s.serial, Some(t));
                    }
                }
            }
        }
        late
    }

    /// The game can ignore a sprint tap or end a sprint by itself, and every
    /// later tap is then read the wrong way round until forward is released.
    /// Check whether the other pace since one of the taps, or for the whole
    /// stretch, would explain the photo much better.
    fn misread(&self, since: i64, t: i64, mut gap: Xz, error: f64) -> bool {
        let Some(from) = self.taps.first().copied().filter(|at| *at <= t) else {
            return false;
        };
        if !self.controls.sprint_toggles()
            || !self.forward()
            || t.saturating_sub(self.sprint_set_at) < SETTLED_MS
        {
            return false;
        }
        let error = error.min(gap.length());
        let mut best = f64::INFINITY;
        for s in self.steps.iter().rev() {
            if self.taps.contains(&s.t) {
                best = best.min(gap.length());
            }
            if s.t <= from.max(since) || s.forward <= 0.0 {
                break;
            }
            let other = 1 - s.kind;
            let unit = displacement(s.yaw, s.forward, s.side, other, s.dt);
            gap = gap + unit * self.learning.speed(other) - s.unit * s.speed;
        }
        best = best.min(gap.length());
        error >= 5.0 && best <= 0.3 * error
    }

    fn measure(&mut self, fix: Fix, new_heading: bool, late: &mut VecDeque<Step>) -> Check {
        let (Some(anchor), Some(then), Some(est)) = (self.anchor, self.pos, self.estimate()) else {
            return Check::default();
        };
        if self.run.odd < 1e-9 {
            self.run.odd = 0.0;
        }
        if self.run.winded < 1e-9 {
            self.run.winded = 0.0;
        }
        let predicted = then - anchor.position();
        let actual = fix.position() - anchor.position();
        let said = predicted.length();
        let went = actual.length();
        let ms = fix.t.saturating_sub(anchor.t);
        let bend = (said > 3.0 && went > 3.0).then(|| {
            predicted
                .cross(actual)
                .atan2(predicted.dot(actual))
                .to_degrees()
        });
        let err = (Xz::new(est.x, est.z) - fix.position()).length();
        let mut check = Check {
            moved: self.run.length.max(0.0),
            err: Some(err),
            r: est.r,
            secs: ms as f64 / 1000.0,
            said,
            went,
            bend,
            parts: est.parts,
            collided: self.run.contacts > 0,
            assisted: self.run.assist.is_some_and(|a| a.contact),
            sprint_ended: false,
            sprint_found: false,
            aim_found: None,
        };
        if est.r0 > 0.0 && check.moved >= 5.0 && check.secs <= 40.0 {
            self.learning.record_error(err, est.r0);
        }

        if new_heading
            && !check.collided
            && check.secs <= 20.0
            && self.run.parts.blind < 0.5
            && self.misread(anchor.t, fix.t, predicted - actual, err)
        {
            let sprinting = !self.sprint_on;
            self.sprint_on = sprinting;
            self.sprint = None;
            self.sprint_set_at = fix.t;
            self.breath = 0.0;
            self.facing.replay_sprint(
                fix.t,
                late.iter_mut().map(|s| (s.t, &mut s.counts)),
                sprinting,
                None,
            );
            if sprinting {
                self.start_sprint(fix.t);
                self.stance = Stance::Stand;
                self.slow = false;
                let now = self.last.unwrap_or(fix.t).max(fix.t);
                self.set_aim(now, Kind::Reset, false);
            }
            let pace = self.pace(WALK);
            for s in late.iter_mut().filter(|s| s.forward > 0.0) {
                s.sprint = self.sprint;
                if sprinting {
                    s.next_kind = Some(SPRINT);
                    s.next_pace = Some(1.0);
                } else {
                    s.end_sprint(pace);
                }
            }
            check.sprint_ended = !sprinting;
            check.sprint_found = sprinting;
        }
        if !(check.sprint_ended || check.sprint_found)
            && !check.collided
            && self.run.odd == 0.0
            && self.run.winded == 0.0
            && self.run.parts.blind <= 0.5
        {
            self.learning.learn(self.run.portions, actual, ms);
        }
        check
    }

    /// Switch the aim if the photos show that it is the wrong way round.
    fn check_aim(&mut self, at: i64, leg: Option<Leg>, late: &mut VecDeque<Step>) -> Option<bool> {
        let (aimed, until) = self.aim.check(at, leg, &self.facing, self.aim_on)?;
        let steps = late.iter_mut().map(|s| (s.t, &mut s.counts));
        self.facing.switch_aim(at, until, steps);
        if until == i64::MAX {
            self.aim_on = !self.aim_on;
        }
        if !self.slow {
            let change = if aimed { AIM_PACE } else { 1.0 / AIM_PACE };
            for s in late.iter_mut().filter(|s| s.kind == WALK && s.t <= until) {
                s.next_pace = Some(s.next_pace.unwrap_or(s.pace) * change);
            }
        }
        Some(aimed)
    }

    pub fn fix(&mut self, fix: Fix, new_heading: bool, photo: bool) -> Option<Check> {
        if self.last.is_none_or(|t| fix.t > t) {
            self.advance(fix.t);
        }
        if self.hist_from.is_some_and(|t| fix.t < t.saturating_sub(50))
            || self.anchor.is_some_and(|a| fix.t <= a.t)
        {
            return None;
        }
        let mut late = self.rewind(fix.t);
        let mut check = self.measure(fix, new_heading, &mut late);
        if new_heading && self.controls.aim_toggles() {
            // A sprint read wrongly already explains the turn.
            let sprint = check.sprint_ended || check.sprint_found;
            let leg = self.facing.leg.take().filter(|_| !sprint);
            check.aim_found = self.check_aim(fix.t, leg, &mut late);
        }
        self.walls.select(fix, photo);
        self.anchor = Some(fix);
        self.pos = Some(fix.position());
        self.run = Run::default();
        self.replay(&mut late, new_heading);
        self.steps = late;
        Some(check)
    }

    fn replay(&mut self, late: &mut VecDeque<Step>, new_heading: bool) {
        let mut turns_changed = false;
        for i in 0..late.len() {
            let step = &mut late[i];
            let sprint = step.sprint;
            let stopped = sprint.and_then(|s| s.stop).is_some_and(|t| t < step.t);
            if stopped && step.next_kind.unwrap_or(step.kind) == SPRINT {
                step.end_sprint(1.0);
            } else if sprint.is_some_and(|s| !stopped && step.t > s.at)
                && step.kind == WALK
                && step.next_kind.is_none()
            {
                step.next_kind = Some(SPRINT);
                step.next_pace = Some(1.0);
            }
            if new_heading || step.next_pace.is_some() || turns_changed {
                step.kind = step.next_kind.take().unwrap_or(step.kind);
                step.pace = step.next_pace.take().unwrap_or(step.pace);
                step.orient(&self.facing);
            }
            self.apply(step, false);
            let Some(sprint) = sprint.filter(|_| !stopped) else {
                continue;
            };
            let t = step.t;
            let hit = step.hit.is_some();
            if (sprint.stop == Some(t)) == hit {
                continue;
            }
            Self::set_stop(&mut self.sprint, late, sprint.serial, hit.then_some(t));
            let until = late
                .iter()
                .rfind(|s| s.sprint.is_some_and(|v| v.serial == sprint.serial))
                .map(|s| s.t);
            self.facing.replay_sprint(
                t.max(sprint.at),
                late.iter_mut().map(|s| (s.t, &mut s.counts)),
                !hit,
                until,
            );
            turns_changed = true;
        }
    }
}
