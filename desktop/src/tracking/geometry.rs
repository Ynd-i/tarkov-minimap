//! Intersect the local mesh with a standing player's vertical span. Motion
//! uses a small sliding window, while the optional drawing uses its own query.
use super::{
    low_prop::{self, PropExit},
    overhead::{self, OverheadExit},
    round,
    tgeo::{Triangles, Vertex},
    Fix, Xz,
};
use std::collections::HashSet;
use std::io;
use std::sync::Arc;

pub(super) const R: f64 = 0.30;
pub(super) const LOW: f64 = 0.45;
pub(super) const HIGH: f64 = 1.65;
pub(super) const STEEP: f64 = 0.30;
pub(super) const EPS: f64 = 1e-8;
pub(super) const SIDE_TOLERANCE: f64 = 0.001;
const GRAZE: f64 = 1e-9;
const MAX_ADJUSTMENT: f64 = 1.5;
const REACH: f64 = 2.0 * R;

#[derive(Clone, Copy)]
pub(super) struct Surface {
    pub a: Vertex,
    pub u: Vertex,
    pub v: Vertex,
    pub normal: Vertex,
}

impl Surface {
    pub fn new([a, b, c]: [Vertex; 3]) -> Self {
        let u = b - a;
        let v = c - a;
        let normal = Vertex::new(
            u.y * v.pos.z - u.pos.z * v.y,
            u.pos.z * v.pos.x - u.pos.x * v.pos.z,
            u.pos.x * v.y - u.y * v.pos.x,
        );
        Self { a, u, v, normal }
    }

    pub fn area_squared(self) -> f64 {
        let n = self.normal;
        n.pos.x * n.pos.x + n.y * n.y + n.pos.z * n.pos.z
    }

    pub fn barycentric(&self, p: Xz) -> [f64; 2] {
        let d = p - self.a.pos;
        [
            self.v.pos.cross(d) / self.normal.y,
            d.cross(self.u.pos) / self.normal.y,
        ]
    }

    pub fn height(&self, s: f64, t: f64) -> f64 {
        self.a.y + s * self.u.y + t * self.v.y
    }

    pub fn floor_at(&self, p: Xz) -> Option<f64> {
        let area = self.area_squared();
        if area == 0.0 || self.normal.y * self.normal.y < 0.5 * area {
            return None;
        }
        let [s, t] = self.barycentric(p);
        (s >= -EPS && t >= -EPS && s + t <= 1.0 + EPS).then(|| self.height(s, t))
    }
}

struct CameraFloors {
    nearest: f64,
    upward: Option<f64>,
}

fn camera_floors(index: &mut impl Triangles, fix: Fix) -> io::Result<Option<CameraFloors>> {
    let p = fix.position();
    let mut nearest = None;
    let mut upward = None;
    index.query(p, 0.0, |f| {
        let surface = Surface::new(f.points);
        let Some(y) = surface
            .floor_at(p)
            .filter(|y| (fix.y - 1.95..=fix.y - 0.15).contains(y))
        else {
            return;
        };
        if nearest.is_none_or(|old| y > old) {
            nearest = Some(y);
        }
        if surface.normal.y > 0.0 && upward.is_none_or(|old| y > old) {
            upward = Some(y);
        }
    })?;
    Ok(nearest.map(|nearest| CameraFloors { nearest, upward }))
}

pub(super) fn camera_floor(index: &mut impl Triangles, fix: Fix) -> io::Result<Option<f64>> {
    Ok(camera_floors(index, fix)?.map(|f| f.upward.unwrap_or(f.nearest)))
}

