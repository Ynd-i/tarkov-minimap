//! Draw a floor plan of a whole map from the indexed export. It cuts the same
//! mesh at the same height as the obstacles that hold the marker, so a wall on
//! the map is where the marker stops.
//!
//! First find every surface one can stand on and follow them from open ground
//! to give each floor of the drawing its height. Then cut the steep faces above
//! that height, join the pieces and simplify them.
use super::geometry::Surface;
use super::tgeo::{paths, Index, Triangles, Vertex};
use super::Xz;
use crate::content::Buildings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, VecDeque};
use std::fmt::Write;
use std::io;
use std::path::Path;

/// Change this when the output changes, so that saved plans are drawn again.
pub const VERSION: u32 = 1;

// The heights and sizes that decide whether an obstacle holds the marker.
const WAIST: f64 = 0.9;
const TALL: f64 = 1.7;
const LARGE: f64 = 1.5;
const JOIN: f64 = 0.02;

/// Floors are chosen by the height of the camera, not of the feet.
const EYES: f64 = 1.6;
const BLOCK: f64 = 32.0;
const MAX_CELLS: f64 = 2.5e6;
const MARGIN: f64 = 6.0;
const HEADROOM: f32 = 1.2;
const CLIMB: f32 = 1.0;
const ROOF: f32 = 1.8;
const NONE: u32 = u32::MAX;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Floor {
    /// Position in the map's list of layers, or none for the ground.
    pub layer: Option<usize>,
    /// Path data in centimetres of the game's X and Z, by kind of shape.
    /// Solid areas have a roof, but no way in from open ground.
    pub solid: Vec<String>,
    pub indoors: Vec<String>,
    pub walls: Vec<String>,
    pub low: Vec<String>,
}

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
struct Floors {
    ground: Extent,
    upper: Vec<Vec<Extent>>,
    buildings: Buildings,
}

impl Floors {
    fn read(def: &Value) -> Self {
        let upper = def["layers"].as_array().into_iter().flatten().map(|l| {
            let extents = l["extents"].as_array().into_iter().flatten();
            extents
                .map(|e| Extent::read(&e["height"], &e["bounds"]))
                .collect()
        });
        Self {
            ground: Extent::read(&def["heightRange"], &Value::Null),
            upper: upper.collect(),
            buildings: Buildings::read(def),
        }
    }

