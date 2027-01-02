//! Every surface one can stand on, and which of them belong to which floor.
use super::super::geometry::Surface;
use super::super::tgeo::{Index, Vertex};
use super::super::Xz;
use super::colliders::Kind;
use super::grid::{Grid, MARGIN};
use super::walls::Barriers;
use crate::content::Buildings;
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet, VecDeque};
use std::io;

/// Floors are chosen by the height of the camera, not of the feet.
pub const EYES: f64 = 1.6;
/// The highest step one can jump up.
const CLIMB: f32 = 1.0;
/// The highest step one jumps down, such as into an empty pool. With more, some
/// roofs would count as floors.
const DROP: f32 = 1.4;
/// The highest step one walks up without a jump.
pub const STEP: f32 = 0.55;
/// The highest step on a level floor.
const FLAT: f32 = 0.1;
/// Room to stand.
pub const ROOF: f32 = 1.8;
/// A doorway is at least this high.
const DOORWAY: f32 = 1.65;
/// Nothing this far up is a ceiling.
const HIGH: f32 = 15.0;
/// Stairs lead at least this much higher.
const RISE: f32 = 1.2;
/// The least height from one floor to the next.
const STOREY: f32 = 2.4;
/// One floor of a house is shown also where the way to another is this much
/// shorter, and a way through a rock instead of its top.
const HOUSE: u32 = 50;
/// One climbs at least this far to a roof, in centimetres.
const HIGH_UP: u32 = 300;
/// Anything smaller can be the top of an object, in square metres. A railway
/// car is one of the largest.
pub const LARGE: f64 = 60.0;
/// The least size of a room on an upper floor, in square metres.
pub const ROOM: f64 = 8.0;
const NONE: u32 = u32::MAX;

struct Extent {
    low: f64,
    high: f64,
    bounds: Vec<[f64; 4]>,
}

impl Extent {
    fn read(height: &Value, bounds: &Value) -> Self {
        let pair = |v: &Value| Some([v[0].as_f64()?, v[1].as_f64()?]);
        Self {
            low: height[0].as_f64().unwrap_or(f64::NEG_INFINITY),
            high: height[1].as_f64().unwrap_or(f64::INFINITY),
            bounds: bounds
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|b| {
                    let (p, q) = (pair(&b[0])?, pair(&b[1])?);
                    Some([
                        p[0].min(q[0]),
                        p[0].max(q[0]),
                        p[1].min(q[1]),
                        p[1].max(q[1]),
                    ])
                })
                .collect(),
        }
    }

    fn covers(&self, p: Xz, y: f64) -> bool {
        y >= self.low
            && y < self.high
            && (self.bounds.is_empty()
                || self
                    .bounds
                    .iter()
                    .any(|b| p.x >= b[0] && p.x <= b[1] && p.z >= b[2] && p.z <= b[3]))
    }
}

/// The floors of a map definition, chosen as the map view does.
pub struct Floors {
    ground: Extent,
    upper: Vec<Vec<Extent>>,
    buildings: Buildings,
    /// Whether there is a published drawing. The plan is all there is without.
    pub published: bool,
}

impl Floors {
    pub fn read(def: &Value) -> Self {
        let upper = def["layers"].as_array().into_iter().flatten().map(|l| {
            let extents = l["extents"].as_array().into_iter().flatten();
            extents
                .map(|e| Extent::read(&e["height"], &e["bounds"]))
                .collect()
        });
        let published = def["svgPath"].as_str().is_some_and(|p| !p.is_empty());
        let mut ground = Extent::read(&def["heightRange"], &Value::Null);
        if !published {
            // A road can rise out of the range of the ground. The map view shows
            // the ground wherever no layer fits.
            ground.high = f64::INFINITY;
        }
        Self {
            ground,
            upper: upper.collect(),
            buildings: Buildings::read(&def["buildings"]),
            published,
        }
    }

    /// 0 for the ground, 1 + n for a layer.
    pub fn at(&self, p: Xz, feet: f32) -> Option<usize> {
        self.chosen(p, f64::from(feet) + EYES)
    }

