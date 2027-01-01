//! Lines as triangles. The graphics card moves the corners away from the
//! center of the line, because the width on the screen depends on the zoom.
use super::{
    shapes::{flatness, outline, Triangles, MOST, TOLERANCE},
    Corner,
};
use lyon_tessellation::{
    math::{vector, Point, Vector},
    path::{iterator::PathIterator, PathEvent},
};
use std::f32::consts::PI;
use tiny_skia::Transform;
use usvg::{LineCap, LineJoin};

/// A line is never thinner than a pixel. With most of a map in view, a pixel is
/// about one unit of the drawing, which is about a metre.
const PIXEL: f32 = 1.;

/// Triangles for the line along a path. They have no color yet.
pub(super) fn triangles(
    path: &tiny_skia::Path,
    stroke: &usvg::Stroke,
    place: Transform,
) -> Triangles {
    let scale = (place.sx * place.sy - place.kx * place.ky).abs().sqrt();
    let mut pen = Pen {
        stroke,
        place,
        scale,
        half: stroke.width().get() / 2.,
        out: Triangles::new(),
    };
    if !scale.is_normal() {
        return pen.out;
    }
    let near = TOLERANCE / scale;
    let dash = stroke.to_tiny_skia().dash;
    let dashed = dash.map(|dash| path.dash(&dash, 1. / near));
    let Some(path) = dashed.as_ref().map_or(Some(path), Option::as_ref) else {
        return pen.out;
    };
    let corner = stroke.linejoin();
    let flat = flatness(path, scale);
    let mut points: Vec<Bend> = vec![];
    for event in outline(path).iter() {
        match event {
            PathEvent::Begin { at } => points = vec![Bend { at, join: corner }],
            PathEvent::End { close, .. } => {
                // A closed line may end on its first point.
                let last = points[points.len() - 1].at;
                if close && points.len() > 1 && points[0].at.distance_to(last) <= near {
                    points.pop();
                }
                pen.draw(&points, close);
            }
            edge => {
                for piece in std::iter::once(edge).flattened(flat) {
                    let at = piece.to();
                    // The direction of a tiny segment says nothing about the line.
                    if points.last().is_none_or(|p| p.at.distance_to(at) > near) {
                        let join = LineJoin::Round;
                        points.push(Bend { at, join });
                    }
                }
                // The pieces of a curve are joined round. Only its end is a corner.
                if let Some(last) = points.last_mut() {
                    last.join = corner;
                }
            }
        }
    }
    pen.out
}

struct Pen<'a> {
    stroke: &'a usvg::Stroke,
    /// From the path to the drawing, and how much larger that makes the line.
    place: Transform,
    scale: f32,
    /// Half the width in units of the path.
    half: f32,
    out: Triangles,
}

/// A point of a line, and how the segments on both sides of it are joined.
#[derive(Clone, Copy)]
struct Bend {
    at: Point,
    join: LineJoin,
}

/// The corners where a segment starts or ends, left and right of its way.
type End = [u32; 2];

fn left(way: Vector) -> Vector {
    vector(-way.y, way.x)
}

