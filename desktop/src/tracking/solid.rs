//! Keep the marker out of walls and other large obstacles. A cut through the
//! local mesh at waist height gives their outlines. Anything small is left
//! out, so doors, lamp posts and clutter never hold the marker.
use super::geometry::Surface;
use super::tgeo::{Triangles, Vertex};
use super::Xz;
use std::collections::HashMap;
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
/// How far along a wall to look for an opening.
const DOOR: f64 = 2.0;
/// Walking on this far into an obstacle shows that the player is not there.
const GIVE_UP: f64 = 6.0;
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

/// The nearest place along the wall from which the way ahead is clear.
fn opening(lines: &[Line], p: Xz, ahead: Xz, wall: Xz, reach: f64) -> Option<Xz> {
    const STEP: f64 = 0.2;
    let along = wall.normal();
    // Look first towards the side the player is already heading to.
    let first = if along.dot(ahead) < 0.0 { -1.0 } else { 1.0 };
    let mut sides = [(first, p, true), (-first, p, true)];
    for _ in 0..(reach / STEP).round() as usize {
        for (sign, at, open) in &mut sides {
            if !*open {
                continue;
            }
            let (next, _) = slide(lines, *at, along * (*sign * STEP));
            *open = (next - *at).length() > 0.5 * STEP;
            *at = next;
            let (end, _) = slide(lines, next, ahead * 1.2);
            if (end - next).dot(ahead) > 1.0 {
                return Some(next);
            }
        }
    }
    None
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
    /// Metres walked into an obstacle without getting anywhere.
    lost: f64,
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
        let (mut end, wall) = slide(lines, shown, delta);
        let gained = (end - shown).dot(ahead).clamp(0.0, distance);
        if let Some(wall) = wall {
            next.contact = true;
            next.blocked = true;
            next.lost += distance - gained;
            if gained < 0.5 * distance {
                if let Some(door) = opening(lines, shown, ahead, wall, DOOR) {
                    let way = door - shown;
                    let far = way.length();
                    if far > 1e-6 {
                        end = slide(lines, shown, way * (distance / far).min(1.0)).0;
                    }
                } else if next.lost > GIVE_UP {
                    // The player walked on, so the way was free after all.
                    let beyond = shown + ahead * next.lost;
                    if lines.iter().all(|l| l.distance(beyond) >= RADIUS) {
                        end = beyond;
                        next.lost = 0.0;
                    }
                }
            }
        } else {
            next.lost = (next.lost - distance).max(0.0);
        }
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

/// How often a path passes through an outline, for the replay report.
#[cfg(test)]
pub(super) fn crossings(index: &mut impl Triangles, floor: f64, path: &[Xz]) -> io::Result<usize> {
    let mut guide = Solid::new(floor);
    let mut y = floor;
    let mut n = 0;
    for step in path.windows(2) {
        let window = guide.window(index, step[0], y)?;
        let d = step[1] - step[0];
        n += usize::from(window.waist.iter().any(|l| {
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
        assert_eq!(crossings(&mut mesh, 0.0, &path).unwrap(), 0);
    }

    #[test]
    fn walking_straight_at_a_wall_finds_the_doorway_beside_it() {
        let wall = |left, right| cuboid([left, right, 0.0, 3.0, 1.0, 1.2]);
        let mut mesh = Mesh([ground(), wall(-9.0, 1.0), wall(2.0, 9.0)].concat());
        let path = walk(&mut mesh, Xz::default(), AHEAD, 6.0, false);
        assert!(path.last().unwrap().z > 3.0);
        assert_eq!(crossings(&mut mesh, 0.0, &path).unwrap(), 0);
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
    fn walking_on_shows_that_the_way_was_open_and_later_walls_still_hold() {
        let wall = |z| cuboid([-9.0, 9.0, 0.0, 3.0, z, z + 0.2]);
        let mut mesh = Mesh([ground(), wall(1.0), wall(12.0)].concat());
        let path = walk(&mut mesh, Xz::default(), AHEAD, 16.0, false);
        assert_eq!(crossings(&mut mesh, 0.0, &path).unwrap(), 1);
        let end = path.last().unwrap();
        assert!((end.z - (12.0 - RADIUS)).abs() < 1e-9, "{end:?}");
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