    /// The floor for the height of a player, which can be that of the camera or
    /// of the feet.
    pub fn chosen(&self, p: Xz, y: f64) -> Option<usize> {
        let building = self.buildings.at(p.x, p.z);
        if let Some(floor) = building.and_then(|b| b.floor(y)) {
            return Some((floor + 1) as usize);
        }
        let layer = self
            .upper
            .iter()
            .position(|l| l.iter().any(|e| e.covers(p, y)));
        match layer {
            Some(i) => Some(i + 1),
            None => self.ground.covers(p, y).then_some(0),
        }
    }

    /// How far one stands above the start of a floor in a measured building.
    pub fn measured(&self, p: Xz, feet: f32) -> Option<f64> {
        let feet = f64::from(feet);
        let (_, start) = self.buildings.at(p.x, p.z)?.storey(feet + EYES)?;
        Some(feet - start)
    }

    /// Whether this is the deck of a ship. In a town it is the roof beside a
    /// storey.
    fn deck(&self, p: Xz, feet: f32) -> bool {
        let above = self.measured(p, feet).filter(|_| !self.published);
        above.is_some_and(|y| y < ROOF.into())
    }

    /// Whether this is measured to lie above the ground floor.
    fn upstairs(&self, p: Xz, feet: f32) -> bool {
        let building = self.buildings.at(p.x, p.z);
        building.is_some_and(|b| b.upstairs(feet.into()))
    }

    /// The layer that begins next above.
    fn next(&self, p: Xz, feet: f32) -> Option<usize> {
        let y = f64::from(feet) + EYES;
        let all = self.upper.iter().zip(1..);
        all.flat_map(|(layer, n)| layer.iter().map(move |e| (e.low, e, n)))
            .filter(|(low, e, _)| *low > y && e.covers(p, *low))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, _, n)| n)
    }
}

/// Every level surface over each cell, lowest first.
pub struct Levels {
    first: Vec<u32>,
    count: Vec<u8>,
    pub height: Vec<f32>,
    kind: Vec<Kind>,
    /// Whether it looks up. Nobody stands on the underside of a ceiling.
    floor: Vec<bool>,
    /// The highest surface of any slope over each cell, without rocks.
    pub top: Vec<f32>,
    /// How much higher a rock is than the ground, the buildings and the sea.
    pub rock: Vec<f32>,
}

impl Levels {
    pub fn read(index: &mut Index, kinds: &[Kind], grid: &Grid, sea: f32) -> io::Result<Self> {
        let mut levels = Self {
            first: vec![0; grid.len()],
            count: vec![0; grid.len()],
            height: vec![],
            kind: vec![],
            floor: vec![],
            top: vec![f32::NEG_INFINITY; grid.len()],
            rock: vec![f32::NEG_INFINITY; grid.len()],
        };
        let mut found: Vec<(u32, f32, Kind, bool)> = vec![];
        let mut built = vec![f32::NEG_INFINITY; grid.len()];
        for block in grid.blocks() {
            let [x0, x1, z0, z1] = block;
            found.clear();
            let (top, rock) = (&mut levels.top, &mut levels.rock);
            grid.query(index, block, |face| {
                let points = face.points;
                let kind = match kinds[face.id as usize] {
                    Kind::Door => Kind::Thing,
                    kind => kind,
                };
                if matches!(kind, Kind::Tree | Kind::Backdrop | Kind::Hidden) {
                    return;
                }
                let surface = Surface::new(points);
                let area = surface.area_squared();
                let up = surface.normal.y * surface.normal.y;
                if up <= 1e-6 * area {
                    return;
                }
                let floor = surface.normal.y > 0.0;
                // Stairs are up to 50 degrees steep.
                let steepest = if floor { 0.41 } else { 0.5 };
                let level = up >= steepest * area;
                let span = |at: fn(&Vertex) -> f64, start: f64, from: usize, to: usize| {
                    let v = [at(&points[0]), at(&points[1]), at(&points[2])];
                    let least = v[0].min(v[1]).min(v[2]);
                    let most = v[0].max(v[1]).max(v[2]);
                    let first = ((least - start) / grid.cell - 0.5).ceil().max(from as f64);
                    let last = ((most - start) / grid.cell - 0.5).floor() + 1.0;
                    first as usize..last.clamp(0.0, to as f64) as usize
                };
                for z in span(|v| v.pos.z, grid.z, z0, z1) {
                    for x in span(|v| v.pos.x, grid.x, x0, x1) {
                        let i = z * grid.w + x;
                        let [s, t] = surface.barycentric(grid.center(i));
                        if s >= -1e-8 && t >= -1e-8 && s + t <= 1.0 + 1e-8 {
                            let y = surface.height(s, t) as f32;
                            if kind == Kind::Rock {
                                rock[i] = rock[i].max(y);
                            } else {
                                top[i] = top[i].max(y);
                            }
                            if matches!(kind, Kind::Built | Kind::Block) {
                                built[i] = built[i].max(y);
                            }
                            if level {
                                found.push((i as u32, y, kind, floor));
                            }
                        }
                    }
                }
            })?;
            found.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            let mut floor = false;
            for (k, &(i, y, kind, up)) in found.iter().enumerate() {
                floor |= up;
                // Of a stack of thin layers only the top matters.
                if found
                    .get(k + 1)
                    .is_some_and(|next| next.0 == i && next.1 - y <= 0.3)
                {
                    continue;
                }
                let floor = std::mem::take(&mut floor);
                let i = i as usize;
                if levels.count[i] == 0 {
                    levels.first[i] = levels.height.len() as u32;
                }
                if levels.count[i] < u8::MAX {
                    // The floor of a hut is below its roof.
                    let last = levels.of(i).last().filter(|&k| y - levels.height[k] > ROOF);
                    if let Some(last) = last.filter(|&k| [kind, levels.kind[k]] == [Kind::Thing; 2])
                    {
                        levels.kind[last] = Kind::Built;
                    }
                    levels.count[i] += 1;
                    levels.height.push(y);
                    levels.kind.push(kind);
                    levels.floor.push(floor);
                }
            }
        }
        levels.height.shrink_to_fit();
        levels.kind.shrink_to_fit();
        levels.floor.shrink_to_fit();
        for (rock, built) in levels.rock.iter_mut().zip(built) {
            *rock -= built.max(sea);
        }
        Ok(levels)
    }

