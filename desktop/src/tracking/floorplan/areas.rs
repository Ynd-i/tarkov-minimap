//! Outlines of areas of cells.
use super::super::Xz;
use super::grid::Grid;
use super::walls::{simplify, simplify_ring, Barriers, Walls};
use std::collections::HashMap;

/// Gaps in a wall up to this wide are doorways.
const DOOR: f64 = 8.0;

/// What an outline follows between a cell inside and its neighbour outside.
#[derive(Clone, Copy)]
pub enum Edge<'a> {
    /// The first wall on the way out, as the floor of a room does.
    Inner,
    /// The last wall, as the outside of a building does.
    Outer,
    /// Where a value of the cells turns negative.
    Zero(&'a [f32]),
}

#[derive(Clone, Copy)]
struct Spot {
    at: Xz,
    /// The direction of the wall it lies on.
    wall: Option<Xz>,
}

pub struct Tracer<'a> {
    pub grid: &'a Grid,
    pub walls: &'a Walls,
    pub barriers: &'a Barriers,
}

impl Tracer<'_> {
    /// The outline and the holes of each connected area of a mask that has at
    /// least this many square metres. The holes turn the other way.
    pub fn areas(&self, mask: &[bool], least: f64, edge: Edge) -> Vec<Vec<Vec<Xz>>> {
        let grid = self.grid;
        let mut label = vec![0u32; grid.len()];
        let mut out = vec![];
        for (id, cells) in grid.groups(mask).into_iter().enumerate() {
            let id = id as u32 + 1;
            for &cell in &cells {
                label[cell] = id;
            }
            let rings = self.rings(&cells, |n| label[n] == id, least, edge);
            if !rings.is_empty() {
                out.push(rings);
            }
        }
        out
    }

    /// The same for one connected area, which starts with its outline.
    pub fn rings(
        &self,
        cells: &[usize],
        inside: impl Fn(usize) -> bool,
        least: f64,
        edge: Edge,
    ) -> Vec<Vec<Xz>> {
        let grid = self.grid;
        let mut rings = vec![];
        if (cells.len() as f64) * grid.cell * grid.cell < least {
            return rings;
        }
        // Corners along the edge, with the area always on the same side.
        type Corner = (usize, usize);
        type Step = (Corner, usize, (isize, isize));
        let mut steps: HashMap<Corner, Vec<Step>> = HashMap::new();
        for &cell in cells {
            let (x, z) = (cell % grid.w, cell / grid.w);
            let sides = [
                ((0, -1), (x, z), (x + 1, z)),
                ((1, 0), (x + 1, z), (x + 1, z + 1)),
                ((0, 1), (x + 1, z + 1), (x, z + 1)),
                ((-1, 0), (x, z + 1), (x, z)),
            ];
            for (way, from, to) in sides {
                if !grid.step(cell, way.0, way.1).is_some_and(&inside) {
                    steps.entry(from).or_default().push((to, cell, way));
                }
            }
        }
        let mut starts: Vec<_> = steps.keys().copied().collect();
        starts.sort_unstable();
        for start in starts {
            while let Some(mut step) = steps.get_mut(&start).and_then(Vec::pop) {
                let mut ring = vec![];
                loop {
                    ring.push(self.spot(step.1, step.2, edge));
                    if step.0 == start {
                        break;
                    }
                    match steps.get_mut(&step.0).and_then(Vec::pop) {
                        Some(next) => step = next,
                        None => break,
                    }
                }
                let ring = self.ring(&ring);
                let next = ring.iter().cycle().skip(1);
                let twice: f64 = ring.iter().zip(next).map(|(a, &b)| a.cross(b)).sum();
                if twice.abs() * 0.5 >= least / 4.0 {
                    rings.push(ring);
                }
            }
        }
        rings
    }

    /// Where an outline passes between a cell and its neighbour outside.
    fn spot(&self, cell: usize, (dx, dz): (isize, isize), edge: Edge) -> Spot {
        let center = self.grid.center(cell);
        let way = Xz::new(dx as f64, dz as f64) * self.grid.cell;
        let middle = Spot {
            at: center + way * 0.5,
            wall: None,
        };
        let Some(next) = self.grid.step(cell, dx, dz) else {
            return middle;
        };
        let far = |at: f32| f64::from(if next > cell { at } else { 1.0 - at });
        let walls = self.barriers.crossings(cell, next).iter();
        let wall = match edge {
            Edge::Inner => walls.min_by(|a, b| far(a.at).total_cmp(&far(b.at))),
            Edge::Outer => walls.max_by(|a, b| far(a.at).total_cmp(&far(b.at))),
            Edge::Zero(value) => {
                let (a, b) = (value[cell], value[next]);
                let turns = a > 0.0 && b <= 0.0 && b.is_finite();
                let at = if turns { f64::from(a / (a - b)) } else { 0.5 };
                return Spot {
                    at: center + way * at,
                    wall: None,
                };
            }
        };
        wall.map_or(middle, |wall| {
            let (a, b) = self.walls.ends(wall.edge as usize);
            Spot {
                at: center + way * far(wall.at),
                wall: Some((b - a) * (1.0 / (b - a).length())),
            }
        })
    }

    /// Put corners where two walls meet, and a straight line where there is
    /// none, such as in a doorway.
    fn ring(&self, spots: &[Spot]) -> Vec<Xz> {
        let count = spots.len();
        let Some(first) = spots.iter().position(|s| s.wall.is_some()) else {
            let ring = spots.iter().map(|s| s.at).collect();
            return simplify_ring(ring, 0.4 * self.grid.cell);
        };
        let mut out: Vec<Xz> = vec![];
        let mut at = first;
        while at < first + count {
            let spot = spots[at % count];
            out.push(spot.at);
            let mut next = at + 1;
            while next < first + count && spots[next % count].wall.is_none() {
                next += 1;
            }
            let to = spots[next % count];
            if next == at + 1 {
                out.extend(self.corner(spot, to));
            } else {
                let gap: Vec<_> = (at..=next).map(|i| spots[i % count].at).collect();
                let across = to.at - spot.at;
                // An area can end before a doorway, but what goes on behind the
                // line is a part of it.
                let away = |p: Xz| {
                    let from = p - spot.at;
                    let t = (from.dot(across) / across.dot(across).max(1e-9)).clamp(0.0, 1.0);
                    let way = (from - across * t).length();
                    let inside = across.cross(from) > 0.0;
                    way > if inside { 2.0 } else { self.grid.cell }
                };
                if across.length() > DOOR || gap.iter().any(|&p| away(p)) {
                    let gap = simplify(&gap, self.grid.cell);
                    out.extend(&gap[1..gap.len() - 1]);
                }
            }
            at = next;
        }
        simplify_ring(out, 0.08)
    }

    fn corner(&self, a: Spot, b: Spot) -> Option<Xz> {
        let (u, v) = (a.wall?, b.wall?);
        let turn = u.cross(v);
        if turn.abs() < 0.35 {
            return None;
        }
        let p = a.at + u * ((b.at - a.at).cross(v) / turn);
        let near = |q: Xz| (p - q).length() <= 1.5 * self.grid.cell;
        (near(a.at) && near(b.at)).then_some(p)
    }
}
