//! Keep the marker out of walls and other large obstacles. A cut through the
//! local mesh at waist height gives their outlines. Anything small is left
//! out, so doors, lamp posts and clutter never hold the marker.
use super::geometry::Surface;
use super::tgeo::{Triangles, Vertex};
use super::Xz;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::io;

/// Heights of the two cuts above the floor. Only obstacles that also reach
/// the upper one hold a player who has just jumped or vaulted.
const WAIST: f64 = 0.9;
const TALL: f64 = 1.7;
const RADIUS: f64 = 0.25;
/// Outlines smaller than this across are clutter.
const LARGE: f64 = 1.5;
/// Obstacle pieces this close together form one outline.
const JOIN: f64 = 0.02;
const VIEW: f64 = 8.0;
const RECENTER: f64 = 3.0;
const STEP_UP: f64 = 0.55;
const FALL: f64 = 8.0;
/// How long a way round an obstacle may be, at first and at most. A player who
/// keeps walking into one has probably passed it on a longer way.
const DETOUR: f64 = 2.0;
const LONG_DETOUR: f64 = 6.0;
/// The grid on which to look for it, and the room to leave beside obstacles.
const CELL: f64 = 0.2;
const MARGIN: f64 = 0.17;
/// Turning further than this (as a cosine) gives up the way round.
const SAME_WAY: f64 = 0.7;
const SLACK: f64 = 1e-9;

#[derive(Clone, Copy, Debug)]
pub(super) struct Line {
    a: Xz,
    b: Xz,
    tangent: Xz,
    length: f64,
}

impl Line {
    fn new(a: Xz, b: Xz) -> Option<Self> {
        let d = b - a;
        let length = d.length();
        (length > 1e-4).then(|| Self {
            a,
            b,
            length,
            tangent: d * (1.0 / length),
        })
    }

    fn distance(&self, p: Xz) -> f64 {
        let d = p - self.a;
        (d - self.tangent * d.dot(self.tangent).clamp(0.0, self.length)).length()
    }

    fn far(&self, p: Xz, reach: f64) -> bool {
        p.x + reach < self.a.x.min(self.b.x)
            || p.x - reach > self.a.x.max(self.b.x)
            || p.z + reach < self.a.z.min(self.b.z)
            || p.z - reach > self.a.z.max(self.b.z)
    }

    /// When a disc moving from p by d first touches this line, and the
    /// direction pointing away from it. Closer starts use a smaller disc, so
    /// a player already against a wall can walk along it but not through it.
    fn contact(&self, p: Xz, d: Xz) -> Option<(f64, Xz)> {
        let r = RADIUS.min(self.distance(p));
        let mut first: Option<(f64, Xz)> = None;
        let side = self.tangent.cross(p - self.a);
        let across = self.tangent.cross(d);
        let sign = if side < 0.0 { -1.0 } else { 1.0 };
        if side.abs() >= r - SLACK && across * sign < -1e-12 {
            let t = ((side.abs() - r) / across.abs()).max(0.0);
            let along = (p + d * t - self.a).dot(self.tangent);
            if t <= 1.0 && (0.0..=self.length).contains(&along) {
                first = Some((t, self.tangent.normal() * sign));
            }
        }
        let speed = d.dot(d);
        for end in [self.a, self.b] {
            let rel = p - end;
            let b = rel.dot(d);
            let c = (rel.dot(rel) - r * r).max(0.0);
            if b >= 0.0 || r < SLACK {
                continue;
            }
            let root = b * b - speed * c;
            if root <= 0.0 {
                continue;
            }
            let t = (-b - root.sqrt()) / speed;
            if (0.0..=1.0).contains(&t) && first.is_none_or(|(old, _)| t < old) {
                let away = rel + d * t;
                first = Some((t, away * (1.0 / away.length())));
            }
        }
        first
    }
}