impl Pen<'_> {
    fn draw(&mut self, points: &[Bend], closed: bool) {
        let count = points.len();
        if count < 2 {
            // Only the caps of a line without length can be seen. They are upright.
            let (at, way) = (points[0].at, vector(1., 0.));
            let [start, end] = [-1., 1.].map(|direction| self.cap(at, way, direction));
            self.segment(start, end);
            return;
        }
        let way = |i: usize| points[(i + 1) % count].at - points[i].at;
        let segments = if closed { count } else { count - 1 };
        let (last, mut start) = if closed {
            self.join(points[0], way(count - 1), way(0))
        } else {
            let end = self.cap(points[count - 1].at, way(count - 2), 1.);
            (end, self.cap(points[0].at, way(0), -1.))
        };
        for (i, &bend) in points.iter().enumerate().take(segments).skip(1) {
            let (end, next) = self.join(bend, way(i - 1), way(i));
            self.segment(start, end);
            start = next;
        }
        self.segment(start, last);
    }

    fn segment(&mut self, [a, b]: End, [c, d]: End) {
        self.out.indices.extend([a, b, c, b, d, c]);
    }

    /// The end of the segment before a point and the start of the one after it.
    fn join(&mut self, Bend { at, join }: Bend, before: Vector, after: Vector) -> (End, End) {
        let shortest = before.length().min(after.length());
        let (before, after) = (before.normalize(), after.normalize());
        let (sin, cos) = (before.cross(after), before.dot(after));
        let tip = left(before + after) / (1. + cos);
        // The longest tip, in halves of the width. Round and beveled joins have
        // none, but it cannot be seen where the line hardly bends.
        let limit = match join {
            LineJoin::Miter | LineJoin::MiterClip => self.stroke.miterlimit().get(),
            LineJoin::Round | LineJoin::Bevel => 1. + TOLERANCE / (self.half * self.scale),
        };
        let pointed = (1. + cos) * limit * limit >= 2.;
        // Segments that are longer than the line is wide can share a corner. A
        // sharp tip cannot be shared. It would stick out where a pixel is wider
        // than the line.
        let wide = self.half.max(PIXEL / self.scale);
        if pointed && cos > -0.1 && sin.abs() / (1. + cos) * wide <= shortest {
            let both = self.pair(at, tip);
            return (both, both);
        }
        // The others overlap inside of the turn and leave a gap outside.
        let outside = if sin > 0. { -1. } else { 1. };
        let [from, to] = [before, after].map(|way| left(way) * outside);
        if join == LineJoin::Round {
            self.arc(at, from, -outside * cos.clamp(-1., 1.).acos());
        } else if pointed {
            self.fan(at, [from, tip * outside, to]);
        } else {
            self.fan(at, [from, to]);
        }
        (self.pair(at, left(before)), self.pair(at, left(after)))
    }

    /// The end of a line, or its start with -1 as the direction.
    fn cap(&mut self, at: Point, way: Vector, direction: f32) -> End {
        let way = way.normalize();
        let mut end = at;
        match self.stroke.linecap() {
            LineCap::Butt => {}
            LineCap::Square => end += way * direction * self.half,
            LineCap::Round => self.arc(at, left(way) * direction, -PI),
        }
        self.pair(end, left(way))
    }

    fn arc(&mut self, at: Point, from: Vector, turn: f32) {
        let step = 2. * (1. - TOLERANCE / (self.half * self.scale)).max(0.).acos();
        // More steps would only show on a line that is much wider than a map.
        let steps = (turn.abs() / step.max(PI / 1000.)).ceil().max(1.);
        let edge = (0..=steps as usize).map(|i| {
            let (sin, cos) = (turn * i as f32 / steps).sin_cos();
            from * cos + left(from) * sin
        });
        self.fan(at, edge);
    }

    /// Triangles between a point of the line and places on its edge. They keep
    /// their true size, or short segments would look too dark from far away.
    fn fan(&mut self, at: Point, edge: impl IntoIterator<Item = Vector>) {
        // The whole line is left out then.
        if self.out.vertices.len() > MOST {
            return;
        }
        let center = self.out.vertices.len() as u32;
        for to in std::iter::once(vector(0., 0.)).chain(edge) {
            let at = self.place(at + to * self.half);
            self.out.vertices.push(Corner {
                at,
                ..Corner::default()
            });
        }
        for i in center + 2..self.out.vertices.len() as u32 {
            self.out.indices.extend([center, i - 1, i]);
        }
    }

    /// The left and the right edge of the line at a point.
    fn pair(&mut self, at: Point, left: Vector) -> End {
        let t = &self.place;
        let (x, y) = (
            (t.sx * left.x + t.kx * left.y) / self.scale,
            (t.ky * left.x + t.sy * left.y) / self.scale,
        );
        let edge = |side: f32| Corner {
            at: self.place(at),
            out: [side * x, side * y],
            half: self.half * self.scale,
            side,
            ..Corner::default()
        };
        let corners = [edge(1.), edge(-1.)];
        self.out.vertices.extend(corners);
        let end = self.out.vertices.len() as u32;
        [end - 2, end - 1]
    }

    fn place(&self, p: Point) -> [f32; 2] {
        let mut p = tiny_skia::Point::from_xy(p.x, p.y);
        self.place.map_point(&mut p);
        [p.x, p.y]
    }
}
