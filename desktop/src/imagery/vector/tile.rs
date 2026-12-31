//! Draw visible solid paths in SVG order. The map-wide centered black CSS
//! shadow has a finite kernel at high zoom, so blur only the tile's alpha
//! and the surrounding pixels that can contribute to it. Unsupported paint
//! or effects return None so the caller can render the entire tree normally.
use resvg::{tiny_skia as sk, usvg};
use usvg::filter::{ColorInterpolation, Input, Kind};

pub(super) fn render(
    group: &usvg::Group,
    ts: sk::Transform,
    target: &mut sk::Pixmap,
) -> Option<()> {
    let tile = sk::IntRect::from_xywh(0, 0, target.width(), target.height())?;
    let view = View {
        clip: tile,
        limit: tile.make_outset(2 * tile.width() as i32, 2 * tile.height() as i32)?,
        shadows: true,
    };
    draw(group, ts, target, view)
}

#[derive(Clone, Copy)]
struct View {
    /// The part of the target that ends up on the tile.
    clip: sk::IntRect,
    /// The largest layer resvg makes for this tile.
    limit: sk::IntRect,
    shadows: bool,
}

fn draw(group: &usvg::Group, ts: sk::Transform, target: &mut sk::Pixmap, view: View) -> Option<()> {
    let bounds = view.clip.make_outset(2, 2)?.to_rect();
    for node in group.children() {
        if let usvg::Node::Group(child) = node {
            let local = ts.pre_concat(child.transform());
            if child
                .layer_bounding_box()
                .transform(local)?
                .to_rect()
                .intersect(&bounds)
                .is_none()
            {
                continue;
            }
            if !child.should_isolate() {
                draw(child, local, target, view)?;
                continue;
            }
            if child.filters().is_empty() {
                fade(child, local, target, view)?;
                continue;
            }
            if !view.shadows {
                return None;
            }
            let (x, y) = radii(child, local)?;
            shadow(child, local, target, view, x, y)?;
        } else if let usvg::Node::Path(path) = node {
            if !path.is_visible()
                || node
                    .stroke_bounding_box()
                    .transform(ts)?
                    .intersect(&bounds)
                    .is_none()
            {
                continue;
            }
            if path.paint_order() != usvg::PaintOrder::FillAndStroke {
                return None;
            }
            let mut paint = sk::Paint {
                anti_alias: path.rendering_mode().use_shape_antialiasing(),
                ..Default::default()
            };
            if let Some(fill) = path.fill() {
                let usvg::Paint::Color(c) = fill.paint() else {
                    return None;
                };
                let b = path.data().bounds();
                if b.width() != 0. && b.height() != 0. {
                    paint.set_color_rgba8(c.red, c.green, c.blue, fill.opacity().to_u8());
                    target.fill_path(path.data(), &paint, super::winding(fill), ts, None);
                }
            }
            if let Some(stroke) = path.stroke() {
                let usvg::Paint::Color(c) = stroke.paint() else {
                    return None;
                };
                paint.set_color_rgba8(c.red, c.green, c.blue, stroke.opacity().to_u8());
                target.stroke_path(path.data(), &paint, &stroke.to_tiny_skia(), ts, None);
            }
        } else {
            return None;
        }
    }
    Some(())
}

/// The floors below the current one are drawn together, then dimmed.
fn fade(group: &usvg::Group, ts: sk::Transform, target: &mut sk::Pixmap, view: View) -> Option<()> {
    if group.clip_path().is_some()
        || group.mask().is_some()
        || group.blend_mode() != usvg::BlendMode::Normal
    {
        return None;
    }
    // Keep resvg's layer, as for shadows. Its origin changes edge pixels.
    let bounds = group.layer_bounding_box().transform(ts)?;
    let area = sk::IntRect::from_xywh(
        bounds.x().floor() as i32 - 2,
        bounds.y().floor() as i32 - 2,
        bounds.width().ceil() as u32 + 5,
        bounds.height().ceil() as u32 + 5,
    )?
    .intersect(&view.limit)?;
    let mut layer = sk::Pixmap::new(area.width(), area.height())?;
    let dx = (bounds.x() - area.x() as f32) - bounds.x();
    let dy = (bounds.y() - area.y() as f32) - bounds.y();
    let inner = View {
        clip: view.clip.translate(-area.x(), -area.y())?,
        ..view
    };
    draw(group, ts.post_translate(dx, dy), &mut layer, inner)?;
    let paint = sk::PixmapPaint {
        opacity: group.opacity().get(),
        ..Default::default()
    };
    let origin = sk::Transform::identity();
    target.draw_pixmap(area.x(), area.y(), layer.as_ref(), &paint, origin, None);
    Some(())
}

