//! Persistent movement calibration. Individual clean runs can teach one
//! speed. A robust fit over many legs can separate mixed walk/sprint input.
use super::{median, round, Xz};
use serde_json::{json, Value};

pub(super) const WALK: usize = 0;
pub(super) const SPRINT: usize = 1;
pub(super) const CROUCH: f64 = 0.55;
const DEFAULTS: [f64; 2] = [3.0, 6.5];
const MIN: [f64; 2] = [1.2, 4.2];
// Clean walks in recorded raids measured 2.8 to 2.9 m/s. Faster ones held a
// sprint that the keys did not show.
const MAX: [f64; 2] = [3.4, 8.6];
const KEEP: usize = 40;

#[derive(Default, Clone, Copy)]
pub(super) struct Portion {
    pub unit: Xz,
    pub time: f64,
}

#[derive(Clone, Copy)]
struct Row {
    walk: Xz,
    sprint: Xz,
    actual: Xz,
}

impl Row {
    fn predicted(self, [walk, sprint]: [f64; 2]) -> Xz {
        self.walk * walk + self.sprint * sprint
    }
    fn miss(self, v: [f64; 2]) -> f64 {
        (self.predicted(v) - self.actual).length()
    }
}

/// The speeds that can be set by hand, in metres per second.
pub fn speed_range(sprint: bool) -> [f64; 2] {
    if sprint {
        [3.0, 9.0]
    } else {
        [1.0, 6.0]
    }
}

pub(super) struct Learning {
    /// Measured from screenshots, or assumed until there are enough.
    speed: [f64; 2],
    /// Set by the player. Measuring goes on but does not change these.
    manual: [Option<f64>; 2],
    pub scale: f64,
    pub slow_sample: Option<f64>,
    limits: [f64; 2],
    obs: [Vec<f64>; 2],
    ratios: Vec<f64>,
    legs: Vec<Row>,
    dirty: bool,
    ring_dirty: bool,
}

impl Learning {
    pub fn new(saved: &Value) -> Self {
        let positive = |key: &str| saved[key].as_f64().filter(|v| *v > 0.0);
        let walk = positive("walk")
            .filter(|v| *v > DEFAULTS[WALK] * CROUCH || saved["walkConfirmed"] == true)
            .filter(|v| *v <= MAX[WALK] * 1.02);
        let sprint = positive("sprint");
        let mut ratios = saved["ring"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_f64)
            .filter(|v| (0.0..100.0).contains(v))
            .rev()
            .take(KEEP)
            .collect::<Vec<_>>();
        ratios.reverse();
        let mut result = Self {
            speed: [
                walk.unwrap_or(DEFAULTS[WALK]),
                sprint.unwrap_or(DEFAULTS[SPRINT]),
            ],
            manual: [None; 2],
            scale: 1.0,
            slow_sample: None,
            limits: MAX,
            obs: [walk.into_iter().collect(), sprint.into_iter().collect()],
            ratios,
            legs: Vec::new(),
            dirty: false,
            ring_dirty: false,
        };
        result.rescale();
        result
    }

    pub fn set_limit(&mut self, kind: usize, limit: Option<f64>) {
        if let Some(value) = limit.filter(|v| (MIN[kind]..=MAX[kind]).contains(v)) {
            self.limits[kind] = value;
        }
    }

    pub fn configure(&mut self, settings: &Value) {
        self.manual = ["walkSpeed", "sprintSpeed"]
            .map(|key| settings[key].as_f64().filter(|v| v.is_finite() && *v > 0.0));
    }

    pub fn speed(&self, kind: usize) -> f64 {
        self.manual[kind].unwrap_or(self.speed[kind])
    }

    pub fn share(&self, kind: usize) -> f64 {
        if self.obs[kind].is_empty() && self.manual[kind].is_none() {
            0.10
        } else {
            0.07
        }
    }

    pub fn measured(&self) -> Value {
        let value = |kind: usize| (!self.obs[kind].is_empty()).then_some(self.speed[kind]);
        json!({"walk":value(WALK),"sprint":value(SPRINT)})
    }

    pub fn save_into(&mut self, settings: &mut Value) -> bool {
        if !self.dirty && !self.ring_dirty {
            return false;
        }
        if self.dirty || !settings["motion"].is_object() {
            settings["motion"] = self.measured();
            settings["motion"]["walkConfirmed"] = json!(!self.obs[WALK].is_empty());
        }
        settings["motion"]["ring"] = json!(self.ratios);
        self.dirty = false;
        self.ring_dirty = false;
        true
    }

