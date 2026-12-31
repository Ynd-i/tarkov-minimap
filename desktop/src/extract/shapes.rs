//! The surfaces of colliders, in the space of their own object.
use super::files::{invalid, Cursor};
use std::io;

#[derive(Default)]
pub(super) struct Shape {
    pub points: Vec<[f64; 3]>,
    pub faces: Vec<[u32; 3]>,
}

/// Rotation and scale in the first three columns, the position in the last.
pub(super) type Matrix = [[f64; 4]; 3];

pub(super) fn local(rotation: [f64; 4], position: [f64; 3], scale: [f64; 3]) -> io::Result<Matrix> {
    let length = rotation.iter().map(|v| v * v).sum::<f64>().sqrt();
    let finite = position.iter().chain(&scale).all(|v| v.is_finite());
    if !finite || !length.is_finite() || length == 0. {
        return Err(invalid("Invalid placement"));
    }
    let [x, y, z, w] = rotation.map(|v| v / length);
    let turn = [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - z * w),
            2. * (x * z + y * w),
        ],
        [
            2. * (x * y + z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z - x * w),
        ],
        [
            2. * (x * z - y * w),
            2. * (y * z + x * w),
            1. - 2. * (x * x + y * y),
        ],
    ];
    Ok(std::array::from_fn(|i| {
        let [a, b, c] = turn[i];
        [a * scale[0], b * scale[1], c * scale[2], position[i]]
    }))
}

pub(super) fn combine(parent: &Matrix, child: &Matrix) -> Matrix {
    std::array::from_fn(|i| {
        let row = parent[i];
        std::array::from_fn(|j| {
            let sum = row[0] * child[0][j] + row[1] * child[1][j] + row[2] * child[2][j];
            if j == 3 {
                sum + row[3]
            } else {
                sum
            }
        })
    })
}

pub(super) fn apply(m: &Matrix, [x, y, z]: [f64; 3]) -> [f32; 3] {
    std::array::from_fn(|i| (x * m[i][0] + y * m[i][1] + z * m[i][2] + m[i][3]) as f32)
}

/// A mirrored object turns its surfaces inside out.
pub(super) fn mirrored(m: &Matrix) -> bool {
    let [a, b, c] = m;
    a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0])
        < 0.
}

pub(super) fn cuboid(size: [f64; 3], center: [f64; 3]) -> io::Result<Shape> {
    if !size.iter().all(|v| v.is_finite() && *v > 0.) || !center.iter().all(|v| v.is_finite()) {
        return Err(invalid("Invalid box"));
    }
    let corners = [
        [-1, -1, -1],
        [1, -1, -1],
        [1, 1, -1],
        [-1, 1, -1],
        [-1, -1, 1],
        [1, -1, 1],
        [1, 1, 1],
        [-1, 1, 1],
    ];
    let place = |c: [i32; 3]| std::array::from_fn(|i| center[i] + f64::from(c[i]) * 0.5 * size[i]);
    Ok(Shape {
        points: corners.map(place).to_vec(),
        faces: vec![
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
        ],
    })
}

/// A ball, or a capsule along the given axis.
pub(super) fn round(
    radius: f64,
    stretch: Option<(f64, i32)>,
    center: [f64; 3],
) -> io::Result<Shape> {
    let (height, axis) = stretch.unwrap_or((radius, 1));
    let sizes = [radius, height].iter().all(|v| v.is_finite() && *v > 0.);
    if !sizes || !(0..3).contains(&axis) || !center.iter().all(|v| v.is_finite()) {
        return Err(invalid("Invalid ball or capsule"));
    }
    let extension = match stretch {
        Some(_) => (height / 2. - radius).max(0.),
        None => 0.,
    };
    const SIDES: u32 = 16;
    // The straight part of a capsule lies between two rings at the equator.
    let mut rings = vec![-3., -2., -1., 0., 1., 2., 3.];
    if extension > 0. {
        rings.insert(3, 0.);
    }
    let mut points = vec![[0., -1., 0.]];
    let mut faces = vec![];
    for (ring, step) in rings.iter().enumerate() {
        let latitude = step * std::f64::consts::PI / 8.;
        let start = points.len() as u32;
        for i in 0..SIDES {
            let angle = f64::from(i) * (2. * std::f64::consts::PI / f64::from(SIDES));
            let flat = latitude.cos();
            points.push([flat * angle.cos(), latitude.sin(), flat * angle.sin()]);
            let (a, b) = (start + i, start + (i + 1) % SIDES);
            if ring == 0 {
                faces.push([0, a, b]);
            } else {
                faces.push([a - SIDES, a, b]);
                faces.push([a - SIDES, b, b - SIDES]);
            }
        }
    }
    let top = points.len() as u32;
    points.push([0., 1., 0.]);
    for i in 0..SIDES {
        faces.push([top - SIDES + i, top, top - SIDES + (i + 1) % SIDES]);
    }
    let middle = points.len() / 2;
    for (i, p) in points.iter_mut().enumerate() {
        let mut v = p.map(|v| v * radius);
        if extension > 0. {
            v[1] += if i < middle { -extension } else { extension };
            v = match axis {
                0 => [v[1], v[2], v[0]],
                1 => v,
                _ => [v[2], v[0], v[1]],
            };
        }
        *p = std::array::from_fn(|i| v[i] + center[i]);
    }
    Ok(Shape { points, faces })
}

