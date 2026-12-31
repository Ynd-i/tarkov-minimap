use super::median;
use serde_json::Value;
use std::collections::VecDeque;

pub const SHOT_LAG_MS: i64 = 300;
pub(super) const BIG: f64 = 25.0;
const SPRINT_TURN: f64 = 0.5;
const SPRINT_MAX: f64 = 420.0;
const KEEP: usize = 7;
const SETTLED: usize = 5;
const AGREE: f64 = 0.04;
/// The longest stretch between photos that can show how it was turned.
const LEG_MS: i64 = 60000;

pub(super) fn wrap(deg: f64) -> f64 {
    (((deg + 180.0) % 360.0 + 360.0) % 360.0) - 180.0
}

pub fn yaw_of([x, y, z, w]: [f64; 4]) -> Option<f64> {
    let fx = 2.0 * (w * y + x * z);
    let fz = 1.0 - 2.0 * (x * x + y * y);
    (fx.hypot(fz) >= 0.02).then(|| fx.atan2(fz).to_degrees())
}

pub fn quat_of_yaw(deg: f64) -> [f64; 4] {
    let (sin, cos) = (deg * std::f64::consts::PI / 360.0).sin_cos();
    [0.0, sin, 0.0, cos]
}

/// The turning speeds that can be set by hand, in percent. Those of a stance
/// are shares of the measured speed, the one for aiming is a share of those.
pub fn turn_range() -> [i64; 2] {
    [10, 300]
}

#[derive(Default, Debug, Clone, Copy)]
struct Span {
    net: f64,
    travel: f64,
}

// The pose of a turn, as an index. Both together are aiming while lying down.
const UPRIGHT: usize = 0;
const PRONE: usize = 1;
const AIMED: usize = 2;

/// Turning by pose, so that each can be weighed with the speed set for it.
/// Aimed counts are already scaled with the ratio of the game's sensitivities.
#[derive(Default, Debug, Clone, Copy)]
pub(super) struct Counts([Span; 4]);

impl Counts {
    fn of(counted: f64, pose: usize) -> Self {
        let mut c = Self::default();
        c.0[pose] = Span {
            net: counted,
            travel: counted.abs(),
        };
        c
    }
    fn add(&mut self, change: Counts) {
        for (a, b) in self.0.iter_mut().zip(change.0) {
            a.net += b.net;
            a.travel += b.travel;
        }
    }
    fn remove(&mut self, change: Counts) {
        for (a, b) in self.0.iter_mut().zip(change.0) {
            a.net -= b.net;
            a.travel -= b.travel;
        }
    }
    fn since(mut self, base: Counts) -> Self {
        self.remove(base);
        self
    }
    pub fn travel(&self) -> f64 {
        self.0.iter().map(|s| s.travel).sum()
    }
}

/// How far a count turns in each pose, as a share of the measured `k`.
#[derive(Clone, Copy)]
struct Gain([f64; 4]);

impl Gain {
    fn new(normal: f64, prone: f64, aim: f64) -> Self {
        Self([normal, prone, normal * aim, prone * aim])
    }
    fn net(self, c: Counts) -> f64 {
        self.0.iter().zip(c.0).map(|(g, s)| g * s.net).sum()
    }
    fn travel(self, c: Counts) -> f64 {
        self.0.iter().zip(c.0).map(|(g, s)| g * s.travel).sum()
    }
}

#[derive(PartialEq, Clone, Copy)]
pub(super) enum Mode {
    Normal,
    Sprint,
    Aim,
}

#[derive(Default, Clone, Copy)]
struct Raw {
    plain: f64,
    sprint: f64,
    aim: f64,
    special: f64,
}

impl Raw {
    fn record(&mut self, mode: Mode, counts: f64, sign: f64) {
        match mode {
            Mode::Normal => self.plain += sign * counts,
            Mode::Sprint => self.sprint += sign * counts,
            Mode::Aim => self.aim += sign * counts,
        }
        if mode != Mode::Normal {
            self.special += sign * counts.abs();
        }
    }
}

struct Sample {
    t: i64,
    counted: f64,
    raw: f64,
    mode: Mode,
    factor: f64,
    pose: usize,
}

/// The turn between two photos.
#[derive(Clone, Copy, Debug)]
pub(super) struct Leg {
    from: i64,
    to: i64,
    pub turned: f64,
    /// Turned while the picture was taken, in degrees.
    pub near: f64,
}