// Stream clipped edges to either the movement window or the drawing sink.
// Join both cuts too, so leaning walls and low rails retain their thickness.
fn slice(
    index: &mut impl Triangles,
    y: f64,
    center: Xz,
    radius: f64,
    mut emit: impl FnMut(Xz, Xz),
) -> io::Result<bool> {
    let low = y + LOW;
    let high = y + HIGH;
    let mut floor = false;
    index.query(center, radius, |face| {
        let [a, b, c] = face.points;
        let min = a.y.min(b.y).min(c.y);
        let max = a.y.max(b.y).max(c.y);
        if min >= high || max < y - 1.0 || (floor && max <= low) {
            return;
        }
        let surface = Surface::new(face.points);
        let n = surface.normal;
        let area = surface.area_squared();
        if area == 0.0 {
            return;
        }
        if !floor {
            floor = surface
                .floor_at(center)
                .is_some_and(|h| h >= y - 1.0 && h <= y + 0.25);
        }
        if max <= low || n.y * n.y > STEEP * STEEP * area {
            return;
        }
        let mut points = [Xz::default(); 6];
        let mut count = 0;
        for (start, end) in [(a, b), (b, c), (c, a)] {
            if (start.y < low && end.y < low) || (start.y > high && end.y > high) {
                continue;
            }
            let intersect = |h: f64| {
                let t = ((if h < low { low } else { high }) - start.y) / (end.y - start.y);
                start.pos + (end.pos - start.pos) * t
            };
            points[count] = if (low..=high).contains(&start.y) {
                start.pos
            } else {
                intersect(start.y)
            };
            count += 1;
            if end.y < low || end.y > high {
                points[count] = intersect(end.y);
                count += 1;
            }
        }
        let points = &points[..count];
        if points.is_empty() {
            return;
        }
        if n.y == 0.0 {
            let axis = |v: Xz| {
                if n.pos.x.abs() > n.pos.z.abs() {
                    v.z
                } else {
                    v.x
                }
            };
            let mut first = points[0];
            let mut last = first;
            for &p in points {
                if axis(p) < axis(first) {
                    first = p;
                }
                if axis(p) > axis(last) {
                    last = p;
                }
            }
            emit(first, last);
        } else {
            let mut previous = points[count - 1];
            for &p in points {
                emit(previous, p);
                previous = p;
            }
        }
    })?;
    Ok(floor)
}

#[derive(Clone, Copy)]
struct Line {
    a: Xz,
    b: Xz,
    tangent: Xz,
    length: f64,
    min: Xz,
    max: Xz,
}

impl Line {
    fn new(a: Xz, b: Xz) -> Option<Self> {
        let d = b - a;
        let length = d.length();
        if length < EPS {
            return None;
        }
        Some(Self {
            a,
            b,
            length,
            tangent: Xz::new(d.x / length, d.z / length),
            min: Xz::new(a.x.min(b.x) - R, a.z.min(b.z) - R),
            max: Xz::new(a.x.max(b.x) + R, a.z.max(b.z) + R),
        })
    }

    fn gap(self, p: Xz) -> Xz {
        let d = p - self.a;
        d - self.tangent * d.dot(self.tangent).clamp(0.0, self.length)
    }

    fn inside(self, p: Xz) -> bool {
        let gap = self.gap(p);
        gap.dot(gap) < (R - EPS) * (R - EPS)
    }
}

