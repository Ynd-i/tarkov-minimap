//! Every place one can walk to from open ground, and the shortest way between
//! two of them. The places are the cells of the floor plan, once for each storey.
use super::super::geometry::Surface;
use super::super::tgeo::Index;
use super::super::Xz;
use super::colliders::{Colliders, Kind};
use super::grid::{Grid, SIDES};
use super::levels::{self, Levels};
use super::walls::{simplify, TALL, WAIST};
use std::collections::HashSet;
use std::io::{self, Read, Write};

/// A player needs this much room between two walls.
const BODY: f64 = 0.5;
/// How far a place can be from where one can walk. The middle of an exit can lie
/// beyond the border of the map, and a quest can be on top of a truck.
const REACH: f64 = 40.0;
/// Climbing over something takes as long as walking this far.
const CLIMB: f64 = 10.0;
/// Each cell of a danger zone counts as this much of a detour.
const DANGER: f64 = 60.0;
/// The same for a door that the player has no key for.
const LOCKED: f64 = 150.0;
/// The position of a door is that of its hinge. Its opening reaches this far, and
/// is narrower than a corridor, also aslant.
const LEAF: f64 = 1.3;
const OPENING: f64 = 1.5;
/// How far the height of a door can be from the floor.
const STOREY: f64 = 2.0;

const NONE: u8 = u8::MAX;
/// Set in a link that needs a jump or leads over something low.
const OVER: u8 = 0x40;
const NOWHERE: u32 = u32::MAX;
/// A straight step and a diagonal one, in fifths of a cell.
const STRAIGHT: u32 = 5;
const ASLANT: u32 = 7;
/// Keeps a way off the walls where there is room.
const BESIDE: u32 = 2;

/// What makes a way longer than it is, by place.
const DANGEROUS: u8 = 1;
const SHUT: u8 = 2;
/// Nobody gets here: the land beyond the border, or the top of a truck.
const OUTSIDE: u8 = 3;

/// A position in the game. The height is that of the feet, the camera or the
/// middle of a zone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub y: Option<f64>,
    pub z: f64,
}

pub struct Ways {
    grid: Grid,
    /// The first place over each cell, and one more for the end.
    first: Vec<u32>,
    /// Centimetres.
    height: Vec<i16>,
    /// The place over the next cell on each side.
    links: Vec<[u8; 4]>,
    toll: Vec<u8>,
}

impl std::fmt::Debug for Ways {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ways({} places)", self.height.len())
    }
}

/// The shortest ways from one place.
pub struct Search {
    far: Vec<u32>,
    from: Vec<u32>,
}

impl Ways {
    /// Follow every surface from the open parts of the ground floor, as far as
    /// walls and steps allow.
    pub(super) fn build(
        index: &mut Index,
        colliders: &Colliders,
        grid: &Grid,
        levels: &Levels,
        floors: &[Vec<f32>],
        start: &[bool],
    ) -> io::Result<Self> {
        // A floor goes on through low doorways.
        let mut stands = vec![false; levels.height.len()];
        for i in 0..grid.len() {
            for k in levels.of(i) {
                let drawn = |floor: &Vec<f32>| floor[i] == levels.height[k];
                stands[k] = levels.free(i, k) || floors.iter().any(drawn);
            }
        }
        let walls = Around::read(index, colliders, grid, levels, &stands)?;
        let step = |i: usize, k: usize, side: usize| -> Option<(usize, usize, bool)> {
            let (x, z) = SIDES[side];
            let to = grid.step(i, x, z)?;
            let y = levels.height[k];
            let rise = |n: &usize| (levels.height[*n] - y).abs();
            let n = levels
                .of(to)
                .filter(|&n| levels::climbs(y, levels.height[n]) && stands[n])
                .min_by(|a, b| rise(a).total_cmp(&rise(b)))?;
            let low = walls.open(k, n, side)?;
            Some((to, n, low || rise(&n) > levels::stride(grid)))
        };
        let mut seen = vec![false; levels.height.len()];
        let mut queue: Vec<_> = (0..grid.len())
            .filter(|&i| start[i])
            .filter_map(|i| Some((i, levels.of(i).find(|&k| levels.height[k] == floors[0][i])?)))
            .collect();
        queue.iter().for_each(|&(_, k)| seen[k] = true);
        while let Some((i, k)) = queue.pop() {
            for side in 0..4 {
                if let Some((to, n, _)) = step(i, k, side).filter(|s| !seen[s.1]) {
                    seen[n] = true;
                    queue.push((to, n));
                }
            }
        }

        let mut out = Self::empty(*grid);
        let places = |i: usize| levels.of(i).filter(|&k| seen[k]).take(usize::from(OVER));
        for i in 0..grid.len() {
            out.first.push(out.height.len() as u32);
            for k in places(i) {
                let y = f64::from(levels.height[k]) * 100.0;
                out.height.push(y.round() as i16);
                // Only what leads back as well. Two surfaces can share a neighbour.
                let link = |side: usize| {
                    let (to, n, over) = step(i, k, side)?;
                    step(to, n, (side + 2) % 4).filter(|back| back.1 == k)?;
                    let at = places(to).position(|p| p == n)? as u8;
                    Some(if over { at | OVER } else { at })
                };
                out.links
                    .push([0, 1, 2, 3].map(|side| link(side).unwrap_or(NONE)));
            }
        }
        out.first.push(out.height.len() as u32);
        out.toll = vec![0; out.height.len()];
        Ok(out)
    }

