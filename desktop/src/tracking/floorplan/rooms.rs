//! Which cells of the ground floor are rooms.
use super::colliders::Thing;
use super::grid::Grid;
use super::levels::{self, Levels, ROOF};
use super::walls::{Barriers, WAIST};

/// What is this close to the open sky is only below the edge of a roof.
const EAVES: f32 = 1.0;
/// A place without walls is covered when it is this deep.
const DEEP: f32 = 2.0;
/// A player that needs this much room to each side does not fit through a door.
const DOOR: f32 = 0.8;
/// The largest hole in a roof, in square metres.
const HOLE: f64 = 40.0;
/// The least size of a closed place, in square metres.
pub const SHUT: f64 = 12.0;

/// Which places of a floor one can walk between.
pub struct Reach {
    /// The part of the floor that each cell belongs to.
    part: Vec<u32>,
    size: Vec<usize>,
}

impl Reach {
    pub fn new(grid: &Grid, height: &[f32], open: impl Fn(usize, usize) -> bool) -> Self {
        let floor: Vec<_> = height.iter().map(|h| !h.is_nan()).collect();
        let step = |a: usize, b: usize| open(a, b) && levels::climbs(height[a], height[b]);
        let parts = grid.parts(&floor, step);
        Self {
            part: grid.label(&parts),
            size: parts.iter().map(Vec::len).collect(),
        }
    }

    /// How many cells the part of this one has.
    fn len(&self, cell: usize) -> usize {
        self.size.get(self.part[cell] as usize).map_or(0, |&n| n)
    }

    /// Whether most of these cells can not be reached from others.
    pub fn closed(&self, cells: &[usize]) -> bool {
        let mut parts: Vec<_> = cells.iter().map(|&i| self.part[i]).collect();
        parts.sort_unstable();
        let open: usize = parts
            .chunk_by(|a, b| a == b)
            .filter(|c| c[0] != u32::MAX && self.size[c[0] as usize] > c.len())
            .map(<[u32]>::len)
            .sum();
        4 * open <= cells.len()
    }

    /// The cells of the parts with open ground, more than a gap beside a roof,
    /// and of the largest part, as a map can be all tunnels.
    pub fn from(&self, sky: &[bool]) -> Vec<bool> {
        let mut open = vec![0; self.size.len()];
        for (&part, _) in self.part.iter().zip(sky).filter(|(_, &sky)| sky) {
            open[part as usize] += 1;
        }
        let most = self.size.iter().max();
        let parts = self.size.iter().zip(open);
        let seen: Vec<_> = parts
            .map(|(n, open)| Some(n) == most || 100 * open > *n)
            .collect();
        let seen = |&part: &u32| seen.get(part as usize) == Some(&true);
        self.part.iter().map(seen).collect()
    }
}

pub struct Rooms {
    /// One can go here, and there is a roof.
    pub indoors: Vec<bool>,
    /// There is a roof, but no way in from open ground.
    pub closed: Vec<bool>,
}