#[derive(Clone, Copy)]
struct Base {
    yaw: f64,
    counts: Counts,
    raw: Raw,
    t: i64,
    at: i64,
    busy: f64,
    rate: f64,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct Turn {
    pub turned: f64,
    pub off: f64,
    pub why: Option<&'static str>,
}

#[derive(Clone, Copy)]
struct Pair {
    counts: f64,
    travel: f64,
    turned: f64,
}

impl Pair {
    fn fitting(&self, k: f64) -> Option<f64> {
        let expected = k * self.counts;
        if expected.abs() < 15.0 || k * self.travel > 1440.0 {
            return None;
        }
        let off = wrap(self.turned - expected);
        (off.abs() <= 3.0_f64.max(0.04 * expected.abs())).then(|| (expected + off) / self.counts)
    }
}

// One burst allowance for grouped mouse reports, renewed by elapsed time.
#[derive(Default)]
struct Limit {
    at: Option<i64>,
    room: f64,
}

impl Limit {
    fn apply(&mut self, counts: f64, t: i64, k: Option<f64>) -> f64 {
        let burst = SPRINT_MAX * 0.1;
        if self.at.is_none() {
            self.at = Some(t);
            self.room = burst;
        }
        let Some(k) = k else {
            return counts;
        };
        let elapsed = t.saturating_sub(self.at.replace(t).unwrap()).max(0);
        self.room = (self.room + SPRINT_MAX * (elapsed as f64) / 1000.0).min(burst);
        let turn = (counts.abs() * k).min(self.room);
        self.room -= turn;
        counts.signum() * turn / k
    }
}

#[derive(Default)]
pub(super) struct Facing {
    pub k: Option<f64>,
    pub last_error: Option<f64>,
    pub counts: Counts,
    pub dirty: bool,
    /// Whether the turns reported next are made lying down.
    pub prone: bool,
    /// Set by the player. Normal and prone are shares of the measured speed,
    /// aiming is a share of either. They are applied when the heading is read,
    /// so a change also covers the turning since the last fix.
    manual: [Option<f64>; 3],
    obs: Vec<f64>,
    history: VecDeque<Sample>,
    base: Option<Base>,
    /// Between the last two photos, until it has been looked at.
    pub leg: Option<Leg>,
    pairs: VecDeque<Pair>,
    fine: VecDeque<f64>,
    raw: Raw,
    aim: Option<f64>,
    limit: Limit,
}

impl Facing {
    pub fn new(k: Option<f64>) -> Self {
        let k = k.filter(|v| *v > 0.0 && v.is_finite());
        Self {
            k,
            obs: k.map_or_else(Vec::new, |v| vec![v; SETTLED]),
            ..Self::default()
        }
    }

    pub fn set_aim(&mut self, ratio: Option<f64>) {
        let aim = ratio.filter(|v| *v > 0.0 && *v < 10.0).map(|v| v * 0.669);
        if aim != self.aim && self.manual[2].is_some() {
            // The aimed counts so far are scaled with the old ratio.
            self.rebase();
        }
        self.aim = aim;
    }

    /// The share that aiming turns according to the controls.
    pub fn aim_ratio(&self) -> Option<f64> {
        self.aim
    }

    pub fn configure(&mut self, settings: &Value) {
        let manual = ["normalTurn", "proneTurn", "aimTurn"].map(|key| {
            let percent = settings[key].as_f64();
            percent.filter(|v| *v > 0.0).map(|v| v / 100.0)
        });
        if manual[1..] != self.manual[1..] {
            // These were counted with the old speeds.
            self.pairs.clear();
            self.fine.clear();
        }
        self.manual = manual;
    }

    fn gain(&self) -> Gain {
        let normal = self.manual[0].unwrap_or(1.0);
        Gain::new(normal, self.manual[1].unwrap_or(normal), self.aim_gain())
    }

    /// What is left to scale aimed counts by.
    fn aim_gain(&self) -> f64 {
        self.manual[2].map_or(1.0, |v| v / self.aim.unwrap_or(1.0))
    }

    /// A speed set by hand is a share of the measured one, which therefore has
    /// to stay as it was once it is known.
    fn held(&self) -> bool {
        self.manual[0].is_some() && self.obs.len() >= SETTLED
    }

    pub fn reset(&mut self) {
        self.base = None;
        self.leg = None;
        self.last_error = None;
        self.history.clear();
        self.pairs.clear();
        self.fine.clear();
        self.limit = Limit::default();
    }

    pub fn clear_calibration(&mut self) {
        self.last_error = None;
        self.k = None;
        self.obs.clear();
        self.fine.clear();
        self.pairs.clear();
        self.dirty = true;
    }

    /// When the last photo was taken.
    pub fn since(&self) -> Option<i64> {
        self.base.map(|b| b.at)
    }

    pub fn base_travel(&self) -> Option<f64> {
        self.base.map(|b| b.counts.travel())
    }