    pub fn of(&self, cell: usize) -> std::ops::Range<usize> {
        let first = self.first[cell] as usize;
        first..first + self.count[cell] as usize
    }

    /// How far it is to the next surface above.
    fn room(&self, cell: usize, k: usize) -> f32 {
        let next = (k + 1 < self.of(cell).end).then(|| self.height[k + 1]);
        next.map_or(f32::INFINITY, |y| y - self.height[k])
    }

    /// Whether one can stand here, below the next surface.
    pub fn free(&self, cell: usize, k: usize) -> bool {
        self.floor[k] && self.room(cell, k) > ROOF
    }

    /// Whether one can stand below it.
    fn hangs(&self, cell: usize, k: usize) -> bool {
        k == self.of(cell).start || self.height[k] - self.height[k - 1] > ROOF
    }

    pub fn roofed(&self, cell: usize, y: f32) -> bool {
        self.top[cell] > y + ROOF
    }

    /// Whether the next surface above is a ceiling. It is no large box and not
    /// far up.
    pub fn ceiling(&self, cell: usize, y: f32) -> bool {
        let next = self.of(cell).find(|&k| self.height[k] > y + ROOF);
        next.is_some_and(|k| self.kind[k] != Kind::Block && self.height[k] < y + HIGH)
    }

    /// Where players are: the connected surfaces with the most room below other
    /// surfaces. Roofs have none, also where all of the map is tunnels.
    fn inhabited(&self, grid: &Grid) -> Vec<bool> {
        let mut free = vec![false; self.height.len()];
        for cell in 0..grid.len() {
            for k in self.of(cell) {
                free[k] = self.free(cell, k);
            }
        }
        let room = |part: &Vec<(u32, u32)>| {
            let below = part
                .iter()
                .filter(|&&(cell, k)| self.roofed(cell as usize, self.height[k as usize]));
            below.count()
        };
        let parts = self.parts(grid, CLIMB, |k| free[k]);
        let mut out = vec![false; self.height.len()];
        for (_, k) in parts.into_iter().max_by_key(room).into_iter().flatten() {
            out[k as usize] = true;
        }
        out
    }