/// Move as far as the obstacles allow, sliding along them. The direction away
/// from the first one is returned if there was a contact.
fn slide(lines: &[Line], mut p: Xz, mut d: Xz) -> (Xz, Option<Xz>) {
    let mut wall = None;
    for _ in 0..5 {
        let length = d.length();
        if length < 1e-7 {
            return (p, wall);
        }
        let mut first: Option<(f64, Xz)> = None;
        for line in lines {
            if line.far(p, length + RADIUS) {
                continue;
            }
            if let Some(hit) = line.contact(p, d) {
                if first.is_none_or(|old| hit.0 < old.0) {
                    first = Some(hit);
                }
            }
        }
        let Some((t, normal)) = first else {
            return (p + d, wall);
        };
        wall = wall.or(Some(normal));
        p = p + d * t;
        d = d * (1.0 - t);
        d = d - normal * d.dot(normal).min(0.0);
    }
    (p, wall)
}

/// Free space around the marker, for finding a way round an obstacle.
struct Grid {
    center: Xz,
    blocked: Vec<bool>,
}

impl Grid {
    const HALF: i32 = 22;
    const SIDE: i32 = 2 * Self::HALF + 1;

    fn new(lines: &[Line], center: Xz) -> Self {
        let mut grid = Self {
            center,
            blocked: vec![false; (Self::SIDE * Self::SIDE) as usize],
        };
        let range = |a: f64, b: f64, mid: f64| {
            let cell = |v: f64| ((v - mid) / CELL).round().clamp(-99.0, 99.0) as i32;
            let (low, high) = (cell(a.min(b) - MARGIN), cell(a.max(b) + MARGIN));
            low.max(-Self::HALF)..=high.min(Self::HALF)
        };
        for line in lines {
            for x in range(line.a.x, line.b.x, center.x) {
                for z in range(line.a.z, line.b.z, center.z) {
                    if line.distance(grid.place(x, z)) < MARGIN {
                        let i = Self::index(x, z).unwrap();
                        grid.blocked[i] = true;
                    }
                }
            }
        }
        grid
    }

    fn index(x: i32, z: i32) -> Option<usize> {
        let ok = |v: i32| (-Self::HALF..=Self::HALF).contains(&v);
        (ok(x) && ok(z)).then(|| ((z + Self::HALF) * Self::SIDE + x + Self::HALF) as usize)
    }

    fn place(&self, x: i32, z: i32) -> Xz {
        self.center + Xz::new(f64::from(x), f64::from(z)) * CELL
    }

    fn free(&self, x: i32, z: i32) -> bool {
        Self::index(x, z).is_some_and(|i| !self.blocked[i])
    }

    /// Nothing but free cells from p along d. Beyond the grid is not known.
    fn clear(&self, p: Xz, d: Xz) -> bool {
        let steps = (d.length() / (0.5 * CELL)).ceil() as i32;
        (1..=steps).all(|i| {
            let q = p + d * (f64::from(i) / f64::from(steps)) - self.center;
            Self::index((q.x / CELL).round() as i32, (q.z / CELL).round() as i32)
                .is_none_or(|i| !self.blocked[i])
        })
    }

    /// The shortest way from the center to the nearest place that will do, as
    /// places to pass from the last to the first.
    fn route(&self, lines: &[Line], reach: f64, done: impl Fn(Xz) -> bool) -> Option<Vec<Xz>> {
        const NEAR: [(i32, i32); 8] = [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ];
        let mut best = vec![u32::MAX; self.blocked.len()];
        let mut from = vec![(0, 0); self.blocked.len()];
        let mut queue = BinaryHeap::from([Reverse((0u32, 0i32, 0i32))]);
        best[Self::index(0, 0).unwrap()] = 0;
        while let Some(Reverse((cost, x, z))) = queue.pop() {
            if cost > best[Self::index(x, z).unwrap()] {
                continue;
            }
            if done(self.place(x, z)) {
                let mut path = vec![];
                let (mut x, mut z) = (x, z);
                while (x, z) != (0, 0) {
                    path.push(self.place(x, z));
                    (x, z) = from[Self::index(x, z).unwrap()];
                }
                return Some(path);
            }
            for (dx, dz) in NEAR {
                let (nx, nz) = (x + dx, z + dz);
                if !self.free(nx, nz) {
                    continue;
                }
                let aslant = dx != 0 && dz != 0;
                // The marker itself may stand closer to a wall than the margin.
                if cost == 0 {
                    let step = self.place(nx, nz) - self.center;
                    if (slide(lines, self.center, step).0 - self.place(nx, nz)).length() > 1e-6 {
                        continue;
                    }
                } else if aslant && !(self.free(x + dx, z) && self.free(x, z + dz)) {
                    continue;
                }
                let next = cost + if aslant { 14 } else { 10 };
                let i = Self::index(nx, nz).unwrap();
                if next < best[i] && f64::from(next) * 0.1 * CELL <= reach {
                    best[i] = next;
                    from[i] = (x, z);
                    queue.push(Reverse((next, nx, nz)));
                }
            }
        }
        None
    }
}

