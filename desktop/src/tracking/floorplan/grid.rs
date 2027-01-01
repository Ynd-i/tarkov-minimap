//! The map from above as square cells, and what can be asked of them.
use super::super::tgeo::{Face, Index, Triangles};
use super::super::Xz;
use serde_json::Value;
use std::collections::VecDeque;
use std::io;

const MAX_CELLS: f64 = 2.5e6;
/// The map is read and written in squares of this many metres.
pub const BLOCK: f64 = 32.0;
/// Room around the bounds of the map.
pub const MARGIN: f64 = 6.0;
pub const SIDES: [(isize, isize); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

#[derive(Clone, Copy)]
pub struct Grid {
    pub x: f64,
    pub z: f64,
    pub cell: f64,
    pub w: usize,
    pub h: usize,
}

impl Grid {
    pub fn new(def: &Value) -> Option<Self> {
        let n = |i: usize, j: usize| def["bounds"][i][j].as_f64();
        let (a, b) = (
            Xz::new(n(0, 0)?.min(n(1, 0)?), n(0, 1)?.min(n(1, 1)?)),
            Xz::new(n(0, 0)?.max(n(1, 0)?), n(0, 1)?.max(n(1, 1)?)),
        );
        let (w, h) = (b.x - a.x + 2.0 * MARGIN, b.z - a.z + 2.0 * MARGIN);
        if !(w.is_finite() && h.is_finite()) || w.max(h) > 8000.0 {
            return None;
        }
        let cell = (w * h / MAX_CELLS).sqrt().max(0.5);
        Some(Self {
            x: a.x - MARGIN,
            z: a.z - MARGIN,
            cell,
            w: (w / cell).ceil() as usize,
            h: (h / cell).ceil() as usize,
        })
    }

    pub fn len(&self) -> usize {
        self.w * self.h
    }

    /// How many cells a distance is.
    pub fn cells(&self, metres: f64) -> usize {
        (metres / self.cell).round() as usize
    }

    pub fn center(&self, i: usize) -> Xz {
        let at = |n: usize| (n as f64 + 0.5) * self.cell;
        Xz::new(self.x + at(i % self.w), self.z + at(i / self.w))
    }

    pub fn find(&self, p: Xz) -> Option<usize> {
        let (i, j) = ((p.x - self.x) / self.cell, (p.z - self.z) / self.cell);
        (i >= 0.0 && j >= 0.0 && i < self.w as f64 && j < self.h as f64)
            .then(|| j as usize * self.w + i as usize)
    }

    pub fn step(&self, i: usize, dx: isize, dz: isize) -> Option<usize> {
        let x = (i % self.w) as isize + dx;
        let z = (i / self.w) as isize + dz;
        (x >= 0 && z >= 0 && x < self.w as isize && z < self.h as isize)
            .then(|| z as usize * self.w + x as usize)
    }

    pub fn sides(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        SIDES.iter().filter_map(move |&(x, z)| self.step(i, x, z))
    }

    /// The height at a place, between the centers of the four cells around it.
    pub fn height(&self, height: &[f32], p: Xz) -> Option<f64> {
        let (x, z) = (
            (p.x - self.x) / self.cell - 0.5,
            (p.z - self.z) / self.cell - 0.5,
        );
        let (i, j) = (x.floor(), z.floor());
        let (mut sum, mut part) = (0.0, 0.0);
        for (a, b) in [(i, j), (i + 1.0, j), (i, j + 1.0), (i + 1.0, j + 1.0)] {
            if a < 0.0 || b < 0.0 || a >= self.w as f64 || b >= self.h as f64 {
                continue;
            }
            let y = height[b as usize * self.w + a as usize];
            if !y.is_nan() {
                let share = (1.0 - (x - a).abs()) * (1.0 - (z - b).abs()) + 1e-9;
                sum += f64::from(y) * share;
                part += share;
            }
        }
        (part > 0.0).then(|| sum / part)
    }

    /// Squares that together cover the grid, as whole cells.
    pub fn blocks(&self) -> Vec<[usize; 4]> {
        let n = (BLOCK / self.cell) as usize;
        let mut out = vec![];
        for z in (0..self.h).step_by(n) {
            for x in (0..self.w).step_by(n) {
                out.push([x, (x + n).min(self.w), z, (z + n).min(self.h)]);
            }
        }
        out
    }

    pub fn query(
        &self,
        index: &mut Index,
        [x0, x1, z0, z1]: [usize; 4],
        visit: impl FnMut(Face),
    ) -> io::Result<()> {
        let mid = |a: usize, b: usize| (a + b) as f64 * 0.5 * self.cell;
        let center = Xz::new(self.x + mid(x0, x1), self.z + mid(z0, z1));
        let r = (x1 - x0).max(z1 - z0) as f64 * 0.5 * self.cell;
        index.query(center, r, visit)
    }

    /// The cells with their center inside of a polygon without dents.
    pub fn inside(&self, outline: &[Xz]) -> Vec<usize> {
        let (mut low, mut high) = (outline[0], outline[0]);
        for p in outline {
            low = Xz::new(low.x.min(p.x), low.z.min(p.z));
            high = Xz::new(high.x.max(p.x), high.z.max(p.z));
        }
        let to = |v: f64, from: f64, end: usize| {
            (((v - from) / self.cell).max(0.0) as usize).min(end - 1)
        };
        let mut out = vec![];
        for z in to(low.z, self.z, self.h)..=to(high.z, self.z, self.h) {
            for x in to(low.x, self.x, self.w)..=to(high.x, self.x, self.w) {
                let i = z * self.w + x;
                let p = self.center(i);
                let left = |(k, &a): (usize, &Xz)| {
                    (outline[(k + 1) % outline.len()] - a).cross(p - a) >= 0.0
                };
                if outline.iter().enumerate().all(left) {
                    out.push(i);
                }
            }
        }
        out
    }

    /// The cells of each connected area of a mask.
    pub fn groups(&self, mask: &[bool]) -> Vec<Vec<usize>> {
        self.parts(mask, |_, _| true)
    }

    /// The same, where only some neighbours are connected.
    pub fn parts(&self, mask: &[bool], joined: impl Fn(usize, usize) -> bool) -> Vec<Vec<usize>> {
        let mut seen = vec![false; self.len()];
        let mut out = vec![];
        for start in 0..self.len() {
            if seen[start] || !mask[start] {
                continue;
            }
            seen[start] = true;
            let mut cells = vec![start];
            let mut next = 0;
            while let Some(&cell) = cells.get(next) {
                next += 1;
                for n in self.sides(cell) {
                    if !seen[n] && mask[n] && joined(cell, n) {
                        seen[n] = true;
                        cells.push(n);
                    }
                }
            }
            out.push(cells);
        }
        out
    }

    /// The number of the part that each cell is in.
    pub fn label(&self, parts: &[Vec<usize>]) -> Vec<u32> {
        let mut out = vec![u32::MAX; self.len()];
        for (cells, id) in parts.iter().zip(0..) {
            cells.iter().for_each(|&i| out[i] = id);
        }
        out
    }

    /// Close gaps of up to two cells, such as thin walls between rooms.
    pub fn close(&self, mask: &mut [bool]) {
        let near = |mask: &[bool], i: usize, want: bool| {
            (-1..=1)
                .any(|dx| (-1..=1).any(|dz| self.step(i, dx, dz).is_some_and(|n| mask[n] == want)))
        };
        let grown: Vec<_> = (0..mask.len()).map(|i| near(mask, i, true)).collect();
        for (i, set) in mask.iter_mut().enumerate() {
            *set |= !near(&grown, i, false);
        }
    }

    /// The way in metres from the nearest cell of a mask, up to a limit, where
    /// one can only go between some cells.
    pub fn walk(&self, from: &[bool], limit: f32, pass: impl Fn(usize, usize) -> bool) -> Vec<f32> {
        let mut out: Vec<f32> = from
            .iter()
            .map(|&m| if m { 0.0 } else { f32::MAX })
            .collect();
        // The ways of one length after the other. A diagonal counts 4 thirds.
        let mut next: [Vec<usize>; 5] = Default::default();
        next[0] = (0..self.len())
            .filter(|&i| from[i] && self.sides(i).any(|n| !from[n]))
            .collect();
        let third = |n: u32| (f64::from(n) / 3.0 * self.cell) as f32;
        let mut thirds = 0;
        while next.iter().any(|n| !n.is_empty()) {
            let now = third(thirds);
            for i in std::mem::take(&mut next[thirds as usize % 5]) {
                if out[i] < now {
                    continue;
                }
                let mut go = |to: usize, more: u32| {
                    let far = third(thirds + more);
                    if far < out[to] && far <= limit {
                        out[to] = far;
                        next[(thirds + more) as usize % 5].push(to);
                    }
                };
                for (dx, dz) in SIDES {
                    let Some(n) = self.step(i, dx, dz).filter(|&n| pass(i, n)) else {
                        continue;
                    };
                    go(n, 3);
                    // Around the corner to the left and to the right.
                    for (dx, dz) in [(-dz, dx), (dz, -dx)] {
                        if let Some(to) = self.step(n, dx, dz).filter(|&to| pass(n, to)) {
                            go(to, 4);
                        }
                    }
                }
            }
            thirds += 1;
        }
        out
    }

    /// Carry on from the cells that have a value into those that have none.
    pub fn extend(&self, out: &mut [f32], cells: usize, next: impl Fn(usize, f32) -> f32) {
        let mut queue: VecDeque<(usize, usize)> = (0..self.len())
            .filter(|&i| !out[i].is_nan() && self.sides(i).any(|n| out[n].is_nan()))
            .map(|i| (i, 0))
            .collect();
        while let Some((i, far)) = queue.pop_front() {
            if far == cells {
                continue;
            }
            for n in self.sides(i) {
                if out[n].is_nan() {
                    out[n] = next(n, out[i]);
                    queue.push_back((n, far + 1));
                }
            }
        }
    }
}
