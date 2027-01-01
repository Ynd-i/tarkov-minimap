//! What the graphics card does with a mesh, in plain code. The tests compare
//! its pictures with those of an SVG renderer.
use super::{Corner, Mesh, Run};

pub const BACKGROUND: [f64; 3] = [10., 17., 19.];
/// Samples of a pixel in each direction.
const SAMPLES: usize = 4;

/// A corner on the screen, with everything that changes across a triangle.
struct Vertex {
    at: [f64; 2],
    color: [f64; 4],
    /// How far from the center of the line, and half of the line that shows.
    dist: f64,
    shown: f64,
    /// Lines below a pixel fade instead of getting thinner.
    pale: f64,
}

impl Vertex {
    fn new(corner: &Corner, m: [f64; 6]) -> Self {
        let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        let half = f64::from(corner.half) * scale;
        let shown = half.max(0.5);
        // Half a pixel more for the soft edge.
        let edge = if half > 0. { shown + 0.5 } else { 0. };
        let [x, y] =
            [0, 1].map(|i| f64::from(corner.at[i]) + f64::from(corner.out[i]) * edge / scale);
        Self {
            at: [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]],
            color: corner.color.map(f64::from),
            dist: f64::from(corner.side) * edge,
            shown,
            pale: if half > 0. { (half / 0.5).min(1.) } else { 1. },
        }
    }
}

/// Red, green and blue of a picture. `m` is from the drawing to pixels:
/// x = a x + c y + e, y = b x + d y + f.
pub fn draw(mesh: &Mesh, runs: &[Run], m: [f64; 6], size: [usize; 2]) -> Vec<[u8; 3]> {
    let mut samples = vec![[BACKGROUND; SAMPLES * SAMPLES]; size[0] * size[1]];
    for run in runs {
        let indices = &mesh.indices[run.indices.start as usize..run.indices.end as usize];
        for t in indices.chunks_exact(3) {
            let corners = [t[0], t[1], t[2]].map(|i| Vertex::new(&mesh.corners[i as usize], m));
            triangle(&mut samples, size, &corners, f64::from(run.opacity));
        }
    }
    let mean = |pixel: &[[f64; 3]], i: usize| {
        pixel.iter().map(|sample| sample[i]).sum::<f64>() / pixel.len() as f64
    };
    samples
        .iter()
        .map(|pixel| [0, 1, 2].map(|i| mean(pixel, i).round() as u8))
        .collect()
}

fn triangle(
    samples: &mut [[[f64; 3]; SAMPLES * SAMPLES]],
    [width, height]: [usize; 2],
    corners: &[Vertex; 3],
    opacity: f64,
) {
    let [a, b, c] = corners.each_ref().map(|corner| corner.at);
    let area = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let whole = area(a, b, c);
    if whole == 0. {
        return;
    }
    // The share of each corner at a place. Inside, no share is negative.
    let shares = |p| [area(b, c, p), area(c, a, p), area(a, b, p)].map(|part| part / whole);
    // How much a share can change within a pixel.
    let slack = [(b, c), (c, a), (a, b)]
        .map(|(p, q)| ((p[0] - q[0]).abs() + (p[1] - q[1]).abs()) / 2. / whole.abs());
    let range = |i: usize, size: usize| {
        let low = a[i].min(b[i]).min(c[i]).floor().max(0.) as usize;
        let high = a[i].max(b[i]).max(c[i]).ceil().max(0.) as usize;
        low..high.min(size)
    };
    for y in range(1, height) {
        for x in range(0, width) {
            let [x0, y0] = [x as f64, y as f64];
            let center = shares([x0 + 0.5, y0 + 0.5]);
            if (0..3).any(|i| center[i] < -slack[i]) {
                continue;
            }
            // The color is that of the center for all samples of the pixel.
            let at = |value: fn(&Vertex) -> f64| {
                (0..3).map(|i| center[i] * value(&corners[i])).sum::<f64>()
            };
            let coverage = (at(|v| v.shown) + 0.5 - at(|v| v.dist).abs()).clamp(0., 1.);
            let color = [at(|v| v.color[0]), at(|v| v.color[1]), at(|v| v.color[2])];
            let alpha = at(|v| v.color[3]) / 255. * coverage * at(|v| v.pale);
            for (i, sample) in samples[y * width + x].iter_mut().enumerate() {
                // A bit off the grid, so that no sample is on the edge of two triangles.
                let [u, v] = [i % SAMPLES, i / SAMPLES].map(|n| (n as f64 + 0.5) / SAMPLES as f64);
                let share = shares([x0 + u + 1e-7, y0 + v + 2.3e-7]);
                if share.iter().any(|share| *share < 0.) {
                    continue;
                }
                for k in 0..3 {
                    let ink = BACKGROUND[k] + (color[k] - BACKGROUND[k]) * opacity;
                    sample[k] += (ink - sample[k]) * alpha.clamp(0., 1.);
                }
            }
        }
    }
}
