//! What each mesh of the export is, told by its shape.
use super::super::geometry::Surface;
use super::super::tgeo::{Index, Vertex};
use super::super::Xz;
use super::levels::LARGE;
use super::walls::{simplify_ring, Owner};
use std::f64::consts::TAU;
use std::io;
use std::ops::Range;

/// The directions that the slopes of a mesh are counted by.
const SECTORS: usize = 16;
/// An outline has at most this many corners.
const CORNERS: usize = 32;
/// Meshes with more triangles are the ground.
const GROUND: usize = 20_000;
/// Things are filled on the map from this size on.
const WIDTH: f64 = 1.5;
/// A railway car is not this wide.
const WIDE: f64 = 4.5;
/// Cliffs have more triangles than anything else of their size.
const CLIFF: usize = 600;
/// A single box or capsule that is taller only keeps players out. The few that
/// are a part of a high rise stand between its other walls.
const TOWER: f64 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The ground, a building or a part of it.
    Built,
    /// A large box. Some hang over open ground and can not be seen.
    Block,
    /// Not longer than a truck, and high enough to stand in the way.
    Thing,
    /// A thing as large as a door. The export has some of those that open.
    Door,
    Rock,
    Tree,
    /// A plane far below the map.
    Backdrop,
    /// A wall around a lake or on a roof that stops players, but nobody sees.
    Hidden,
}

/// Something solid, such as a car, a container or a pillar.
pub struct Thing {
    pub faces: Range<usize>,
    /// From above.
    pub outline: Vec<Xz>,
    pub low: f64,
    pub high: f64,
    /// Wider than any vehicle. It can be a hut.
    pub wide: bool,
    /// There is room below its own ceiling.
    pub hollow: bool,
}

pub struct Colliders {
    /// The kind of every triangle of the export.
    pub kinds: Vec<Kind>,
    pub things: Vec<Thing>,
    pub trees: Vec<Xz>,
}

impl Colliders {
    pub fn read(index: &mut Index) -> io::Result<Self> {
        let mut out = Self {
            kinds: vec![Kind::Built; index.triangles],
            things: vec![],
            trees: vec![],
        };
        let mut faces = vec![];
        for range in index.meshes()? {
            if range.len() > GROUND {
                continue;
            }
            faces.clear();
            for id in range.clone() {
                faces.push(index.triangle(id)?);
            }
            let mesh = Mesh::new(&faces);
            let kind = mesh.kind();
            match kind {
                Kind::Built | Kind::Thing => out.things.extend(mesh.thing(range.clone())),
                Kind::Tree => out.trees.push(mesh.low.pos + mesh.size.pos * 0.5),
                Kind::Door | Kind::Block | Kind::Rock | Kind::Backdrop | Kind::Hidden => {}
            }
            out.kinds[range].fill(kind);
        }
        Ok(out)
    }

    pub fn owner(&self, face: u32) -> Owner {
        let face = face as usize;
        match self.kinds.get(face) {
            Some(Kind::Rock) => return Owner::Rock,
            Some(Kind::Hidden) => return Owner::Hidden,
            Some(Kind::Door) => return Owner::Door,
            _ => {}
        }
        let n = self.things.partition_point(|t| t.faces.end <= face);
        match self.things.get(n) {
            Some(thing) if thing.faces.contains(&face) => Owner::Thing(n as u32),
            _ => Owner::Built,
        }
    }
}

struct Mesh<'a> {
    faces: &'a [[Vertex; 3]],
    low: Vertex,
    size: Vertex,
    /// Twice the area of all faces, and of the slopes by the direction they
    /// face.
    area: f64,
    sloped: [f64; SECTORS],
    volume: f64,
    /// The area of the faces that look up and down, as seen from there.
    above: f64,
    below: f64,
}

impl<'a> Mesh<'a> {
    fn new(faces: &'a [[Vertex; 3]]) -> Self {
        let mut low = Vertex::new(f64::MAX, f64::MAX, f64::MAX);
        let mut high = Vertex::new(f64::MIN, f64::MIN, f64::MIN);
        for p in faces.iter().flatten() {
            low = Vertex::new(
                low.pos.x.min(p.pos.x),
                low.y.min(p.y),
                low.pos.z.min(p.pos.z),
            );
            high = Vertex::new(
                high.pos.x.max(p.pos.x),
                high.y.max(p.y),
                high.pos.z.max(p.pos.z),
            );
        }
        let mut mesh = Self {
            faces,
            low,
            size: high - low,
            area: 0.0,
            sloped: [0.0; SECTORS],
            volume: 0.0,
            above: 0.0,
            below: 0.0,
        };
        for &points in faces {
            let surface = Surface::new(points);
            let (normal, area) = (surface.normal, surface.area_squared().sqrt());
            let from = points[0] - low;
            mesh.area += area;
            mesh.above += normal.y.max(0.0) / 2.0;
            mesh.below -= normal.y.min(0.0) / 2.0;
            mesh.volume += (from.pos.dot(normal.pos) + from.y * normal.y) / 6.0;
            if (0.15..0.95).contains(&(normal.y.abs() / area)) {
                let turn = normal.pos.z.atan2(normal.pos.x) / TAU;
                let sector = (turn.rem_euclid(1.0) * SECTORS as f64).round() as usize;
                mesh.sloped[sector % SECTORS] += area;
            }
        }
        mesh
    }