    /// 0 for the ground, 1 + n for a layer.
    fn at(&self, p: Xz, feet: f32) -> Option<usize> {
        let y = f64::from(feet) + EYES;
        if let Some(floor) = self.buildings.at(p.x, p.z).and_then(|b| b.floor(y)) {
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
}

#[derive(Clone, Copy)]
struct Grid {
    x: f64,
    z: f64,
    cell: f64,
    w: usize,
    h: usize,
}

impl Grid {
    fn new(def: &Value) -> Option<Self> {
        let n = |i: usize, j: usize| def["bounds"][i][j].as_f64();
        let (a, b) = (
            Xz::new(n(0, 0)?.min(n(1, 0)?), n(0, 1)?.min(n(1, 1)?)),
            Xz::new(n(0, 0)?.max(n(1, 0)?), n(0, 1)?.max(n(1, 1)?)),
        );
        let (w, h) = (b.x - a.x + 2.0 * MARGIN, b.z - a.z + 2.0 * MARGIN);
        if !(w.is_finite() && h.is_finite()) || w.max(h) > 8000.0 {
            return None;
        }
        let cell = if w * h * 4.0 <= MAX_CELLS { 0.5 } else { 1.0 };
        Some(Self {
            x: a.x - MARGIN,
            z: a.z - MARGIN,
            cell,
            w: (w / cell).ceil() as usize,
            h: (h / cell).ceil() as usize,
        })
    }

    fn len(&self) -> usize {
        self.w * self.h
    }

    fn center(&self, i: usize) -> Xz {
        let at = |n: usize| (n as f64 + 0.5) * self.cell;
        Xz::new(self.x + at(i % self.w), self.z + at(i / self.w))
    }

    fn find(&self, p: Xz) -> Option<usize> {
        let (i, j) = ((p.x - self.x) / self.cell, (p.z - self.z) / self.cell);
        (i >= 0.0 && j >= 0.0 && i < self.w as f64 && j < self.h as f64)
            .then(|| j as usize * self.w + i as usize)
    }

    fn step(&self, i: usize, dx: isize, dz: isize) -> Option<usize> {
        let x = (i % self.w) as isize + dx;
        let z = (i / self.w) as isize + dz;
        (x >= 0 && z >= 0 && x < self.w as isize && z < self.h as isize)
            .then(|| z as usize * self.w + x as usize)
    }

    /// Squares that together cover the grid, as whole cells.
    fn blocks(&self) -> Vec<[usize; 4]> {
        let n = (BLOCK / self.cell) as usize;
        let mut out = vec![];
        for z in (0..self.h).step_by(n) {
            for x in (0..self.w).step_by(n) {
                out.push([x, (x + n).min(self.w), z, (z + n).min(self.h)]);
            }
        }
        out
    }

    fn query(
        &self,
        index: &mut impl Triangles,
        [x0, x1, z0, z1]: [usize; 4],
        mut visit: impl FnMut([Vertex; 3]),
    ) -> io::Result<()> {
        let mid = |a: usize, b: usize| (a + b) as f64 * 0.5 * self.cell;
        let center = Xz::new(self.x + mid(x0, x1), self.z + mid(z0, z1));
        let r = (x1 - x0).max(z1 - z0) as f64 * 0.5 * self.cell;
        index.query(center, r, |face| visit(face.points))
    }
}

const SIDES: [(isize, isize); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// Every level surface over each cell, lowest first.
struct Levels {
    first: Vec<u32>,
    count: Vec<u8>,
    height: Vec<f32>,
}

impl Levels {
    fn read(index: &mut impl Triangles, grid: &Grid) -> io::Result<Self> {
        let mut levels = Self {
            first: vec![0; grid.len()],
            count: vec![0; grid.len()],
            height: vec![],
        };
        let mut found: Vec<(u32, f32)> = vec![];
        for block in grid.blocks() {
            let [x0, x1, z0, z1] = block;
            found.clear();
            grid.query(index, block, |points| {
                let surface = Surface::new(points);
                let area = surface.area_squared();
                if area == 0.0 || surface.normal.y * surface.normal.y < 0.5 * area {
                    return;
                }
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
                        if let Some(y) = surface.floor_at(grid.center(i)) {
                            found.push((i as u32, y as f32));
                        }
                    }
                }
            })?;
            found.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            for (k, &(i, y)) in found.iter().enumerate() {
                // Of a stack of thin layers only the top matters.
                if found
                    .get(k + 1)
                    .is_some_and(|next| next.0 == i && next.1 - y <= 0.3)
                {
                    continue;
                }
                let i = i as usize;
                if levels.count[i] == 0 {
                    levels.first[i] = levels.height.len() as u32;
                }
                if levels.count[i] < u8::MAX {
                    levels.count[i] += 1;
                    levels.height.push(y);
                }
            }
        }
        Ok(levels)
    }

    fn of(&self, cell: usize) -> std::ops::Range<usize> {
        let first = self.first[cell] as usize;
        first..first + self.count[cell] as usize
    }

    /// Room to stand below the next surface.
    fn free(&self, cell: usize, k: usize) -> bool {
        k + 1 >= self.of(cell).end || self.height[k + 1] - self.height[k] > HEADROOM
    }

    fn roofed(&self, cell: usize, y: f32) -> bool {
        let top = self.of(cell).last();
        top.is_some_and(|k| self.height[k] > y + ROOF)
    }

    /// Climb from open ground to every surface that can be reached. The way
    /// with the least climbing tells the ground floor from those above it.
    fn climb(&self, grid: &Grid, floors: &Floors) -> Vec<u32> {
        let top: Vec<u32> = (0..grid.len())
            .map(|cell| {
                let p = grid.center(cell);
                self.of(cell)
                    .rev()
                    .find(|&k| floors.at(p, self.height[k]) == Some(0) && self.free(cell, k))
                    .map_or(NONE, |k| k as u32)
            })
            .collect();
        let mut seen = vec![false; grid.len()];
        let mut open: Vec<usize> = vec![];
        // The ground has slopes and things on it. Some maps also have a larger
        // backdrop far below, which is flat.
        let mut most = 0;
        for start in 0..grid.len() {
            if top[start] == NONE || seen[start] {
                continue;
            }
            seen[start] = true;
            let mut group = vec![start];
            let mut uneven = 0;
            let mut next = 0;
            while let Some(&cell) = group.get(next) {
                next += 1;
                let y = self.height[top[cell] as usize];
                for (dx, dz) in SIDES {
                    let Some(to) = grid.step(cell, dx, dz) else {
                        continue;
                    };
                    if top[to] == NONE {
                        continue;
                    }
                    let step = (self.height[top[to] as usize] - y).abs();
                    uneven += usize::from(step > 0.01 && step <= CLIMB);
                    if !seen[to] && step <= CLIMB {
                        seen[to] = true;
                        group.push(to);
                    }
                }
            }
            if (uneven, group.len()) > (most, open.len()) {
                most = uneven;
                open = group;
            }
        }
        let mut cost = vec![NONE; self.height.len()];
        let mut queue = BinaryHeap::new();
        for cell in open {
            cost[top[cell] as usize] = 0;
            queue.push((Reverse(0u32), cell as u32, top[cell]));
        }
        while let Some((Reverse(spent), cell, k)) = queue.pop() {
            if cost[k as usize] != spent {
                continue;
            }
            let y = self.height[k as usize];
            for (dx, dz) in SIDES {
                let Some(to) = grid.step(cell as usize, dx, dz) else {
                    continue;
                };
                for n in self.of(to) {
                    let rise = (self.height[n] - y).abs();
                    let total = spent + 1 + (rise * 100.0) as u32;
                    if rise <= CLIMB && total < cost[n] && self.free(to, n) {
                        cost[n] = total;
                        queue.push((Reverse(total), to as u32, n as u32));
                    }
                }
            }
        }
        cost
    }
}

/// The height of one floor of the drawing over each cell. Not a number where
/// it has none.
fn heights(grid: &Grid, floors: &Floors, levels: &Levels, cost: &[u32]) -> Vec<Vec<f32>> {
    let mut out = vec![vec![f32::NAN; grid.len()]; floors.upper.len() + 1];
    let mut best = vec![NONE; out.len()];
    for (cell, p) in (0..grid.len()).map(|i| (i, grid.center(i))) {
        best.fill(NONE);
        for k in levels.of(cell) {
            if cost[k] == NONE {
                continue;
            }
            let y = levels.height[k];
            let Some(floor) = floors.at(p, y) else {
                continue;
            };
            // An upper floor is indoors. This leaves out the roofs beside it.
            if cost[k] < best[floor] && (floor == 0 || levels.roofed(cell, y)) {
                best[floor] = cost[k];
                out[floor][cell] = y;
            }
        }
    }
    out
}

/// Continue the nearest height for some cells beyond its edge.
fn extend(grid: &Grid, height: &[f32], cells: usize) -> Vec<f32> {
    let mut out = height.to_vec();
    let mut queue: VecDeque<(usize, usize)> = (0..grid.len())
        .filter(|&i| !height[i].is_nan())
        .filter(|&i| {
            SIDES
                .iter()
                .any(|&(x, z)| grid.step(i, x, z).is_some_and(|n| height[n].is_nan()))
        })
        .map(|i| (i, 0))
        .collect();
    while let Some((i, far)) = queue.pop_front() {
        if far == cells {
            continue;
        }
        for (dx, dz) in SIDES {
            if let Some(n) = grid.step(i, dx, dz).filter(|&n| out[n].is_nan()) {
                out[n] = out[i];
                queue.push_back((n, far + 1));
            }
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Piece {
    a: Xz,
    b: Xz,
    tall: bool,
}

/// Cut a steep face above the floor below it. A long face can cross several
/// heights, so take it two metres at a time.
fn cut(points: [Vertex; 3], floor: impl Fn(Xz) -> Option<f32>, out: &mut Vec<Piece>) {
    let high = points[0].y.max(points[1].y).max(points[2].y);
    let low = points[0].y.min(points[1].y).min(points[2].y);
    let mut ends = [points[0].pos; 2];
    let spread = |at: fn(Xz) -> f64| {
        let v = points.map(|p| at(p.pos));
        v[0].max(v[1]).max(v[2]) - v[0].min(v[1]).min(v[2])
    };
    let axis: fn(Xz) -> f64 = if spread(|p| p.x) >= spread(|p| p.z) {
        |p| p.x
    } else {
        |p| p.z
    };
    for p in points {
        if axis(p.pos) < axis(ends[0]) {
            ends[0] = p.pos;
        }
        if axis(p.pos) > axis(ends[1]) {
            ends[1] = p.pos;
        }
    }
    let along = ends[1] - ends[0];
    let parts = (along.length() / 2.0).ceil().max(1.0);
    for n in 0..parts as usize {
        let (from, to) = (n as f64 / parts, (n + 1) as f64 / parts);
        let Some(floor) = floor(ends[0] + along * ((from + to) / 2.0)) else {
            continue;
        };
        let y = f64::from(floor) + WAIST;
        if low > y || high < y {
            continue;
        }
        let mut hit = [Xz::default(); 2];
        let mut hits = 0;
        for (p, q) in [
            (points[0], points[1]),
            (points[1], points[2]),
            (points[2], points[0]),
        ] {
            if (p.y >= y) != (q.y >= y) && hits < 2 {
                hit[hits] = p.pos + (q.pos - p.pos) * ((y - p.y) / (q.y - p.y));
                hits += 1;
            }
        }
        if hits < 2 {
            continue;
        }
        let range = [from, to].map(|t| axis(ends[0] + along * t));
        let (start, length) = (axis(hit[0]), axis(hit[1]) - axis(hit[0]));
        let mut clip = [0.0, 1.0];
        if length.abs() > 1e-9 {
            let t = range.map(|v| (v - start) / length);
            clip = [
                t[0].min(t[1]).clamp(0.0, 1.0),
                t[0].max(t[1]).clamp(0.0, 1.0),
            ];
        }
        let d = hit[1] - hit[0];
        let (a, b) = (hit[0] + d * clip[0], hit[0] + d * clip[1]);
        if (b - a).length() > 1e-3 {
            out.push(Piece {
                a,
                b,
                tall: high >= f64::from(floor) + TALL,
            });
        }
    }
}

/// Follow connected pieces and drop the points a straight line does not need.
fn join(pieces: &[Piece]) -> (Vec<Vec<Xz>>, Vec<Vec<Xz>>) {
    let mut nodes: Vec<Xz> = vec![];
    let mut ids: HashMap<(i64, i64), u32> = HashMap::new();
    let mut node = |p: Xz| {
        let key = |v: f64| (v / JOIN).round() as i64;
        let (x, z) = (key(p.x), key(p.z));
        for dx in [0, -1, 1] {
            for dz in [0, -1, 1] {
                if let Some(&id) = ids.get(&(x + dx, z + dz)) {
                    return id;
                }
            }
        }
        ids.insert((x, z), nodes.len() as u32);
        nodes.push(p);
        nodes.len() as u32 - 1
    };
    let mut edges: Vec<(u32, u32, bool)> = pieces
        .iter()
        .filter_map(|p| {
            let (a, b) = (node(p.a), node(p.b));
            (a != b).then_some((a.min(b), a.max(b), !p.tall))
        })
        .collect();
    edges.sort_unstable();
    edges.dedup_by_key(|e| (e.0, e.1));

    let mut start = vec![0u32; nodes.len() + 1];
    for &(a, b, _) in &edges {
        start[a as usize] += 1;
        start[b as usize] += 1;
    }
    let mut total = 0;
    for n in &mut start {
        total += std::mem::replace(n, total);
    }
    let mut links = vec![(0u32, 0u32); 2 * edges.len()];
    let mut next = start.clone();
    for (e, &(a, b, _)) in edges.iter().enumerate() {
        for (from, to) in [(a, b), (b, a)] {
            links[next[from as usize] as usize] = (to, e as u32);
            next[from as usize] += 1;
        }
    }
    let around = |n: u32| &links[start[n as usize] as usize..start[n as usize + 1] as usize];

    // The marker ignores small outlines, and those that are not tall can be
    // climbed. Both depend on everything a piece is joined to.
    let mut group = vec![NONE; nodes.len()];
    let mut groups: Vec<([f64; 4], bool)> = vec![];
    for n in 0..nodes.len() as u32 {
        if group[n as usize] != NONE {
            continue;
        }
        let id = groups.len() as u32;
        let mut bounds = [f64::MAX, f64::MIN, f64::MAX, f64::MIN];
        let mut tall = false;
        let mut rest = vec![n];
        group[n as usize] = id;
        while let Some(n) = rest.pop() {
            let p = nodes[n as usize];
            bounds = [
                bounds[0].min(p.x),
                bounds[1].max(p.x),
                bounds[2].min(p.z),
                bounds[3].max(p.z),
            ];
            for &(to, e) in around(n) {
                tall |= !edges[e as usize].2;
                if group[to as usize] == NONE {
                    group[to as usize] = id;
                    rest.push(to);
                }
            }
        }
        groups.push((bounds, tall));
    }

    let mut used = vec![false; edges.len()];
    let (mut walls, mut low) = (vec![], vec![]);
    let mut follow = |from: u32| {
        let (b, tall) = groups[group[from as usize] as usize];
        let large = (b[1] - b[0]).hypot(b[3] - b[2]) >= LARGE;
        for &(to, e) in around(from) {
            if std::mem::replace(&mut used[e as usize], true) || !large {
                continue;
            }
            let mut line = vec![nodes[from as usize], nodes[to as usize]];
            let mut at = to;
            while around(at).len() == 2 {
                let Some(&(to, e)) = around(at).iter().find(|l| !used[l.1 as usize]) else {
                    break;
                };
                used[e as usize] = true;
                line.push(nodes[to as usize]);
                at = to;
            }
            let line = simplify(&line, 0.05);
            let out = if tall { &mut walls } else { &mut low };
            out.push(line);
        }
    };
    for pass in 0..2 {
        for n in 0..nodes.len() as u32 {
            // Loops have no end to start from. Take them last.
            if pass == 1 || around(n).len() != 2 {
                follow(n);
            }
        }
    }
    (walls, low)
}

fn simplify(line: &[Xz], tolerance: f64) -> Vec<Xz> {
    let mut keep = vec![false; line.len()];
    let mut rest = vec![(0, line.len() - 1)];
    keep[0] = true;
    keep[line.len() - 1] = true;
    while let Some((a, b)) = rest.pop() {
        let d = line[b] - line[a];
        let length = d.dot(d);
        let mut far = (tolerance, 0);
        for (i, p) in line.iter().enumerate().take(b).skip(a + 1) {
            let from = *p - line[a];
            let t = if length > 0.0 {
                (from.dot(d) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let away = (from - d * t).length();
            if away > far.0 {
                far = (away, i);
            }
        }
        if far.1 > 0 {
            keep[far.1] = true;
            rest.push((a, far.1));
            rest.push((far.1, b));
        }
    }
    let kept = line.iter().zip(keep).filter(|(_, k)| *k);
    kept.map(|(p, _)| *p).collect()
}

fn path(out: &mut String, line: &[Xz], close: bool) {
    let cm = |v: f64| (v * 100.0).round() as i64;
    let mut last = (0, 0);
    let count = line.len() - usize::from(close);
    for (n, p) in line.iter().take(count).enumerate() {
        let at = (cm(p.x), cm(p.z));
        if n > 0 && at == last {
            continue;
        }
        let command = match n {
            0 => "M",
            1 => "l",
            _ => " ",
        };
        let (x, z) = if n == 0 {
            at
        } else {
            (at.0 - last.0, at.1 - last.1)
        };
        write!(out, "{command}{x} {z}").unwrap();
        last = at;
    }
    if close {
        out.push('z');
    }
}

/// Lines that are close to each other share a path, so that drawing a small
/// part of the map can skip the rest.
fn chunks(lines: &[Vec<Xz>]) -> Vec<String> {
    let mut out: BTreeMap<(i64, i64), String> = BTreeMap::new();
    for line in lines {
        let near = |v: f64| (v / BLOCK).floor() as i64;
        let key = (near(line[0].x), near(line[0].z));
        path(out.entry(key).or_default(), line, false);
    }
    out.into_values().collect()
}

/// The cells of each connected area of a mask.
fn groups(grid: &Grid, mask: &[bool]) -> Vec<Vec<usize>> {
    let mut seen = vec![false; grid.len()];
    let mut out = vec![];
    for start in 0..grid.len() {
        if seen[start] || !mask[start] {
            continue;
        }
        seen[start] = true;
        let mut cells = vec![start];
        let mut next = 0;
        while let Some(&cell) = cells.get(next) {
            next += 1;
            for (dx, dz) in SIDES {
                if let Some(n) = grid.step(cell, dx, dz) {
                    if !seen[n] && mask[n] {
                        seen[n] = true;
                        cells.push(n);
                    }
                }
            }
        }
        out.push(cells);
    }
    out
}

/// The outline of each connected area of a mask, with its holes.
fn areas(grid: &Grid, mask: &[bool], least: f64) -> Vec<String> {
    let mut label = vec![0u32; grid.len()];
    let mut out = vec![];
    for (id, cells) in groups(grid, mask).into_iter().enumerate() {
        let id = id as u32 + 1;
        for &cell in &cells {
            label[cell] = id;
        }
        let area = grid.cell * grid.cell;
        if (cells.len() as f64) * area < least {
            continue;
        }
        // Corners along the edge, with the area always on the same side.
        let mut edge: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::new();
        for &cell in &cells {
            let (x, z) = (cell % grid.w, cell / grid.w);
            let sides = [
                ((0, -1), (x, z), (x + 1, z)),
                ((1, 0), (x + 1, z), (x + 1, z + 1)),
                ((0, 1), (x + 1, z + 1), (x, z + 1)),
                ((-1, 0), (x, z + 1), (x, z)),
            ];
            for ((dx, dz), from, to) in sides {
                if grid.step(cell, dx, dz).is_none_or(|n| label[n] != id) {
                    edge.entry(from).or_default().push(to);
                }
            }
        }
        let mut starts: Vec<_> = edge.keys().copied().collect();
        starts.sort_unstable();
        let mut shape = String::new();
        for start in starts {
            while let Some(first) = edge.get_mut(&start).and_then(Vec::pop) {
                let point = |(x, z): (usize, usize)| {
                    Xz::new(grid.x + x as f64 * grid.cell, grid.z + z as f64 * grid.cell)
                };
                let mut ring = vec![point(start), point(first)];
                let mut at = first;
                while at != start {
                    let Some(to) = edge.get_mut(&at).and_then(Vec::pop) else {
                        break;
                    };
                    ring.push(point(to));
                    at = to;
                }
                let twice: f64 = ring.windows(2).map(|e| e[0].cross(e[1])).sum();
                if twice.abs() * 0.5 < least.min(3.0) {
                    continue;
                }
                // Split the ring first. Its ends are the same point.
                let half = ring.len() / 2;
                let mut line = simplify(&ring[..=half], grid.cell);
                line.pop();
                line.extend(simplify(&ring[half..], grid.cell));
                if line.len() > 3 {
                    path(&mut shape, &line, true);
                }
            }
        }
        if !shape.is_empty() {
            out.push(shape);
        }
    }
    out
}

/// Close gaps of up to two cells, such as thin walls between rooms.
fn close(grid: &Grid, mask: &mut [bool]) {
    let near = |mask: &[bool], i: usize, want: bool| {
        (-1..=1).any(|dx| (-1..=1).any(|dz| grid.step(i, dx, dz).is_some_and(|n| mask[n] == want)))
    };
    let grown: Vec<_> = (0..mask.len()).map(|i| near(mask, i, true)).collect();
    for (i, set) in mask.iter_mut().enumerate() {
        *set |= !near(&grown, i, false);
    }
}

/// Rooms are mostly level. The ground below a rock that leans over is not.
fn level(grid: &Grid, height: &[f32], mask: &mut [bool]) {
    for cells in groups(grid, mask) {
        let flat = cells.iter().filter(|&&i| {
            SIDES[..2].iter().all(|&(dx, dz)| {
                grid.step(i, dx, dz)
                    .is_some_and(|n| (height[n] - height[i]).abs() <= 0.03)
            })
        });
        if flat.count() * 3 < cells.len() {
            for i in cells {
                mask[i] = false;
            }
        }
    }
}

/// A building has walls along its edge. Some maps hang large invisible boxes
/// over open ground, which only look like a roof.
fn walled(grid: &Grid, blocked: &[u8], mask: &mut [bool]) {
    for cells in groups(grid, mask) {
        let (mut edge, mut walls) = (0, 0);
        for &i in &cells {
            for (dx, dz) in SIDES {
                if let Some(n) = grid.step(i, dx, dz).filter(|&n| !mask[n]) {
                    let shift = if dx == 0 { 3 } else { 0 };
                    edge += 1;
                    walls += usize::from(blocked[i.min(n)] >> shift & 7 != 0);
                }
            }
        }
        if walls * 5 < edge {
            for i in cells {
                mask[i] = false;
            }
        }
    }
}

/// Which ways between neighbouring cells a wall crosses. Three lines for each
/// find doorways that are narrower than a cell.
fn barriers(grid: &Grid, pieces: &[Piece]) -> Vec<u8> {
    // Three bits towards the next cell in X, then three in Z.
    let mut blocked = vec![0u8; grid.len()];
    for piece in pieces {
        let to = |p: Xz| {
            Xz::new(
                (p.x - grid.x) / grid.cell - 0.5,
                (p.z - grid.z) / grid.cell - 0.5,
            )
        };
        let (a, b) = (to(piece.a), to(piece.b));
        for (axis, shift) in [(0, 0), (1, 3)] {
            // Lines run along one axis at fixed thirds of the other.
            let (a, b) = if axis == 0 {
                (a, b)
            } else {
                (Xz::new(a.z, a.x), Xz::new(b.z, b.x))
            };
            let (low, high) = (a.z.min(b.z), a.z.max(b.z));
            let mut line = (low * 3.0).ceil();
            while line <= high * 3.0 && high > low {
                let z = line / 3.0;
                let x = a.x + (b.x - a.x) * ((z - a.z) / (b.z - a.z));
                let (row, col) = (z.round(), x.floor());
                let bit = (line - row * 3.0) as i32 + 1;
                let (i, j) = if axis == 0 { (col, row) } else { (row, col) };
                if i >= 0.0 && j >= 0.0 && i < grid.w as f64 && j < grid.h as f64 {
                    blocked[j as usize * grid.w + i as usize] |= 1 << (shift + bit);
                }
                line += 1.0;
            }
        }
    }
    blocked
}

/// Spread over the ground without crossing a wall, at most some cells far.
fn spread(
    grid: &Grid,
    height: &[f32],
    blocked: &[u8],
    from: &[bool],
    into: impl Fn(usize) -> bool,
    cells: usize,
) -> Vec<bool> {
    let mut seen = from.to_vec();
    let mut rest: Vec<usize> = (0..grid.len()).filter(|&i| from[i]).collect();
    for _ in 0..cells {
        let mut next = vec![];
        for i in rest {
            for (dx, dz) in SIDES {
                let Some(n) = grid.step(i, dx, dz).filter(|&n| !seen[n] && into(n)) else {
                    continue;
                };
                let shift = if dx == 0 { 3 } else { 0 };
                let wall = blocked[i.min(n)] >> shift & 7;
                if wall != 7 && (height[n] - height[i]).abs() <= CLIMB {
                    seen[n] = true;
                    next.push(n);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        rest = next;
    }
    seen
}

fn draw(index: &mut impl Triangles, def: &Value) -> io::Result<Vec<Floor>> {
    let grid = Grid::new(def)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid map bounds"))?;
    let floors = Floors::read(def);
    let levels = Levels::read(index, &grid)?;
    let cost = levels.climb(&grid, &floors);
    let height = heights(&grid, &floors, &levels, &cost);
    drop(cost);

    let cells = |metres: f64| (metres / grid.cell) as usize;
    let near: Vec<_> = height
        .iter()
        .enumerate()
        .map(|(n, h)| extend(&grid, h, cells(if n == 0 { MARGIN } else { 1.5 })))
        .collect();
    let mut pieces: Vec<Vec<Piece>> = vec![vec![]; height.len()];
    for block in grid.blocks() {
        let [x0, x1, z0, z1] = block;
        let used: Vec<usize> = (0..near.len())
            .filter(|&n| (z0..z1).any(|z| (x0..x1).any(|x| !near[n][z * grid.w + x].is_nan())))
            .collect();
        if used.is_empty() {
            continue;
        }
        grid.query(index, block, |points| {
            let surface = Surface::new(points);
            let area = surface.area_squared();
            if area == 0.0 || surface.normal.y * surface.normal.y > 0.25 * area {
                return;
            }
            for &n in &used {
                let floor = |p: Xz| {
                    // A face can reach into other blocks. Each part belongs to one.
                    let i = grid.find(p)?;
                    let (x, z) = (i % grid.w, i / grid.w);
                    let y = near[n][i];
                    ((x0..x1).contains(&x) && (z0..z1).contains(&z) && !y.is_nan()).then_some(y)
                };
                cut(points, floor, &mut pieces[n]);
            }
        })?;
    }
    drop(near);

    let mut out = vec![];
    for (n, (height, pieces)) in height.iter().zip(pieces).enumerate() {
        let mut solid = vec![];
        let mut indoors: Vec<bool>;
        if n == 0 {
            let ground = extend(&grid, height, cells(40.0));
            let roof: Vec<_> = (0..grid.len())
                .map(|i| levels.roofed(i, ground[i]))
                .collect();
            let open: Vec<_> = (0..grid.len())
                .map(|i| !roof[i] && !height[i].is_nan())
                .collect();
            let walls = barriers(&grid, &pieces);
            let reach = |from: &[bool], into: &dyn Fn(usize) -> bool, cells: usize| {
                spread(&grid, height, &walls, from, into, cells)
            };
            let seen = reach(&open, &|_| true, usize::MAX);
            // The strip below the edge of a roof is still outdoors. Doorways
            // are filled again from the inside.
            let edge = cells(1.5);
            let outside = reach(&open, &|_| true, edge);
            let inside: Vec<_> = (0..grid.len()).map(|i| seen[i] && !outside[i]).collect();
            indoors = reach(&inside, &|i| roof[i], cells(1.0));
            close(&grid, &mut indoors);
            level(&grid, height, &mut indoors);
            walled(&grid, &walls, &mut indoors);
            let mut rest: Vec<_> = (0..grid.len())
                .map(|i| roof[i] && !seen[i] && !indoors[i])
                .collect();
            close(&grid, &mut rest);
            level(&grid, &ground, &mut rest);
            solid = areas(&grid, &rest, 12.0);
        } else {
            indoors = height.iter().map(|h| !h.is_nan()).collect();
            close(&grid, &mut indoors);
            level(&grid, height, &mut indoors);
        }
        let (walls, low) = join(&pieces);
        let floor = Floor {
            layer: n.checked_sub(1),
            solid,
            indoors: areas(&grid, &indoors, if n == 0 { 16.0 } else { 8.0 }),
            walls: chunks(&walls),
            low: chunks(&low),
        };
        if !(floor.indoors.is_empty() && floor.walls.is_empty()) {
            out.push(floor);
        }
    }
    Ok(out)
}

/// Tells whether a map has been exported again.
pub fn source(root: &Path, preset: &str) -> io::Result<String> {
    let file = std::fs::metadata(paths(root, preset)?.0)?;
    let time = file.modified()?.duration_since(std::time::UNIX_EPOCH);
    Ok(format!(
        "{} {}",
        file.len(),
        time.unwrap_or_default().as_millis()
    ))
}

/// Read the whole map once. This can take several seconds and is meant for a
/// background thread.
pub fn floorplan(root: &Path, preset: &str, def: &Value) -> io::Result<Vec<Floor>> {
    draw(&mut Index::open(root, preset)?, def)
}

#[cfg(test)]
mod tests {
    use super::super::tgeo::tests::{cuboid, floor, Fixture, Mesh};
    use super::*;
    use crate::content::update_plan;
    use serde_json::json;

    /// Path data back in metres.
    fn lines(paths: &[String]) -> Vec<Vec<Xz>> {
        let shapes = paths.iter().flat_map(|d| d.split('M').skip(1));
        let numbers = shapes.map(|d| {
            let d = d.trim_end_matches('z').replace('l', " ");
            let v: Vec<f64> = d.split(' ').map(|n| n.parse().unwrap()).collect();
            v
        });
        numbers
            .map(|v| {
                let mut at = Xz::default();
                let steps = v.chunks(2).map(|p| {
                    at = at + Xz::new(p[0], p[1]) * 0.01;
                    at
                });
                steps.collect()
            })
            .collect()
    }

    fn inside(paths: &[String], x: f64, z: f64) -> bool {
        let mut hit = false;
        for ring in lines(paths) {
            for (i, a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                if (a.z > z) != (b.z > z) && x < a.x + (b.x - a.x) * (z - a.z) / (b.z - a.z) {
                    hit = !hit;
                }
            }
        }
        hit
    }

    /// Whether a line passes within three centimetres.
    fn drawn(paths: &[String], x: f64, z: f64) -> bool {
        let p = Xz::new(x, z);
        lines(paths).iter().any(|line| {
            line.windows(2).any(|e| {
                let d = e[1] - e[0];
                let t = ((p - e[0]).dot(d) / d.dot(d)).clamp(0.0, 1.0);
                (p - e[0] - d * t).length() < 0.03
            })
        })
    }

    fn yard() -> Vec<[Vertex; 3]> {
        [
            // A backdrop that is larger than the map, and the ground.
            floor(-90.0, -500.0, 500.0, -500.0, 500.0),
            floor(0.0, -40.0, 40.0, -40.0, 40.0),
            cuboid([-30.0, -29.0, 0.0, 0.4, -30.0, -29.0]),
            // A house with a door in its left wall and a floor above.
            cuboid([0.0, 0.3, 0.0, 6.0, 0.0, 4.0]),
            cuboid([0.0, 0.3, 0.0, 6.0, 5.2, 10.0]),
            cuboid([0.0, 0.3, 2.1, 6.0, 4.0, 5.2]),
            cuboid([15.7, 16.0, 0.0, 6.0, 0.0, 10.0]),
            cuboid([0.0, 16.0, 0.0, 6.0, -0.3, 0.0]),
            cuboid([0.0, 16.0, 0.0, 6.0, 10.0, 10.3]),
            floor(6.0, 0.0, 16.0, -0.3, 10.3),
            floor(3.0, 0.0, 16.0, 0.0, 7.0),
            floor(3.0, 0.0, 6.0, 7.0, 10.0),
            // Something to climb over, and something too small to matter.
            cuboid([-12.0, -10.0, 0.0, 1.2, -12.0, -10.0]),
            cuboid([-20.0, -19.2, 0.0, 1.2, -12.0, -11.2]),
            // No way in.
            cuboid([-20.0, -10.0, 0.0, 4.0, 10.0, 18.0]),
            // An invisible box over open ground.
            cuboid([15.0, 35.0, 5.0, 15.0, -35.0, -15.0]),
        ]
        .into_iter()
        .flatten()
        .chain((0..18).flat_map(|n| {
            // Stairs up to the floor above.
            let (x, y) = (15.4 - f64::from(n) * 0.5, f64::from(n + 1) / 6.0);
            cuboid([x - 0.5, x, 0.0, y, 7.2, 9.8])
        }))
        .collect()
    }

    fn def() -> Value {
        json!({"key":"factory","bounds":[[40,-40],[-40,40]],
            "layers":[{"extents":[{"height":[4,8]}]}]})
    }

    #[test]
    fn a_plan_has_the_walls_rooms_and_floors_that_hold_the_marker() {
        let plan = draw(&mut Mesh(yard()), &def()).unwrap();
        assert_eq!(
            plan.iter().map(|f| f.layer).collect::<Vec<_>>(),
            [None, Some(0)]
        );
        let (ground, upper) = (&plan[0], &plan[1]);
        for z in [2.0, 7.0] {
            assert!(drawn(&ground.walls, 0.0, z));
            assert!(drawn(&ground.walls, 16.0, z));
        }
        assert!(!drawn(&ground.walls, 0.0, 4.6), "the doorway is open");
        assert!(inside(&ground.indoors, 8.0, 3.0));
        assert!(!inside(&ground.indoors, -4.0, 3.0));
        assert!(!inside(&ground.solid, 8.0, 3.0));
        assert!(inside(&ground.solid, -15.0, 14.0));
        assert!(!inside(&ground.indoors, -15.0, 14.0));
        assert!(drawn(&ground.low, -11.0, -10.0));
        assert!(!drawn(&ground.walls, -11.0, -10.0));
        assert!(!drawn(&ground.low, -19.6, -12.0));
        assert!(!inside(&ground.indoors, 25.0, -25.0));
        assert!(!inside(&ground.solid, 25.0, -25.0));

        assert!(inside(&upper.indoors, 8.0, 3.0));
        assert!(!inside(&upper.indoors, -15.0, 14.0));
        assert!(drawn(&upper.walls, 0.0, 4.6), "no doorway up here");
    }

    #[test]
    fn a_plan_follows_the_measured_floors_of_a_building() {
        // The published range puts both storeys of the house on the ground.
        let mut def = def();
        def["heightRange"] = json!([-10, 20]);
        def["layers"][0]["extents"][0]["height"] = json!([20, 30]);
        let plan = draw(&mut Mesh(yard()), &def).unwrap();
        assert_eq!(plan.iter().map(|f| f.layer).collect::<Vec<_>>(), [None]);
        let house = json!([[-0.6, -0.6], [16.6, -0.6], [16.6, 10.6], [-0.6, 10.6]]);
        def["buildings"] = json!([{"area": house, "floors": [[-1, -0.5], [0, 2.9]]}]);

        let floors = Floors::read(&def);
        let (house, outside) = (Xz::new(8.0, 3.0), Xz::new(-15.0, 14.0));
        // The slab, and a camera at the height where the floor changes.
        for (feet, floor) in [(0.0, 0), (1.29, 0), (1.31, 1), (3.0, 1), (40.0, 1)] {
            assert_eq!(floors.at(house, feet), Some(floor), "{feet}");
        }
        assert_eq!(floors.at(house, -5.0), Some(0));
        assert_eq!(floors.at(house, -20.0), None, "below every range");
        assert_eq!(floors.at(outside, 4.0), Some(0));

        let plan = draw(&mut Mesh(yard()), &def).unwrap();
        assert_eq!(
            plan.iter().map(|f| f.layer).collect::<Vec<_>>(),
            [None, Some(0)]
        );
        let (ground, upper) = (&plan[0], &plan[1]);
        assert!(inside(&ground.indoors, 8.0, 3.0));
        assert!(!drawn(&ground.walls, 0.0, 4.6), "the doorway is open");
        assert!(inside(&upper.indoors, 8.0, 3.0));
        assert!(!inside(&upper.indoors, -15.0, 14.0));
        assert!(drawn(&upper.walls, 0.0, 4.6), "no doorway up here");
    }

    #[test]
    fn a_map_is_drawn_again_only_after_a_new_export() {
        let f = Fixture::new();
        f.factory();
        let cache = f.0.join("cache");
        let file = cache.join("plans/factory.json");
        assert!(update_plan(&f.0, &cache, &def()).unwrap());
        let first = std::fs::read(&file).unwrap();
        assert!(!update_plan(&f.0, &cache, &def()).unwrap());
        let mut other = def();
        other["layers"][0]["extents"][0]["height"][0] = json!(5);
        assert!(update_plan(&f.0, &cache, &other).unwrap());
        assert!(update_plan(&f.0, &cache, &def()).unwrap());
        let mut other = def();
        other["buildings"] =
            json!([{"area": [[0, 0], [16, 0], [16, 10]], "floors": [[-1, 0], [0, 3]]}]);
        assert!(update_plan(&f.0, &cache, &other).unwrap());
        assert!(!update_plan(&f.0, &cache, &other).unwrap());
        assert!(update_plan(&f.0, &cache, &def()).unwrap());
        assert_eq!(std::fs::read(&file).unwrap(), first);
        std::thread::sleep(std::time::Duration::from_millis(20));
        f.factory();
        assert!(update_plan(&f.0, &cache, &def()).unwrap());
        std::fs::write(&file, "{").unwrap();
        assert!(update_plan(&f.0, &cache, &def()).unwrap());
        let missing = json!({"key":"woods","bounds":[[40,-40],[-40,40]]});
        let error = update_plan(&f.0, &cache, &missing).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