    fn rescale(&mut self) {
        if self.ratios.len() < 10 {
            self.scale = 1.0;
            return;
        }
        let mut sorted = self.ratios.clone();
        sorted.sort_unstable_by(f64::total_cmp);
        self.scale = sorted[sorted.len() * 3 / 4].clamp(0.4, 1.6);
    }

    pub fn record_error(&mut self, err: f64, r0: f64) {
        self.ratios.push(round((err / r0).min(5.0) * 100.0) / 100.0);
        if self.ratios.len() > KEEP {
            self.ratios.remove(0);
        }
        self.rescale();
        self.ring_dirty = true;
    }

    pub fn learn(&mut self, parts: [Portion; 2], actual: Xz, ms: i64) {
        let time = parts[WALK].time + parts[SPRINT].time;
        let distance = actual.length();
        let row = Row {
            walk: parts[WALK].unit,
            sprint: parts[SPRINT].unit,
            actual,
        };
        if ms <= 120000
            && time >= 3.0
            && distance >= 10.0
            && (row.walk + row.sprint).length() >= 0.85 * time
        {
            self.measure_one(row, parts, time, distance);
        }
        if !(3000..=40000).contains(&ms) || time < 2.0 || distance < 5.0 {
            return;
        }
        self.legs.push(row);
        if self.legs.len() > KEEP {
            self.legs.remove(0);
        }
        if self.legs.len() >= 15 {
            self.fit_legs();
        }
    }

    fn measure_one(&mut self, row: Row, parts: [Portion; 2], time: f64, distance: f64) {
        let predicted = row.predicted(self.speed);
        let len = predicted.length();
        if len <= 0.0 || predicted.dot(row.actual) / (len * distance) < 20.0_f64.to_radians().cos()
        {
            return;
        }
        let kind = if parts[SPRINT].time >= 0.9 * time {
            SPRINT
        } else if parts[WALK].time >= 0.9 * time {
            WALK
        } else {
            return;
        };
        let other = 1 - kind;
        let direction = Xz::new(row.actual.x / distance, row.actual.z / distance);
        let along = parts[kind].unit.dot(direction);
        if along <= 0.0 {
            return;
        }
        let seen = (distance - self.speed[other] * parts[other].unit.dot(direction)) / along;
        if !(MIN[kind]..=self.limits[kind] * 1.02).contains(&seen) {
            return;
        }
        if !self.obs[other].is_empty()
            && if kind == SPRINT {
                seen < 1.2 * self.speed[WALK]
            } else {
                seen > self.speed[SPRINT] / 1.2
            }
        {
            return;
        }
        if kind == WALK {
            // One crouch-like sample may simply mean a missed stance change.
            if seen <= DEFAULTS[WALK] * CROUCH
                && self
                    .slow_sample
                    .is_none_or(|v| (seen / v - 1.0).abs() > 0.1)
            {
                self.slow_sample = Some(seen);
                return;
            }
            self.slow_sample = None;
        }
        self.obs[kind].push(seen);
        if self.obs[kind].len() > 7 {
            self.obs[kind].remove(0);
        }
        self.speed[kind] = median(&self.obs[kind]);
        self.dirty = true;
    }

    fn fit_legs(&mut self) {
        let walk = self.legs.iter().map(|r| r.walk.length()).sum::<f64>();
        let sprint = self.legs.iter().map(|r| r.sprint.length()).sum::<f64>();
        let only = if sprint < 0.1 * (walk + sprint) {
            Some(WALK)
        } else if walk < 0.1 * (walk + sprint) {
            Some(SPRINT)
        } else {
            None
        };
        let mut rows = self.legs.clone();
        let Some(mut solution) = self.fit(&rows, only) else {
            return;
        };
        for _ in 0..2 {
            rows.sort_by(|a, b| a.miss(solution).total_cmp(&b.miss(solution)));
            rows.truncate((rows.len() * 4).div_ceil(5));
            let Some(next) = self.fit(&rows, only) else {
                return;
            };
            solution = next;
        }
        if solution[SPRINT] < solution[WALK] * 1.2
            || solution
                .iter()
                .enumerate()
                .any(|(i, v)| !(MIN[i]..=self.limits[i] * 1.02).contains(v))
        {
            return;
        }
        let mean = |v| self.legs.iter().map(|r| r.miss(v)).sum::<f64>() / self.legs.len() as f64;
        if mean(solution) > 0.8 * mean(self.speed) {
            return;
        }
        for (i, speed) in solution.into_iter().enumerate() {
            if only.is_none_or(|kind| kind == i) {
                self.speed[i] = speed;
                self.obs[i] = vec![speed];
            }
        }
        self.dirty = true;
    }