    pub fn turn(&mut self, raw: f64, t: i64, mode: Mode, factor: f64) {
        let pose =
            if self.prone { PRONE } else { UPRIGHT } + if mode == Mode::Aim { AIMED } else { 0 };
        let mode = if mode == Mode::Aim && !self.aim_known() {
            Mode::Normal
        } else {
            mode
        };
        self.raw.record(mode, raw, 1.0);
        let counted = if mode == Mode::Sprint {
            let k = self.k.map(|k| k * self.gain().0[UPRIGHT]);
            self.limit.apply(raw * SPRINT_TURN, t, k) * factor
        } else {
            self.limit = Limit::default();
            if mode == Mode::Aim {
                raw * self.aim.unwrap_or(1.0)
            } else {
                raw
            }
        };
        self.counts.add(Counts::of(counted, pose));
        self.history.push_back(Sample {
            t,
            counted,
            raw,
            mode,
            factor,
            pose,
        });
        while self
            .history
            .front()
            .is_some_and(|p| p.t < t.saturating_sub(LEG_MS + 10000))
        {
            self.history.pop_front();
        }
    }

    /// A step ending at a wall precedes any turn at that timestamp. A picture
    /// already includes that turn. Only replay reports from the same sprint.
    pub fn replay_sprint<'a>(
        &mut self,
        at: i64,
        steps: impl Iterator<Item = (i64, &'a mut Counts)>,
        sprinting: bool,
        until: Option<i64>,
    ) {
        let mut steps = steps.peekable();
        self.limit = Limit::default();
        let mut change = Counts::default();
        let k = self.k.map(|k| k * self.gain().0[UPRIGHT]);
        let (from, to) = if sprinting {
            (Mode::Normal, Mode::Sprint)
        } else {
            (Mode::Sprint, Mode::Normal)
        };
        for entry in &mut self.history {
            if entry.mode != from
                || until.map_or(entry.t <= at, |end| entry.t < at || entry.t > end)
            {
                continue;
            }
            while steps.peek().is_some_and(|(t, _)| *t <= entry.t) {
                steps.next().unwrap().1.add(change);
            }
            let next = if sprinting {
                self.limit.apply(entry.raw * SPRINT_TURN, entry.t, k) * entry.factor
            } else {
                entry.raw
            };
            change.remove(Counts::of(entry.counted, entry.pose));
            if sprinting {
                // Nobody sprints lying down, so that stance was misread.
                entry.pose = UPRIGHT;
            }
            change.add(Counts::of(next, entry.pose));
            self.raw.record(from, entry.raw, -1.0);
            self.raw.record(to, entry.raw, 1.0);
            entry.mode = to;
            entry.counted = next;
        }
        for (_, counts) in steps {
            counts.add(change);
        }
        self.counts.add(change);
    }

    /// Whether aimed turns can be told from others.
    fn aim_known(&self) -> bool {
        self.manual[2].is_some() || self.aim.is_some_and(|a| a != 1.0)
    }

    /// The degrees turned in each stretch between the marks, as they were read
    /// and had the aim been the other way round.
    pub fn stretches(&self, leg: Leg, marks: &[i64]) -> Option<Vec<[f64; 2]>> {
        let k = self.k.filter(|_| self.obs.len() >= SETTLED)?;
        if !self.aim_known() || leg.to.saturating_sub(leg.from) > LEG_MS {
            return None;
        }
        let gain = self.gain().0;
        let mut out = vec![[0.0; 2]; marks.len() + 1];
        let mut i = 0;
        for p in self
            .history
            .iter()
            .filter(|p| p.t > leg.from && p.t <= leg.to)
        {
            // A turn reported together with a key was made before it.
            while marks.get(i).is_some_and(|t| *t < p.t) {
                i += 1;
            }
            let read = k * gain[p.pose] * p.counted;
            out[i][0] += read;
            out[i][1] += if p.mode == Mode::Sprint {
                read
            } else {
                let (_, counted, pose) = self.other_aim(p);
                k * gain[pose] * counted
            };
        }
        Some(out)
    }

    fn other_aim(&self, p: &Sample) -> (Mode, f64, usize) {
        if p.mode == Mode::Aim {
            (Mode::Normal, p.raw, p.pose - AIMED)
        } else {
            (Mode::Aim, p.raw * self.aim.unwrap_or(1.0), p.pose + AIMED)
        }
    }