/// The nearest place from which the way ahead leads straight past this wall,
/// and the first straight part of the walk there.
fn way_round(lines: &[Line], p: Xz, ahead: Xz, wall: Xz, reach: f64) -> Option<(Xz, Xz)> {
    const PAST: f64 = 1.2;
    let grid = Grid::new(lines, p);
    let through = wall * -1.0;
    let path = grid.route(lines, reach, |q| {
        // Going sideways is not getting past, so measure behind the wall too.
        let back = p - q;
        let run = (back.dot(ahead).max(0.0) + PAST)
            .max((back.dot(through) + 0.5 * PAST) / ahead.dot(through).max(0.5));
        let run = ahead * run;
        grid.clear(q, run) && (slide(lines, q, run).0 - (q + run)).length() < 0.3
    })?;
    Some((*path.first()?, first_leg(lines, p, &path)?))
}

/// The furthest place on the way that can be walked to in a straight line.
fn first_leg(lines: &[Line], p: Xz, path: &[Xz]) -> Option<Xz> {
    path.iter()
        .copied()
        .find(|q| (slide(lines, p, *q - p).0 - *q).length() < 1e-6)
        .or(path.last().copied())
}

struct Ground {
    surface: Surface,
    min: Xz,
    max: Xz,
}

struct Window {
    center: Xz,
    floor: f64,
    waist: Vec<Line>,
    tall: Vec<Line>,
    ground: Vec<Ground>,
}

fn cut([a, b, c]: [Vertex; 3], y: f64) -> Option<Line> {
    let mut ends = [Xz::default(); 2];
    let mut n = 0;
    for (p, q) in [(a, b), (b, c), (c, a)] {
        if (p.y >= y) != (q.y >= y) {
            ends[n] = p.pos + (q.pos - p.pos) * ((y - p.y) / (q.y - p.y));
            n += 1;
        }
    }
    (n == 2).then(|| Line::new(ends[0], ends[1])).flatten()
}

/// Drop outlines that belong to small objects.
fn large(lines: Vec<Line>) -> Vec<Line> {
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut parent: Vec<_> = (0..lines.len()).collect();
    let mut ends: HashMap<(i64, i64), usize> = HashMap::new();
    for (i, line) in lines.iter().enumerate() {
        for p in [line.a, line.b] {
            let (x, z) = ((p.x / JOIN).round() as i64, (p.z / JOIN).round() as i64);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if let Some(&other) = ends.get(&(x + dx, z + dz)) {
                        let (a, b) = (root(&mut parent, i), root(&mut parent, other));
                        parent[a] = b;
                    }
                }
            }
            ends.insert((x, z), i);
        }
    }
    let mut bounds: HashMap<usize, [f64; 4]> = HashMap::new();
    for (i, line) in lines.iter().enumerate() {
        let r = root(&mut parent, i);
        let b = bounds
            .entry(r)
            .or_insert([f64::MAX, f64::MIN, f64::MAX, f64::MIN]);
        for p in [line.a, line.b] {
            *b = [b[0].min(p.x), b[1].max(p.x), b[2].min(p.z), b[3].max(p.z)];
        }
    }
    let mut keep = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let b = bounds[&root(&mut parent, i)];
        if (b[1] - b[0]).hypot(b[3] - b[2]) >= LARGE {
            keep.push(*line);
        }
    }
    keep
}