impl Rooms {
    pub fn find(
        grid: &Grid,
        levels: &Levels,
        height: &[f32],
        barriers: &Barriers,
        tall: &Barriers,
        [reach, halls]: [&Reach; 2],
    ) -> Self {
        let cells = |test: &dyn Fn(usize) -> bool| (0..grid.len()).map(test).collect::<Vec<_>>();
        let open = |a: usize, b: usize| barriers.open(a, b);
        let step = |a: usize, b: usize| open(a, b) && levels::climbs(height[a], height[b]);
        // Below buildings one can not enter, the ground goes on.
        let ground = levels.extend(grid, height, 40.0);
        let mut roof = cells(&|i| levels.top[i] - ground[i] >= ROOF);
        // A hole in a roof has no walls around it.
        let sky = cells(&|i| !roof[i] && !height[i].is_nan());
        for hole in grid.parts(&sky, open) {
            let ways = hole
                .iter()
                .flat_map(|&i| grid.sides(i).map(move |n| (i, n)));
            let edge: Vec<_> = ways.filter(|&(i, n)| !open(i, n) || !sky[n]).collect();
            let roofed = edge.iter().filter(|&&(i, n)| open(i, n) && roof[n]).count();
            if hole.len() as f64 * grid.cell * grid.cell < HOLE && 2 * roofed > edge.len() {
                for i in hole {
                    roof[i] = true;
                }
            }
        }

        let sky = cells(&|i| !roof[i] && !height[i].is_nan());
        // A nook behind posts is a part of the room.
        let large = |i: usize| halls.len(i) as f64 * grid.cell * grid.cell >= SHUT;
        let [reached, entered] = [reach, halls].map(|reach| reach.from(&sky));
        let reached = cells(&|i| reached[i] && (entered[i] || !large(i)));
        // Stairs lead down to some rooms from another floor.
        let rest = cells(&|i| !reached[i] && roof[i] && !height[i].is_nan());
        let mut seen = reached.clone();
        for room in grid.parts(&rest, step) {
            for i in levels.stairs(grid, height, &room, |a, b| !seen[b] && tall.open(a, b)) {
                seen[i] = true;
            }
        }
        let far = grid.walk(&sky, DEEP + 1.0, step);
        // Rooms are where a wide player from open ground does not get to.
        let edge = cells(&|i| grid.sides(i).any(|n| barriers.wall(i, n)));
        let wide = DOOR.max(1.2 * grid.cell as f32);
        let room = grid.walk(&edge, wide, |_, _| true);
        let start = cells(&|i| sky[i] && room[i] > wide);
        let walk = grid.walk(&start, f32::MAX, |a, b| room[b] > wide && step(a, b));
        let walked = grid.walk(&cells(&|i| walk[i] < f32::MAX), wide, |_, _| true);
        let covered = cells(&|i| roof[i] && seen[i] && far[i] > EAVES);
        let deep = cells(&|i| covered[i] && (walked[i] > wide || far[i] >= DEEP));
        let back = DEEP - EAVES + 0.5 * grid.cell as f32;
        let back = grid.walk(&deep, back, |a, b| covered[b] && open(a, b));
        let mut indoors = cells(&|i| back[i] < f32::MAX);
        grid.close(&mut indoors);
        // A quarter is enough, as some halls have no floor but the ground, such as
        // the sawmill on Woods.
        built(grid, height, barriers, &mut indoors, 0.25);
        uncover(grid, levels, height, barriers, &mut indoors);

        // A ramp is no room.
        let seen = cells(&|i| reached[i] || (seen[i] && indoors[i]));
        let mut closed = cells(&|i| {
            let high = f64::from(levels.top[i] - ground[i]) >= WAIST;
            !seen[i] && roof[i] && high && levels.rock[i] <= 0.0
        });
        grid.close(&mut closed);
        let mut closed = cells(&|i| closed[i] && !seen[i]);
        // One can climb over what is not tall.
        built(grid, &ground, tall, &mut closed, 0.4);
        Self { indoors, closed }
    }
}

/// Whether a thing is a building with rooms.
pub fn is_hut(grid: &Grid, thing: &Thing, room: impl Fn(usize) -> bool) -> bool {
    let inside = grid.inside(&thing.outline);
    let rooms = inside.iter().filter(|&&i| room(i));
    thing.wide && 2 * rooms.count() > inside.len()
}

/// A canopy has hardly any walls. Some maps hang large boxes that can not be
/// seen over open ground, and cranes are far above it. Such a place is a room
/// only with walls around it.
fn uncover(grid: &Grid, levels: &Levels, height: &[f32], barriers: &Barriers, mask: &mut [bool]) {
    let open = |a: usize, b: usize| barriers.open(a, b);
    let parts = grid.parts(mask, open);
    let part = grid.label(&parts);
    for cells in parts {
        let ways = cells
            .iter()
            .flat_map(|&i| grid.sides(i).map(move |n| (i, n)));
        let edge: Vec<_> = ways.filter(|&(i, n)| part[i] != part[n]).collect();
        let walls = edge.iter().filter(|&&(i, n)| !open(i, n)).count();
        let roofed = cells
            .iter()
            .filter(|&&i| levels.ceiling(i, height[i]))
            .count();
        if 5 * walls < edge.len() || (2 * roofed < cells.len() && 4 * walls < 3 * edge.len()) {
            cells.into_iter().for_each(|i| mask[i] = false);
        }
    }
}

/// What hangs above an open deck is no roof. There is deck all around it.
pub fn canopies(grid: &Grid, height: &[f32], barriers: &Barriers, roof: &mut [bool]) {
    let deck = |i: usize| !height[i].is_nan() && !roof[i];
    let mut parts = grid.groups(roof);
    parts.retain(|part| {
        let ways = part
            .iter()
            .flat_map(|&i| grid.sides(i).map(move |n| (i, n)));
        let mut edge = ways.filter(|&(_, n)| !roof[n]);
        edge.all(|(i, n)| deck(n) && barriers.open(i, n))
    });
    parts.iter().flatten().for_each(|&i| roof[i] = false);
}