// Sweep a disc against both long sides and rounded ends, sliding along
// each contact's tangent. Never push a true fix out of an overlapping wall.
fn sweep(lines: &[Line], mut p: Xz, mut d: Xz) -> Option<Xz> {
    let mut blocked = false;
    for _ in 0..6 {
        let speed2 = d.dot(d);
        if speed2 < EPS * EPS {
            break;
        }
        let end = p + d;
        let min = Xz::new(p.x.min(end.x), p.z.min(end.z));
        let max = Xz::new(p.x.max(end.x), p.z.max(end.z));
        let mut first = 1.0;
        let mut normal = Xz::default();
        for line in lines {
            if line.max.x < min.x
                || line.min.x > max.x
                || line.max.z < min.z
                || line.min.z > max.z
                || line.inside(p)
            {
                continue;
            }
            let tangent = line.tangent;
            let side = tangent.cross(p - line.a);
            let across = tangent.cross(d);
            if side.abs() >= R - EPS && across * side.signum() < -EPS {
                let t = ((side.signum() * R - side) / across).max(0.0);
                if t < first {
                    let along = (p + d * t - line.a).dot(tangent);
                    if (0.0..=line.length).contains(&along) {
                        first = t;
                        normal = tangent.normal();
                    }
                }
            }
            for (endpoint, last) in [(line.a, false), (line.b, true)] {
                let rel = p - endpoint;
                let b = rel.dot(d);
                if b >= -EPS * R {
                    continue;
                }
                let det = b * b - speed2 * (rel.dot(rel) - R * R);
                if det <= speed2 * (2.0 * R - GRAZE) * GRAZE {
                    continue;
                }
                let t = ((-b - det.sqrt()) / speed2).max(0.0);
                if t >= first {
                    continue;
                }
                let hit = rel + d * t;
                let along = hit.dot(tangent);
                if (last && along < 0.0) || (!last && along > 0.0) {
                    continue;
                }
                first = t;
                let distance = hit.length();
                normal = Xz::new(hit.x / distance, hit.z / distance);
            }
        }
        if first == 1.0 {
            return blocked.then_some(p + d);
        }
        blocked = true;
        p = p + d * first;
        d = (d - normal * normal.dot(d)) * (1.0 - first);
    }
    blocked.then_some(p)
}

struct Window {
    center: Xz,
    radius: f64,
    lines: Arc<[Line]>,
    floor: bool,
}

impl Window {
    fn read(index: &mut impl Triangles, y: f64, center: Xz, reach: f64) -> io::Result<Self> {
        let mut lines = Vec::new();
        let radius = reach + 3.0;
        let floor = slice(index, y, center, radius, |a, b| {
            if let Some(line) = Line::new(a, b) {
                lines.push(line);
            }
        })?;
        Ok(Self {
            center,
            radius,
            lines: lines.into(),
            floor,
        })
    }

    fn constrain(
        &mut self,
        index: &mut impl Triangles,
        y: f64,
        pos: Xz,
        delta: Xz,
    ) -> io::Result<Option<Xz>> {
        if delta == Xz::default() {
            return Ok(None);
        }
        let reach = delta.length() + R;
        let rel = pos - self.center;
        if rel.x.abs().max(rel.z.abs()) + reach > self.radius {
            *self = Self::read(index, y, pos, reach)?;
        }
        Ok(sweep(&self.lines, pos, delta))
    }
}

struct Projection {
    ds: Xz,
    dt: Xz,
    s: f64,
    t: f64,
    h: f64,
    uy: f64,
    vy: f64,
    floor: bool,
}

#[derive(Default)]
struct Span {
    lo: f64,
    hi: f64,
}

impl Span {
    fn clip(&mut self, start: f64, delta: f64) -> bool {
        if delta > 0.0 {
            self.lo = self.lo.max(-start / delta);
        } else if delta < 0.0 {
            self.hi = self.hi.min(-start / delta);
        } else if start < 0.0 {
            return false;
        }
        self.lo <= self.hi
    }
}

// Clip each projected triangle to the whole movement segment. An unsupported
// gap between two samples is enough to rule out the departure.
fn supported(faces: &[Projection], p: Xz, d: Xz) -> bool {
    let mut spans = Vec::new();
    for f in faces {
        let s = f.ds.dot(p);
        let t = f.dt.dot(p);
        let ds = f.ds.dot(d);
        let dt = f.dt.dot(d);
        let mut span = Span { lo: 0.0, hi: 1.0 };
        if !span.clip(f.s + s + EPS, ds)
            || !span.clip(f.t + t + EPS, dt)
            || !span.clip(1.0 + EPS - f.s - s - f.t - t, -ds - dt)
        {
            continue;
        }
        let h = f.h + s * f.uy + t * f.vy;
        let dh = ds * f.uy + dt * f.vy;
        let a = h + span.lo * dh;
        let b = h + span.hi * dh;
        if a.max(b) >= LOW && a.min(b) <= HIGH {
            return false;
        }
        if f.floor && span.clip(h + 1.0, dh) && span.clip(0.25 - h, -dh) {
            spans.push(span);
        }
    }
    spans.sort_by(|a, b| a.lo.total_cmp(&b.lo));
    let mut end = 0.0_f64;
    for span in spans {
        if span.lo > end + EPS {
            return false;
        }
        end = end.max(span.hi);
    }
    end >= 1.0 - EPS
}