impl Window {
    fn read(index: &mut impl Triangles, center: Xz, floor: f64, radius: f64) -> io::Result<Self> {
        let (mut waist, mut tall, mut ground) = (vec![], vec![], vec![]);
        index.query(center, radius, |face| {
            let [a, b, c] = face.points;
            let low = a.y.min(b.y).min(c.y);
            let high = a.y.max(b.y).max(c.y);
            if low > floor + TALL || high < floor - FALL {
                return;
            }
            let surface = Surface::new(face.points);
            let area = surface.area_squared();
            if area == 0.0 {
                return;
            }
            let up = surface.normal.y * surface.normal.y;
            if up >= 0.5 * area {
                if low <= floor + 2.0 * STEP_UP {
                    let xs = [a.pos.x, b.pos.x, c.pos.x];
                    let zs = [a.pos.z, b.pos.z, c.pos.z];
                    let least = |v: [f64; 3]| v[0].min(v[1]).min(v[2]);
                    let most = |v: [f64; 3]| v[0].max(v[1]).max(v[2]);
                    ground.push(Ground {
                        surface,
                        min: Xz::new(least(xs), least(zs)),
                        max: Xz::new(most(xs), most(zs)),
                    });
                }
            } else if up <= 0.25 * area {
                waist.extend(cut(face.points, floor + WAIST));
                tall.extend(cut(face.points, floor + TALL));
            }
        })?;
        Ok(Self {
            center,
            floor,
            waist: large(waist),
            tall: large(tall),
            ground,
        })
    }

