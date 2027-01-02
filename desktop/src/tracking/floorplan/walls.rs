//! Cut the steep faces above a floor and join the pieces into outlines.
use super::super::tgeo::Vertex;
use super::super::Xz;
use super::grid::Grid;
use std::collections::{BTreeSet, HashMap};

// The heights and sizes that decide whether an obstacle holds the marker.
pub const WAIST: f64 = 0.9;
pub const TALL: f64 = 1.7;
const LARGE: f64 = 1.5;
const JOIN: f64 = 0.02;
const SHORT: f64 = 0.2;
/// A floor is taken to be even over this distance.
const EVEN: f64 = 2.0;

/// What a wall is a part of.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    Built,
    Door,
    Thing(u32),
    Rock,
    Hidden,
}

#[derive(Clone, Copy)]
pub struct Piece {
    pub a: Xz,
    pub b: Xz,
    pub tall: bool,
    pub owner: Owner,
}

/// Cut a face at waist height above the floor below it. Faces that share an
/// edge are divided at the same places, so their pieces meet.
pub fn cut(
    points: [Vertex; 3],
    high: f64,
    owner: Owner,
    grid: &Grid,
    height: &[f32],
    out: &mut Vec<Piece>,
) {
    // A face can reach far beyond the map. There is no floor from half a cell
    // outside of the grid on.
    let beside = |at: fn(Vertex) -> f64, start: f64, cells: usize| {
        let v = points.map(|p| (at(p) - start) / grid.cell);
        v.iter().all(|&v| v < -0.5) || v.iter().all(|&v| v > cells as f64 + 0.5)
    };
    if beside(|p| p.pos.x, grid.x, grid.w) || beside(|p| p.pos.z, grid.z, grid.h) {
        return;
    }
    let floor = |p| grid.height(height, p);
    let [a, b, c] = points;
    let far = |a: Vertex, b: Vertex| (b.pos - a.pos).length();
    let sides = [
        (far(a, b), [a, b, c]),
        (far(b, c), [b, c, a]),
        (far(c, a), [c, a, b]),
    ];
    let (long, [a, b, c]) = sides
        .into_iter()
        .max_by(|p, q| p.0.total_cmp(&q.0))
        .unwrap();
    if long > EVEN {
        let mid = Vertex {
            pos: (a.pos + b.pos) * 0.5,
            y: (a.y + b.y) * 0.5,
        };
        cut([a, mid, c], high, owner, grid, height, out);
        cut([mid, b, c], high, owner, grid, height, out);
        return;
    }
    let above = |p: Vertex| Some(p.y - floor(p.pos)? - WAIST);
    let (Some(da), Some(db), Some(dc)) = (above(a), above(b), above(c)) else {
        return;
    };
    let mut ends = [(a, da, b, db), (b, db, c, dc), (c, dc, a, da)]
        .into_iter()
        .filter(|&(_, dp, _, dq)| (dp >= 0.0) != (dq >= 0.0))
        .map(|(p, dp, q, dq)| p.pos + (q.pos - p.pos) * (dp / (dp - dq)));
    if let (Some(a), Some(b)) = (ends.next(), ends.next()) {
        if (b - a).length() > 1e-3 {
            let tall = floor((a + b) * 0.5).is_some_and(|y| high >= y + TALL);
            out.push(Piece { a, b, tall, owner });
        }
    }
}

#[derive(Clone, Copy)]
struct Edge {
    a: u32,
    b: u32,
    tall: bool,
    owner: Owner,
}

/// The pieces of a floor, joined where they meet.
pub struct Walls {
    nodes: Vec<Xz>,
    edges: Vec<Edge>,
}

impl Walls {
    pub fn join(pieces: Vec<Piece>) -> Self {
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
        let mut edges: Vec<Edge> = pieces
            .into_iter()
            .filter_map(|p| {
                let (a, b) = (node(p.a), node(p.b));
                (a != b).then_some(Edge {
                    a: a.min(b),
                    b: a.max(b),
                    tall: p.tall,
                    owner: p.owner,
                })
            })
            .collect();
        edges.sort_unstable_by_key(|e| (e.a, e.b, !e.tall, e.owner));
        edges.dedup_by_key(|e| (e.a, e.b));
        Self { nodes, edges }
    }