    /// Climb from open ground to every surface that can be reached. The way
    /// with the least climbing tells the ground floor from those above it. The
    /// cost is one per cell walked plus one per centimetre climbed.
    fn climb(&self, grid: &Grid, floors: &Floors) -> Vec<u32> {
        let inhabited = self.inhabited(grid);
        let top: Vec<_> = (0..grid.len())
            .map(|cell| {
                let p = grid.center(cell);
                let ground =
                    |&k: &usize| floors.at(p, self.height[k]) == Some(0) && self.free(cell, k);
                let mut all = self.of(cell).rev().filter(ground);
                let top = all.next().filter(|&k| inhabited[k])?;
                // An upper storey is no open ground.
                let storey = self.roofed(cell, self.height[top]) && all.any(|k| inhabited[k]);
                (!storey).then_some(top)
            })
            .collect();
        let mask: Vec<_> = top.iter().map(Option::is_some).collect();
        let height = |cell: usize| top[cell].map_or(f32::NAN, |k| self.height[k]);
        // With a jump one also gets to roofs.
        let step = stride(grid);
        let open = grid.parts(&mask, |a, b| (height(a) - height(b)).abs() <= step);
        let open = open.into_iter().max_by_key(Vec::len).unwrap_or_default();
        // All of a map can be tunnels. Then its largest floor is the ground, and
        // the top of a tunnel is no way.
        let buried = 10 * open.len() < inhabited.iter().filter(|&&i| i).count();
        let start = if buried {
            let parts = self.parts(grid, FLAT, |k| inhabited[k]);
            parts.into_iter().max_by_key(Vec::len).unwrap_or_default()
        } else {
            let tops = open
                .into_iter()
                .filter_map(|i| Some((i as u32, top[i]? as u32)));
            tops.collect()
        };
        let mut cost = vec![NONE; self.height.len()];
        let mut queue = BinaryHeap::new();
        for (cell, k) in start {
            let rock = self.kind[k as usize] == Kind::Rock;
            cost[k as usize] = if rock { HOUSE } else { 0 };
            queue.push((Reverse(cost[k as usize]), cell, k));
        }
        while let Some((Reverse(spent), cell, k)) = queue.pop() {
            if cost[k as usize] != spent {
                continue;
            }
            let y = self.height[k as usize];
            for to in grid.sides(cell as usize) {
                for n in self.of(to) {
                    let rise = (self.height[n] - y).abs();
                    let most = if self.height[n] < y { DROP } else { CLIMB };
                    let above = buried && !self.roofed(to, self.height[n]);
                    let total = spent + 1 + (rise * 100.0) as u32 + if above { 1000 } else { 0 };
                    if rise <= most && total < cost[n] && self.free(to, n) {
                        cost[n] = total;
                        queue.push((Reverse(total), to as u32, n as u32));
                    }
                }
            }
        }
        cost
    }

    /// The levels of each part that is connected by steps, with their cells.
    fn parts(&self, grid: &Grid, step: f32, of: impl Fn(usize) -> bool) -> Vec<Vec<(u32, u32)>> {
        let mut rest: Vec<bool> = (0..self.height.len()).map(of).collect();
        let mut out = vec![];
        for start in 0..grid.len() {
            for first in self.of(start) {
                if !std::mem::take(&mut rest[first]) {
                    continue;
                }
                let mut part = vec![(start as u32, first as u32)];
                let mut next = 0;
                while let Some(&(cell, k)) = part.get(next) {
                    next += 1;
                    for to in grid.sides(cell as usize) {
                        for n in self.of(to) {
                            let rise = (self.height[n] - self.height[k as usize]).abs();
                            if rise <= step && std::mem::take(&mut rest[n]) {
                                part.push((to as u32, n as u32));
                            }
                        }
                    }
                }
                out.push(part);
            }
        }
        out
    }

