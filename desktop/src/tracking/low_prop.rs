//! Only let a fix inside a low prop leave through the nearest unambiguous
//! side. The complete closed shell, supporting floor and headroom must agree.
use super::geometry::{Surface, EPS, HIGH, LOW, R, SIDE_TOLERANCE, STEEP};
use super::tgeo::{Triangles, Vertex};
use super::Xz;
use std::collections::{HashMap, HashSet};
use std::io;

pub(super) const MAX_FACES: usize = 16_384;
pub(super) type Edge = (usize, usize);

struct Node {
    p: Vertex,
    faces: Vec<usize>,
}

#[derive(Clone, Copy)]
pub(super) struct Face {
    pub id: u32,
    pub nodes: [usize; 3],
    pub points: [Vertex; 3],
}

impl Face {
    pub fn edges(&self) -> [Edge; 3] {
        let [a, b, c] = self.nodes;
        [(a, b), (b, c), (c, a)]
    }
}

#[derive(Clone, Copy)]
struct Side {
    normal: Xz,
    depth: f64,
}

pub(super) struct PropExit {
    start: Xz,
    sides: Vec<Side>,
}

impl PropExit {
    pub fn clear(&self, pos: Xz, delta: Xz) -> Option<bool> {
        let exit = self.sides[0];
        if delta.dot(exit.normal) < delta.cross(exit.normal).abs()
            || self
                .sides
                .iter()
                .any(|side| delta.dot(side.normal) < -1e-10)
        {
            return None;
        }
        Some((pos + delta - self.start).dot(exit.normal) >= exit.depth + R)
    }
}

fn paired(edges: &HashSet<Edge>) -> bool {
    edges.iter().all(|&(a, b)| edges.contains(&(b, a)))
}

struct Ground {
    face: Face,
    center: bool,
    h: f64,
    slope: f64,
}

fn nearby(a: Xz, b: Xz, radius: f64) -> bool {
    let d = b - a;
    let k = (-a.dot(d) / d.dot(d)).clamp(0.0, 1.0);
    (a + d * k).length() <= radius
}

// With the same winding on each face, a matched opposite edge proves that
// coverage continues across a seam. A crack or a thin rail fails this test.
pub(super) fn continuous_floor<'a>(faces: impl Iterator<Item = &'a Face>, radius: f64) -> bool {
    let mut edges = HashSet::new();
    for face in faces {
        for (i, edge) in face.edges().into_iter().enumerate() {
            if nearby(face.points[i].pos, face.points[(i + 1) % 3].pos, radius)
                && !edges.insert(edge)
            {
                return false;
            }
        }
    }
    paired(&edges)
}

// Reuse both buffers across all faces and edges in a departure query.
#[derive(Default)]
pub(super) struct Polygon {
    pub points: Vec<Vertex>,
    clipped: Vec<Vertex>,
}

impl Polygon {
    pub fn reset(&mut self, points: &[Vertex]) {
        self.points.clear();
        self.points.extend_from_slice(points);
    }

    pub fn clip(&mut self, signed: impl Fn(Vertex) -> f64) {
        let Some(mut a) = self.points.last().copied() else {
            return;
        };
        self.clipped.clear();
        let mut u = signed(a);
        for &b in &self.points {
            let v = signed(b);
            if (u < 0.0) != (v < 0.0) {
                let k = u / (u - v);
                self.clipped.push(Vertex {
                    pos: a.pos + (b.pos - a.pos) * k,
                    y: a.y + k * (b.y - a.y),
                });
            }
            if v >= 0.0 {
                self.clipped.push(b);
            }
            a = b;
            u = v;
        }
        std::mem::swap(&mut self.points, &mut self.clipped);
    }
}

struct RoofHit {
    height: f64,
    up: bool,
    seam: bool,
}