    fn kind(&self) -> Kind {
        let (count, size) = (self.faces.len(), self.size);
        let wide = size.pos.length();
        if count <= 12 && size.pos.x.min(size.pos.z) > 180.0 {
            return Kind::Backdrop;
        }
        // The exporter writes a box as 12 triangles, a capsule as 256 and a
        // sphere as 224.
        if size.y > TOWER && (count == 12 || (count == 256 && wide > 3.0)) {
            return Kind::Hidden;
        }
        // Upright capsules are trunks and crowns. The thickest are chimneys.
        let upright = size.y > (1.2 * wide).max(2.5);
        if count == 256 && upright && (wide < 2.0 || size.y < 4.0 * wide) {
            return Kind::Tree;
        }
        // Built things have few slopes, or slopes to few sides.
        let sum: f64 = self.sloped.iter().sum();
        let square: f64 = self.sloped.iter().map(|a| a * a).sum();
        let slopes = sum / self.area;
        let rough = sum * sum / square * slopes;
        let cliff = count >= CLIFF && rough > 2.0 && slopes > 0.25;
        let ball = matches!(count, 224 | 256);
        // The faces of a tunnel look inwards.
        let tunnel = self.volume < -0.2 * size.pos.x * size.y * size.pos.z;
        let other = ball || tunnel;
        if count >= 20 && wide > 3.0 && (rough > 3.8 || cliff) && !other && !self.round() {
            return Kind::Rock;
        }
        if (0.75..WIDTH).contains(&wide) && (1.8..2.5).contains(&size.y) {
            return Kind::Door;
        }
        if wide < 14.0 && size.y > 0.6 {
            return Kind::Thing;
        }
        if count == 12 && size.pos.x.min(size.pos.z) > 6.0 && size.y > 2.5 {
            return Kind::Block;
        }
        Kind::Built
    }

    /// The farthest points to all sides, from above.
    fn corners(&self) -> impl Iterator<Item = Xz> + '_ {
        (0..CORNERS).map(|n| {
            let (sin, cos) = (n as f64 / CORNERS as f64 * TAU).sin_cos();
            let all = self.faces.iter().flatten();
            let far = all.map(|p| (p.pos.dot(Xz::new(cos, sin)), p.pos));
            far.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1
        })
    }

    /// Domes and the tops of tanks are round, but no rock is.
    fn round(&self) -> bool {
        let size = self.size.pos;
        if (size.x - size.z).abs() > 0.05 * size.x.max(size.z) {
            return false;
        }
        let middle = self.low.pos + size * 0.5;
        let far = self.corners().map(|p| (p - middle).length());
        let (least, most) = far.fold((f64::MAX, 0.0), |(a, b), r| (r.min(a), r.max(b)));
        least > 0.95 * most
    }

    fn thing(&self, faces: Range<usize>) -> Option<Thing> {
        let wide = self.size.pos.length();
        if !(WIDTH..20.0).contains(&wide) || self.size.y < 0.9 {
            return None;
        }
        let outline = simplify_ring(self.corners().collect(), 0.05);
        let (mut area, mut length, mut narrow) = (0.0, 0.0, f64::MAX);
        for (i, &a) in outline.iter().enumerate() {
            let side = outline[(i + 1) % outline.len()] - a;
            area += (a - self.low.pos).cross(side) / 2.0;
            length += side.length();
            let far = outline.iter().map(|&p| side.cross(p - a).abs());
            narrow = narrow.min(far.fold(0.0, f64::max) / side.length());
        }
        // Frames and the corners of walls are not solid. A line is enough for
        // what is thin.
        let solid = self.above.max(self.below) > 0.5 * area && area > 0.125 * length;
        (solid && area < LARGE).then_some(Thing {
            faces,
            outline,
            low: self.low.y,
            high: self.low.y + self.size.y,
            wide: narrow > WIDE,
            hollow: self.below > 0.5 * area && self.volume < 0.3 * area * self.size.y,
        })
    }
}