    fn empty(grid: Grid) -> Self {
        Self {
            grid,
            first: Vec::with_capacity(grid.len() + 1),
            height: vec![],
            links: vec![],
            toll: vec![],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.height.is_empty()
    }

    fn over(&self, cell: usize) -> std::ops::Range<usize> {
        self.first[cell] as usize..self.first[cell + 1] as usize
    }

    fn cell(&self, place: usize) -> usize {
        self.first.partition_point(|&first| first as usize <= place) - 1
    }

    fn at(&self, place: usize) -> Xz {
        self.grid.center(self.cell(place))
    }

    /// The next place on a side, and whether one has to climb.
    fn next(&self, cell: usize, place: usize, side: usize) -> Option<(usize, usize, bool)> {
        let link = self.links[place][side];
        if link == NONE {
            return None;
        }
        let (x, z) = SIDES[side];
        let to = self.grid.step(cell, x, z)?;
        let place = self.first[to] as usize + usize::from(link & !OVER);
        Some((to, place, link & OVER != 0))
    }

    /// The places next to this one with the length of the step. Across a corner
    /// both ways around it have to be open.
    fn steps(&self, cell: usize, place: usize, mut visit: impl FnMut(usize, usize, u32, bool)) {
        let next = [0, 1, 2, 3].map(|side| self.next(cell, place, side));
        for (side, to) in next.iter().enumerate() {
            let Some((to, a, over)) = *to else { continue };
            visit(to, a, STRAIGHT, over);
            let turn = (side + 1) % 4;
            let Some((other, b, false)) = next[turn].filter(|_| !over) else {
                continue;
            };
            let corner = self.next(to, a, turn).filter(|n| !n.2);
            let same = self.next(other, b, side).filter(|n| !n.2);
            if let Some((to, across, _)) = corner.filter(|_| corner == same) {
                visit(to, across, ASLANT, false);
            }
        }
    }

    /// Whether there is something in the way on a side.
    fn beside(&self, place: usize) -> bool {
        self.links[place].iter().any(|&link| link & OVER != 0)
    }

    /// Metres in fifths of a cell.
    fn units(&self, metres: f64) -> u32 {
        (metres / self.grid.cell * f64::from(STRAIGHT)).round() as u32
    }

    /// Only keep the part of the map that the players are in, which most of their
    /// starts lie in. Without starts it is the largest one.
    pub fn settle(&mut self, starts: &[Spot]) {
        let mut part = vec![NOWHERE; self.height.len()];
        let mut sizes: Vec<usize> = vec![];
        for first in 0..part.len() {
            if part[first] != NOWHERE {
                continue;
            }
            let id = sizes.len() as u32;
            let mut size = 0;
            let mut queue = vec![(self.cell(first), first)];
            part[first] = id;
            while let Some((cell, place)) = queue.pop() {
                size += 1;
                for (to, next, _) in (0..4).filter_map(|side| self.next(cell, place, side)) {
                    if part[next] == NOWHERE {
                        part[next] = id;
                        queue.push((to, next));
                    }
                }
            }
            sizes.push(size);
        }
        let mut votes = vec![0; sizes.len()];
        for place in starts.iter().filter_map(|&start| self.near(start)) {
            votes[part[place] as usize] += 1;
        }
        let most = (0..sizes.len()).max_by_key(|&id| (votes[id], sizes[id]));
        for (toll, part) in self.toll.iter_mut().zip(part) {
            if Some(part as usize) != most {
                *toll = OUTSIDE;
            }
        }
    }

    /// Keep away from an area. The caller tells for a position and its height
    /// whether it belongs to it.
    pub fn avoid(&mut self, area: [f64; 4], inside: impl Fn(f64, f64, f64) -> bool) {
        for place in self.inside(area, inside) {
            self.toll[place] = self.toll[place].max(DANGEROUS);
        }
    }

    /// Keep away from a door, but not from the corridor in front of it.
    pub fn lock(&mut self, hinge: Spot) {
        let p = Xz::new(hinge.x, hinge.z);
        let near = |reach: f64| {
            let area = [p.x - reach, p.x + reach, p.z - reach, p.z + reach];
            self.inside(area, |x, y, z| {
                let level = hinge.y.is_none_or(|h| (h - y).abs() <= STOREY);
                level && (Xz::new(x, z) - p).length() <= reach
            })
        };
        let mut door = near(LEAF);
        door.retain(|&place| self.width(place) <= OPENING);
        if door.is_empty() {
            // A gate is wide.
            door = near(0.5 * LEAF);
        }
        for place in door {
            self.toll[place] = self.toll[place].max(SHUT);
        }
    }

    /// The room between the walls on two sides of a place, where it is less.
    fn width(&self, place: usize) -> f64 {
        let most = self.grid.cells(OPENING) + 1;
        let free = |side: usize| {
            let (mut cell, mut place, mut n) = (self.cell(place), place, 0);
            while let Some((to, next, _)) = self.next(cell, place, side).filter(|_| n < most) {
                (cell, place, n) = (to, next, n + 1);
            }
            n
        };
        let cells = (1 + free(0) + free(2)).min(1 + free(1) + free(3));
        cells as f64 * self.grid.cell
    }

    fn inside(&self, area: [f64; 4], inside: impl Fn(f64, f64, f64) -> bool) -> Vec<usize> {
        let grid = &self.grid;
        let mut out = vec![];
        let [left, right, back, front] = area;
        let span = |low: f64, high: f64, start: f64, end: usize| {
            let at = |v: f64| ((v - start) / grid.cell).clamp(0.0, end as f64) as usize;
            at(low)..(at(high) + 1).min(end)
        };
        for z in span(back, front, grid.z, grid.h) {
            for x in span(left, right, grid.x, grid.w) {
                let cell = z * grid.w + x;
                let p = grid.center(cell);
                let here = |&place: &usize| inside(p.x, f64::from(self.height[place]) * 0.01, p.z);
                out.extend(self.over(cell).filter(here));
            }
        }
        out
    }

    /// The place to walk to for a position in the game.
    pub fn near(&self, spot: Spot) -> Option<usize> {
        let (grid, p) = (&self.grid, Xz::new(spot.x, spot.z));
        let low = |v: f64, start: f64| (((v - REACH - start) / grid.cell).max(0.0)) as usize;
        let wide = grid.cells(2.0 * REACH) + 1;
        let (x0, z0) = (low(p.x, grid.x), low(p.z, grid.z));
        let mut best = None;
        for z in z0..(z0 + wide).min(grid.h) {
            for x in x0..(x0 + wide).min(grid.w) {
                let cell = z * grid.w + x;
                let far = (grid.center(cell) - p).length();
                if far > REACH {
                    continue;
                }
                for place in self.over(cell).filter(|&p| self.toll[p] != OUTSIDE) {
                    // Another storey is farther than anything beside the spot.
                    let above = spot.y.map(|y| y - f64::from(self.height[place]) * 0.01);
                    let off = above.map_or(0.0, |y| ((y - 1.0).abs() - 1.5).max(0.0));
                    let far = far + 4.0 * off;
                    // Without a height, take the highest place.
                    if best.is_none_or(|(least, _)| far <= least) {
                        best = Some((far, place));
                    }
                }
            }
        }
        best.map(|(_, place)| place)
    }

    /// Walk from a place in all directions until all of these are reached.
    pub fn search(&self, from: usize, to: &[usize]) -> Search {
        let climb = self.units(CLIMB);
        let tolls = [0, self.units(DANGER), self.units(LOCKED), 0];
        let mut rest: HashSet<_> = to.iter().copied().collect();
        let mut far = vec![NOWHERE; self.height.len()];
        let mut back = vec![NOWHERE; self.height.len()];
        // The ways of one length after the other.
        let most = ASLANT + climb + BESIDE + tolls[1].max(tolls[2]) + 1;
        let mut queue: Vec<Vec<[u32; 2]>> = vec![vec![]; most as usize];
        let (mut now, mut waiting) = (0, 1);
        far[from] = 0;
        queue[0].push([self.cell(from) as u32, from as u32]);
        while waiting > 0 {
            while let Some([cell, place]) = queue[(now % most) as usize].pop() {
                waiting -= 1;
                let place = place as usize;
                if far[place] != now {
                    continue;
                }
                if rest.remove(&place) && rest.is_empty() {
                    return Search { far, from: back };
                }
                self.steps(cell as usize, place, |cell, to, length, over| {
                    let mut next = now + length + tolls[usize::from(self.toll[to])];
                    if over {
                        next += climb;
                    }
                    if self.beside(to) {
                        next += BESIDE;
                    }
                    if next < far[to] {
                        (far[to], back[to]) = (next, place as u32);
                        queue[(next % most) as usize].push([cell as u32, to as u32]);
                        waiting += 1;
                    }
                });
            }
            now += 1;
        }
        Search { far, from: back }
    }

    /// How far it is to a place, with what makes the way longer.
    pub fn metres(&self, search: &Search, to: usize) -> Option<f64> {
        let far = search.far[to];
        (far != NOWHERE).then(|| f64::from(far) / f64::from(STRAIGHT) * self.grid.cell)
    }

    /// The way to a place as a line with as few corners as the walls allow.
    pub fn line(&self, search: &Search, to: usize) -> Option<Vec<[f64; 2]>> {
        if search.far[to] == NOWHERE {
            return None;
        }
        let mut places = vec![to];
        let mut at = to;
        while search.from[at] != NOWHERE {
            at = search.from[at] as usize;
            places.push(at);
        }
        places.reverse();
        let points: Vec<_> = places.iter().map(|&p| self.at(p)).collect();
        // Corners first, as trying every pair of places takes long.
        let mut next = places.iter().zip(&points);
        let corners: Vec<_> = simplify(&points, 0.01 * self.grid.cell)
            .into_iter()
            .filter_map(|c| next.find(|(_, p)| **p == c).map(|(&place, &p)| (place, p)))
            .collect();
        let mut out = vec![corners[0].1.point()];
        let mut n = 0;
        while n + 1 < corners.len() {
            let (mut best, mut failed) = (n + 1, 0);
            for to in n + 2..corners.len() {
                if self.clear(corners[n].0, corners[to].0) {
                    (best, failed) = (to, 0);
                } else {
                    failed += 1;
                }
                if failed > 24 {
                    break;
                }
            }
            n = best;
            out.push(corners[n].1.point());
        }
        Some(out)
    }

    /// Whether one can walk from one place to another in a straight line. Beside
    /// a wall it could cut a corner, so there the way keeps to the cells.
    fn clear(&self, from: usize, to: usize) -> bool {
        let (mut cell, mut place) = (self.cell(from), from);
        let (end, end_place) = (self.cell(to), to);
        let w = self.grid.w;
        let delta = |a: usize, b: usize| b as i64 - a as i64;
        let (dx, dz) = (delta(cell % w, end % w), delta(cell / w, end / w));
        let (nx, nz) = (dx.abs(), dz.abs());
        let sides = [if dx > 0 { 0 } else { 2 }, if dz > 0 { 1 } else { 3 }];
        let (mut x, mut z) = (0, 0);
        while x + z < nx + nz {
            // The line leaves the cell on the side that it crosses first.
            let along = (2 * x + 1) * nz < (2 * z + 1) * nx;
            let Some((to, next, false)) = self.next(cell, place, sides[usize::from(!along)]) else {
                return false;
            };
            if self.toll[next] != 0 || (next != end_place && self.beside(next)) {
                return false;
            }
            (cell, place) = (to, next);
            if along {
                x += 1;
            } else {
                z += 1;
            }
        }
        place == to
    }

    /// Level ground from (0, 0) on with a cell for each letter. None is on a `#`.
    #[cfg(test)]
    pub fn drawn(rows: &[&str], cell: f64) -> Self {
        let (w, h) = (rows[0].len(), rows.len());
        let grid = Grid {
            x: 0.0,
            z: 0.0,
            cell,
            w,
            h,
        };
        let free = |i: usize| rows[i / w].as_bytes()[i % w] != b'#';
        let mut out = Self::empty(grid);
        for i in 0..grid.len() {
            out.first.push(out.height.len() as u32);
            if free(i) {
                let open = |(x, z)| grid.step(i, x, z).is_some_and(free);
                out.links
                    .push(SIDES.map(|side| if open(side) { 0 } else { NONE }));
                out.height.push(0);
            }
        }
        out.first.push(out.height.len() as u32);
        out.toll = vec![0; out.height.len()];
        out
    }

    pub fn write(&self, out: impl Write) -> io::Result<()> {
        // A way is searched in a raid. Reading it has to be quick, not small.
        let mut out = flate2::write::DeflateEncoder::new(out, flate2::Compression::fast());
        let g = &self.grid;
        for v in [g.x, g.z, g.cell, g.w as f64, g.h as f64] {
            out.write_all(&v.to_le_bytes())?;
        }
        let counts: Vec<_> = self.first.windows(2).map(|w| (w[1] - w[0]) as u8).collect();
        out.write_all(&counts)?;
        let mut last = 0i16;
        let steps = self.height.iter().flat_map(|&y| {
            let step = y.wrapping_sub(last);
            last = y;
            step.to_le_bytes()
        });
        out.write_all(&steps.collect::<Vec<_>>())?;
        out.write_all(self.links.as_flattened())?;
        out.finish()?.flush()
    }

    pub fn read(input: impl Read) -> io::Result<Self> {
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "Invalid walkable ways");
        let mut input = flate2::read::DeflateDecoder::new(input);
        let mut head = [0.0; 5];
        for v in &mut head {
            let mut bytes = [0; 8];
            input.read_exact(&mut bytes)?;
            *v = f64::from_le_bytes(bytes);
        }
        let [x, z, cell, w, h] = head;
        let sound = head.iter().all(|v| v.is_finite()) && cell > 0.0;
        if !sound || !(1.0..=1e7).contains(&(w * h)) || w < 1.0 || h < 1.0 {
            return Err(bad());
        }
        let (w, h) = (w as usize, h as usize);
        let mut out = Self::empty(Grid { x, z, cell, w, h });
        let mut counts = vec![0; w * h];
        input.read_exact(&mut counts)?;
        let mut places = 0u32;
        for &n in &counts {
            out.first.push(places);
            places += u32::from(n);
        }
        out.first.push(places);
        let places = places as usize;
        let mut steps = vec![0; 2 * places];
        input.read_exact(&mut steps)?;
        let mut last = 0i16;
        out.height.extend(steps.chunks_exact(2).map(|b| {
            last = last.wrapping_add(i16::from_le_bytes([b[0], b[1]]));
            last
        }));
        out.links = vec![[NONE; 4]; places];
        input.read_exact(out.links.as_flattened_mut())?;
        out.toll = vec![0; places];
        // A search follows the links without looking.
        for cell in 0..w * h {
            for place in out.over(cell) {
                for (link, (x, z)) in out.links[place].into_iter().zip(SIDES) {
                    let there = || out.grid.step(cell, x, z).map(|to| out.over(to).len());
                    if link != NONE && there().is_none_or(|n| usize::from(link & !OVER) >= n) {
                        return Err(bad());
                    }
                }
            }
        }
        Ok(out)
    }
}

