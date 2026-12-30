//! Only let a fix inside a low prop leave through the nearest unambiguous
//! side. The complete closed shell, supporting floor and headroom must agree.
use super::geometry::{Surface, EPS, HIGH, LOW, R, SIDE_TOLERANCE, STEEP};
use super::tgeo::{Triangles, Vertex};
use super::Xz;
use std::collections::{HashMap, HashSet};
use std::io;

type Edge = (usize, usize);

struct Node {
    p: Vertex,
    faces: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Face {
    id: u32,
    nodes: [usize; 3],
    points: [Vertex; 3],
}

impl Face {
    fn edges(self) -> [Edge; 3] {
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
fn continuous_floor(faces: &[Ground], floor: &Ground, radius: f64) -> bool {
    let mut edges = HashSet::new();
    for g in faces {
        let span = radius * g.slope;
        if (g.h - floor.h).abs() + span > 0.1 || g.h - span < -1.0 || g.h + span > 0.25 {
            continue;
        }
        for (i, edge) in g.face.edges().into_iter().enumerate() {
            if nearby(g.face.points[i].pos, g.face.points[(i + 1) % 3].pos, radius)
                && !edges.insert(edge)
            {
                return false;
            }
        }
    }
    radius * floor.slope <= 0.1 && paired(&edges)
}

// Clip the full face against the volume reachable by the disc, including
// overhangs missed by the normal standing-height wall slice.
fn intersects(points: [Vertex; 3], direction: Xz, radius: f64, y: f64, top: f64) -> bool {
    let mut polygon = points.to_vec();
    let mut clipped = Vec::with_capacity(10);
    for plane in 0..7 {
        let signed = |p: Vertex| match plane {
            0 => p.y - LOW - y + 0.1,
            1 => HIGH + top - p.y,
            2 => direction.dot(p.pos) + R,
            3 => radius - p.pos.x,
            4 => radius + p.pos.x,
            5 => radius - p.pos.z,
            _ => radius + p.pos.z,
        };
        let mut a = *polygon.last().unwrap();
        let mut u = signed(a);
        for &b in &polygon {
            let v = signed(b);
            if (u < 0.0) != (v < 0.0) {
                let k = u / (u - v);
                clipped.push(Vertex {
                    pos: a.pos + (b.pos - a.pos) * k,
                    y: a.y + k * (b.y - a.y),
                });
            }
            if v >= 0.0 {
                clipped.push(b);
            }
            a = b;
            u = v;
        }
        if clipped.is_empty() {
            return false;
        }
        std::mem::swap(&mut polygon, &mut clipped);
        clipped.clear();
    }
    true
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
    if top - floor.h + 0.1 >= HIGH || !continuous_floor(&ground, floor, radius) {
        return false;
    }
    !other
        .iter()
        .any(|&p| intersects(p, direction, radius, floor.h, top))
        && outside(&roofs, direction, radius)
}

fn vertex_key(p: Vertex) -> [u64; 3] {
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
        if faces.len() >= 16384 {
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
        tgeo::tests::Mesh,
        Fix,
    };
    type Tri = [Vertex; 3];

    fn cuboid([left, right, bottom, top, back, front]: [f64; 6]) -> Vec<Tri> {
        let v = [back, front]
            .into_iter()
            .flat_map(|z| {
                [
                    Vertex::new(left, bottom, z),
                    Vertex::new(right, bottom, z),
                    Vertex::new(right, top, z),
                    Vertex::new(left, top, z),
                ]
            })
            .collect::<Vec<_>>();
        [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
            [0, 1, 5],
            [0, 5, 4],
            [2, 3, 7],
            [2, 7, 6],
        ]
        .map(|face| face.map(|id| v[id]))
        .to_vec()
    }

    fn floor(y: f64, left: f64, right: f64, back: f64, front: f64) -> Vec<Tri> {
        let a = Vertex::new(left, y, back);
        let b = Vertex::new(left, y, front);
        let c = Vertex::new(right, y, front);
        let d = Vertex::new(right, y, back);
        vec![[a, b, c], [a, c, d]]
    }

    const BOX: [f64; 6] = [-0.45, 0.45, -0.04, 1.0, -0.8, 0.1];
    fn ground() -> Vec<Tri> {
        floor(-0.05, -4.0, 4.0, -4.0, 4.0)
    }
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
        let triangles = [ground(), cuboid(BOX)].concat();
        let points: Vec<_> = triangles
            .iter()
            .flatten()
            .map(|p| [p.pos.x as f32, p.y as f32, p.pos.z as f32])
            .collect();
        let count = triangles.len() as u32;
        let faces: Vec<_> = (0..count)
            .map(|id| [3 * id, 3 * id + 1, 3 * id + 2])
            .collect();
        f.write(
            "factory",
            &points,
            &faces,
            &[(u32::MAX, (0..count).collect())],
        );
        let manifest = json!({"format":"TGEO","version":1,"synthetic":false,"maps":{"factory":{
            "vertices":points.len(),"triangles":faces.len(),"status":"exported"}}});
        std::fs::write(f.0.join("manifest.json"), manifest.to_string()).unwrap();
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
