//! A fix under a projecting lip can recover only by walking past one
//! exposed side. Keep the unmodified input path until the whole disc clears.
use super::geometry::{Surface, EPS, HIGH, LOW, R, SIDE_TOLERANCE, STEEP};
use super::low_prop::{continuous_floor, vertex_key, Edge, Face, Polygon, MAX_FACES};
use super::tgeo::{Triangles, Vertex};
use super::Xz;
use std::collections::HashMap;
use std::f64::consts::FRAC_1_SQRT_2;
use std::io;

const MARGIN: f64 = 0.1;
const MINIMUM: f64 = 2.0 * LOW + MARGIN;
const WIDTH: f64 = 1.5 * R;

pub(super) struct OverheadExit {
    start: Xz,
    normal: Xz,
    depth: f64,
}

impl OverheadExit {
    pub fn clear(&self, pos: Xz, delta: Xz) -> Option<bool> {
        // Even with turns, lateral travel is bounded by reach / 4 <= R / 2.
        if delta.dot(self.normal) < 4.0 * delta.cross(self.normal).abs() {
            return None;
        }
        Some((pos + delta - self.start).dot(self.normal) >= self.depth + SIDE_TOLERANCE + R)
    }

    fn at_edge(start: Xz, p: Xz, q: Xz, side: Vertex) -> Option<Self> {
        let length = (p - q).length();
        if side.y.abs() > STEEP || length == 0.0 {
            return None;
        }
        let normal = Xz::new((q.z - p.z) / length, (p.x - q.x) / length);
        let depth = normal.dot(p);
        // The finite edge must span every allowed crossing, even near a corner.
        let a = p.cross(normal);
        let b = q.cross(normal);
        if a.min(b) > -depth / 4.0 - SIDE_TOLERANCE || a.max(b) < depth / 4.0 + SIDE_TOLERANCE {
            return None;
        }
        (depth > SIDE_TOLERANCE && depth + SIDE_TOLERANCE < R && side.pos.dot(normal) > 0.99)
            .then_some(Self {
                start,
                normal,
                depth,
            })
    }

    fn clip_strip(&self, polygon: &mut Polygon, points: &[Vertex], radius: f64) {
        polygon.reset(points);
        polygon.clip(|p| p.pos.dot(self.normal) + R);
        polygon.clip(|p| radius - p.pos.dot(self.normal));
        polygon.clip(|p| WIDTH - p.pos.cross(self.normal));
        polygon.clip(|p| WIDTH + p.pos.cross(self.normal));
        polygon.clip(|p| p.y + MARGIN);
    }

    fn exposed(
        &self,
        faces: &[Panel],
        radius: f64,
        opposite: impl Fn(Edge) -> Option<usize>,
    ) -> bool {
        let mut polygon = Polygon::default();
        let along = |p: &Vertex| p.pos.dot(self.normal);
        let ceiling = |p: Vertex| HIGH + MARGIN - p.y;
        for panel in faces.iter().filter(|f| !f.ground) {
            let points = &panel.face.points;
            self.clip_strip(&mut polygon, points, radius);
            // Even a high ceiling beyond the edge could enclose the fix.
            if polygon
                .points
                .iter()
                .any(|p| along(p) > self.depth + SIDE_TOLERANCE)
            {
                return false;
            }
            polygon.clip(ceiling);
            let part = &polygon.points;
            if part.is_empty() {
                continue;
            }
            if !panel.shell || !panel.normal.y.is_finite() || part.iter().any(|p| p.y <= MINIMUM) {
                return false;
            }
            // Only the underside and its outward-facing rim may touch the body ahead.
            if part.iter().any(|p| along(p) >= -SIDE_TOLERANCE)
                && panel.normal.y > -FRAC_1_SQRT_2
                && (panel.normal.pos.dot(self.normal) <= 0.99
                    || part.iter().any(|p| along(p) < self.depth - SIDE_TOLERANCE))
            {
                return false;
            }
            // An unpaired edge can cross the body with both endpoints outside.
            for (i, edge) in panel.face.edges().into_iter().enumerate() {
                if opposite(edge).is_none() {
                    self.clip_strip(&mut polygon, &[points[i], points[(i + 1) % 3]], radius);
                    polygon.clip(ceiling);
                    if !polygon.points.is_empty() {
                        return false;
                    }
                }
            }
        }
        true
    }
}