    /// One can jump on a car or a crate, but their tops are not the floor.
    fn leave_tops(&self, grid: &Grid, floors: &Floors, cost: &mut [u32]) {
        let step = stride(grid);
        let least = (LARGE / (grid.cell * grid.cell)) as usize;
        let mut floor = vec![false; cost.len()];
        for part in self.parts(grid, step, |k| {
            cost[k] != NONE && self.kind[k] != Kind::Thing
        }) {
            if part.len() >= least {
                part.iter().for_each(|&(_, k)| floor[k as usize] = true);
            }
        }
        for part in self.parts(grid, step, |k| cost[k] != NONE && !floor[k]) {
            let (mut bottom, mut top, mut sum) = (f32::MAX, f32::MIN, 0.0);
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for &(cell, k) in &part {
                let y = self.height[k as usize];
                (bottom, top, sum) = (bottom.min(y), top.max(y), sum + y);
                for to in grid.sides(cell as usize) {
                    for n in self
                        .of(to)
                        .filter(|&n| floor[n] && climbs(self.height[n], y))
                    {
                        low = low.min(self.height[n]);
                        high = high.max(self.height[n]);
                    }
                }
            }
            let platform = sum / part.len() as f32 <= high + 0.7;
            let stairs = high - low >= RISE || top - bottom >= STOREY;
            // The beams of a catwalk are things, but not the plates between them.
            let hangs = part.iter().filter(|&&(cell, k)| {
                let (cell, k) = (cell as usize, k as usize);
                let upper = floors.at(grid.center(cell), self.height[k]) > Some(0);
                upper && self.kind[k] != Kind::Thing && self.hangs(cell, k)
            });
            let catwalk = 3 * hangs.count() > part.len();
            if !platform && !stairs && !catwalk {
                part.iter().for_each(|&(_, k)| cost[k as usize] = NONE);
            }
        }
    }

    /// The height of each floor of the drawing over each cell, or not a number
    /// where it has none. And whether the highest surface there is no roof but
    /// ground, such as a ramp, a garden or a bridge.
    pub fn floors(&self, grid: &Grid, floors: &Floors) -> (Vec<Vec<f32>>, Vec<bool>) {
        let climbed = self.climb(grid, floors);
        let mut cost = climbed.clone();
        self.leave_tops(grid, floors, &mut cost);
        let mut out = vec![vec![f32::NAN; grid.len()]; floors.upper.len() + 1];
        let mut best = vec![(true, NONE); out.len()];
        for (cell, p) in (0..grid.len()).map(|i| (i, grid.center(i))) {
            best.fill((true, NONE));
            for k in self.of(cell) {
                if cost[k] == NONE {
                    continue;
                }
                let y = self.height[k];
                let Some(floor) = floors.at(p, y) else {
                    continue;
                };
                let measured = floors.measured(p, y);
                // An upper floor is indoors. This leaves out the roofs beside it.
                let fits = match floor {
                    0 => measured.is_some() || self.easiest(cell, k, &cost),
                    _ => floors.deck(p, y) || self.roofed(cell, y),
                };
                // Stairs and beds can be high enough for a floor that lies above
                // them. They count only where it has nothing else.
                let way = (measured.is_some_and(|y| y < 0.0), cost[k]);
                if way < best[floor] && fits {
                    best[floor] = way;
                    out[floor][cell] = y;
                }
            }
        }
        self.complete(grid, floors, &cost, &mut out[0]);
        self.unite(grid, floors, &cost, &mut out[0]);
        self.mend(grid, &cost, &mut out[0]);
        self.lift(grid, floors, &cost, &mut out);
        (1..out.len()).for_each(|n| leave_furniture(grid, n, &mut out));
        for height in &mut out {
            self.open_doorways(grid, height);
        }
        let ground = |cell: usize| {
            let top = self.of(cell).last();
            let top = top.filter(|&k| !self.roofed(cell, self.height[k]));
            top.is_some_and(|k| {
                // One gets on a small bridge, but not from the floor below it.
                let high = 100.0 * (self.height[k] - out[0][cell]) > HIGH_UP as f32;
                cost[k] < HIGH_UP || (climbed[k] < HIGH_UP && high)
            })
        };
        let ground = (0..grid.len()).map(ground).collect();
        (out, ground)
    }

