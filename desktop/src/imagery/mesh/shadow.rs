//! The dark edge that the published drawings put around their floors with
//! `filter: drop-shadow(0 0 2px #000)`. A blur has no fine detail, so a grid
//! with a corner for every standard deviation is enough to follow it.
use super::{
    shapes::{rgba, Triangles},
    Corner,
};
use crate::imagery::vector::winding;
use tiny_skia::{Paint, Pixmap, Stroke, Transform};
use usvg::filter::Kind;

/// Points of the largest grid. A shadow that needs more is too thin to see on a
/// map, and is left out.
const LARGEST: f32 = 4e6;
/// A bell curve over the steps of the grid. It is a bit narrower than one step,
/// because the grid blurs as well.
const WEIGHTS: [f32; 4] = [1., 0.535, 0.082, 0.004];

/// What to draw below the shapes of a group.
pub(super) fn below(group: &usvg::Group, place: Transform, opacity: f32) -> Option<Triangles> {
    let [filter] = group.filters() else {
        return None;
    };
    let [primitive] = filter.primitives() else {
        return None;
    };
    let Kind::DropShadow(shadow) = primitive.kind() else {
        return None;
    };
    let (sx, sy) = place.get_scale();
    let step = (sx * shadow.std_dev_x().get()).max(sy * shadow.std_dev_y().get());
    if shadow.dx() != 0. || shadow.dy() != 0. || !step.is_normal() {
        return None;
    }
    let area = group.abs_stroke_bounding_box();
    let (left, top) = (area.left() - 3. * step, area.top() - 3. * step);
    let [width, height] = [area.width(), area.height()].map(|side| (side / step).ceil() + 6.);
    if width * height > LARGEST {
        return None;
    }
    let mut shapes = Pixmap::new(width as u32, height as u32)?;
    let mut edges = shapes.clone();
    let view = Transform::from_row(1. / step, 0., 0., 1. / step, -left / step, -top / step);
    ink(group, view.pre_concat(place), 1., &mut shapes, &mut edges);

    let alpha: Vec<_> = shapes.pixels().iter().map(|p| p.alpha() as f32).collect();
    let solid: Vec<_> = alpha
        .iter()
        .zip(edges.pixels())
        .map(|(&alpha, edge)| alpha == 255. && edge.alpha() == 0)
        .collect();
    let (width, height) = (width as usize, height as usize);
    let alpha = blur(&blur(&alpha, width), height);
    let mut out = Triangles::new();
    let mut corners = vec![None; alpha.len()];
    for i in (1..height).flat_map(|y| y * width + 1..(y + 1) * width) {
        let cell = [i - width - 1, i - width, i, i - 1];
        // A solid shape covers its own shadow.
        if cell.iter().all(|&i| alpha[i] < 1.) || cell.iter().all(|&i| solid[i]) {
            continue;
        }
        let [a, b, c, d] = cell.map(|i| {
            *corners[i].get_or_insert_with(|| {
                let alpha = alpha[i] / 255. * shadow.opacity().get() * opacity;
                out.vertices.push(Corner {
                    at: [
                        left + ((i % width) as f32 + 0.5) * step,
                        top + ((i / width) as f32 + 0.5) * step,
                    ],
                    color: rgba(shadow.color(), alpha),
                    ..Corner::default()
                });
                out.vertices.len() as u32 - 1
            })
        });
        // Cut the square between the corners that are most alike.
        let [p, q, r, s] = cell.map(|i| alpha[i]);
        out.indices.extend(if (p - r).abs() < (q - s).abs() {
            [a, b, c, a, c, d]
        } else {
            [a, b, d, b, c, d]
        });
    }
    Some(out)
}

/// The shapes of a group in black, and apart from them the edges. The grid is
/// too coarse to show a narrow gap in the shapes.
fn ink(
    group: &usvg::Group,
    place: Transform,
    opacity: f32,
    shapes: &mut Pixmap,
    edges: &mut Pixmap,
) {
    let paint = |own: usvg::Opacity| {
        let mut paint = Paint::default();
        paint.shader.apply_opacity(own.get() * opacity);
        paint
    };
    let hairline = Stroke {
        width: 0.,
        ..Stroke::default()
    };
    for node in group.children() {
        match node {
            usvg::Node::Group(group) => {
                let opacity = opacity * group.opacity().get();
                let place = place.pre_concat(group.transform());
                ink(group, place, opacity, shapes, edges);
            }
            usvg::Node::Path(path) if path.is_visible() => {
                if let Some(fill) = path.fill() {
                    let rule = winding(fill);
                    shapes.fill_path(path.data(), &paint(fill.opacity()), rule, place, None);
                    edges.stroke_path(path.data(), &Paint::default(), &hairline, place, None);
                }
                if let Some(stroke) = path.stroke() {
                    let style = stroke.to_tiny_skia();
                    shapes.stroke_path(path.data(), &paint(stroke.opacity()), &style, place, None);
                }
            }
            _ => {}
        }
    }
}

/// Blur the rows and turn the picture on its side, for the other direction.
fn blur(rows: &[f32], width: usize) -> Vec<f32> {
    let sum = 2. * WEIGHTS.iter().sum::<f32>() - WEIGHTS[0];
    let height = rows.len() / width;
    let mut out = vec![0.; rows.len()];
    for (y, row) in rows.chunks_exact(width).enumerate() {
        for x in 0..width {
            let near = x.saturating_sub(3)..(x + 4).min(width);
            let total: f32 = near.map(|i| row[i] * WEIGHTS[i.abs_diff(x)]).sum();
            out[x * height + y] = total / sum;
        }
    }
    out
}