    /// Count the turns after one moment and up to another the other way round.
    pub fn switch_aim<'a>(
        &mut self,
        after: i64,
        until: i64,
        steps: impl Iterator<Item = (i64, &'a mut Counts)>,
    ) {
        if !self.aim_known() {
            return;
        }
        let mut steps = steps.peekable();
        let mut change = Counts::default();
        for i in 0..self.history.len() {
            let entry = &self.history[i];
            if entry.t <= after || entry.t > until || entry.mode == Mode::Sprint {
                continue;
            }
            while steps.peek().is_some_and(|(t, _)| *t <= entry.t) {
                steps.next().unwrap().1.add(change);
            }
            let (mode, counted, pose) = self.other_aim(entry);
            let entry = &mut self.history[i];
            change.remove(Counts::of(entry.counted, entry.pose));
            change.add(Counts::of(counted, pose));
            self.raw.record(entry.mode, entry.raw, -1.0);
            self.raw.record(mode, entry.raw, 1.0);
            (entry.mode, entry.counted, entry.pose) = (mode, counted, pose);
        }
        for (_, counts) in steps {
            counts.add(change);
        }
        self.counts.add(change);
    }

    pub fn yaw(&self) -> Option<f64> {
        self.k?;
        self.heading(self.counts)
    }

    pub fn heading(&self, c: Counts) -> Option<f64> {
        let b = self.base?;
        match self.k {
            Some(k) => Some(wrap(b.yaw + k * self.gain().net(c.since(b.counts)))),
            None => (c.since(b.counts).travel() <= 40.0).then_some(b.yaw),
        }
    }

    pub fn doubt(&self, c: Counts) -> f64 {
        let Some(b) = self.base else {
            return 180.0;
        };
        let Some(k) = self.k else {
            return if self.heading(c).is_some() {
                5.0
            } else {
                180.0
            };
        };
        let (gain, turned) = (self.gain(), c.since(b.counts));
        let net = (k * gain.net(turned)).abs();
        let travel = k * gain.travel(turned);
        let weight = if self.obs.len() >= 3 { 0.04 } else { 0.08 };
        (3.0 + weight * net + 0.012 * travel).min(180.0)
    }

    pub fn shot(&mut self, yaw: f64, t: i64, lag: i64) -> Option<Turn> {
        let at = t.saturating_sub(if lag >= 0 { lag } else { SHOT_LAG_MS });
        let (from, to) = if lag >= 0 {
            (at.saturating_sub(50), at.saturating_add(50))
        } else {
            (t.saturating_sub(320), t.saturating_add(30))
        };
        let mut counts = self.counts;
        let mut raw = self.raw;
        let (mut busy, mut near) = (0.0, 0.0);
        for p in &self.history {
            if p.t > at {
                counts.remove(Counts::of(p.counted, p.pose));
                raw.record(p.mode, p.raw, -1.0);
            }
            if p.t > from && p.t <= to {
                busy += p.counted.abs();
            }
            if p.t > at.saturating_sub(150) && p.t <= at.saturating_add(150) {
                near += p.counted.abs();
            }
        }
        let rate = self.k.unwrap_or(0.0) * near / 0.3;
        let base = Base {
            yaw,
            counts,
            raw,
            t,
            at,
            busy,
            rate,
        };
        let previous = self.base.replace(base);
        self.leg = previous.map(|prev| Leg {
            from: prev.at,
            to: at,
            turned: wrap(yaw - prev.yaw),
            near: 0.3 * rate,
        });
        let check = previous.zip(self.k).map(|(prev, k)| {
            let turned = k * self.gain().net(counts.since(prev.counts));
            let off = wrap(yaw - (prev.yaw + turned));
            let why = (off.abs() > BIG).then(|| self.explain(prev, base, off, k));
            Turn { turned, off, why }
        });
        self.last_error = check.map(|c| c.off.abs());
        let Some(prev) = previous else {
            return check;
        };
        let since = counts.since(prev.counts);
        // Measuring asks what an upright count is worth at 100%.
        let measured = Gain::new(1.0, self.manual[1].unwrap_or(1.0), self.aim_gain());
        let delta = measured.net(since);
        if !self.held() && busy + prev.busy <= 0.06 * delta.abs() {
            let elapsed = t.saturating_sub(prev.t);
            let travel = measured.travel(since);
            // A speed set by hand is too rough to refine the measured one.
            let guessed = self.manual[1].is_some() && since.0[PRONE].travel > 0.0;
            if let Some(c) = check {
                if self.obs.len() >= SETTLED
                    && elapsed <= 30000
                    && delta.abs() >= 0.9 * travel
                    && raw.special == prev.raw.special
                    && !guessed
                    && (60.0..=720.0).contains(&c.turned.abs())
                    && busy + prev.busy <= 0.005 * travel
                    && c.off.abs() <= AGREE * c.turned.abs()
                {
                    self.refine((c.turned + c.off) / delta);
                }
            }
            self.learn(
                Pair {
                    counts: delta,
                    travel,
                    turned: wrap(yaw - prev.yaw),
                },
                elapsed,
            );
        }
        check
    }