fn radii(group: &usvg::Group, ts: sk::Transform) -> Option<([usize; 5], [usize; 5])> {
    let [filter] = group.filters() else {
        return None;
    };
    let [p] = filter.primitives() else {
        return None;
    };
    let Kind::DropShadow(shadow) = p.kind() else {
        return None;
    };
    if group.clip_path().is_some()
        || group.mask().is_some()
        || group.blend_mode() != usvg::BlendMode::Normal
        || p.rect() != filter.rect()
        || p.color_interpolation() != ColorInterpolation::SRGB
        || shadow.input() != &Input::SourceGraphic
        || shadow.color() != usvg::Color::black()
        || shadow.opacity().get() != 1.
        || shadow.dx() != 0.
        || shadow.dy() != 0.
    {
        return None;
    }
    let (sx, sy) = ts.get_scale();
    let (x, y) = (sx * shadow.std_dev_x().get(), sy * shadow.std_dev_y().get());
    // resvg uses an infinite impulse response filter for small sigmas.
    if !x.is_finite() || !y.is_finite() || !(2.0..=64.).contains(&x.max(y)) {
        return None;
    }
    Some((box_radii(x), box_radii(y)))
}

// Match resvg 0.45's five box filters. Each pass uses one of two adjacent
// odd widths, chosen so their combined variance approximates sigma squared.
fn box_radii(sigma: f32) -> [usize; 5] {
    let variance = 12. * sigma * sigma;
    let r = (((variance / 5.).sqrt() + 1.) as usize - 1) / 2;
    let w = (r * 2 + 1) as f32;
    let small = ((variance - 5. * w * w - 20. * w - 15.) / (-4. * w - 4.)).round() as usize;
    std::array::from_fn(|i| r + usize::from(i >= small))
}

// Slide down columns and transpose so the next pass is horizontal. The
// outside is transparent and odd denominators never have rounding ties.
fn blur(src: &[u8], dst: &mut [u8], width: usize, radius: usize) {
    let height = src.len() / width;
    for x in 0..width {
        let mut sum = (0..radius.min(height))
            .map(|y| src[y * width + x] as usize)
            .sum::<usize>();
        for y in 0..height {
            if y + radius < height {
                sum += src[(y + radius) * width + x] as usize;
            }
            if y > radius {
                sum -= src[(y - radius - 1) * width + x] as usize;
            }
            dst[x * height + y] = ((sum + radius) / (radius * 2 + 1)) as u8;
        }
    }
}

fn shadow(
    group: &usvg::Group,
    ts: sk::Transform,
    target: &mut sk::Pixmap,
    view: View,
    x: [usize; 5],
    y: [usize; 5],
) -> Option<()> {
    let halo = view.clip.make_outset(
        x.iter().sum::<usize>() as i32 + 2,
        y.iter().sum::<usize>() as i32 + 2,
    )?;
    let bounds = group.layer_bounding_box().transform(ts)?;
    // Keep resvg's precise layer origin and clipping for antialiased edges.
    // Moving that origin before drawing changes some fractional edge pixels.
    let filter = bounds.to_rect().round_out()?.intersect(&view.limit)?;
    let Some(area) = filter.intersect(&halo) else {
        return Some(());
    };
    let mut source = sk::Pixmap::new(filter.width(), filter.height())?;
    let dx = (bounds.x() - filter.x() as f32) - bounds.x();
    let dy = (bounds.y() - filter.y() as f32) - bounds.y();
    let clip = area.translate(-filter.x(), -filter.y())?;
    let inner = View {
        clip,
        shadows: false,
        ..view
    };
    draw(group, ts.post_translate(dx, dy), &mut source, inner)?;
    let source = source.clone_rect(clip)?;
    let mut alpha: Vec<_> = source.pixels().iter().map(|p| p.alpha()).collect();
    if alpha.iter().all(|v| *v == 0) {
        return Some(());
    }
    let mut tmp = vec![0; alpha.len()];
    for i in 0..5 {
        blur(&alpha, &mut tmp, area.width() as usize, y[i]);
        blur(&tmp, &mut alpha, area.height() as usize, x[i]);
    }
    let mut layer = sk::Pixmap::new(area.width(), area.height())?;
    for (p, value) in layer.data_mut().chunks_exact_mut(4).zip(alpha) {
        p[3] = value;
    }
    layer.draw_pixmap(
        0,
        0,
        source.as_ref(),
        &sk::PixmapPaint::default(),
        sk::Transform::identity(),
        None,
    );
    let paint = sk::PixmapPaint {
        opacity: group.opacity().get(),
        ..Default::default()
    };
    target.draw_pixmap(
        area.x(),
        area.y(),
        layer.as_ref(),
        &paint,
        sk::Transform::identity(),
        None,
    );
    Some(())
}