fn outward(lines: &[Line], p: Xz, d: Xz) -> bool {
    let length = d.length();
    for line in lines {
        if !line.inside(p) {
            continue;
        }
        let gap = line.gap(p);
        let distance = gap.length();
        if distance <= SIDE_TOLERANCE || gap.dot(d) < -EPS * distance * length {
            return false;
        }
    }
    true
}

enum Departure {
    Overlap {
        start: Xz,
        lines: Arc<[Line]>,
        faces: Vec<Projection>,
    },
    Prop(PropExit),
    Overhead(OverheadExit),
}

impl Departure {
    fn prepare(
        index: &mut impl Triangles,
        y: f64,
        start: Xz,
        lines: Arc<[Line]>,
    ) -> io::Result<Option<Self>> {
        let mut first = f64::INFINITY;
        let mut inside = false;
        let mut seed = None;
        let mut ambiguous = false;
        let mut faces = Vec::new();
        index.query(start, REACH, |face| {
            let [a, b, c] = face.points;
            if a.y.max(b.y).max(c.y) < y - 1.0 {
                return;
            }
            let Surface { u, v, normal, .. } = Surface::new(face.points);
            let ny = normal.y;
            if ny == 0.0 {
                return;
            }
            let ds = Xz::new(-v.pos.z / ny, v.pos.x / ny);
            let dt = Xz::new(u.pos.z / ny, -u.pos.x / ny);
            let s = ds.dot(start - a.pos);
            let t = dt.dot(start - a.pos);
            let h = a.y - y + s * u.y + t * v.y;
            if s >= -EPS && t >= -EPS && s + t <= 1.0 + EPS && h >= LOW {
                if h < first - EPS {
                    first = h;
                    inside = ny > 0.0;
                    seed = Some(a);
                    ambiguous = false;
                } else if h <= first + EPS && (!inside || ny < 0.0) {
                    ambiguous = true;
                }
            }
            if a.y.min(b.y).min(c.y) > y + HIGH {
                return;
            }
            faces.push(Projection {
                ds,
                dt,
                s,
                t,
                h,
                uy: u.y,
                vy: v.y,
                floor: ny * ny >= normal.pos.dot(normal.pos),
            });
        })?;
        if inside || first <= HIGH {
            if ambiguous || first >= HIGH {
                return Ok(None);
            }
            let Some(seed) = seed else {
                return Ok(None);
            };
            let origin = Vertex { pos: start, y };
            return Ok(if inside {
                low_prop::detect(index, origin, seed, REACH)?.map(Self::Prop)
            } else {
                overhead::detect(index, origin, seed, REACH)?.map(Self::Overhead)
            });
        }
        Ok(
            outward(&lines, start, Xz::default()).then_some(Self::Overlap {
                start,
                lines,
                faces,
            }),
        )
    }