    fn fit(&self, rows: &[Row], only: Option<usize>) -> Option<[f64; 2]> {
        let (mut a, mut b, mut c, mut p, mut q) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for r in rows {
            a += r.walk.dot(r.walk);
            b += r.walk.dot(r.sprint);
            c += r.sprint.dot(r.sprint);
            p += r.walk.dot(r.actual);
            q += r.sprint.dot(r.actual);
        }
        if only == Some(WALK) {
            return (a > 0.0).then(|| [(p - b * self.speed[SPRINT]) / a, self.speed[SPRINT]]);
        }
        if only == Some(SPRINT) {
            return (c > 0.0).then(|| [self.speed[WALK], (q - b * self.speed[WALK]) / c]);
        }
        let det = a * c - b * b;
        (det > 1e-6 * a * c).then(|| [(p * c - q * b) / det, (q * a - p * b) / det])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracking::near;

    #[test]
    fn fits_mixed_paces_only_after_fifteen_legs_rejecting_outliers_and_singular_fits() {
        let mut l = Learning::new(&Value::Null);
        let mut singular = Learning::new(&json!({"walk":2.1,"sprint":6.8}));
        for i in 0..18 {
            let (s, c) = (i as f64 * 50.0).to_radians().sin_cos();
            let direction = Xz::new(s, c);
            let portion = |time| Portion {
                unit: direction * time,
                time,
            };
            let walk = 3.0 + (i % 4) as f64;
            let sprint = 2.0 + (i % 3) as f64;
            let distance = (2.0 * walk + 7.0 * sprint) * if i == 6 { 0.4 } else { 1.0 };
            l.learn(
                [portion(walk), portion(sprint)],
                direction * distance,
                ((walk + sprint) * 1000.0) as i64,
            );
            singular.learn([portion(4.0), portion(3.0)], direction * 29.0, 7000);
            if i < 14 {
                assert_eq!(l.measured(), json!({"walk":null,"sprint":null}));
            }
        }
        near(l.speed[WALK], 2.0);
        near(l.speed[SPRINT], 7.0);
        assert_eq!(singular.speed, [2.1, 6.8]);
    }

    #[test]
    fn a_missed_sprint_cannot_raise_the_walking_speed_and_old_ones_are_dropped() {
        let saved = json!({"walk":4.39,"sprint":6.08,"walkConfirmed":true});
        let mut l = Learning::new(&saved);
        assert_eq!([l.speed(WALK), l.speed(SPRINT)], [3.0, 6.08]);
        let mut walk = |speed: f64| {
            let unit = Xz::new(0.0, 8.0);
            let parts = [Portion { unit, time: 8.0 }, Portion::default()];
            l.learn(parts, unit * speed, 8000);
            l.speed(WALK)
        };
        assert_eq!(walk(4.4), 3.0);
        near(walk(2.8), 2.8);
    }

    #[test]
    fn speeds_set_by_hand_hold_while_measuring_goes_on() {
        let mut l = Learning::new(&Value::Null);
        l.configure(&json!({"walkSpeed":2.5,"sprintSpeed":0}));
        assert_eq!([l.speed(WALK), l.speed(SPRINT)], [2.5, 6.5]);
        let unit = Xz::new(0.0, 8.0);
        let parts = [Portion { unit, time: 8.0 }, Portion::default()];
        l.learn(parts, unit * 2.9, 8000);
        assert_eq!(l.speed(WALK), 2.5);
        l.configure(&json!({"walkSpeed":0}));
        near(l.speed(WALK), 2.9);
    }

    #[test]
    fn ring_is_bounded_and_round_trips_alongside_measured_speeds() {
        let mut l = Learning::new(&json!({"walk":3.0}));
        for _ in 0..9 {
            l.record_error(0.0, 5.0);
        }
        assert_eq!(l.scale, 1.0);
        l.record_error(0.0, 5.0);
        assert_eq!(l.scale, 0.4);
        for _ in 0..45 {
            l.record_error(100.0, 5.0);
        }
        assert_eq!(l.scale, 1.6);
        let mut settings = json!({"motion":{"walk":3.0}});
        assert!(l.save_into(&mut settings));
        assert!(!l.save_into(&mut settings));
        let other = Learning::new(&settings["motion"]);
        assert_eq!(other.scale, l.scale);
        assert_eq!(other.ratios.len(), 40);
        assert_eq!(other.measured(), l.measured());
    }
}