    /// The floor under p, given the floor the player came from.
    fn under(&self, p: Xz, floor: f64) -> Option<f64> {
        self.ground
            .iter()
            .filter(|g| p.x >= g.min.x && p.x <= g.max.x && p.z >= g.min.z && p.z <= g.max.z)
            .filter_map(|g| g.surface.floor_at(p))
            .filter(|y| (floor - FALL..=floor + STEP_UP).contains(y))
            .max_by(f64::total_cmp)
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub(super) struct Assist {
    /// From the position the keys alone would give to the one shown.
    pub offset: Xz,
    pub floor: f64,
    pub contact: bool,
    pub blocked: bool,
    /// Metres walked into an obstacle without getting anywhere. This widens
    /// the search for a way round. It never lets the marker through.
    pub lost: f64,
    /// Where a way round leads, and the direction walked when it was chosen.
    round: Option<(Xz, Xz)>,
    /// Metres to catch up after a way round, in the direction walked.
    behind: Option<(f64, Xz)>,
}

pub(super) struct Solid {
    pub floor: f64,
    window: Option<Window>,
}

impl Solid {
    pub fn new(floor: f64) -> Self {
        Self {
            floor,
            window: None,
        }
    }

    fn window(&mut self, index: &mut impl Triangles, p: Xz, floor: f64) -> io::Result<&Window> {
        if self
            .window
            .as_ref()
            .is_none_or(|w| (p - w.center).length() > RECENTER || (floor - w.floor).abs() > 0.25)
        {
            self.window = Some(Window::read(index, p, floor, VIEW)?);
        }
        Ok(self.window.as_ref().unwrap())
    }

    pub fn step(
        &mut self,
        index: &mut impl Triangles,
        pos: Xz,
        delta: Xz,
        previous: Option<Assist>,
        jumping: bool,
    ) -> io::Result<Assist> {
        let mut next = previous.unwrap_or(Assist {
            floor: self.floor,
            ..Assist::default()
        });
        let shown = pos + next.offset;
        let distance = delta.length();
        next.blocked = false;
        if distance < 1e-9 {
            return Ok(next);
        }
        let window = self.window(index, shown, next.floor)?;
        let lines = if jumping { &window.tall } else { &window.waist };
        let ahead = delta * (1.0 / distance);
        next.round = next.round.filter(|(_, way)| way.dot(ahead) >= SAME_WAY);
        next.behind = next.behind.filter(|(_, way)| way.dot(ahead) >= SAME_WAY);
        let catch_up = next.behind.map_or(0.0, |(d, _)| d.min(0.5 * distance));
        let mut leg = next.round.and_then(|(goal, _)| {
            let grid = Grid::new(lines, shown);
            let path = grid.route(lines, 2.0 * LONG_DETOUR, |q| (q - goal).length() <= CELL)?;
            first_leg(lines, shown, &path)
        });
        let (mut end, mut wall) = (shown, None);
        if leg.is_none() {
            if next.round.take().is_some() {
                // Arrived. The player did not lose any time here, but never
                // get ahead of where the keys lead.
                let late = next.lost.min(-next.offset.dot(ahead)).max(0.0);
                next.behind = Some((late, ahead));
                next.lost = 0.0;
            }
            (end, wall) = slide(lines, shown, delta + ahead * catch_up);
            let gained = (end - shown).dot(ahead).clamp(0.0, distance);
            if let Some(wall) = wall {
                next.contact = true;
                next.lost += distance - gained;
                next.behind = None;
                if gained < 0.5 * distance {
                    let reach = (DETOUR + 0.5 * next.lost).min(LONG_DETOUR);
                    if let Some((goal, first)) = way_round(lines, shown, ahead, wall, reach) {
                        next.round = Some((goal, ahead));
                        leg = Some(first);
                    }
                }
            } else {
                next.lost = (next.lost - distance).max(0.0);
                if let Some((d, _)) = &mut next.behind {
                    *d -= catch_up;
                }
            }
        }
        if let Some(to) = leg {
            let way = to - shown;
            let far = way.length();
            end = if far > 1e-9 {
                slide(lines, shown, way * (distance / far).min(1.0)).0
            } else {
                shown
            };
            next.lost += distance - (end - shown).dot(ahead);
            wall = None;
        }
        next.blocked = wall.is_some();
        if let Some(y) = window.under(end, next.floor) {
            next.floor = y;
        }
        next.offset = end - (pos + delta);
        Ok(next)
    }
}

/// The outlines that hold the marker, clipped to a circle for drawing.
pub(super) fn outlines(
    index: &mut impl Triangles,
    floor: f64,
    center: Xz,
    radius: f64,
) -> io::Result<Vec<[f64; 4]>> {
    let window = Window::read(index, center, floor, radius)?;
    let cm = |v: f64| super::round(v * 100.0) / 100.0;
    let mut lines: Vec<_> = window
        .waist
        .iter()
        .filter_map(|line| {
            let from = center - line.a;
            let along = from.dot(line.tangent);
            let aside = from.cross(line.tangent);
            let half = (radius * radius - aside * aside).max(0.0).sqrt();
            let (start, end) = ((along - half).max(0.0), (along + half).min(line.length));
            if end - start < 0.05 {
                return None;
            }
            let (p, q) = (line.a + line.tangent * start, line.a + line.tangent * end);
            Some([cm(p.x), cm(p.z), cm(q.x), cm(q.z)])
        })
        .collect();
    lines.sort_by(|a, b| {
        let near =
            |l: &[f64; 4]| (Xz::new((l[0] + l[2]) / 2.0, (l[1] + l[3]) / 2.0) - center).length();
        near(a).total_cmp(&near(b))
    });
    lines.truncate(4096);
    Ok(lines)
}

/// How often a path passes through an outline, for the replay report. Steps
/// marked as a jump may pass over the low ones.
#[cfg(test)]
pub(super) fn crossings(
    index: &mut impl Triangles,
    floor: f64,
    path: &[Xz],
    jumps: &[bool],
) -> io::Result<usize> {
    let mut guide = Solid::new(floor);
    let mut y = floor;
    let mut n = 0;
    for (i, step) in path.windows(2).enumerate() {
        let window = guide.window(index, step[0], y)?;
        let d = step[1] - step[0];
        let jump = jumps.get(i + 1).is_some_and(|j| *j);
        let lines = if jump { &window.tall } else { &window.waist };
        n += usize::from(lines.iter().any(|l| {
            let e = l.b - l.a;
            let den = d.cross(e);
            let rel = l.a - step[0];
            den.abs() > 1e-12
                && (0.0..1.0).contains(&(rel.cross(e) / den))
                && (0.0..1.0).contains(&(rel.cross(d) / den))
        }));
        y = window.under(step[1], y).unwrap_or(y);
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::super::tgeo::tests::{cuboid, floor, Mesh, Tri};
    use super::*;

    fn ground() -> Vec<Tri> {
        floor(0.0, -30.0, 30.0, -30.0, 30.0)
    }

    /// Walk from the origin in steps of 0.15 m. Returns every position shown.
    fn walk(mesh: &mut Mesh, from: Xz, heading: Xz, metres: f64, jumping: bool) -> Vec<Xz> {
        let mut guide = Solid::new(0.0);
        let step = heading * (0.15 / heading.length());
        let (mut pos, mut assist, mut path) = (from, None, vec![from]);
        for _ in 0..(metres / 0.15).round() as usize {
            let next = guide.step(mesh, pos, step, assist, jumping).unwrap();
            pos = pos + step;
            path.push(pos + next.offset);
            assist = Some(next);
        }
        path
    }

    const AHEAD: Xz = Xz::new(0.0, 1.0);

    #[test]
    fn a_long_wall_holds_and_the_marker_slides_past_its_end() {
        let mut mesh = Mesh([ground(), cuboid([-9.0, 5.0, 0.0, 3.0, 1.0, 1.2])].concat());
        let path = walk(&mut mesh, Xz::default(), Xz::new(1.0, 1.0), 12.0, false);
        for p in &path {
            assert!(p.z <= 1.0 - RADIUS + 1e-9 || p.x >= 5.0, "{p:?}");
        }
        let end = path.last().unwrap();
        assert!(end.x > 5.0 && end.z > 1.5, "{end:?}");
        assert_eq!(crossings(&mut mesh, 0.0, &path, &[]).unwrap(), 0);
    }

    #[test]
    fn walking_straight_at_a_wall_finds_the_doorway_beside_it() {
        let wall = |left, right| cuboid([left, right, 0.0, 3.0, 1.0, 1.2]);
        let mut mesh = Mesh([ground(), wall(-9.0, 1.0), wall(2.0, 9.0)].concat());
        let path = walk(&mut mesh, Xz::default(), AHEAD, 6.0, false);
        assert!(path.last().unwrap().z > 3.0);
        assert_eq!(crossings(&mut mesh, 0.0, &path, &[]).unwrap(), 0);
    }

    #[test]
    fn small_objects_are_ignored_and_large_ones_hold() {
        let ends = |bounds| {
            let mut mesh = Mesh([ground(), cuboid(bounds)].concat());
            walk(&mut mesh, Xz::default(), AHEAD, 4.0, false)
                .last()
                .unwrap()
                .z
        };
        assert!(ends([-0.1, 0.1, 0.0, 6.0, 1.0, 1.2]) > 3.9);
        assert!(ends([-0.5, 0.5, 0.0, 1.0, 1.0, 1.9]) > 3.9);
        assert!(ends([-9.0, 9.0, 0.0, 0.6, 1.0, 1.2]) > 3.9);
        assert!(ends([-6.0, 6.0, 0.0, 2.6, 1.0, 3.4]) < 0.76);
    }

    #[test]
    fn no_amount_of_walking_on_takes_the_marker_through_a_wall() {
        let wall = cuboid([-29.0, 29.0, 0.0, 3.0, 1.0, 1.2]);
        let mut mesh = Mesh([ground(), wall].concat());
        for heading in [AHEAD, Xz::new(0.2, 1.0), Xz::new(-0.1, 1.0)] {
            let path = walk(&mut mesh, Xz::default(), heading, 100.0, false);
            assert_eq!(crossings(&mut mesh, 0.0, &path, &[]).unwrap(), 0);
            let end = path.last().unwrap();
            assert!((end.z - (1.0 - RADIUS)).abs() < 1e-9, "{end:?}");
        }
    }

    #[test]
    fn a_way_round_leads_out_of_a_corner_and_makes_up_the_lost_time() {
        // A nook open towards the player: walls ahead and on both sides.
        let nook = [
            cuboid([-1.0, 1.0, 0.0, 3.0, 2.0, 2.2]),
            cuboid([-1.2, -1.0, 0.0, 3.0, 0.5, 2.2]),
            cuboid([1.0, 1.2, 0.0, 3.0, 0.5, 2.2]),
        ]
        .concat();
        let mut mesh = Mesh([ground(), nook].concat());
        let path = walk(&mut mesh, Xz::default(), AHEAD, 24.0, false);
        assert_eq!(crossings(&mut mesh, 0.0, &path, &[]).unwrap(), 0);
        let end = path.last().unwrap();
        assert!((23.0..=24.0 + 1e-9).contains(&end.z), "{end:?}");
        // It never moves faster than half as fast again.
        for w in path.windows(2) {
            assert!((w[1] - w[0]).length() <= 0.15 * 1.5 + 1e-9);
        }
    }

    #[test]
    fn turning_away_gives_up_the_way_round() {
        let wall = cuboid([-1.5, 9.0, 0.0, 3.0, 1.0, 1.2]);
        let mut mesh = Mesh([ground(), wall].concat());
        let mut guide = Solid::new(0.0);
        let (mut pos, mut assist) = (Xz::default(), None);
        let mut go = |step: Xz, n: usize| {
            for _ in 0..n {
                assist = Some(guide.step(&mut mesh, pos, step, assist, false).unwrap());
                pos = pos + step;
            }
            assist.unwrap()
        };
        assert!(go(AHEAD * 0.15, 9).round.is_some());
        let before = go(AHEAD * -0.15, 1);
        assert!(before.round.is_none() && before.behind.is_none());
        let after = go(AHEAD * -0.15, 9);
        assert!((after.offset - before.offset).length() < 1e-9);
    }

    #[test]
    fn walking_on_looks_further_along_the_wall_for_a_way_round() {
        let wall = |left, right| cuboid([left, right, 0.0, 3.0, 1.0, 1.2]);
        let mut mesh = Mesh([ground(), wall(-9.0, 2.6), wall(3.8, 9.0)].concat());
        let end = |mesh: &mut Mesh, metres| {
            let path = walk(mesh, Xz::default(), AHEAD, metres, false);
            assert_eq!(crossings(mesh, 0.0, &path, &[]).unwrap(), 0);
            path.last().unwrap().z
        };
        assert!(end(&mut mesh, 2.0) < 1.0);
        assert!(end(&mut mesh, 12.0) > 3.0);
    }

    #[test]
    fn a_jump_clears_a_barrier_but_not_a_wall() {
        for (top, jumping, clear) in [(1.2, false, false), (1.2, true, true), (3.0, true, false)] {
            let barrier = cuboid([-9.0, 9.0, 0.0, top, 1.0, 1.2]);
            let mut mesh = Mesh([ground(), barrier].concat());
            let path = walk(&mut mesh, Xz::default(), AHEAD, 3.0, jumping);
            assert_eq!(path.last().unwrap().z > 2.0, clear, "{top} {jumping}");
        }
    }

    #[test]
    fn walls_belong_to_the_floor_the_player_climbed_to() {
        let (low, high) = (Vertex::new(-2.0, 0.0, 1.0), Vertex::new(-2.0, 3.0, 6.0));
        let right = |v: Vertex| Vertex::new(2.0, v.y, v.pos.z);
        let ramp = vec![[low, high, right(high)], [low, right(high), right(low)]];
        let upper = floor(3.0, -9.0, 9.0, 6.0, 20.0);
        let below = cuboid([-9.0, 9.0, 0.0, 2.8, 8.0, 8.2]);
        let above = cuboid([-9.0, 9.0, 3.0, 5.8, 11.0, 11.2]);
        let mut mesh = Mesh([ground(), ramp, upper, below, above].concat());
        let path = walk(&mut mesh, Xz::default(), AHEAD, 14.0, false);
        let end = path.last().unwrap();
        assert!((end.z - (11.0 - RADIUS)).abs() < 1e-9, "{end:?}");
    }

    #[test]
    fn a_start_against_a_wall_can_leave_or_follow_it_but_not_cross() {
        let wall = cuboid([-9.0, 9.0, 0.0, 3.0, 1.0, 1.2]);
        let mut mesh = Mesh([ground(), wall].concat());
        let start = Xz::new(0.0, 0.95);
        let mut end = |heading| *walk(&mut mesh, start, heading, 3.0, false).last().unwrap();
        assert!(end(AHEAD).z < 1.0);
        assert!(end(AHEAD * -1.0).z < -2.0);
        let along = end(Xz::new(1.0, 0.2));
        assert!(along.x > 2.5 && along.z < 1.0, "{along:?}");
    }
}