    /// A doorway is often lower than the room to stand. Carry the floor on from
    /// one side of the wall to the other.
    fn open_doorways(&self, grid: &Grid, height: &mut [f32]) {
        let start = height.to_vec();
        let low = |cell: usize, y: f32| {
            self.of(cell).find(|&k| {
                let low = (DOORWAY..=ROOF).contains(&self.room(cell, k));
                low && self.floor[k] && (self.height[k] - y).abs() <= STEP
            })
        };
        let deep = grid.cells(1.0) as isize;
        for i in (0..grid.len()).filter(|&i| !start[i].is_nan()) {
            for (x, z) in [(1, 0), (0, 1)] {
                let (mut y, mut way) = (start[i], vec![]);
                for n in (1..=deep + 1).map_while(|n| grid.step(i, n * x, n * z)) {
                    if (start[n] - y).abs() <= STEP {
                        way.iter().for_each(|&(cell, y)| height[cell] = y);
                    }
                    let Some(k) = low(n, y).filter(|_| start[n].is_nan()) else {
                        break;
                    };
                    y = self.height[k];
                    way.push((n, y));
                }
            }
        }
    }

    /// Whether no other surface here is much easier to get to. By its height, a
    /// gallery can belong to the ground floor when the hall below it does not.
    fn easiest(&self, cell: usize, k: usize, cost: &[u32]) -> bool {
        self.of(cell)
            .all(|n| cost[k] <= cost[n].saturating_add(HOUSE))
    }

    /// Two storeys can lie in the range of one floor, which shows the lower one.
    /// The next floor above shows the other if it has none there, but not in an
    /// atrium, where it is open to the storey below.
    fn lift(&self, grid: &Grid, floors: &Floors, cost: &[u32], out: &mut [Vec<f32>]) {
        let hidden = |cell: usize| {
            let p = grid.center(cell);
            let above = |y: f32| floors.at(p, y).is_some_and(|n| y - out[n][cell] > ROOF);
            let all = self.of(cell).filter(|&k| cost[k] != NONE);
            all.map(|k| self.height[k])
                .filter(|&y| above(y) && self.roofed(cell, y) && floors.measured(p, y).is_none())
                .filter_map(|y| Some((y, floors.next(p, y)?)))
                .find(|&(_, n)| out[n][cell].is_nan())
        };
        let storey: Vec<_> = (0..grid.len()).map(hidden).collect();
        let mask: Vec<_> = storey.iter().map(Option::is_some).collect();
        let joined = |a: usize, b: usize| {
            let both = storey[a].zip(storey[b]);
            both.is_some_and(|((a, n), (b, m))| n == m && (a - b).abs() <= STEP)
        };
        for cells in grid.parts(&mask, joined) {
            let Some((_, n)) = storey[cells[0]] else {
                continue;
            };
            let sides = cells.iter().flat_map(|&i| grid.sides(i));
            let edge: Vec<_> = sides.filter(|&i| !mask[i]).collect();
            let open = edge.iter().filter(|&&i| !out[n][i].is_nan()).count();
            if 2 * open < edge.len() {
                for i in cells {
                    out[n][i] = storey[i].map_or(f32::NAN, |(y, _)| y);
                }
            }
        }
    }

    /// One can walk into a house on a slope on two of its floors. Carry on the
    /// upper one through all of the house.
    fn unite(&self, grid: &Grid, floors: &Floors, cost: &[u32], height: &mut [f32]) {
        let mut queue: VecDeque<usize> = (0..grid.len())
            .filter(|&i| grid.sides(i).any(|n| height[i] - height[n] > ROOF))
            .collect();
        while let Some(i) = queue.pop_front() {
            for n in grid.sides(i) {
                let below = self.of(n).find(|&k| self.height[k] == height[n]);
                let Some(below) = below else { continue };
                let above = (below + 1..self.of(n).end).find(|&k| {
                    let y = self.height[k];
                    (y - height[i]).abs() <= STEP
                        && cost[k] <= cost[below].saturating_add(HOUSE)
                        && self.roofed(n, y)
                        && floors.at(grid.center(n), y) == Some(0)
                });
                if let Some(k) = above {
                    height[n] = self.height[k];
                    queue.push_back(n);
                }
            }
        }
    }

