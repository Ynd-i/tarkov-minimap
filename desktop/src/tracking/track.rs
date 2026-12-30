use super::{round, Fix, Xz};
use serde::{Serialize, Serializer};

const MAX_POINTS: usize = 6000;
const TRUST_METRES: f64 = 12.0;

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Point {
    pub x: f64,
    pub z: f64,
    pub y: Option<f64>,
    pub t: i64,
    pub slack: f64,
    pub real: bool,
}

impl From<Fix> for Point {
    fn from(f: Fix) -> Self {
        Self {
            x: f.x,
            z: f.z,
            y: f.y.is_finite().then_some(f.y),
            t: f.t,
            slack: 0.0,
            real: true,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Leg {
    pub t0: i64,
    pub t1: i64,
    pub err: f64,
    pub len: f64,
    pub trusted: bool,
    pub watched: bool,
    pub points: Vec<Point>,
    #[serde(serialize_with = "serialize_path")]
    pub path: Vec<[f64; 2]>,
}

fn serialize_path<S: Serializer>(values: &[[f64; 2]], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(values.iter().map(|&[x, z]| Xz::new(x, z)))
}

impl Leg {
    pub fn at(&self, t: i64) -> Option<&Point> {
        if t < self.t0 || t > self.t1 {
            return None;
        }
        let count = self.points.iter().take_while(|p| p.t <= t).count();
        let p = self.points.get(count.saturating_sub(1))?;
        // At rest before the next fix, prefer that exact position.
        if !p.real && count + 1 == self.points.len() {
            self.points.last()
        } else {
            Some(p)
        }
    }

    pub fn extend_trail(&self, trail: &mut Vec<[f64; 2]>) {
        let start = if trail.is_empty() {
            self.path.len().saturating_sub(1)
        } else {
            0
        };
        extend_trail(trail, &self.path[start..]);
    }
}

pub(super) struct Look {
    pub off: f64,
    pub a0: f64,
    pub a1: f64,
}

struct Sample {
    pos: Xz,
    t: i64,
    distance: f64,
    travel: f64,
}

#[derive(Default)]
pub(super) struct Track {
    start: Option<Fix>,
    samples: Vec<Sample>,
}

impl Track {
    pub fn start(&mut self, fix: Fix) {
        self.start = Some(fix);
        self.samples.clear();
    }

    pub fn add(&mut self, pos: Xz, t: i64, travel: f64) {
        let Some(start) = self.start.filter(|start| t >= start.t) else {
            return;
        };
        let (last, distance) = self
            .samples
            .last()
            .map_or((start.position(), 0.0), |p| (p.pos, p.distance));
        self.samples.push(Sample {
            pos,
            t,
            travel,
            distance: distance + (pos - last).length(),
        });
        if self.samples.len() > MAX_POINTS {
            *self = Self::default();
        }
    }

    pub fn close(&mut self, end: Fix, watched: bool, look: Option<Look>) -> Leg {
        let old = self.start.replace(end);
        let Some(start) = old.filter(|p| p.t < end.t) else {
            self.samples.clear();
            return Leg {
                t0: end.t,
                t1: end.t,
                err: 0.0,
                len: 0.0,
                trusted: true,
                watched: false,
                points: vec![end.into()],
                path: vec![end.position().point()],
            };
        };
        self.samples.retain(|p| p.t <= end.t);
        let (last, len) = self
            .samples
            .last()
            .map_or((start.position(), 0.0), |p| (p.pos, p.distance));
        let error = end.position() - last;
        let err = error.length();
        let mut points = Vec::with_capacity(self.samples.len() + 2);
        let first = Point::from(start);
        let final_point = Point::from(end);
        points.push(first);
        for p in &self.samples {
            let time = p.t.saturating_sub(start.t) as f64 / end.t.saturating_sub(start.t) as f64;
            let share = if len > 0.5 { p.distance / len } else { time };
            let pos = p.pos + error * share;
            let y = match (first.y, final_point.y) {
                (Some(a), Some(b)) => Some(a + (b - a) * time),
                (a, b) => b.or(a),
            };
            points.push(Point {
                x: pos.x,
                z: pos.z,
                y,
                t: p.t,
                slack: 0.5 + err * share.min(1.0 - share),
                real: false,
            });
        }
        points.push(final_point);
        // Heading drift improves the rendered path. Quest evidence keeps only
        // the distance-weighted correction and its own uncertainty.
        let path =
            if let Some(look) = look.filter(|l| len > 0.5 && l.a1 > l.a0 && l.off.is_finite()) {
                self.correct_heading(start.position(), end.position(), len, look)
            } else {
                points.iter().map(|p| [p.x, p.z]).collect()
            };
        self.samples.clear();
        Leg {
            t0: start.t,
            t1: end.t,
            err,
            len,
            trusted: err <= TRUST_METRES,
            watched,
            points,
            path,
        }
    }

    fn correct_heading(&self, start: Xz, end: Xz, len: f64, look: Look) -> Vec<[f64; 2]> {
        let mut path = Vec::with_capacity(self.samples.len() + 2);
        path.push(start.point());
        let mut prev = start;
        let mut pos = start;
        for p in &self.samples {
            let f = ((p.travel - look.a0) / (look.a1 - look.a0)).clamp(0.0, 1.0);
            let (sin, cos) = (look.off * f).to_radians().sin_cos();
            let delta = p.pos - prev;
            pos = pos + (delta * cos - delta.normal() * sin);
            path.push(pos.point());
            prev = p.pos;
        }
        let rest = end - pos;
        for (pt, sample) in path[1..].iter_mut().zip(&self.samples) {
            *pt = (Xz::new(pt[0], pt[1]) + rest * (sample.distance / len)).point();
        }
        path.push(end.point());
        path
    }
}

fn thin(points: &[[f64; 2]], tolerance: f64) -> Vec<[f64; 2]> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let end = points.len() - 1;
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[end] = true;
    let mut pending = vec![(0, end)];
    while let Some((a, b)) = pending.pop() {
        let start = Xz::new(points[a][0], points[a][1]);
        let delta = Xz::new(points[b][0], points[b][1]) - start;
        let length2 = delta.dot(delta);
        let mut far = tolerance;
        let mut split = None;
        for (i, &[x, z]) in points.iter().enumerate().take(b).skip(a + 1) {
            let p = Xz::new(x, z);
            let t = if length2 > 0.0 {
                ((p - start).dot(delta) / length2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let off = (start + delta * t - p).length();
            if off > far {
                split = Some(i);
                far = off;
            }
        }
        if let Some(i) = split {
            keep[i] = true;
            pending.extend([(a, i), (i, b)]);
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(&p, keep)| keep.then_some(p))
        .collect()
}

pub fn extend_trail(trail: &mut Vec<[f64; 2]>, points: &[[f64; 2]]) {
    for point in thin(points, 0.4) {
        let rounded = point.map(|v| round(v * 100.0) / 100.0);
        if trail.last() != Some(&rounded) {
            trail.push(rounded);
        }
    }
    if trail.len() > MAX_POINTS {
        trail.drain(..trail.len() - MAX_POINTS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracking::near;

    #[test]
    fn corrects_by_distance_interpolates_height_and_uses_real_stationary_end() {
        let mut tr = Track::default();
        tr.start(Fix {
            y: 10.0,
            ..Fix::default()
        });
        for i in 1..=100 {
            tr.add(Xz::new(i as f64, 0.0), i * 100, 0.0);
        }
        tr.add(Xz::new(110.0, 0.0), 15000, 0.0);
        let leg = tr.close(
            Fix {
                x: 100.0,
                y: 12.0,
                z: 10.0,
                t: 12000,
            },
            true,
            None,
        );
        assert!(leg.trusted && leg.watched);
        assert_eq!(leg.points.len(), 102);
        assert_eq!(leg.err, 10.0);
        let mid = leg.at(5000).unwrap();
        near(mid.x, 50.0);
        near(mid.z, 5.0);
        near(mid.y.unwrap(), 10.0 + 5.0 / 6.0);
        near(mid.slack, 5.5);
        assert!(leg.at(11000).unwrap().real);
        assert!(leg.at(13000).is_none());
        let leg = tr.close(
            Fix {
                x: 140.0,
                t: 14000,
                ..Fix::default()
            },
            true,
            None,
        );
        assert!(!leg.trusted);
        assert_eq!(leg.points.len(), 2);
    }

    #[test]
    fn removes_facing_drift_from_trail_only() {
        let mut tr = Track::default();
        tr.start(Fix::default());
        let mut real = Xz::default();
        let mut estimated = real;
        let mut expected = vec![real];
        for i in 1..=400 {
            let f = i as f64 / 400.0;
            let (s, c) = (f * 150.0).to_radians().sin_cos();
            real = real + Xz::new(s, c) * 0.5;
            expected.push(real);
            let (s, c) = (f * 110.0).to_radians().sin_cos();
            estimated = estimated + Xz::new(s, c) * 0.5;
            tr.add(estimated, i * 100, 1000.0 + 500.0 * f);
        }
        let leg = tr.close(
            Fix {
                x: real.x,
                z: real.z,
                y: 0.0,
                t: 40000,
            },
            true,
            Some(Look {
                off: 40.0,
                a0: 1000.0,
                a1: 1500.0,
            }),
        );
        for (&[x, z], p) in leg.path.iter().zip(expected) {
            near(x, p.x);
            near(z, p.z);
        }
        assert!((leg.points[200].x - leg.path[200][0]).abs() > 1.0);
        let mut trail = vec![];
        leg.extend_trail(&mut trail);
        assert_eq!(trail.len(), 1);
        assert_eq!(serde_json::to_value(&leg).unwrap()["path"][0]["x"], 0.0);
    }

    #[test]
    fn thinning_preserves_double_backs_and_bounds_path_memory() {
        let path = [[0.0, 0.0], [50.0, 0.0], [0.0, 0.0]];
        assert_eq!(thin(&path, 0.4), path);
        let mut tr = Track::default();
        tr.start(Fix::default());
        for i in 0..=MAX_POINTS {
            tr.add(Xz::new(i as f64, 0.0), i as i64, 0.0);
        }
        assert_eq!(
            tr.close(
                Fix {
                    t: 9999,
                    ..Fix::default()
                },
                true,
                None
            )
            .points
            .len(),
            1
        );
        let mut trail = vec![[1.0, 0.0]; MAX_POINTS];
        extend_trail(&mut trail, &[[-1.125, 0.0], [-1.12, 0.0]]);
        assert_eq!(trail.last().unwrap(), &[-1.12, 0.0]);
        assert_eq!(trail.len(), MAX_POINTS);
    }
}
