//! The whole drawing as triangles. The graphics card gets them once per map and
//! draws them from the camera every frame, so turning, zooming and changing
//! floor leave nothing to load.
use crate::layout::{Camera, Point};
use std::ops::Range;

mod gradient;
mod line;
mod shadow;
pub(super) mod shapes;
#[cfg(test)]
pub(super) mod software;

/// Pixels around the view that are drawn as well. The soft edge of a thin line
/// reaches out of its bounds.
const MARGIN: f64 = 4.;

/// One corner of a triangle, in units of the drawing. The graphics card reads
/// this layout.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corner {
    /// The place of the corner. For a line, the nearest point on its center.
    pub at: [f32; 2],
    /// From the center of a line to its edge, in halves of its width.
    pub out: [f32; 2],
    /// Half the width of a line, or 0 in a filled shape.
    pub half: f32,
    /// -1 on one edge of a line and 1 on the other.
    pub side: f32,
    /// Red, green, blue and alpha, not premultiplied.
    pub color: [u8; 4],
}

impl Corner {
    /// Where the corner is in the drawing, with the width of the line.
    fn place(&self) -> [f32; 2] {
        let [x, y] = self.at;
        [x + self.out[0] * self.half, y + self.out[1] * self.half]
    }
}

/// Neighbouring triangles of one floor, in the order of the drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Position in `Drawing::groups`, or none for shapes on every floor.
    pub group: Option<usize>,
    /// Left, top, right and bottom, with the width of the lines.
    pub bounds: [f32; 4],
    pub indices: Range<u32>,
}

impl Part {
    /// Whether a view of this size shows something of its bounds.
    fn is_in(&self, [a, b, c, d, e, f]: [f64; 6], size: Point) -> bool {
        let [left, top, right, bottom] = self.bounds.map(f64::from);
        let (x, y) = ((left + right) / 2., (top + bottom) / 2.);
        let (w, h) = ((right - left) / 2., (bottom - top) / 2.);
        let near = |middle: f64, reach: f64, size: f64| {
            middle + reach >= -MARGIN && middle - reach <= size + MARGIN
        };
        near(a * x + c * y + e, a.abs() * w + c.abs() * h, size.x)
            && near(b * x + d * y + f, b.abs() * w + d.abs() * h, size.y)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    /// Width and height of the drawing in its own units.
    pub size: [f32; 2],
    pub corners: Vec<Corner>,
    pub indices: Vec<u32>,
    pub parts: Vec<Part>,
}

/// Triangles to draw together, blended into the background by the opacity of
/// their floor.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub indices: Range<u32>,
    pub opacity: f32,
}

/// The parts in a view, joined where possible. They keep the order of the
/// drawing, except that a chosen floor covers the dimmed ones. An underground
/// floor comes before most of the ground there.
pub fn visible(parts: &[Part], transform: [f64; 6], size: Point, floors: &[f32]) -> Vec<Run> {
    let mut runs: Vec<Run> = vec![];
    let dimmed = floors.iter().any(|&opacity| opacity > 0. && opacity < 1.);
    for chosen in [false, true] {
        for part in parts {
            let floor = part.group.map(|i| floors.get(i).copied().unwrap_or(1.));
            if floor.is_some_and(|opacity| opacity <= 0.)
                || chosen != (dimmed && floor == Some(1.))
                || !part.is_in(transform, size)
            {
                continue;
            }
            let opacity = floor.unwrap_or(1.);
            match runs.last_mut() {
                Some(run) if run.opacity == opacity && run.indices.end == part.indices.start => {
                    run.indices.end = part.indices.end;
                }
                _ => runs.push(Run {
                    indices: part.indices.clone(),
                    opacity,
                }),
            }
        }
    }
    runs
}

/// A mesh on the graphics device, with what the camera sees of it.
pub struct Drawn<'a, S> {
    pub shape: &'a S,
    pub size: [f32; 2],
    pub runs: &'a [Run],
}

/// From units of a drawing of this size to the view of a camera:
/// x = a x + c y + e, y = b x + d y + f.
pub fn transform(size: [f32; 2], camera: &Camera) -> [f64; 6] {
    let rect = camera.svg_rect;
    let [w, h] = size.map(f64::from);
    let at = |x: f64, y: f64| {
        camera.to_screen(Point::new(
            rect.x0 + x * rect.width() / w,
            rect.y0 + y * rect.height() / h,
        ))
    };
    let (zero, x, y) = (at(0., 0.), at(1., 0.), at(0., 1.));
    [
        x.x - zero.x,
        x.y - zero.y,
        y.x - zero.x,
        y.y - zero.y,
        zero.x,
        zero.y,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Projection, Rect};

    #[test]
    fn the_drawing_lies_where_the_markers_expect_it() {
        let rect = Rect::new(-20., 10., 82., 88.);
        let camera = Camera {
            center: Point::new(30., 40.),
            anchor: Point::new(60., 90.),
            scale: 3.,
            theta: 0.6,
            width: 120.,
            height: 150.,
            projection: Projection::new(&serde_json::Value::Null),
            map_rect: rect,
            svg_rect: rect,
            floor: -1,
            auto_floor: true,
            use_svg: true,
        };
        let [a, b, c, d, e, f] = transform([100., 80.], &camera);
        for (x, y, corner) in [
            (0., 0., Point::new(rect.x0, rect.y0)),
            (100., 0., Point::new(rect.x1, rect.y0)),
            (0., 80., Point::new(rect.x0, rect.y1)),
        ] {
            let at = Point::new(a * x + c * y + e, b * x + d * y + f);
            assert!(at.distance(camera.to_screen(corner)) < 1e-9);
        }
    }

    #[test]
    fn hidden_floors_and_parts_outside_the_view_are_not_drawn() {
        let part = |group, x: f32, indices| Part {
            group,
            bounds: [x, 0., x + 10., 10.],
            indices,
        };
        let parts = [
            part(None, 0., 0..3),
            part(Some(0), 5., 3..9),
            part(Some(0), 100., 9..12),
            part(Some(1), 5., 12..15),
            part(Some(2), 5., 15..18),
            part(Some(2), 8., 18..21),
        ];
        let run = |indices, opacity| Run { indices, opacity };
        let size = Point::new(50., 50.);
        assert_eq!(
            visible(&parts, [1., 0., 0., 1., 0., 0.], size, &[1., 0., 0.45]),
            [run(0..3, 1.), run(15..21, 0.45), run(3..9, 1.)]
        );
        let right = [1., 0., 0., 1., -60., 0.];
        assert_eq!(
            visible(&parts, right, size, &[0.45, 1., 1.]),
            [run(9..12, 0.45)]
        );
        // The soft edge of a line reaches into a view that starts beside it.
        let beside = [1., 0., 0., 1., -111., 0.];
        assert_eq!(visible(&parts, beside, size, &[]), [run(9..12, 1.)]);
        // A quarter turn puts the parts below each other.
        let turned = [0., 1., -1., 0., 30., -60.];
        assert_eq!(visible(&parts, turned, size, &[]), [run(9..12, 1.)]);
        assert!(visible(&parts, right, Point::new(30., 50.), &[]).is_empty());
    }
}
