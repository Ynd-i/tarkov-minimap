//! Linear gradients, with a color for every corner.
use super::{
    shapes::{rgba, Triangles, MOST},
    Corner,
};
use tiny_skia::{Point, Transform};

/// Color a shape along a gradient. The color changes evenly within a triangle,
/// so triangles are cut where the gradient has a stop.
pub(super) fn paint(
    shape: &Triangles,
    gradient: &usvg::LinearGradient,
    place: Transform,
    opacity: f32,
) -> Triangles {
    let mut out = Triangles::new();
    let Some(back) = place.pre_concat(gradient.transform()).invert() else {
        return out;
    };
    let (x, y) = (gradient.x2() - gradient.x1(), gradient.y2() - gradient.y1());
    // How far along the gradient a corner is, from 0 to 1.
    let along = |corner: &Corner| {
        let mut p = Point::from(<(f32, f32)>::from(corner.place()));
        back.map_point(&mut p);
        ((p.x - gradient.x1()) * x + (p.y - gradient.y1()) * y) / (x * x + y * y)
    };
    let stops: Vec<_> = gradient
        .stops()
        .iter()
        .map(|stop| {
            let color = rgba(stop.color(), stop.opacity().get() * opacity);
            (stop.offset().get(), color.map(f32::from))
        })
        .collect();
    // Every stop can cut every triangle. That many would not fit.
    if shape.indices.len() * stops.len() > MOST {
        return out;
    }
    for triangle in shape.indices.chunks_exact(3) {
        let triangle = [0, 1, 2].map(|i| shape.vertices[triangle[i] as usize]);
        let mut pieces = vec![triangle];
        for (offset, _) in &stops {
            pieces = pieces
                .into_iter()
                .flat_map(|piece| cut(piece, piece.map(|corner| along(&corner) - offset)))
                .collect();
        }
        for piece in pieces {
            let places = piece.map(|corner| along(&corner));
            let middle = places.iter().sum::<f32>() / 3.;
            let next = stops.partition_point(|(offset, _)| *offset <= middle);
            let (from, start) = stops[next.saturating_sub(1)];
            let (to, end) = stops[next.min(stops.len() - 1)];
            for (corner, at) in piece.into_iter().zip(places) {
                let part = if to > from {
                    ((at - from) / (to - from)).clamp(0., 1.)
                } else {
                    0.
                };
                let color = |i: usize| (start[i] + (end[i] - start[i]) * part).round() as u8;
                out.indices.push(out.vertices.len() as u32);
                out.vertices.push(Corner {
                    color: std::array::from_fn(color),
                    ..corner
                });
            }
        }
    }
    out
}

/// Cut a triangle where the values of its corners pass zero.
fn cut(triangle: [Corner; 3], values: [f32; 3]) -> Vec<[Corner; 3]> {
    let above = values.map(|value| value > 0.);
    let Some(alone) = (0..3).find(|i| {
        let others = [above[(i + 1) % 3], above[(i + 2) % 3]];
        others == [!above[*i]; 2]
    }) else {
        return vec![triangle];
    };
    let [a, b, c] = [0, 1, 2].map(|i| triangle[(alone + i) % 3]);
    let [p, q, r] = [0, 1, 2].map(|i| values[(alone + i) % 3]);
    let (ab, ac) = (between(a, b, p / (p - q)), between(a, c, p / (p - r)));
    vec![[a, ab, ac], [ab, b, c], [ab, c, ac]]
}

fn between(a: Corner, b: Corner, part: f32) -> Corner {
    let mix = |a: f32, b: f32| a + (b - a) * part;
    Corner {
        at: [mix(a.at[0], b.at[0]), mix(a.at[1], b.at[1])],
        out: [mix(a.out[0], b.out[0]), mix(a.out[1], b.out[1])],
        side: mix(a.side, b.side),
        ..a
    }
}