/// The ground, in strips that share their edge points.
pub(super) fn terrain(
    data: &[u8],
    mut visit: impl FnMut(Shape) -> io::Result<()>,
) -> io::Result<()> {
    let mut c = Cursor::new(data);
    c.text()?;
    c.list(12)?;
    c.list(12)?;
    c.take(8)?;
    for _ in 0..c.count(8)? {
        c.list(1)?;
        c.list(1)?;
    }
    c.list(116)?; // plants
    c.take(40)?;
    c.list(36)?; // trees
    c.list(20)?;
    c.list(12)?;
    c.take(36)?;
    let heights = c.list(2)?;
    let holes = c.list(1)?;
    c.list(1)?;
    c.u8()?;
    c.align()?;
    c.list(4)?;
    c.list(4)?;
    let n = c.u32()? as usize;
    c.i32()?;
    let scale = c.floats::<3>()?;
    let cells = n.saturating_sub(1).saturating_mul(n.saturating_sub(1));
    if !(2..=16385).contains(&n)
        || heights.len() != 2 * n * n
        || !scale.iter().all(|v| v.is_finite() && *v > 0.)
        || !(holes.is_empty() || holes.len() == cells)
    {
        return Err(invalid("Invalid terrain"));
    }
    let rows = (65536 / n).max(1);
    for begin in (0..n - 1).step_by(rows) {
        let end = (begin + rows).min(n - 1);
        let mut shape = Shape::default();
        for row in begin..end {
            for column in 0..n - 1 {
                if holes.is_empty() || holes[row * (n - 1) + column] != 0 {
                    let c = ((row - begin) * n + column) as u32;
                    let n = n as u32;
                    shape.faces.push([c, c + n, c + 1]);
                    shape.faces.push([c + 1, c + n, c + n + 1]);
                }
            }
        }
        if shape.faces.is_empty() {
            continue;
        }
        for row in begin..=end {
            for column in 0..n {
                let at = 2 * (row * n + column);
                let height = i16::from_le_bytes([heights[at], heights[at + 1]]);
                // Unity stores the full height as 32766.
                shape.points.push([
                    column as f64 * scale[0],
                    f64::from(height) * (scale[1] / 32766.),
                    row as f64 * scale[2],
                ]);
            }
        }
        visit(shape)?;
    }
    Ok(())
}

/// Numbers packed into as few bits as they need.
struct Packed<'a> {
    count: usize,
    range: f64,
    start: f64,
    data: &'a [u8],
    bits: usize,
}

impl<'a> Packed<'a> {
    fn read(c: &mut Cursor<'a>, floats: bool) -> io::Result<Self> {
        let count = c.u32()? as usize;
        let [range, start] = if floats { c.floats()? } else { [0.; 2] };
        let data = c.list(1)?;
        let bits = c.u8()?.into();
        c.align()?;
        if bits > 32 || count.checked_mul(bits).is_none_or(|n| n > 8 * data.len()) {
            return Err(invalid("Invalid packed mesh"));
        }
        Ok(Self {
            count,
            range,
            start,
            data,
            bits,
        })
    }

    fn integers(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.count).map(|i| {
            let at = i * self.bits;
            let bytes = &self.data[at / 8..self.data.len().min(at / 8 + 5)];
            let word = bytes.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
            (word >> (at % 8) & ((1 << self.bits) - 1)) as u32
        })
    }

    fn floats(&self) -> Vec<f64> {
        let scale = match self.bits {
            0 => 0.,
            bits => self.range / ((1u64 << bits) - 1) as f64,
        };
        self.integers()
            .map(|n| f64::from(n) * scale + self.start)
            .collect()
    }
}

fn half(bits: u16) -> f64 {
    let sign = if bits >> 15 == 0 { 1. } else { -1. };
    let fraction = f64::from(bits & 0x3ff);
    sign * match bits >> 10 & 31 {
        0 => fraction * 2f64.powi(-24),
        31 => f64::NAN,
        exponent => (1024. + fraction) * 2f64.powi(i32::from(exponent) - 25),
    }
}