    /// The cells of a room and of the stairs indoors that lead up from it to
    /// another storey, or none if it has no stairs.
    pub fn stairs(
        &self,
        grid: &Grid,
        height: &[f32],
        room: &[usize],
        open: impl Fn(usize, usize) -> bool,
    ) -> Vec<usize> {
        let mut out = vec![];
        let mut ways: Vec<_> = room.iter().map(|&i| (i, height[i], height[i])).collect();
        // Start with the lowest, as the first steps can be a part of the room.
        ways.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        let mut seen = HashSet::new();
        let mut storey = false;
        while let Some((cell, y, floor)) = ways.pop() {
            if y - height[cell] > ROOF {
                storey = true;
                continue;
            }
            out.push(cell);
            for to in grid.sides(cell).filter(|&to| open(cell, to)) {
                for k in self.of(to).filter(|&k| self.free(to, k)) {
                    let next = self.height[k];
                    let step = (y - FLAT..=y + STEP).contains(&next) && next > floor + FLAT;
                    if step && self.roofed(to, next) && seen.insert(k) {
                        ways.push((to, next, floor));
                    }
                }
            }
        }
        if !storey {
            out.clear();
        }
        out
    }

    /// The cells of every floor that one gets to from some of the ground floor.
    /// The way leads over all surfaces, also those between the floors such as
    /// stairs, but not through the walls of a floor about as high.
    pub fn entered(
        &self,
        grid: &Grid,
        floors: &[Vec<f32>],
        near: &[Vec<f32>],
        walls: &[Barriers],
        start: &[bool],
    ) -> Vec<Vec<bool>> {
        let on = |floor: &[f32], i: usize| self.of(i).find(|&k| self.height[k] == floor[i]);
        // A floor goes on through low doorways.
        let stands = |i: usize, k: usize| {
            self.free(i, k) || floors.iter().any(|floor| floor[i] == self.height[k])
        };
        let mut seen = vec![false; self.height.len()];
        let mut ways: Vec<_> = (0..grid.len())
            .filter(|&i| start[i])
            .filter_map(|i| Some((i, on(&floors[0], i)?)))
            .collect();
        ways.iter().for_each(|&(_, k)| seen[k] = true);
        while let Some((i, k)) = ways.pop() {
            let y = self.height[k];
            for to in grid.sides(i) {
                for n in self.of(to) {
                    let next = self.height[n];
                    if seen[n] || !climbs(y, next) || !stands(to, n) {
                        continue;
                    }
                    let wall = |(floor, walls): (&Vec<f32>, &Barriers)| {
                        let here = [floor[i] - y, floor[to] - next];
                        here.iter().all(|up| up.abs() < ROOF) && !walls.wide(i, to)
                    };
                    if !near.iter().zip(walls).any(wall) {
                        seen[n] = true;
                        ways.push((to, n));
                    }
                }
            }
        }
        let cells = |floor: &Vec<f32>| {
            let seen = |i: usize| on(floor, i).is_some_and(|k| seen[k]);
            (0..grid.len()).map(seen).collect()
        };
        floors.iter().map(cells).collect()
    }

    /// Another floor shows through where a wall or a large thing stands on the
    /// ground floor. Take the height around it.
    fn mend(&self, grid: &Grid, cost: &[u32], height: &mut [f32]) {
        let start = height.to_vec();
        let near = |i| (-1..=1).flat_map(move |x| (-1..=1).filter_map(move |z| grid.step(i, x, z)));
        let highest = |i| near(i).map(|n| start[n]).fold(f32::NAN, f32::max);
        for i in (0..grid.len()).filter(|&i| highest(i) - start[i] > ROOF) {
            let closed = near(i).map(highest).fold(f32::NAN, f32::min);
            // Where one can stand on both, the lower one is easier to get to.
            let above = self.of(i).any(|k| {
                let y = self.height[k];
                cost[k] != NONE && y > start[i] + ROOF && y < closed + STEP
            });
            if closed - start[i] > ROOF && !above {
                height[i] = closed;
            }
        }
        let step = stride(grid);
        let known: Vec<_> = height.iter().map(|y| !y.is_nan()).collect();
        let large = (LARGE / (grid.cell * grid.cell)) as usize;
        for part in grid.parts(&known, |a, b| (height[a] - height[b]).abs() <= step) {
            if part.len() >= large {
                continue;
            }
            // A pit first, then a peak.
            for up in [1.0, -1.0] {
                let ways = part
                    .iter()
                    .flat_map(|&i| grid.sides(i).map(move |n| (i, n)));
                let edge = ways
                    .map(|(i, n)| (up * height[n], up * (height[n] - height[i])))
                    .filter(|(_, rise)| rise.abs() > step || rise.is_nan())
                    .map(|(y, rise)| (rise > ROOF).then_some(y))
                    .reduce(|a, b| Some(a?.min(b?)));
                if let Some(Some(edge)) = edge {
                    part.iter().for_each(|&i| height[i] = up * edge);
                }
            }
        }
    }