    fn explain(&self, prev: Base, next: Base, off: f64, k: f64) -> &'static str {
        let plain = next.raw.plain - prev.raw.plain;
        let sprint = next.raw.sprint - prev.raw.sprint;
        let aimed = next.raw.aim - prev.raw.aim;
        let known = self.manual[2].or(self.aim);
        let aim = known.unwrap_or(1.0);
        let Gain([normal, prone, ..]) = self.gain();
        let lying =
            Gain::new(0.0, prone - normal, self.aim_gain()).net(next.counts.since(prev.counts));
        let mut best = None;
        let mut remaining = f64::INFINITY;
        for (name, possible, predicted) in [
            ("sprint-off", sprint != 0.0, plain + sprint + aim * aimed),
            (
                "sprint-on",
                plain != 0.0,
                SPRINT_TURN * (plain + sprint) + aim * aimed,
            ),
            (
                "aim",
                known.is_some() && plain != 0.0,
                aim * (plain + aimed) + SPRINT_TURN * sprint,
            ),
            (
                "aim-off",
                known.is_some() && aimed != 0.0,
                plain + aimed + SPRINT_TURN * sprint,
            ),
        ] {
            let turned = normal * predicted + lying;
            let left = wrap(next.yaw - prev.yaw - k * turned).abs();
            if possible && left <= 8.0_f64.max(0.25 * off.abs()) && left < remaining {
                best = Some(name);
                remaining = left;
            }
        }
        if let Some(name) = best {
            name
        } else if next.t.saturating_sub(prev.t) > 30000 {
            "gap"
        } else if next.rate.max(prev.rate) * 0.06 >= 0.5 * off.abs() {
            "timing"
        } else {
            "unknown"
        }
    }

    fn refine(&mut self, value: f64) {
        self.fine.push_back(value);
        if self.fine.len() > KEEP {
            self.fine.pop_front();
        }
        let close: Vec<_> = self
            .fine
            .iter()
            .copied()
            .filter(|v| (v / value - 1.0).abs() <= 0.004)
            .collect();
        if close.len() < 3 {
            return;
        }
        let k = median(&close);
        if self.k.is_some_and(|old| (k / old - 1.0).abs() < 0.001) {
            return;
        }
        self.k = Some(k);
        self.obs = vec![k; SETTLED];
        self.dirty = true;
    }

    fn learn(&mut self, p: Pair, ms: i64) {
        if p.counts.abs() < 150.0 || ms > 180000 {
            return;
        }
        if ms <= 60000 {
            self.pairs.push_back(p);
            if self.pairs.len() > 24 {
                self.pairs.pop_front();
            }
        }
        if self.obs.len() >= SETTLED
            && self
                .k
                .is_some_and(|k| wrap(p.turned - k * p.counts).abs() <= 3.0)
        {
            return;
        }
        let mut seen = None;
        if self.obs.len() < SETTLED {
            if ms <= 30000
                && p.counts.abs() >= 0.8 * p.travel
                && (20.0..=160.0).contains(&p.turned.abs())
                && p.counts.signum() == p.turned.signum()
            {
                seen = Some(p.turned / p.counts);
            } else if let Some(k) = self.k {
                let expected = k * p.counts;
                let off = wrap(p.turned - expected);
                if expected.abs() >= 25.0
                    && k * p.travel <= 1440.0
                    && off.abs() <= 3.0_f64.max(0.03 * expected.abs())
                {
                    seen = Some((expected + off) / p.counts);
                }
            }
        }
        if let Some(value) =
            seen.filter(|v| *v > 0.0 && self.k.is_none_or(|k| (v / k - 1.0).abs() <= AGREE))
        {
            self.obs.push(value);
        } else {
            let Some(mut together) = self.solve(if self.k.is_some() { 4 } else { 3 }) else {
                return;
            };
            if let Some(k) = self.k {
                let change = median(&together) / k;
                // Scopes can explain slow turns. Do not lower calibration if
                // even one recent pair still fits the stored sensitivity.
                if (change - 1.0).abs() <= 0.15
                    || (change < 1.0
                        && (together.len() < 8
                            || self.pairs.iter().any(|pair| pair.fitting(k).is_some())))
                {
                    return;
                }
            }
            self.obs = together.split_off(together.len().saturating_sub(KEEP));
            self.fine.clear();
        }
        self.k = Some(median(&self.obs));
        self.dirty = true;
    }

