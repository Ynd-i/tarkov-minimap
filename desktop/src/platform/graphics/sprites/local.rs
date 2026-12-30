//! Strip only the placement from a drawing. The local paint, including all
//! colors, widths and dashes, identifies the cached pixels.
use crate::layout::{Paint, Point};

// Movement estimates and animated zoom can change a dashed radius on every
// frame. Keep those circles as vectors until a radius actually recurs.
pub(super) fn reusable(item: &Paint, recent_radii: &mut [f64; 8]) -> bool {
    if let Paint::Circle {
        radius,
        stroke: Some(line),
        ..
    } = item
    {
        if line.dash.is_some() && !recent_radii.contains(radius) {
            recent_radii.rotate_right(1);
            recent_radii[0] = *radius;
            return false;
        }
    }
    true
}

// Draw fine lines at their subpixel offset in the atlas. Blitting the
// result on an integer device pixel avoids a second filtering pass.
fn placement(at: Point, origin: Point, scale: f64) -> (Point, Point) {
    let align = |v: f64, start: f64| {
        let px = ((v + start) * scale * 4.).round() / 4.;
        let base = px.floor();
        (base / scale - start, (px - base) / scale)
    };
    let (x, dx) = align(at.x, origin.x);
    let (y, dy) = align(at.y, origin.y);
    (Point::new(x, y), Point::new(dx, dy))
}

pub(super) fn local(item: &Paint, origin: Point, scale: f64) -> Option<(Paint, Point, f64)> {
    match item {
        Paint::Circle {
            center,
            radius,
            fill,
            stroke,
        } if (0.0..=32.).contains(radius) => {
            let (at, offset) = placement(*center, origin, scale);
            Some((
                Paint::Circle {
                    center: offset,
                    radius: *radius,
                    fill: *fill,
                    stroke: *stroke,
                },
                at,
                0.,
            ))
        }
        Paint::Cone {
            center,
            angle,
            half_angle,
            radius,
        } if (0.0..=std::f64::consts::FRAC_PI_2).contains(half_angle)
            && (0.0..=96.).contains(radius) =>
        {
            Some((
                Paint::Cone {
                    center: Point::default(),
                    angle: 0.,
                    half_angle: *half_angle,
                    radius: *radius,
                },
                *center,
                *angle,
            ))
        }
        // Stars, diamonds and arrows. Remove the arrow's rotation as well,
        // keeping the exact bearing for the eventual bitmap transform.
        Paint::Path {
            points,
            closed: true,
            fill,
            stroke,
        } if matches!(points.len(), 4 | 10) && stroke.is_none_or(|s| s.dash.is_none()) => {
            let at = points[0];
            let angle = if points.len() == 4 {
                points[2].angle_to(at)
            } else {
                0.
            };
            let (s, c) = angle.sin_cos();
            let mut shape = Vec::with_capacity(points.len());
            for p in points {
                let (x, y) = (p.x - at.x, p.y - at.y);
                if x.abs().max(y.abs()) > 32. {
                    return None;
                }
                // Same tolerance as the geometry cache. Floating-point drift
                // from translating or rotating a symbol must not duplicate it.
                let round = |v: f64| (v * 512.).round() / 512.;
                shape.push(Point::new(round(c * x + s * y), round(c * y - s * x)));
            }
            let at = if points.len() == 10 {
                let (base, offset) = placement(at, origin, scale);
                for p in &mut shape {
                    *p = p.offset(offset.x, offset.y);
                }
                base
            } else {
                at
            };
            Some((Paint::polygon(shape, *fill, *stroke), at, angle))
        }
        // Keep text on the window's DirectWrite target. Rasterizing a label
        // on a transparent surface can shift hinted glyphs by a whole pixel.
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Font, Rect, Stroke};

    #[test]
    fn arrows_share_pixels_but_keep_their_full_bearing_and_position() {
        let arrow = |at: Point, angle: f64| {
            let (s, c) = angle.sin_cos();
            let points = [(8.5, -0.), (-6., -6.), (-2.5, 0.), (-6., 6.)]
                .into_iter()
                .map(|(x, y)| at.offset(c * x - s * y, s * x + c * y))
                .collect();
            Paint::polygon(points, Some(0xcc80ffff), Some(Stroke::new(0xb0000000, 1.)))
        };
        let zero = Point::default();
        let base = local(&arrow(zero, 0.), zero, 1.).unwrap().0;
        for i in -90..90 {
            let angle = f64::from(i) / 23.;
            let original = arrow(Point::new(324.055, 13.219), angle);
            let (shape, at, rotation) = local(&original, zero, 1.).unwrap();
            assert_eq!(shape, base);
            let Paint::Path { points, .. } = shape else {
                unreachable!()
            };
            let Paint::Path {
                points: expected, ..
            } = original
            else {
                unreachable!()
            };
            let (s, c) = rotation.sin_cos();
            for (p, e) in points.iter().zip(expected) {
                let restored = at.offset(c * p.x - s * p.y, s * p.x + c * p.y);
                assert!(e.distance(restored) < 0.002);
            }
        }
    }

    #[test]
    fn star_outlines_blit_on_whole_pixels_while_the_map_pans() {
        for scale in [1., 1.25, 1.5, 2.] {
            let origin = Point::new(0., 30.);
            let tip = Point::new(113.82, -12.56);
            let star = Paint::polygon(
                (0..10).map(|i| tip.offset(i as f64, 4.)).collect(),
                Some(0xffcc88ff),
                None,
            );
            let (shape, at, _) = local(&star, origin, scale).unwrap();
            let Paint::Path { points, .. } = shape else {
                unreachable!()
            };
            for v in [(at.x + origin.x) * scale, (at.y + origin.y) * scale] {
                assert!((v - v.round()).abs() < 1e-10);
            }
            assert!((at.x + points[0].x - tip.x).abs() * scale <= 0.125);
            assert!((at.y + points[0].y - tip.y - 4.).abs() * scale <= 0.125);
        }
    }

    #[test]
    fn text_uses_the_original_layout_on_the_window_target() {
        let origin = Point::new(0., 0.5);
        for size in [9., 9.9, 10., 11., 11.5] {
            let label = Paint::label(
                Rect::at(Point::new(69.71, 70.49), 42., 15.),
                "EX3",
                Font::new(size, 600),
                0xffe6eceb,
                true,
            );
            assert!(local(&label, origin, 1.5).is_none());
        }
    }

    #[test]
    fn changing_ink_and_radii_do_not_alias_and_live_trails_stay_vector() {
        let ring = |radius, ink| Paint::Circle {
            center: Point::new(171.125, 182.),
            radius,
            fill: Some(0x20ffffff),
            stroke: Some(Stroke::dashed(ink, 1.2, 4., 4.)),
        };
        let key = |p: Paint| local(&p, Point::default(), 1.).map(|r| r.0);
        let first = key(ring(10.2, 0x8cffffff)).unwrap();
        let mut recent = [0.; 8];
        for i in 0..100 {
            assert!(!reusable(
                &ring(3. + f64::from(i) / 100., 0x8cffffff),
                &mut recent
            ));
        }
        assert!(!reusable(&first, &mut recent));
        assert!(reusable(&first, &mut recent));
        assert_ne!(first, key(ring(10.2, 0x88ffffff)).unwrap());
        assert_ne!(first, key(ring(10.3, 0x8cffffff)).unwrap());
        assert!(key(ring(200., 0x8cffffff)).is_none());
        assert!(key(Paint::line(
            vec![Point::default(); 4],
            Stroke::new(0xffffffff, 2.)
        ))
        .is_none());
    }
}