    /// Part of the ground floor can belong to another floor of the drawing by
    /// its height. Carry on as far as one can walk without much climbing, the
    /// easiest way first.
    fn complete(&self, grid: &Grid, floors: &Floors, cost: &[u32], height: &mut [f32]) {
        let start = height.to_vec();
        let mut queue: BinaryHeap<_> = (0..grid.len())
            .filter(|&i| !start[i].is_nan() && grid.sides(i).any(|n| start[n].is_nan()))
            .map(|i| (Reverse(0), i, i))
            .collect();
        while let Some((_, i, from)) = queue.pop() {
            for n in grid.sides(i) {
                if !height[n].is_nan() {
                    continue;
                }
                let near = |k: &usize| (self.height[*k] - height[i]).abs();
                let upstairs = |k: usize| floors.upstairs(grid.center(n), self.height[k]);
                let next = self
                    .of(n)
                    .filter(|&k| cost[k] != NONE && near(&k) <= STEP && self.easiest(n, k, cost))
                    .filter(|&k| !upstairs(k))
                    .min_by(|a, b| near(a).total_cmp(&near(b)));
                if let Some(k) = next.filter(|&k| (self.height[k] - start[from]).abs() <= ROOF) {
                    height[n] = self.height[k];
                    queue.push((Reverse(cost[k]), n, from));
                }
            }
        }
    }

    /// The level of a cell that carries on a height best, or the same height.
    fn follow(&self, cell: usize, y: f32) -> f32 {
        let near = |k: &usize| (self.height[*k] - y).abs();
        let best = self.of(cell).min_by(|a, b| near(a).total_cmp(&near(b)));
        best.filter(|k| near(k) <= STEP)
            .map_or(y, |k| self.height[k])
    }

    /// Continue a floor for some metres beyond its edge and below objects.
    pub fn extend(&self, grid: &Grid, height: &[f32], metres: f64) -> Vec<f32> {
        let mut out = height.to_vec();
        grid.extend(&mut out, grid.cells(metres), |i, y| self.follow(i, y));
        out
    }
}

/// On a bed or a table one is as high as the next floor begins. What is smaller
/// than a room and mostly a step above another floor does not belong to it.
fn leave_furniture(grid: &Grid, n: usize, out: &mut [Vec<f32>]) {
    let mut known: Vec<_> = out[n].iter().map(|h| !h.is_nan()).collect();
    grid.close(&mut known);
    for part in grid.groups(&known) {
        if part.len() as f64 * grid.cell * grid.cell >= ROOM {
            continue;
        }
        let (mut steps, mut edge) = (0, 0);
        for &i in &part {
            for to in grid.sides(i).filter(|&to| !known[to]) {
                let mut down = out.iter().map(|floor| out[n][i] - floor[to]);
                steps += usize::from(down.any(|y| (0.0..ROOF).contains(&y)));
                edge += 1;
            }
        }
        if 2 * steps > edge {
            part.into_iter().for_each(|i| out[n][i] = f32::NAN);
        }
    }
}

/// The lower side of an edge sees a wall there. Move the edge one cell away
/// from it.
pub fn lower(grid: &Grid, height: &[f32]) -> Vec<f32> {
    let mut out = height.to_vec();
    for (i, y) in out.iter_mut().enumerate() {
        for dx in -1..=1 {
            for dz in -1..=1 {
                if let Some(n) = grid.step(i, dx, dz) {
                    if height[i] - height[n] > 0.5 {
                        *y = y.min(height[n]);
                    }
                }
            }
        }
    }
    out
}

/// How far a floor goes on in areas that belong to it only for the walls.
pub fn reach(floor: usize) -> f64 {
    if floor == 0 {
        MARGIN
    } else {
        1.5
    }
}

/// The highest step between neighbouring cells without a jump, also on a slope.
pub fn stride(grid: &Grid) -> f32 {
    STEP.max(0.8 * grid.cell as f32)
}

pub fn climbs(a: f32, b: f32) -> bool {
    (a - b).abs() <= CLIMB
}