struct Panel {
    face: Face,
    normal: Vertex,
    ground: bool,
    shell: bool,
}

// Keep the first face in each winding. A third face invalidates both.
#[derive(Default)]
struct EdgeGroup {
    count: usize,
    forward: Option<usize>,
    reverse: Option<usize>,
}

fn find_exit(faces: &mut [Panel], root: usize, start: Xz, radius: f64) -> Option<OverheadExit> {
    let mut groups = HashMap::<Edge, EdgeGroup>::new();
    for (id, panel) in faces.iter().enumerate() {
        for (p, q) in panel.face.edges() {
            let group = groups.entry((p.min(q), p.max(q))).or_default();
            group.count += 1;
            if p <= q {
                group.forward.get_or_insert(id);
            } else {
                group.reverse.get_or_insert(id);
            }
        }
    }
    let opposite = |(p, q): Edge| {
        let group = &groups[&(p.min(q), p.max(q))];
        if group.count != 2 {
            None
        } else if q <= p {
            group.forward
        } else {
            group.reverse
        }
    };

    let underside = &faces[root].face;
    let mut exit = None;
    for (i, edge) in underside.edges().into_iter().enumerate() {
        let Some(side) = opposite(edge) else {
            continue;
        };
        let p = underside.points[i].pos;
        let q = underside.points[(i + 1) % 3].pos;
        if let Some(candidate) = OverheadExit::at_edge(start, p, q, faces[side].normal) {
            if exit.replace(candidate).is_some() {
                return None;
            }
        }
    }
    let exit = exit?;
    let mut shell = vec![root];
    faces[root].shell = true;
    let mut cursor = 0;
    while cursor < shell.len() {
        for edge in faces[shell[cursor]].face.edges() {
            if let Some(other) = opposite(edge) {
                if !faces[other].shell {
                    faces[other].shell = true;
                    shell.push(other);
                }
            }
        }
        cursor += 1;
    }
    exit.exposed(faces, radius, opposite).then_some(exit)
}

pub(super) fn detect(
    index: &mut impl Triangles,
    origin: Vertex,
    seed: Vertex,
    reach: f64,
) -> io::Result<Option<OverheadExit>> {
    if !(reach > 0.0 && reach <= 2.0 * R) {
        return Ok(None);
    }
    let radius = reach + R;
    let mut faces = Vec::new();
    let mut ids = HashMap::new();
    let mut root = None;
    let mut supported = false;
    let mut invalid = false;
    index.query(origin.pos, radius.hypot(WIDTH), |source| {
        if invalid || source.points.iter().all(|v| v.y < origin.y - MARGIN) {
            return;
        }
        if faces.len() >= MAX_FACES {
            invalid = true;
            return;
        }
        let nodes = source.points.map(|v| {
            let next = ids.len();
            *ids.entry(vertex_key(v)).or_insert(next)
        });
        let points = source.points.map(|v| v - origin);
        let surface = Surface::new(points);
        let n = surface.normal;
        let horizontal = n.pos.length();
        let length = horizontal.hypot(n.y);
        let normal = Vertex::new(n.pos.x / length, n.y / length, n.pos.z / length);
        let mut ground = false;
        if n.y != 0.0 {
            let [s, t] = surface.barycentric(Xz::default());
            let center = s.min(t).min(1.0 - s - t);
            let h = surface.height(s, t);
            // Every supporting face stays within 10 cm of the fix over the disc.
            ground = n.y > 0.0 && h.abs() + radius * (horizontal / n.y) <= MARGIN;
            supported |= ground && center >= -EPS;
            if source.points[0] == seed
                && center > EPS
                && normal.y <= -FRAC_1_SQRT_2
                && h > MINIMUM
                && h < HIGH
            {
                if root.is_some() {
                    invalid = true;
                    return;
                }
                root = Some(faces.len());
            }
        }
        faces.push(Panel {
            face: Face {
                id: source.id,
                nodes,
                points,
            },
            normal,
            ground,
            shell: false,
        });
    })?;
    drop(ids);
    let Some(root) = root else {
        return Ok(None);
    };
    let ground = faces.iter().filter(|f| f.ground).map(|f| &f.face);
    if invalid || !supported || !continuous_floor(ground, radius) {
        return Ok(None);
    }
    Ok(find_exit(&mut faces, root, origin.pos, radius))
}