    // Each pair admits a signed turn plus whole revolutions. Require a clear
    // winner across the recent pairs before replacing an established scale.
    fn solve(&self, min: usize) -> Option<Vec<f64>> {
        let mut scores = Vec::new();
        let mut best = (0.0, Vec::new());
        for p in &self.pairs {
            for turn in [0.0, -360.0, 360.0] {
                let k = (p.turned + turn) / p.counts;
                if !(0.004..=0.8).contains(&k) {
                    continue;
                }
                let fits: Vec<_> = self.pairs.iter().filter_map(|row| row.fitting(k)).collect();
                scores.push((k, fits.len()));
                if fits.len() > best.1.len() {
                    best = (k, fits);
                }
            }
        }
        if best.1.len() < min {
            return None;
        }
        let other = scores
            .into_iter()
            .filter(|(k, _)| (k / best.0 - 1.0).abs() > 0.06)
            .map(|(_, n)| n)
            .max()
            .unwrap_or(0);
        (best.1.len() >= other + 2).then_some(best.1)
    }

    /// Count on from the present heading, after which other speeds may apply.
    fn rebase(&mut self) {
        if let Some(yaw) = self.yaw() {
            let base = self.base.as_mut().unwrap();
            base.yaw = yaw;
            base.counts = self.counts;
            base.busy = f64::INFINITY;
        }
    }