    /// The marker ignores small outlines, and those that are not tall can be
    /// climbed. Both depend on everything an edge is joined to.
    pub fn leave_small(&mut self) {
        fn root(parent: &mut [u32], mut i: u32) -> u32 {
            while parent[i as usize] != i {
                parent[i as usize] = parent[parent[i as usize] as usize];
                i = parent[i as usize];
            }
            i
        }
        let mut parent: Vec<u32> = (0..self.nodes.len() as u32).collect();
        for e in &self.edges {
            let (a, b) = (root(&mut parent, e.a), root(&mut parent, e.b));
            parent[a as usize] = b;
        }
        let mut groups = vec![([f64::MAX, f64::MIN, f64::MAX, f64::MIN], false); parent.len()];
        for (i, p) in self.nodes.iter().enumerate() {
            let b = &mut groups[root(&mut parent, i as u32) as usize].0;
            *b = [b[0].min(p.x), b[1].max(p.x), b[2].min(p.z), b[3].max(p.z)];
        }
        for e in &self.edges {
            groups[root(&mut parent, e.a) as usize].1 |= e.tall;
        }
        self.edges.retain_mut(|e| {
            let (b, tall) = groups[root(&mut parent, e.a) as usize];
            e.tall = tall;
            (b[1] - b[0]).hypot(b[3] - b[2]) >= LARGE
        });
    }

    /// Leave out the lines of these things, of rocks that one can climb and of
    /// what nobody sees.
    pub fn hide(&mut self, things: &BTreeSet<u32>) {
        self.edges.retain(|e| match e.owner {
            Owner::Built | Owner::Door => true,
            Owner::Thing(id) => !things.contains(&id),
            Owner::Rock => e.tall,
            Owner::Hidden => false,
        });
    }