/// What is in the way around each surface, as far as half a cell to each side.
/// The walls of the floor plan are cut above the drawn floors. Here they have to
/// be right on a bridge or a landing between two of them as well.
struct Around {
    /// Three lines lead to each side: one from the middle, and one to the left
    /// and to the right of it by a third of a cell. A bit for each line that
    /// ends at something one can climb, and at a wall.
    low: Vec<u16>,
    tall: Vec<u16>,
    /// Centimetres from the middle to a wall on each side.
    room: Vec<[u8; 4]>,
}

impl Around {
    fn read(
        index: &mut Index,
        colliders: &Colliders,
        grid: &Grid,
        levels: &Levels,
        stands: &[bool],
    ) -> io::Result<Self> {
        let mut out = Self {
            low: vec![0; stands.len()],
            tall: vec![0; stands.len()],
            room: vec![[u8::MAX; 4]; stands.len()],
        };
        for block in grid.blocks() {
            let [x0, x1, z0, z1] = block;
            grid.query(index, block, |face| {
                let surface = Surface::new(face.points);
                let area = surface.area_squared();
                let flat = surface.normal.y * surface.normal.y > 0.25 * area;
                let kind = colliders.kinds.get(face.id as usize);
                // A door may open.
                if area == 0.0 || flat || matches!(kind, Some(Kind::Backdrop | Kind::Door)) {
                    return;
                }
                for axis in 0..2 {
                    // Along the lines, across them and the height. The middle of
                    // each cell is a whole number.
                    let corners = face.points.map(|p| {
                        let x = (p.pos.x - grid.x) / grid.cell - 0.5;
                        let z = (p.pos.z - grid.z) / grid.cell - 0.5;
                        if axis == 0 {
                            [x, z, p.y]
                        } else {
                            [z, x, p.y]
                        }
                    });
                    let (along, across) = if axis == 0 {
                        (x0..x1, z0..z1)
                    } else {
                        (z0..z1, x0..x1)
                    };
                    let [a, b, c] = corners.map(|p| p[1]);
                    let from = a.min(b).min(c).max(across.start as f64 - 0.4);
                    let to = a.max(b).max(c).min(across.end as f64 - 0.6);
                    let mut line = (from * 3.0).ceil();
                    while line <= to * 3.0 {
                        let (at, row) = (line / 3.0, (line / 3.0).round());
                        let part = (line - row * 3.0 + 1.0) as usize;
                        line += 1.0;
                        let Some([p, q]) = cut(corners, at) else {
                            continue;
                        };
                        let first = p[0].min(q[0]).round().max(along.start as f64) as usize;
                        let last = p[0].max(q[0]).round().min(along.end as f64 - 1.0);
                        if last < 0.0 {
                            continue;
                        }
                        for col in first..=last as usize {
                            let cell = if axis == 0 {
                                row as usize * grid.w + col
                            } else {
                                col * grid.w + row as usize
                            };
                            for k in levels.of(cell).filter(|&k| stands[k]) {
                                out.mark(
                                    [p, q],
                                    col as f64,
                                    levels.height[k],
                                    [k, axis, part],
                                    grid,
                                );
                            }
                        }
                    }
                }
            })?;
        }
        Ok(out)
    }