/// Take the walled parts of an upper floor that nobody gets to out of its rooms,
/// such as the hall between the shops of a mall. Small ones stay, and those that
/// are full of things.
pub fn shut(
    grid: &Grid,
    barriers: &Barriers,
    entered: &[bool],
    things: &[usize],
    mask: &mut [bool],
) -> Vec<bool> {
    let mut space = vec![true; grid.len()];
    things.iter().for_each(|&i| space[i] = false);
    let mut out = vec![false; grid.len()];
    for part in grid.parts(mask, |a, b| barriers.wide(a, b)) {
        let space = part.iter().filter(|&&i| space[i]).count();
        let large = space as f64 * grid.cell * grid.cell >= SHUT;
        if large && !part.iter().any(|&i| entered[i]) {
            for i in part {
                (mask[i], out[i]) = (false, true);
            }
        }
    }
    out
}

/// What stands in a room is a part of it, such as the truck in a hall. There
/// is more of the room around it than of what is open, without a wall between.
pub fn furnish(
    grid: &Grid,
    things: &[usize],
    mask: &mut [bool],
    wall: impl Fn(usize, usize) -> bool,
    open: impl Fn(usize) -> bool,
) {
    let mut rest = vec![false; grid.len()];
    things.iter().for_each(|&i| rest[i] = !mask[i]);
    for part in grid.groups(&rest) {
        let ways = part
            .iter()
            .flat_map(|&i| grid.sides(i).map(move |n| (i, n)));
        let (mut room, mut outside) = (0, 0);
        for (_, n) in ways.filter(|&(i, n)| !rest[n] && !wall(i, n)) {
            room += usize::from(mask[n]);
            outside += usize::from(!mask[n] && open(n));
        }
        if room > outside {
            part.into_iter().for_each(|i| mask[i] = true);
        }
    }
}

/// Fill what is left out of a floor, such as the place of a wardrobe. It has at
/// most this many square metres and is open to the floor or in the middle of it.
pub fn fill(grid: &Grid, barriers: &Barriers, mask: &mut [bool], most: f64) {
    let rest: Vec<_> = mask.iter().map(|m| !m).collect();
    let open = |a: usize, b: usize| barriers.open(a, b);
    for part in grid.parts(&rest, open) {
        if part.len() as f64 * grid.cell * grid.cell > most {
            continue;
        }
        let ways = part
            .iter()
            .flat_map(|&i| grid.sides(i).map(move |n| (i, n)));
        let edge: Vec<_> = ways.filter(|&(i, n)| !rest[n] || !open(i, n)).collect();
        let floor: Vec<_> = edge.iter().filter(|&&(_, n)| !rest[n]).collect();
        if floor.iter().any(|&&(i, n)| open(i, n)) || 2 * floor.len() > edge.len() {
            part.into_iter().for_each(|i| mask[i] = true);
        }
    }
}

/// What is built is level or has walls around it, such as a house on a slope or
/// a tank with a slanted bottom.
fn built(grid: &Grid, height: &[f32], barriers: &Barriers, mask: &mut [bool], least: f64) {
    let all = mask.to_vec();
    level(grid, height, mask, least);
    for cells in grid.groups(&all) {
        let ways = cells
            .iter()
            .flat_map(|&i| grid.sides(i).map(move |n| (i, n)));
        let edge: Vec<_> = ways.filter(|&(_, n)| !all[n]).collect();
        let walls = edge.iter().filter(|&&(i, n)| !barriers.open(i, n)).count();
        if 4 * walls >= 3 * edge.len() {
            cells.into_iter().for_each(|i| mask[i] = true);
        }
    }
}

/// At least this share of a room is level. The ground below a rock that leans
/// over is not.
pub fn level(grid: &Grid, height: &[f32], mask: &mut [bool], least: f64) {
    for cells in grid.groups(mask) {
        let known = |i: usize| mask[i] && !height[i].is_nan();
        let (mut flat, mut all) = (0, 0);
        for &i in cells.iter().filter(|&&i| known(i)) {
            let next = [(1, 0), (0, 1)].map(|(x, z)| grid.step(i, x, z).filter(|&n| known(n)));
            if let [Some(a), Some(b)] = next {
                let even = |n: usize| (height[n] - height[i]).abs() <= 0.03;
                flat += usize::from(even(a) && even(b));
                all += 1;
            }
        }
        if (flat as f64) < least * all as f64 {
            for i in cells {
                mask[i] = false;
            }
        }
    }
}