    /// The tall ones or the low ones, without doors, as these may open.
    pub fn part(&self, tall: bool) -> Self {
        let keep = |e: &&Edge| e.tall == tall && e.owner != Owner::Door;
        Self {
            nodes: self.nodes.clone(),
            edges: self.edges.iter().filter(keep).copied().collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.edges.len()
    }

    /// Whether an edge belongs to one of these things.
    pub fn is_of(&self, edge: usize, things: &BTreeSet<u32>) -> bool {
        matches!(self.edges[edge].owner, Owner::Thing(id) if things.contains(&id))
    }

    pub fn ends(&self, edge: usize) -> (Xz, Xz) {
        let e = &self.edges[edge];
        (self.nodes[e.a as usize], self.nodes[e.b as usize])
    }

    /// Follow connected edges and drop the points a straight line does not
    /// need. Returns the tall lines and the low ones.
    pub fn lines(&self) -> [Vec<Vec<Xz>>; 2] {
        let mut start = vec![0u32; self.nodes.len() + 1];
        for e in &self.edges {
            start[e.a as usize] += 1;
            start[e.b as usize] += 1;
        }
        let mut total = 0;
        for n in &mut start {
            total += std::mem::replace(n, total);
        }
        let mut links = vec![(0u32, 0u32); 2 * self.edges.len()];
        let mut next = start.clone();
        for (i, e) in self.edges.iter().enumerate() {
            for (from, to) in [(e.a, e.b), (e.b, e.a)] {
                links[next[from as usize] as usize] = (to, i as u32);
                next[from as usize] += 1;
            }
        }
        let around = |n: u32| &links[start[n as usize] as usize..start[n as usize + 1] as usize];
        let mut used = vec![false; self.edges.len()];
        let mut out = [vec![], vec![]];
        let mut follow = |from: u32| {
            for &(to, e) in around(from) {
                if std::mem::replace(&mut used[e as usize], true) {
                    continue;
                }
                let mut line = vec![self.nodes[from as usize], self.nodes[to as usize]];
                let mut at = to;
                while around(at).len() == 2 {
                    let Some(&(to, e)) = around(at).iter().find(|l| !used[l.1 as usize]) else {
                        break;
                    };
                    used[e as usize] = true;
                    line.push(self.nodes[to as usize]);
                    at = to;
                }
                let line = simplify(&line, 0.1);
                // A shorter one is hidden below the width of those it joins.
                let length: f64 = line.windows(2).map(|p| (p[1] - p[0]).length()).sum();
                if length >= SHORT {
                    out[usize::from(!self.edges[e as usize].tall)].push(line);
                }
            }
        };
        for pass in 0..2 {
            for n in 0..self.nodes.len() as u32 {
                // Loops have no end to start from. Take them last.
                if pass == 1 || around(n).len() != 2 {
                    follow(n);
                }
            }
        }
        out
    }
}

pub fn simplify(line: &[Xz], tolerance: f64) -> Vec<Xz> {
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

/// Simplify a line that returns to its start.
pub fn simplify_ring(mut ring: Vec<Xz>, tolerance: f64) -> Vec<Xz> {
    ring.push(ring[0]);
    // Split it first. Its ends are the same point.
    let half = ring.len() / 2;
    let mut out = simplify(&ring[..=half], tolerance);
    out.pop();
    out.extend(simplify(&ring[half..], tolerance));
    out.pop();
    out
}

/// Where a wall crosses the line between the centers of two cells.
#[derive(Clone, Copy)]
pub struct Crossing {
    /// The first cell and the axis, 0 for X and 1 for Z.
    way: u32,
    /// Between the centers, from 0 to 1.
    pub at: f32,
    pub edge: u32,
}

/// The ways between neighbouring cells that walls cross. Three lines for each
/// find doorways that are narrower than a cell.
pub struct Barriers {
    /// Five bits for the way to the next cell in X, then five for Z: whether
    /// each line is crossed, and the first and the last third of the middle
    /// one.
    crossed: Vec<u16>,
    crossings: Vec<Crossing>,
    width: usize,
}

const FIRST: usize = 3;
const LAST: usize = 4;
const BITS: usize = 5;

impl Barriers {
    pub fn new(grid: &Grid, walls: &Walls) -> Self {
        let mut crossed = vec![0u16; grid.len()];
        let mut crossings = vec![];
        for edge in 0..walls.len() {
            let to = |p: Xz| {
                Xz::new(
                    (p.x - grid.x) / grid.cell - 0.5,
                    (p.z - grid.z) / grid.cell - 0.5,
                )
            };
            let (a, b) = walls.ends(edge);
            let (a, b) = (to(a), to(b));
            for axis in 0..2 {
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
                    let side = (line - row * 3.0 + 1.0) as usize;
                    let (i, j) = if axis == 0 { (col, row) } else { (row, col) };
                    if i >= 0.0 && j >= 0.0 && i < grid.w as f64 && j < grid.h as f64 {
                        let cell = j as usize * grid.w + i as usize;
                        let mut mark = |bit: usize| crossed[cell] |= 1 << (axis * BITS + bit);
                        mark(side);
                        if side == 1 {
                            let at = x - col;
                            if at * 3.0 <= 1.0 {
                                mark(FIRST);
                            } else if at * 3.0 >= 2.0 {
                                mark(LAST);
                            }
                            crossings.push(Crossing {
                                way: 2 * cell as u32 + axis as u32,
                                at: at as f32,
                                edge: edge as u32,
                            });
                        }
                    }
                    line += 1.0;
                }
            }
        }
        crossings.sort_unstable_by(|a, b| {
            (a.way, a.edge)
                .cmp(&(b.way, b.edge))
                .then(a.at.total_cmp(&b.at))
        });
        Self {
            crossed,
            crossings,
            width: grid.w,
        }
    }

    fn crossed(&self, cell: usize, axis: usize, bit: usize) -> bool {
        (self.crossed[cell] >> (axis * BITS + bit)) & 1 == 1
    }

    /// Whether one can go between two neighbours, straight or through a gap to
    /// the left or to the right.
    pub fn open(&self, a: usize, b: usize) -> bool {
        let (a, b) = (a.min(b), a.max(b));
        let axis = usize::from(b - a != 1);
        let step = if axis == 0 { self.width } else { 1 };
        let aside = |cell: usize, side: usize| match side {
            0 => cell >= step && !self.crossed(cell - step, 1 - axis, LAST),
            _ => !self.crossed(cell, 1 - axis, FIRST),
        };
        !self.crossed(a, axis, 1)
            || [0, 2]
                .into_iter()
                .any(|side| !self.crossed(a, axis, side) && aside(a, side) && aside(b, side))
    }

    /// Whether the way between two neighbours is open at least a third of a cell
    /// wide. Nobody fits through the frame of a door.
    pub fn wide(&self, a: usize, b: usize) -> bool {
        let axis = usize::from(a.abs_diff(b) != 1);
        let open = |side: usize| !self.crossed(a.min(b), axis, side);
        open(1) && (open(0) || open(2))
    }

    /// Whether there is a wall on the way between two neighbours.
    pub fn wall(&self, a: usize, b: usize) -> bool {
        let axis = usize::from(a.abs_diff(b) != 1);
        (self.crossed[a.min(b)] >> (axis * BITS)) & 7 != 0
    }

    pub fn crossings(&self, a: usize, b: usize) -> &[Crossing] {
        let way = 2 * a.min(b) as u32 + u32::from(a.abs_diff(b) != 1);
        let from = self.crossings.partition_point(|c| c.way < way);
        let to = self.crossings.partition_point(|c| c.way <= way);
        &self.crossings[from..to]
    }
}