    pub fn rescale(&mut self, factor: f64) {
        let Some(k) = self.k.filter(|k| factor > 0.0 && (factor * k).is_finite()) else {
            return;
        };
        self.pairs.clear();
        self.fine.clear();
        self.rebase();
        self.k = Some(k * factor);
        for o in &mut self.obs {
            *o *= factor;
        }
        self.dirty = true;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracking::near;
    use serde_json::json;

    #[test]
    fn quaternion_and_blind_heading() {
        for deg in [-120.0, 37.0, 0.0, 179.5] {
            near(yaw_of(quat_of_yaw(deg)).unwrap(), deg);
        }
        let vertical = std::f64::consts::FRAC_1_SQRT_2;
        assert!(yaw_of([vertical, 0.0, 0.0, vertical]).is_none());
        let mut f = Facing::default();
        assert_eq!(f.doubt(f.counts), 180.0);
        f.shot(10.0, 1000, 0);
        assert!(f.yaw().is_none());
        assert_eq!(f.heading(f.counts), Some(10.0));
        f.turn(40.0, 1500, Mode::Normal, 1.0);
        assert_eq!(f.doubt(f.counts), 5.0);
        f.turn(1960.0, 1700, Mode::Normal, 1.0);
        assert!(f.heading(f.counts).is_none());
        f.shot(100.0, 4000, 0);
        near(f.k.unwrap(), 0.045);
        f.turn(-2000.0, 5000, Mode::Normal, 1.0);
        near(f.yaw().unwrap(), 10.0);
        near(f.doubt(f.counts), 3.0 + 0.08 * 90.0 + 0.012 * 90.0);
        f.reset();
        assert!(f.heading(f.counts).is_none());
        near(f.k.unwrap(), 0.045);
    }

    #[test]
    fn adjusts_late_turns_and_never_learns_during_capture() {
        let mut f = Facing::new(Some(0.05));
        f.turn(100.0, 9000, Mode::Normal, 1.0);
        f.turn(200.0, 9950, Mode::Normal, 1.0);
        f.shot(40.0, 10000, -1);
        near(f.yaw().unwrap(), 50.0);
        let mut f = Facing::default();
        f.shot(0.0, 10000, -1);
        for i in 0..40 {
            f.turn(50.0, 10100 + i * 50, Mode::Normal, 1.0);
        }
        f.shot(90.0, 12050, -1);
        assert!(f.k.is_none());
    }

    #[test]
    fn refines_only_clean_full_rotations_and_rescales_future_turns() {
        for mixed in [true, false] {
            let mut f = Facing::new(Some(0.101));
            f.set_aim(Some(0.5 / 0.669));
            f.shot(10.0, 0, 0);
            for i in 1..=3 {
                f.turn(
                    if i % 2 == 1 { 3600.0 } else { -3600.0 },
                    i * 1000 - 600,
                    Mode::Normal,
                    1.0,
                );
                if mixed {
                    f.turn(30.0, i * 1000 - 400, Mode::Aim, 1.0);
                    f.turn(-30.0, i * 1000 - 300, Mode::Sprint, 1.0);
                }
                f.shot(10.0, i * 1000, 0);
                near(f.k.unwrap(), if i < 3 || mixed { 0.101 } else { 0.1 });
            }
            f.turn(600.0, 4000, Mode::Normal, 1.0);
            let before = f.yaw().unwrap();
            f.rescale(0.5);
            near(f.yaw().unwrap(), before);
            f.turn(600.0, 4200, Mode::Normal, 1.0);
            near(f.yaw().unwrap(), before + f.k.unwrap() * 600.0);
            f.shot(90.0, 4800, 0);
            assert!(f.pairs.is_empty());
            f.clear_calibration();
            assert!(f.fine.is_empty() && f.last_error.is_none());
        }
    }

    #[test]
    fn ambiguous_pairs_resolve_and_slow_replacement_needs_stronger_evidence() {
        let k = 0.0856;
        let mut f = Facing::default();
        for (c, extra) in [
            (1024.0, 1200.0),
            (-1500.0, 900.0),
            (2500.0, 1500.0),
            (-700.0, 800.0),
        ] {
            f.learn(
                Pair {
                    counts: c,
                    travel: c.abs() + 2.0 * extra,
                    turned: wrap(k * c),
                },
                11000,
            );
        }
        near(f.k.unwrap(), k);
        for scale in [0.5, 2.0] {
            let mut f = Facing::new(Some(k));
            let counts = if scale == 0.5 {
                [1500.0, -2000.0, 1700.0, -1400.0]
            } else {
                [500.0, -700.0, 600.0, -450.0]
            };
            for c in counts {
                f.learn(
                    Pair {
                        counts: c,
                        travel: c.abs(),
                        turned: wrap(scale * k * c),
                    },
                    11000,
                );
            }
            near(f.k.unwrap(), if scale == 0.5 { k } else { scale * k });
            for c in [1600.0, -1800.0].into_iter().cycle().take(26) {
                f.learn(
                    Pair {
                        counts: c,
                        travel: c.abs(),
                        turned: wrap(scale * k * c),
                    },
                    11000,
                );
            }
            near(f.k.unwrap(), scale * k);
        }
    }

    #[test]
    fn rate_limit_and_replay_keep_each_sprint_factor() {
        let mut f = Facing::new(Some(0.1));
        f.shot(0.0, 0, 0);
        f.turn(1000.0, 200, Mode::Sprint, 0.8);
        f.turn(1000.0, 250, Mode::Sprint, 0.6);
        near(f.yaw().unwrap(), 42.0 * 0.8 + 21.0 * 0.6);
        f.replay_sprint(150, std::iter::empty(), false, None);
        near(f.yaw().unwrap(), -160.0);
        f.replay_sprint(150, std::iter::empty(), true, None);
        near(f.yaw().unwrap(), 42.0 * 0.8 + 21.0 * 0.6);
    }

    #[test]
    fn turning_speeds_set_by_hand_cover_the_turning_since_the_last_fix() {
        let mut f = Facing::new(Some(0.1));
        f.shot(0.0, 0, 0);
        f.turn(500.0, 1000, Mode::Normal, 1.0);
        f.prone = true;
        f.turn(400.0, 2000, Mode::Normal, 1.0);
        near(f.yaw().unwrap(), 90.0);
        for (settings, yaw, travel) in [
            (json!({"proneTurn":50}), 70.0, 70.0),
            (json!({"normalTurn":120,"proneTurn":50}), 80.0, 80.0),
            (json!({"normalTurn":120}), 108.0, 108.0),
            (json!({"normalTurn":0,"proneTurn":0}), 90.0, 90.0),
        ] {
            f.configure(&settings);
            near(f.yaw().unwrap(), yaw);
            near(f.doubt(f.counts), 3.0 + 0.04 * yaw + 0.012 * travel);
        }
        f.configure(&json!({"proneTurn":50}));
        let turn = f.shot(72.0, 3000, 0).unwrap();
        near(turn.turned, 70.0);
        near(turn.off, 2.0);
    }

    #[test]
    fn aiming_multiplies_the_speed_of_the_stance() {
        // Without known sensitivities aiming turns as usual until it is set.
        for ratio in [Some(0.5 / 0.669), None] {
            let auto = if ratio.is_some() { 0.5 } else { 1.0 };
            let mut f = Facing::new(Some(0.1));
            f.set_aim(ratio);
            f.shot(0.0, 0, 0);
            f.turn(100.0, 1000, Mode::Normal, 1.0);
            f.turn(200.0, 1100, Mode::Aim, 1.0);
            f.prone = true;
            f.turn(300.0, 1200, Mode::Normal, 1.0);
            f.turn(400.0, 1300, Mode::Aim, 1.0);
            for (settings, normal, prone, aim) in [
                (json!({}), 1.0, 1.0, auto),
                (json!({"aimTurn":40}), 1.0, 1.0, 0.4),
                (json!({"proneTurn":30}), 1.0, 0.3, auto),
                (json!({"proneTurn":30,"aimTurn":40}), 1.0, 0.3, 0.4),
                (json!({"normalTurn":110,"aimTurn":100}), 1.1, 1.1, 1.0),
            ] {
                f.configure(&settings);
                let yaw = normal * (10.0 + 20.0 * aim) + prone * (30.0 + 40.0 * aim);
                near(f.yaw().unwrap(), yaw);
                near(f.doubt(f.counts), 3.0 + 0.052 * yaw);
            }
            f.configure(&json!({"proneTurn":30,"aimTurn":40}));
            let before = f.yaw().unwrap();
            f.set_aim(Some(0.8));
            near(f.yaw().unwrap(), before);
            f.turn(100.0, 1400, Mode::Aim, 1.0);
            near(f.yaw().unwrap(), before + 10.0 * 0.3 * 0.4);
        }
    }

    #[test]
    fn causes_of_a_miss_use_the_aiming_speed_set_by_hand() {
        for (mode, actual, why) in [(Mode::Normal, 36.0, "aim"), (Mode::Aim, 120.0, "aim-off")] {
            let mut f = Facing::new(Some(0.08));
            f.configure(&json!({"aimTurn":30}));
            f.shot(0.0, 1000, 0);
            f.turn(1500.0, 3000, mode, 1.0);
            assert_eq!(f.shot(actual, 12000, 0).unwrap().why, Some(why));
        }
    }

    #[test]
    fn a_normal_speed_set_by_hand_stops_measuring_only_once_there_is_a_measurement() {
        let quarter_turns = |f: &mut Facing, from: i64| {
            for i in from..from + 8 {
                f.turn(1000.0, i * 1000 - 600, Mode::Normal, 1.0);
                f.shot(wrap(90.0 * i as f64), i * 1000, 0);
            }
        };
        let mut f = Facing::new(Some(0.0895));
        f.configure(&json!({"normalTurn":105}));
        f.shot(0.0, 0, 0);
        quarter_turns(&mut f, 1);
        near(f.k.unwrap(), 0.0895);
        assert!(!f.dirty);
        f.configure(&json!({"normalTurn":0}));
        quarter_turns(&mut f, 9);
        near(f.k.unwrap(), 0.09);

        let mut f = Facing::default();
        f.configure(&json!({"normalTurn":105}));
        f.shot(0.0, 0, 0);
        quarter_turns(&mut f, 1);
        near(f.k.unwrap(), 0.09);
        f.turn(100.0, 9000, Mode::Normal, 1.0);
        near(f.yaw().unwrap(), wrap(720.0 + 9.45));
    }

    #[test]
    fn prone_turns_set_by_hand_do_not_refine_the_measured_speed() {
        for by_hand in [true, false] {
            let mut f = Facing::new(Some(0.101));
            f.configure(&json!({"proneTurn":if by_hand {100} else {0}}));
            f.prone = true;
            f.shot(10.0, 0, 0);
            for i in 1..=3 {
                f.turn(3600.0, i * 1000 - 600, Mode::Normal, 1.0);
                f.shot(10.0, i * 1000, 0);
            }
            near(f.k.unwrap(), if by_hand { 0.101 } else { 0.1 });
        }
    }

    #[test]
    fn a_sprint_found_later_is_no_longer_counted_as_prone() {
        let mut f = Facing::new(Some(0.1));
        f.configure(&json!({"proneTurn":50}));
        f.shot(0.0, 0, 0);
        f.prone = true;
        f.turn(100.0, 1000, Mode::Normal, 1.0);
        near(f.yaw().unwrap(), 5.0);
        let mut step = f.counts;
        f.replay_sprint(500, [(1100, &mut step)].into_iter(), true, None);
        near(f.yaw().unwrap(), 5.0);
        near(f.counts.0[PRONE].net, 0.0);
        near(f.counts.0[UPRIGHT].net, 50.0);
        near(step.0[UPRIGHT].net, 50.0);
        f.configure(&json!({"proneTurn":20}));
        near(f.yaw().unwrap(), 5.0);
    }

    #[test]
    fn distinguishes_aim_sprint_timing_and_gaps() {
        for (mode, actual, why) in [
            (Mode::Normal, 60.0, "sprint-on"),
            (Mode::Sprint, 120.0, "sprint-off"),
            (Mode::Normal, 120.0 * 0.669 * 0.5 / 0.7, "aim"),
            (Mode::Aim, 120.0, "aim-off"),
            (Mode::Normal, -150.0, "unknown"),
            (Mode::Normal, -150.0, "gap"),
            (Mode::Normal, 160.0, "timing"),
        ] {
            let mut f = Facing::new(Some(0.08));
            f.set_aim(Some(0.5 / 0.7));
            f.shot(0.0, 1000, 0);
            if why == "timing" {
                for t in (11700..=12200).step_by(25) {
                    f.turn(125.0, t, mode, 1.0);
                }
            } else {
                f.turn(1500.0, 3000, mode, 1.0);
            }
            assert_eq!(
                f.shot(actual, if why == "gap" { 60000 } else { 12000 }, 0)
                    .unwrap()
                    .why,
                Some(why)
            );
        }
    }
}