// Follow vertical rays through the ceiling. Each exit must follow an entry.
// Only a shared seam may count two coplanar upward hits as one.
fn outside(roofs: &[Surface], direction: Xz, radius: f64) -> bool {
    for i in -1..8 {
        let (sin, cos) = (i as f64 * std::f64::consts::FRAC_PI_4).sin_cos();
        let p = if i < 0 {
            Xz::default()
        } else {
            Xz::new(cos, sin) * (radius / 2.0)
        };
        if direction.dot(p) < -R {
            continue;
        }
        let mut hits = Vec::new();
        for roof in roofs {
            let [s, t] = roof.barycentric(p);
            let edge = s.min(t).min(1.0 - s - t);
            let height = roof.height(s, t);
            if edge >= -EPS && height >= HIGH {
                hits.push(RoofHit {
                    height,
                    up: roof.normal.y > 0.0,
                    seam: edge <= EPS,
                });
            }
        }
        hits.sort_by(|a, b| a.height.total_cmp(&b.height));
        if i < 0 && hits.first().is_some_and(|h| h.up) {
            return false;
        }
        let mut depth = 0;
        let mut last: Option<RoofHit> = None;
        for hit in hits {
            if let Some(prev) = last.as_mut().filter(|prev| hit.height - prev.height < EPS) {
                if prev.up != hit.up {
                    return false;
                }
                if hit.up && (!prev.seam || !hit.seam) {
                    depth = -1;
                    break;
                }
                prev.seam = false;
                continue;
            }
            depth += if hit.up { -1 } else { 1 };
            if depth < 0 {
                break;
            }
            last = Some(hit);
        }
        if depth >= 0 {
            return true;
        }
    }
    false
}

fn clear_ground(faces: &[Face], shell: &HashSet<u32>, direction: Xz, reach: f64) -> bool {
    let radius = reach + R;
    let mut ground = Vec::new();
    let mut other = Vec::new();
    let mut roofs = Vec::new();
    let mut base = None;
    let mut top = f64::NEG_INFINITY;
    for &face in faces {
        let p = face.points;
        let prop = shell.contains(&face.id);
        let max = p[0].y.max(p[1].y).max(p[2].y);
        if prop {
            top = top.max(max);
        }
        if p.iter().all(|v| v.pos.x > radius)
            || p.iter().all(|v| v.pos.x < -radius)
            || p.iter().all(|v| v.pos.z > radius)
            || p.iter().all(|v| v.pos.z < -radius)
        {
            continue;
        }
        if !prop {
            other.push(p);
        }
        let surface = Surface::new(p);
        let ny = surface.normal.y;
        if ny == 0.0 {
            continue;
        }
        let [s, t] = surface.barycentric(Xz::default());
        let h = surface.height(s, t);
        let center = s.min(t).min(1.0 - s - t) >= -EPS;
        if prop {
            if center && ny < 0.0 {
                base = Some(h);
            }
            continue;
        }
        if max >= HIGH {
            roofs.push(surface);
        }
        if ny > 0.0 && (-1.0..=0.25).contains(&h) {
            ground.push(Ground {
                face,
                center,
                h,
                slope: surface.normal.pos.length() / ny,
            });
        }
    }
    let Some(base) = base else {
        return false;
    };
    let Some(floor) = ground.iter().find(|f| {
        f.center
            && (f.h - base).abs() <= 0.05
            && radius * f.slope <= 0.1
            && f.h - radius * f.slope >= -1.0
            && f.h + radius * f.slope <= 0.25
    }) else {
        return false;
    };
    let support = ground.iter().filter_map(|g| {
        let span = radius * g.slope;
        ((g.h - floor.h).abs() + span <= 0.1 && g.h - span >= -1.0 && g.h + span <= 0.25)
            .then_some(&g.face)
    });
    if top - floor.h + 0.1 >= HIGH || !continuous_floor(support, radius) {
        return false;
    }
    // Include overhangs missed by the normal standing-height wall slice.
    let mut polygon = Polygon::default();
    for points in other {
        polygon.reset(&points);
        polygon.clip(|p| p.y - LOW - floor.h + 0.1);
        polygon.clip(|p| HIGH + top - p.y);
        polygon.clip(|p| direction.dot(p.pos) + R);
        polygon.clip(|p| radius - p.pos.x);
        polygon.clip(|p| radius + p.pos.x);
        polygon.clip(|p| radius - p.pos.z);
        polygon.clip(|p| radius + p.pos.z);
        if !polygon.points.is_empty() {
            return false;
        }
    }
    outside(&roofs, direction, radius)
}