    /// Note where a face is in the way of someone on a surface.
    fn mark(
        &mut self,
        [p, q]: [[f64; 2]; 2],
        middle: f64,
        feet: f32,
        [k, axis, part]: [usize; 3],
        grid: &Grid,
    ) {
        for height in [WAIST, TALL] {
            let y = f64::from(feet) + height;
            if (p[1] > y) == (q[1] > y) {
                continue;
            }
            let far = p[0] + (q[0] - p[0]) * (y - p[1]) / (q[1] - p[1]) - middle;
            // A wall right between two cells counts for both.
            if far.abs() > 0.5 + 1e-6 {
                continue;
            }
            let side = if far >= 0.0 { axis } else { axis + 2 };
            let bit = 1 << (3 * side + part);
            if height == WAIST {
                self.low[k] |= bit;
            } else {
                self.tall[k] |= bit;
                if part == 1 {
                    let room = &mut self.room[k][side];
                    *room = (*room).min((far.abs() * grid.cell * 100.0) as u8);
                }
            }
        }
    }

    /// Whether one gets from a surface to the next one on a side, and has to
    /// climb. A third of a cell beside the middle is enough for a doorway.
    fn open(&self, k: usize, n: usize, side: usize) -> Option<bool> {
        let wide = |bits: &[u16]| {
            let lines = (bits[k] >> (3 * side)) | (bits[n] >> (3 * ((side + 2) % 4)));
            lines & 0b010 == 0 && lines & 0b101 != 0b101
        };
        let fits = !self.narrow(k) && !self.narrow(n) && wide(&self.tall);
        fits.then(|| !wide(&self.low))
    }

    /// Whether the walls on two sides leave no room for a player.
    fn narrow(&self, k: usize) -> bool {
        let room = self.room[k];
        [0, 1].into_iter().any(|side| {
            let (a, b) = (room[side], room[side + 2]);
            a.max(b) < u8::MAX && f64::from(a) + f64::from(b) < 100.0 * BODY
        })
    }
}

/// Where a face crosses a line, as the place along the line and the height.
fn cut(corners: [[f64; 3]; 3], at: f64) -> Option<[[f64; 2]; 2]> {
    let [a, b, c] = corners;
    let mut ends = [(a, b), (b, c), (c, a)]
        .into_iter()
        .filter(|(p, q)| (p[1] > at) != (q[1] > at))
        .map(|(p, q)| {
            let t = (at - p[1]) / (q[1] - p[1]);
            [p[0] + (q[0] - p[0]) * t, p[2] + (q[2] - p[2]) * t]
        });
    Some([ends.next()?, ends.next()?])
}