    /// Some(false) is still safely leaving. None means this attempt failed.
    fn clear(&self, p: Xz, d: Xz) -> Option<bool> {
        match self {
            Self::Prop(prop) => prop.clear(p, d),
            Self::Overhead(edge) => edge.clear(p, d),
            Self::Overlap {
                start,
                lines,
                faces,
            } => {
                if !outward(lines, p, d)
                    || sweep(lines, p, d).is_some()
                    || !supported(faces, p - *start, d)
                {
                    return None;
                }
                Some(!lines.iter().any(|line| line.inside(p + d)))
            }
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub(super) struct Assist {
    pub offset: Xz,
    pub contact: bool,
    pub blocked: bool,
    pub done: bool,
    pub releasing: bool,
    pub pending: Option<bool>,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Guidance {
    pub previous: Option<Assist>,
    pub length: f64,
    pub doubt: f64,
    pub blind: bool,
    pub jumping: bool,
}

pub(super) struct Guide {
    pub floor: f64,
    window: Window,
    departure: Option<Departure>,
}

impl Guide {
    pub fn start(index: &mut impl Triangles, fix: Fix, photo: bool) -> io::Result<Option<Self>> {
        let p = fix.position();
        if !photo {
            return Self::at_floor(index, p, fix.y);
        }
        let Some(floors) = camera_floors(index, fix)? else {
            return Ok(None);
        };
        // Keep any usable nearest plane, regardless of winding. A lower
        // plane is valid only when it proves an exit from under the lip.
        if let Some(guide) = Self::at_floor(index, p, floors.nearest)? {
            return Ok(Some(guide));
        }
        let Some(ground) = floors.upward else {
            return Ok(None);
        };
        let gap = floors.nearest - ground;
        if gap <= 2.0 * LOW || gap >= HIGH {
            return Ok(None);
        }
        Ok(Self::at_floor(index, p, ground)?
            .filter(|guide| matches!(guide.departure, Some(Departure::Overhead(_)))))
    }

    fn at_floor(index: &mut impl Triangles, p: Xz, floor: f64) -> io::Result<Option<Self>> {
        let window = Window::read(index, floor, p, R)?;
        if !window.floor {
            return Ok(None);
        }
        let departure = if window.lines.iter().any(|line| line.inside(p)) {
            let Some(departure) = Departure::prepare(index, floor, p, window.lines.clone())? else {
                return Ok(None);
            };
            Some(departure)
        } else {
            None
        };
        Ok(Some(Self {
            floor,
            window,
            departure,
        }))
    }

    pub fn pending(&self) -> bool {
        self.departure.is_some()
    }

    pub fn step(
        &mut self,
        index: &mut impl Triangles,
        pos: Xz,
        delta: Xz,
        ctx: Guidance,
    ) -> io::Result<Option<Assist>> {
        let prev = ctx.previous.unwrap_or_default();
        if prev.done {
            return Ok(ctx.previous);
        }
        let distance = delta.length();
        let certain = !ctx.jumping && !ctx.blind && ctx.doubt < MAX_ADJUSTMENT;
        if let Some(exit) = self
            .departure
            .as_ref()
            .filter(|_| prev.pending != Some(false))
        {
            let left = REACH - ctx.length - distance;
            if certain && left >= -1e-12 {
                if let Some(ready) = exit.clear(pos, delta) {
                    if ready || left > 1e-12 {
                        return Ok(Some(Assist {
                            pending: Some(!ready),
                            ..Assist::default()
                        }));
                    }
                }
            }
            return Ok(Some(Assist {
                done: true,
                ..Assist::default()
            }));
        }
        let pending = prev.pending;
        if !prev.releasing && certain {
            match self
                .window
                .constrain(index, self.floor, pos + prev.offset, delta)?
            {
                None => {
                    return Ok(ctx.previous.map(|old| Assist {
                        blocked: false,
                        ..old
                    }))
                }
                Some(end) => {
                    let offset = end - (pos + delta);
                    if offset.length() <= MAX_ADJUSTMENT {
                        return Ok(Some(Assist {
                            offset,
                            pending,
                            contact: true,
                            blocked: true,
                            ..Assist::default()
                        }));
                    }
                }
            }
        }
        // Release at most one metre of accumulated offset per metre moved.
        let gap = prev.offset.length();
        if gap <= distance {
            Ok(Some(Assist {
                pending,
                done: true,
                contact: prev.contact,
                ..Assist::default()
            }))
        } else {
            Ok(Some(Assist {
                pending,
                offset: prev.offset * (1.0 - distance / gap),
                contact: true,
                releasing: true,
                ..Assist::default()
            }))
        }
    }
}

pub(super) fn outlines(
    index: &mut impl Triangles,
    y: f64,
    center: Xz,
    radius: f64,
) -> io::Result<Vec<[f64; 4]>> {
    const LIMIT: usize = 4096;
    if !center.x.is_finite() || !center.z.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return Ok(vec![]);
    }
    let radius = radius.min(32.0);
    let snap = |delta: Xz| {
        let coords = |p: Xz| p.point().map(|n| round(n * 100.0));
        let [x, z] = coords(center + delta);
        let d = Xz::new(x / 100.0, z / 100.0) - center;
        let point = if d.dot(d) > radius * radius {
            coords(
                center
                    + delta * ((radius - std::f64::consts::FRAC_1_SQRT_2 / 100.0) / delta.length()),
            )
        } else {
            [x, z]
        };
        point.map(|n| n as i64)
    };
    let mut near = Vec::new();
    let mut seen = HashSet::new();
    let mut cutoff = f64::INFINITY;
    slice(index, y, center, radius, |a, b| {
        let delta = b - a;
        let len = delta.length();
        if len < 0.05 {
            return;
        }
        let tangent = Xz::new(delta.x / len, delta.z / len);
        let side = (a - center).cross(tangent);
        if side * side >= radius * radius {
            return;
        }
        let chord = (radius * radius - side * side).sqrt();
        let start = (-chord).max((a - center).dot(tangent));
        let end = chord.min((b - center).dot(tangent));
        if end - start < 0.05 {
            return;
        }
        let nearest = start.max(-end).max(0.0);
        let distance = side * side + nearest * nearest;
        if distance >= cutoff {
            return;
        }
        let origin = tangent.normal() * (-side);
        let mut p = snap(origin + tangent * start);
        let mut q = snap(origin + tangent * end);
        if (p[0] as f64 - q[0] as f64).powi(2) + (p[1] as f64 - q[1] as f64).powi(2) < 25.0 {
            return;
        }
        if p > q {
            std::mem::swap(&mut p, &mut q);
        }
        let key = [p[0], p[1], q[0], q[1]];
        if seen.insert(key) {
            near.push((distance, key));
        }
        if near.len() == 2 * LIMIT {
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, key) in near.drain(LIMIT..) {
                seen.remove(&key);
            }
            cutoff = near[LIMIT - 1].0;
        }
    })?;
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(near
        .into_iter()
        .take(LIMIT)
        .map(|(_, key)| key.map(|n| n as f64 / 100.0))
        .collect())
}
#[cfg(test)]
mod overhead_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracking::{near, tgeo::tests::Mesh};

    type Tri = [Vertex; 3];
    fn wall(x: f64, z: f64, u: f64, v: f64, lo: f64, hi: f64) -> Vec<Tri> {
        let a = Vertex::new(x, lo, z);
        let b = Vertex::new(u, lo, v);
        let c = Vertex::new(u, hi, v);
        let d = Vertex::new(x, hi, z);
        vec![[a, b, c], [a, c, d]]
    }
    fn floor(lo: f64, hi: f64, y: f64) -> Vec<Tri> {
        let a = Vertex::new(-5.0, y, lo);
        let b = Vertex::new(-5.0, y, hi);
        let c = Vertex::new(5.0, y, lo);
        let d = Vertex::new(5.0, y, hi);
        vec![[a, b, c], [d, c, b]]
    }
    fn start(mut mesh: Mesh) -> Option<Guide> {
        Guide::start(&mut mesh, Fix::default(), false).unwrap()
    }
    fn overlap(extra: Vec<Tri>) -> Mesh {
        Mesh([extra, wall(-5.0, -0.1, 5.0, -0.1, 0.0, 2.0)].concat())
    }
    fn forward(z: f64) -> Xz {
        Xz::new(0.0, z)
    }
    fn test_step(guide: &mut Guide, p: Xz, d: Xz, ctx: Guidance) -> Assist {
        guide
            .step(&mut Mesh::default(), p, d, ctx)
            .unwrap()
            .unwrap()
    }

    #[test]
    fn refuses_unsupported_embedded_and_imprecise_starts() {
        assert!(start(overlap(vec![])).is_none());
        for z in [0.0, 0.0009, 0.0011, 0.5] {
            let g = start(Mesh(
                [floor(-5.0, 5.0, 0.0), wall(-5.0, z, 5.0, z, 0.0, 2.0)].concat(),
            ));
            assert_eq!(
                g.as_ref().map(Guide::pending),
                if z < 0.001 { None } else { Some(z < 0.3) }
            );
        }
        for y in [0.8, 2.0] {
            assert!(start(overlap(
                [floor(-5.0, 5.0, 0.0), floor(-1.0, 1.0, y)].concat()
            ))
            .is_none());
        }
    }

    #[test]
    fn supported_departure_leaves_position_untouched_until_clear() {
        let mut g = start(overlap(floor(-5.0, 5.0, 0.0))).unwrap();
        let initial = Guidance::default();
        let a = test_step(&mut g, forward(0.0), forward(0.15), initial);
        assert_eq!(a.pending, Some(true));
        let b = test_step(
            &mut g,
            forward(0.15),
            forward(0.15),
            Guidance {
                length: 0.15,
                previous: Some(a),
                ..initial
            },
        );
        assert_eq!(b.pending, Some(false));
        let c = test_step(
            &mut g,
            forward(0.3),
            forward(-0.25),
            Guidance {
                length: 0.3,
                previous: Some(b),
                ..initial
            },
        );
        assert!(c.contact && c.blocked);
        near(c.offset.z, 0.15);
        for ctx in [
            Guidance {
                blind: true,
                ..initial
            },
            Guidance {
                jumping: true,
                ..initial
            },
            Guidance {
                doubt: 1.5,
                ..initial
            },
        ] {
            assert!(test_step(&mut g, forward(0.0), forward(0.3), ctx).done);
        }
        assert!(test_step(&mut g, forward(0.0), forward(-0.5), initial).done);
        assert!(
            test_step(
                &mut g,
                forward(0.15),
                forward(-0.05),
                Guidance {
                    previous: Some(a),
                    ..initial
                }
            )
            .done
        );
    }

    #[test]
    fn expires_after_one_diameter_and_rejects_gaps_and_other_obstructions() {
        let mut g = start(overlap(floor(-5.0, 5.0, 0.0))).unwrap();
        let mut ctx = Guidance::default();
        for _ in 0..59 {
            let a = test_step(&mut g, Xz::new(ctx.length, 0.0), Xz::new(0.01, 0.0), ctx);
            assert_eq!(a.pending, Some(true));
            ctx.previous = Some(a);
            ctx.length += 0.01;
        }
        assert!(test_step(&mut g, Xz::new(ctx.length, 0.0), Xz::new(0.01, 0.0), ctx).done);
        for (triangles, ok) in [
            (
                [floor(-5.0, 0.04, 0.0), floor(0.04, 5.0, 0.0)].concat(),
                true,
            ),
            (
                [floor(-5.0, 0.04, 0.0), floor(0.05, 5.0, 0.0)].concat(),
                false,
            ),
            (
                [floor(-5.0, 5.0, 0.0), floor(0.04, 0.05, 0.9)].concat(),
                false,
            ),
            (
                [floor(-5.0, 5.0, 0.0), wall(-5.0, 0.45, 5.0, 0.45, 0.0, 2.0)].concat(),
                false,
            ),
        ] {
            let mut g = start(overlap(triangles)).unwrap();
            let step = test_step(&mut g, forward(0.0), forward(0.25), Guidance::default());
            assert_eq!(step.pending == Some(false), ok);
            assert_ne!(step.done, ok);
        }
    }

    fn constrained(planes: Vec<Tri>, y: f64, p: Xz, d: Xz) -> Option<Xz> {
        let mut mesh = Mesh(planes);
        let mut window = Window::read(&mut mesh, y, p, R).unwrap();
        window.constrain(&mut mesh, y, p, d).unwrap()
    }
    #[test]
    fn sweeps_sides_caps_corners_and_diagonals() {
        let wall1 = wall(-5.0, 1.0, 5.0, 1.0, 0.0, 2.0);
        let origin = Xz::default();
        let stop = constrained(wall1.clone(), 0.0, origin, Xz::new(2.0, 4.0)).unwrap();
        near(stop.z, 0.7);
        near(stop.x, 2.0);
        assert!(constrained(wall1.clone(), 0.0, stop, forward(-1.0)).is_none());
        assert!(constrained(wall1.clone(), 0.0, stop, Xz::new(-2.0, 0.0)).is_none());
        near(
            constrained(wall1.clone(), 0.0, forward(2.0), forward(-5.0))
                .unwrap()
                .z,
            1.3,
        );
        let corner = constrained(
            [wall1, wall(2.0, 5.0, 2.0, -5.0, 0.0, 2.0)].concat(),
            0.0,
            origin,
            Xz::new(4.0, 4.0),
        )
        .unwrap();
        near(corner.x, 1.7);
        near(corner.z, 0.7);
        let hit = constrained(
            wall(-4.0, 6.0, 6.0, -4.0, 0.0, 2.0),
            0.0,
            origin,
            forward(4.0),
        )
        .unwrap();
        near(hit.x + hit.z, 2.0 - 0.3 * std::f64::consts::SQRT_2);
        near(hit.z - hit.x, 4.0);
        let door = [
            wall(-5.0, 1.0, -0.5, 1.0, 0.0, 2.0),
            wall(0.5, 1.0, 5.0, 1.0, 0.0, 2.0),
        ]
        .concat();
        assert!(constrained(door.clone(), 0.0, origin, forward(4.0)).is_none());
        let cap = constrained(door, 0.0, Xz::new(0.35, 0.0), forward(1.0)).unwrap();
        assert!(cap.x < 0.35 && cap.z < 1.0);
    }

    #[test]
    fn filters_walkable_slopes_low_steps_and_other_floors() {
        let triangles = [
            vec![[
                Vertex::new(-4.0, -1.0, 0.0),
                Vertex::new(4.0, -1.0, 0.0),
                Vertex::new(0.0, 2.0, 6.0),
            ]],
            wall(-5.0, 1.0, 5.0, 1.0, 0.0, 0.3),
            wall(-5.0, 2.0, 5.0, 2.0, 2.1, 6.0),
        ]
        .concat();
        assert!(constrained(triangles.clone(), 0.0, Xz::default(), forward(4.0)).is_none());
        near(
            constrained(triangles, 3.0, Xz::default(), forward(4.0))
                .unwrap()
                .z,
            1.7,
        );
    }

    #[test]
    fn drawing_clips_long_lines_caps_radius_and_keeps_nearest_segments() {
        let mut mesh = Mesh(wall(-1000.0, -4.0, 1000.0, -4.0, 0.0, 2.0));
        let p = Xz::new(10.0, -4.0);
        assert_eq!(
            outlines(&mut mesh, 0.0, p, 16.0).unwrap(),
            [[-6.0, -4.0, 26.0, -4.0]]
        );
        assert_eq!(
            outlines(&mut mesh, 0.0, p, 1000.0).unwrap(),
            [[-22.0, -4.0, 42.0, -4.0]]
        );
        let p = Xz::new(10.123, 0.456);
        let [a, b, c, d] = outlines(&mut mesh, 0.0, p, 8.0).unwrap()[0];
        for point in [Xz::new(a, b), Xz::new(c, d)] {
            let r = (point - p).length();
            assert!(r <= 8.0 && r > 7.98);
        }
        let mut dense = Mesh::default();
        for i in 0..10000 {
            let x = (i % 100) as f64 / 10.0;
            let z = 10.0 - (i / 100) as f64 / 10.0;
            let face = [
                Vertex::new(x, 0.5, z),
                Vertex::new(x + 0.1, 0.5, z),
                Vertex::new(x + 0.1, 1.5, z),
            ];
            dense.0.extend([face, face]);
        }
        let lines = outlines(&mut dense, 0.0, Xz::default(), 16.0).unwrap();
        assert_eq!(lines.len(), 4096);
        assert_eq!(lines[0], [0.0, 0.1, 0.1, 0.1]);
        assert!(!lines.iter().any(|line| line.contains(&10.0)));
    }
}