pub(super) fn vertex_key(p: Vertex) -> [u64; 3] {
    [p.pos.x, p.y, p.pos.z].map(|v| if v == 0.0 { 0 } else { v.to_bits() })
}

pub(super) fn detect(
    index: &mut impl Triangles,
    origin: Vertex,
    seed: Vertex,
    reach: f64,
) -> io::Result<Option<PropExit>> {
    let limit = 8.0 * R;
    let mut faces = Vec::new();
    let mut vertices: Vec<Node> = Vec::new();
    let mut ids = HashMap::new();
    let mut overflow = false;
    // Weld identical coordinates, including meshes with separate vertices per face.
    index.query(origin.pos, limit, |face| {
        if overflow || face.points.iter().all(|v| v.y < origin.y - 1.0) {
            return;
        }
        if faces.len() >= MAX_FACES {
            overflow = true;
            return;
        }
        let nodes = face.points.map(|v| {
            let id = *ids.entry(vertex_key(v)).or_insert_with(|| {
                let id = vertices.len();
                vertices.push(Node {
                    p: v - origin,
                    faces: Vec::new(),
                });
                id
            });
            vertices[id].faces.push(faces.len());
            id
        });
        faces.push(Face {
            id: face.id,
            nodes,
            points: nodes.map(|id| vertices[id].p),
        });
    })?;
    let Some(&start) = ids.get(&vertex_key(seed)) else {
        return Ok(None);
    };
    if overflow {
        return Ok(None);
    }
    let mut shell = vec![start];
    let mut seen = HashSet::from([start]);
    let mut connected = HashSet::new();
    let mut edges = HashSet::new();
    let mut sides = Vec::new();
    let mut top = false;
    let mut bottom = false;
    let mut i = 0;
    while i < shell.len() {
        let node = &vertices[shell[i]];
        i += 1;
        let p = node.p;
        if p.pos.x.abs().max(p.pos.z.abs()) >= limit || p.y < -1.0 || p.y >= HIGH {
            return Ok(None);
        }
        for &id in &node.faces {
            if !connected.insert(faces[id].id) {
                continue;
            }
            if connected.len() > 64 {
                return Ok(None);
            }
            let face = faces[id];
            for (a, b) in face.edges() {
                if a == b || !edges.insert((a, b)) {
                    return Ok(None);
                }
                if seen.insert(a) {
                    shell.push(a);
                }
            }
            let n = Surface::new(face.points).normal;
            let length = n.pos.length();
            let cosine = n.y / length.hypot(n.y);
            let [a, b, c] = face.points;
            let low = a.y.min(b.y).min(c.y);
            let high = a.y.max(b.y).max(c.y);
            if cosine >= std::f64::consts::FRAC_1_SQRT_2 && low > 0.0 {
                top = true;
            } else if cosine <= -std::f64::consts::FRAC_1_SQRT_2 && high <= 0.0 {
                bottom = true;
            } else if cosine.abs() <= STEEP && low <= 0.0 && high >= LOW {
                sides.push((Xz::new(n.pos.x / length, n.pos.z / length), face.points));
            } else {
                return Ok(None);
            }
        }
    }
    if !top
        || !bottom
        || sides.is_empty()
        || 2 * (shell.len() + connected.len()) != edges.len() + 4
        || !paired(&edges)
    {
        return Ok(None);
    }
    let mut near = Vec::new();
    for (normal, points) in sides {
        let (mut depth, mut back) = (f64::NEG_INFINITY, f64::INFINITY);
        for &id in &shell {
            let extent = vertices[id].p.pos.dot(normal);
            depth = depth.max(extent);
            back = back.min(extent);
        }
        let gap = points
            .iter()
            .map(|p| p.pos.dot(normal))
            .fold(f64::INFINITY, f64::min);
        if gap <= SIDE_TOLERANCE || depth - back < 2.0 * R {
            return Ok(None);
        }
        if gap < R {
            near.push(Side { normal, depth });
        }
    }
    near.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    let Some(&exit) = near.first() else {
        return Ok(None);
    };
    if exit.depth >= R
        || near
            .iter()
            .any(|s| s.depth - exit.depth <= SIDE_TOLERANCE && exit.normal.dot(s.normal) < 0.99)
        || !clear_ground(&faces, &connected, exit.normal, reach)
    {
        return Ok(None);
    }
    Ok(Some(PropExit {
        start: origin.pos,
        sides: near,
    }))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracking::{
        geometry::{Guidance, Guide},
        near,
        tgeo::tests::{cuboid, floor, ground, Mesh, Tri},
        Fix,
    };

    const BOX: [f64; 6] = [-0.45, 0.45, -0.04, 1.0, -0.8, 0.1];

    fn pending(triangles: Vec<Tri>) -> bool {
        let mut mesh = Mesh(triangles);
        Guide::start(&mut mesh, Fix::default(), false)
            .unwrap()
            .is_some_and(|g| g.pending())
    }

    #[test]
    fn delayed_log_rewinds_a_low_prop_reentry_and_keeps_the_input_path() {
        use crate::tracking::{quat_of_yaw, tgeo::tests::Fixture, Tracker};
        use serde_json::json;
        let f = Fixture::new();
        f.write_factory(&[ground(), cuboid(BOX)].concat());
        let settings = json!({"geometryDir":f.0,"facing":{"k":0.1}});
        let mut m = Tracker::new(&settings, &f.0, &f.0.join("test.exe"));
        m.set_map("factory", Some("factory"));
        m.screenshot(
            Fix {
                t: 0,
                y: 1.55,
                z: 2.0,
                ..Fix::default()
            },
            quat_of_yaw(0.0),
            0,
            false,
            true,
            0,
        );
        let start = Fix {
            t: 1000,
            ..Fix::default()
        };
        m.game_position(start, "Run", None, true, 1000);
        assert_eq!(m.status()["geometry"]["state"], "uncertain");
        m.keys(1, 1000, false);
        for t in [1050, 1100, 1150] {
            m.tick(t);
        }
        assert_eq!(m.status()["geometry"]["state"], "active");
        m.keys(2, 1150, false);
        near(m.tick(1200).unwrap().z, 0.4);
        let late = m
            .game_position(
                Fix {
                    t: 1020,
                    z: 0.06,
                    ..start
                },
                "Run",
                None,
                true,
                1200,
            )
            .unwrap();
        let check = late.check.unwrap();
        near(check.err.unwrap(), 0.0);
        assert!(!check.assisted);
        assert_eq!(check.departed, Some(false));
        near(late.estimate.unwrap().z, 0.4);
        assert_eq!(m.status()["geometry"]["state"], "active");
        let check = m
            .game_position(
                Fix {
                    t: 1200,
                    z: 0.4,
                    ..start
                },
                "Run",
                None,
                true,
                1200,
            )
            .unwrap()
            .check
            .unwrap();
        assert!(check.assisted && !check.collided);
        near(check.said, 0.24);
    }

    #[test]
    fn walks_out_only_by_the_nearest_side_and_requires_full_clearance() {
        let mut mesh = Mesh([ground(), cuboid(BOX)].concat());
        let mut guide = Guide::start(&mut mesh, Fix::default(), false)
            .unwrap()
            .unwrap();
        assert!(guide.pending());
        let mut ctx = Guidance::default();
        for z in [0.09, 0.11, 0.399, 0.401] {
            let step = guide
                .step(
                    &mut mesh,
                    Xz::new(0.0, ctx.length),
                    Xz::new(0.0, z - ctx.length),
                    ctx,
                )
                .unwrap()
                .unwrap();
            assert_eq!(step.pending, Some(z < 0.4));
            assert_eq!(step.offset, Xz::default());
            ctx.previous = Some(step);
            ctx.length = z;
        }
        let back = guide
            .step(
                &mut mesh,
                Xz::new(0.0, ctx.length),
                Xz::new(0.0, -0.15),
                ctx,
            )
            .unwrap()
            .unwrap();
        near(ctx.length - 0.15 + back.offset.z, 0.4);
        for d in [Xz::new(0.4, 0.1), Xz::new(0.0, -0.05)] {
            assert!(
                guide
                    .step(&mut mesh, Xz::default(), d, Guidance::default())
                    .unwrap()
                    .unwrap()
                    .done
            );
        }
        let mut bounds = BOX;
        bounds[1] = 0.18;
        let mut mesh = Mesh([ground(), cuboid(bounds)].concat());
        let mut guide = Guide::start(&mut mesh, Fix::default(), false)
            .unwrap()
            .unwrap();
        assert!(
            guide
                .step(
                    &mut mesh,
                    Xz::default(),
                    Xz::new(-0.01, 0.15),
                    Guidance::default()
                )
                .unwrap()
                .unwrap()
                .done
        );
    }

    #[test]
    fn requires_continuous_upward_ground_and_closed_unambiguous_shell() {
        for (height, valid) in [
            (-0.089, true),
            (-0.091, false),
            (-0.94, false),
            (0.23, false),
        ] {
            assert_eq!(
                pending([floor(height, -4.0, 4.0, -4.0, 4.0), cuboid(BOX)].concat()),
                valid
            );
        }
        for seam in [0.2, 0.201] {
            let ground = [
                floor(-0.05, -4.0, 0.2, -4.0, 4.0),
                floor(-0.05, seam, 4.0, -4.0, 4.0),
            ]
            .concat();
            assert_eq!(pending([ground, cuboid(BOX)].concat()), seam == 0.2);
        }
        let mut reversed = ground();
        for triangle in &mut reversed {
            triangle.swap(1, 2);
        }
        for bad in [
            vec![],
            reversed,
            floor(-0.05, -0.015, 0.015, -4.0, 4.0),
            floor(-0.05, -4.0, 0.899, -4.0, 4.0),
        ] {
            assert!(!pending([bad, cuboid(BOX)].concat()));
        }
        let mut inverted = cuboid(BOX);
        inverted[0].swap(1, 2);
        for bad in [
            inverted,
            cuboid(BOX)[1..].to_vec(),
            [cuboid(BOX), vec![cuboid(BOX)[0]]].concat(),
        ] {
            assert!(!pending([ground(), bad].concat()));
        }
        for (i, n) in [(3, 1.8), (1, 0.1005), (5, 0.0005)] {
            let mut bounds = BOX;
            bounds[i] = n;
            assert!(!pending([ground(), cuboid(bounds)].concat()));
        }
    }

    #[test]
    fn rejects_intruding_shelves_and_enclosing_solids_even_under_a_roof() {
        let roof = cuboid([-4.0, 4.0, 3.0, 3.5, -4.0, 4.0]);
        let ceiling = cuboid([-4.0, 4.0, 1.9, 2.15, -4.0, 4.0]);
        for (extra, ok) in [
            (roof.clone(), true),
            (ceiling, false),
            (floor(1.0, 0.125, 0.27, 0.25, 0.5), false),
            (floor(1.0, -0.2, 0.2, -0.2999, -0.25), false),
            (floor(1.0, -0.2, 0.2, 0.8999, 1.1), false),
            (floor(1.0, -0.2, 0.2, -0.5, -0.3001), true),
            (floor(1.0, -0.2, 0.2, 0.9001, 1.1), true),
            (cuboid([0.13, 0.25, 0.3, 0.8, 0.42, 0.55]), false),
            (
                vec![[
                    Vertex::new(-5.0, 0.3001, 0.24),
                    Vertex::new(5.0, 0.3001, 0.24),
                    Vertex::new(0.0, 0.3001, 5.0),
                ]],
                false,
            ),
        ] {
            assert_eq!(pending([ground(), extra, cuboid(BOX)].concat()), ok);
        }
        for bottom in [-3.0, -0.05, 0.0, 0.2] {
            for top in [3.5, 4.0] {
                let enclosing = cuboid([-3.0, 3.0, bottom, top, -3.0, 3.0]);
                assert!(!pending(
                    [ground(), enclosing, roof.clone(), cuboid(BOX)].concat()
                ));
            }
        }
    }
}