/// The surface of a mesh. Large ones keep their points in a file of their own,
/// which `stream` reads from the given name, position and size.
pub(super) fn mesh(
    data: &[u8],
    stream: impl FnOnce(&str, u64, usize) -> io::Result<Vec<u8>>,
) -> io::Result<Shape> {
    let mut c = Cursor::new(data);
    c.text()?;
    let parts = c.list(48)?;
    c.list(40)?; // blend shapes
    c.list(12)?;
    for _ in 0..c.count(16)? {
        c.text()?;
        c.take(12)?;
    }
    c.list(4)?;
    c.list(64)?; // bones
    c.list(4)?;
    c.take(4)?;
    c.list(24)?;
    c.list(4)?;
    c.take(4)?;
    let wide = c.i32()? != 0;
    let indices = c.list(1)?;
    let count = c.u32()? as usize;
    let channels = c.list(4)?;
    let own = c.list(1)?;
    let packed = Packed::read(&mut c, true)?;
    for floats in [true, true, true, false, false, false, true, false] {
        Packed::read(&mut c, floats)?;
    }
    let packed_indices = Packed::read(&mut c, false)?;
    c.take(4 + 24 + 8)?;
    c.list(1)?;
    c.list(1)?;
    c.take(8)?;
    let (at, size) = (c.u64()?, c.u32()? as usize);
    let path = c.text()?;

    let points: Vec<[f64; 3]> = if packed.count > 0 {
        let flat = packed.floats();
        flat.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect()
    } else {
        let streamed;
        let vertices = if path.is_empty() {
            own
        } else {
            streamed = stream(&path, at, size)?;
            &streamed
        };
        positions(vertices, count, channels)?
    };
    if points.is_empty() || !points.iter().flatten().all(|v| v.is_finite()) {
        return Err(invalid("Invalid mesh points"));
    }

    let indices: Vec<u32> = if packed_indices.count > 0 {
        packed_indices.integers().collect()
    } else if wide {
        let word = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
        indices.chunks_exact(4).map(word).collect()
    } else {
        let word = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]).into();
        indices.chunks_exact(2).map(word).collect()
    };
    let mut faces = vec![];
    for part in parts.chunks_exact(48) {
        let word = |i: usize| u32::from_le_bytes(part[4 * i..4 * i + 4].try_into().unwrap());
        let first = word(0) as usize / if wide { 4 } else { 2 };
        let row = first
            .checked_add(word(1) as usize)
            .and_then(|end| indices.get(first..end))
            .ok_or_else(|| invalid("Invalid mesh indices"))?;
        let start = faces.len();
        match word(2) {
            0 if row.len() % 3 == 0 => {
                faces.extend(row.chunks_exact(3).map(|f| [f[0], f[1], f[2]]));
            }
            1 => {
                for (i, f) in row.windows(3).enumerate() {
                    let [a, b, c] = [f[0], f[1], f[2]];
                    if a != b && a != c && b != c {
                        faces.push(if i % 2 == 1 { [b, a, c] } else { [a, b, c] });
                    }
                }
            }
            2 if row.len() % 4 == 0 => {
                for f in row.chunks_exact(4) {
                    faces.extend([[f[0], f[1], f[2]], [f[0], f[2], f[3]]]);
                }
            }
            _ => return Err(invalid("Unknown mesh type")),
        }
        let base = word(3);
        for index in faces[start..].iter_mut().flatten() {
            *index = index
                .checked_add(base)
                .filter(|i| (*i as usize) < points.len())
                .ok_or_else(|| invalid("Invalid mesh indices"))?;
        }
    }
    if faces.is_empty() {
        return Err(invalid("Empty mesh"));
    }
    Ok(Shape { points, faces })
}

/// The positions among the values stored for each point.
fn positions(data: &[u8], count: usize, channels: &[u8]) -> io::Result<Vec<[f64; 3]>> {
    let size = |format: u8| match format {
        0 | 10 | 11 => Ok(4),
        1 | 4 | 5 | 8 | 9 => Ok(2),
        2 | 3 | 6 | 7 => Ok(1),
        _ => Err(invalid("Unknown mesh format")),
    };
    // Each channel has its stream, its offset there, a format and a dimension.
    let [stream, offset, format, dimension] = *channels
        .first_chunk()
        .ok_or_else(|| invalid("Empty mesh"))?;
    if dimension & 15 != 3 || format > 1 {
        return Err(invalid("Unknown mesh format"));
    }
    let mut start = 0usize;
    let mut stride = 0;
    for s in 0..=stream {
        stride = 0;
        for c in channels.chunks_exact(4).filter(|c| c[0] == s && c[3] > 0) {
            stride += usize::from(c[3] & 15) * size(c[2])?;
        }
        if s < stream {
            start += (count.saturating_mul(stride) + 15) & !15;
        }
    }
    let width = 3 * size(format)?;
    (0..count)
        .map(|i| {
            let at = start + i * stride + usize::from(offset);
            let bytes = data
                .get(at..at + width)
                .ok_or(io::ErrorKind::UnexpectedEof)?;
            if format == 0 {
                Cursor::new(bytes).floats()
            } else {
                Ok(std::array::from_fn(|k| {
                    half(u16::from_le_bytes([bytes[2 * k], bytes[2 * k + 1]]))
                }))
            }
        })
        .collect()
}
