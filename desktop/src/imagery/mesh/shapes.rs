//! Cut a drawing into triangles, once for every floor, turn and zoom.
use super::{gradient, line, shadow, Corner, Mesh, Part};
use lyon_tessellation::{
    math::point,
    path::{iterator::PathIterator, Path},
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
};
use tiny_skia::{PathSegment, Transform};

/// How far an edge may be off its curve, in units of the drawing. Every drawing has
/// about one unit per metre, so this is a quarter of a pixel at the closest zoom.
pub(super) const TOLERANCE: f32 = 0.015;
/// Large shapes are split into squares of this size, to skip those out of view.
const SQUARE: f32 = 64.;
/// Corners of a drawing at most, for a buffer that every graphics card can hold.
/// The largest map needs about a tenth. A shape that needs more is left out.
pub(super) const MOST: usize = 4_000_000;

pub(super) type Triangles = VertexBuffers<Corner, u32>;

/// Triangles for a drawing with these top-level groups.
pub(in crate::imagery) fn mesh(tree: &usvg::Tree, groups: &[(String, Option<String>)]) -> Mesh {
    let mut builder = Builder::default();
    builder.mesh.size = [tree.size().width(), tree.size().height()];
    let (mut root, mut place, mut opacity) = (tree.root(), Transform::identity(), 1.);
    // A view box with an offset or a scale wraps the groups in one more, and an
    // effect on the whole drawing in another. A shadow of the whole drawing is
    // left out, because it would show the hidden floors as well.
    while let [usvg::Node::Group(wrapper)] = root.children() {
        if groups.is_empty() || !wrapper.id().is_empty() {
            break;
        }
        root = wrapper;
        place = place.pre_concat(wrapper.transform());
        opacity *= wrapper.opacity().get();
    }
    for node in root.children() {
        builder.group = groups.iter().position(|(id, _)| id == node.id());
        builder.square = None;
        builder.node(node, place, opacity);
    }
    builder.mesh
}

#[derive(Default)]
struct Builder {
    mesh: Mesh,
    tessellator: FillTessellator,
    /// The top-level group that is being added, and where its last part is.
    group: Option<usize>,
    square: Option<[i32; 2]>,
}

impl Builder {
    fn node(&mut self, node: &usvg::Node, place: Transform, opacity: f32) {
        match node {
            usvg::Node::Group(group) => self.group(group, place, opacity),
            usvg::Node::Text(text) => self.group(text.flattened(), place, opacity),
            usvg::Node::Path(path) if path.is_visible() => self.path(path, place, opacity),
            _ => {}
        }
    }

    fn group(&mut self, group: &usvg::Group, place: Transform, opacity: f32) {
        let place = place.pre_concat(group.transform());
        let opacity = opacity * group.opacity().get();
        if let Some(shadow) = shadow::below(group, place, opacity) {
            self.add(shadow);
        }
        for node in group.children() {
            self.node(node, place, opacity);
        }
    }

    fn path(&mut self, path: &usvg::Path, place: Transform, opacity: f32) {
        let fill = path.fill().map(|fill| {
            let shape = self.fill(path.data(), fill.rule(), place);
            (shape, fill.paint(), fill.opacity())
        });
        let line = path.stroke().map(|stroke| {
            let shape = line::triangles(path.data(), stroke, place);
            (shape, stroke.paint(), stroke.opacity())
        });
        for (mut shape, paint, own) in fill.into_iter().chain(line) {
            let opacity = opacity * own.get();
            match paint {
                usvg::Paint::Color(color) => {
                    let color = rgba(*color, opacity);
                    shape.vertices.iter_mut().for_each(|c| c.color = color);
                }
                usvg::Paint::LinearGradient(paint) => {
                    shape = gradient::paint(&shape, paint, place, opacity);
                }
                // No drawing uses these, and they have no single color.
                usvg::Paint::RadialGradient(_) | usvg::Paint::Pattern(_) => continue,
            }
            self.add(shape);
        }
    }

    fn fill(
        &mut self,
        path: &tiny_skia::Path,
        rule: usvg::FillRule,
        place: Transform,
    ) -> Triangles {
        let rule = match rule {
            usvg::FillRule::NonZero => FillRule::NonZero,
            usvg::FillRule::EvenOdd => FillRule::EvenOdd,
        };
        let options = FillOptions::tolerance(TOLERANCE).with_fill_rule(rule);
        // Short indices stop a shape that crosses itself too often. It could take
        // minutes. The largest real shape has about 7,000 corners.
        let mut shape = VertexBuffers::<Corner, u16>::new();
        let mut out = BuffersBuilder::new(&mut shape, |vertex: FillVertex| Corner {
            at: vertex.position().to_array(),
            ..Corner::default()
        });
        if let Some(path) = path.clone().transform(place) {
            let (path, flat) = (outline(&path), flatness(&path, 1.));
            // A shape that cannot be cut leaves nothing in the buffers.
            let _ = self
                .tessellator
                .tessellate(path.iter().flattened(flat), &options, &mut out);
        }
        Triangles {
            vertices: shape.vertices,
            indices: shape.indices.into_iter().map(u32::from).collect(),
        }
    }

    /// Add a shape above the ones before it, if there is room for it.
    fn add(&mut self, shape: Triangles) {
        if self.mesh.corners.len() + shape.vertices.len() > MOST {
            return;
        }
        let first = self.mesh.corners.len() as u32;
        self.mesh.corners.extend(shape.vertices);
        let corners = &self.mesh.corners;
        let whole = bounds(&corners[first as usize..]);
        let large = (whole[2] - whole[0]).max(whole[3] - whole[1]) > SQUARE;
        let mut triangles: Vec<_> = shape
            .indices
            .chunks_exact(3)
            .map(|t| {
                let t = [t[0], t[1], t[2]].map(|i| first + i);
                let area = if large {
                    bounds(t.iter().map(|&i| &corners[i as usize]))
                } else {
                    whole
                };
                (square(area), t)
            })
            .collect();
        triangles.sort_by_key(|(square, _)| *square);
        for same in triangles.chunk_by(|a, b| a.0 == b.0) {
            let indices = same.iter().flat_map(|(_, t)| t);
            let area = bounds(indices.clone().map(|&i| &corners[i as usize]));
            let start = self.mesh.indices.len() as u32;
            self.mesh.indices.extend(indices);
            let end = self.mesh.indices.len() as u32;
            let square = Some(same[0].0);
            match self.mesh.parts.last_mut() {
                Some(part) if self.square == square => {
                    part.bounds = around(part.bounds, area);
                    part.indices.end = end;
                }
                _ => self.mesh.parts.push(Part {
                    group: self.group,
                    bounds: area,
                    indices: start..end,
                }),
            }
            self.square = square;
        }
    }
}

/// Where the middle of an area is. Rows come first, because neighbours in the
/// order of the parts are drawn together.
fn square([left, top, right, bottom]: [f32; 4]) -> [i32; 2] {
    [top + bottom, left + right].map(|sum| (sum / 2. / SQUARE).floor() as i32)
}

fn around(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn bounds<'a>(corners: impl IntoIterator<Item = &'a Corner>) -> [f32; 4] {
    let nothing = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    corners.into_iter().fold(nothing, |area, corner| {
        let [x, y] = corner.place();
        around(area, [x, y, x, y])
    })
}

pub(super) fn rgba(color: usvg::Color, opacity: f32) -> [u8; 4] {
    let alpha = (opacity * 255.).round() as u8;
    [color.red, color.green, color.blue, alpha]
}

/// How far the edge of a path may be off its curves, in the units of the path. It
/// is more for absurd numbers, or cutting the curves would use up the memory.
pub(super) fn flatness(path: &tiny_skia::Path, scale: f32) -> f32 {
    let area = path.bounds();
    (TOLERANCE / scale).max(area.width().max(area.height()) / 1e6)
}

/// The same path for the tessellator.
pub(super) fn outline(path: &tiny_skia::Path) -> Path {
    let to = |p: tiny_skia::Point| point(p.x, p.y);
    let mut out = Path::builder();
    let mut open = false;
    let mut segments = path.segments().peekable();
    while let Some(segment) = segments.next() {
        match segment {
            // A path can end with a move. No line starts there.
            PathSegment::MoveTo(_) if segments.peek().is_none() => {}
            PathSegment::MoveTo(p) => {
                if open {
                    out.end(false);
                }
                out.begin(to(p));
                open = true;
            }
            PathSegment::LineTo(p) => {
                out.line_to(to(p));
            }
            PathSegment::QuadTo(a, p) => {
                out.quadratic_bezier_to(to(a), to(p));
            }
            PathSegment::CubicTo(a, b, p) => {
                out.cubic_bezier_to(to(a), to(b), to(p));
            }
            PathSegment::Close => {
                out.end(true);
                open = false;
            }
        }
    }
    if open {
        out.end(false);
    }
    out.build()
}

#[cfg(test)]
mod tests {
    use super::super::{software, visible, Run};
    use super::*;
    use crate::{imagery::vector::Drawing, layout::Point};
    use serde_json::Value;

    /// Pixels on each side of a test picture.
    const SIDE: usize = 120;
    const SIZE: Point = Point {
        x: SIDE as f64,
        y: SIDE as f64,
    };
    /// Smooth edges differ by up to 7 levels.
    const LIMIT: f64 = 9.;

    /// From a drawing of 60 x 60 units to a turned picture of its middle.
    fn view(zoom: f64) -> [f64; 6] {
        let (sin, cos) = 33f64.to_radians().sin_cos();
        let (a, b) = (cos * zoom, sin * zoom);
        let middle = SIDE as f64 / 2.;
        [
            a,
            b,
            -b,
            a,
            middle - 30. * a + 30. * b,
            middle - 30. * b - 30. * a,
        ]
    }

    /// The picture of an SVG renderer, four times larger and then averaged.
    /// Thin lines are only right that way.
    fn expected(tree: &usvg::Tree, zoom: f64) -> Vec<[f64; 3]> {
        const FINE: usize = 4;
        let side = SIDE * FINE;
        let mut out = tiny_skia::Pixmap::new(side as u32, side as u32).unwrap();
        let [a, b, c, d, e, f] = view(zoom).map(|v| (v * FINE as f64) as f32);
        let place = Transform::from_row(a, b, c, d, e, f);
        resvg::render(tree, place, &mut out.as_mut());
        let pixels = out.pixels();
        (0..SIDE * SIDE)
            .map(|i| {
                let mut sum = [0.; 3];
                for j in 0..FINE * FINE {
                    let x = i % SIDE * FINE + j % FINE;
                    let y = i / SIDE * FINE + j / FINE;
                    let p = pixels[y * side + x];
                    let below = 1. - f64::from(p.alpha()) / 255.;
                    for (k, color) in [p.red(), p.green(), p.blue()].into_iter().enumerate() {
                        sum[k] += f64::from(color) + software::BACKGROUND[k] * below;
                    }
                }
                sum.map(|sum| sum / (FINE * FINE) as f64)
            })
            .collect()
    }

    /// The largest difference in levels of 255. It is that of 4 x 4 pixels,
    /// because every renderer has its own smooth edges.
    fn difference(actual: &[[u8; 3]], expected: &[[f64; 3]]) -> f64 {
        let mut most = 0f64;
        for y in 0..SIDE - 3 {
            for x in 0..SIDE - 3 {
                for k in 0..3 {
                    let sum: f64 = (0..16)
                        .map(|i| (y + i / 4) * SIDE + x + i % 4)
                        .map(|i| f64::from(actual[i][k]) - expected[i][k])
                        .sum();
                    most = most.max(sum.abs() / 16.);
                }
            }
        }
        most
    }

    fn svg(shapes: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60" width="60" height="60">{shapes}</svg>"#
        )
    }

    fn drawn(svg: &str) -> Mesh {
        let drawing = Drawing::parse(svg, &Value::Null).unwrap();
        let mesh = drawing.mesh(&drawing.tree().unwrap());
        // The graphics card can only draw to places that are numbers.
        let mut places = mesh.corners.iter().flat_map(Corner::place);
        assert!(places.all(f32::is_finite), "{svg}");
        mesh
    }

    /// The largest difference between floors of a drawing, from far away to close
    /// up, and a plain SVG of what they should show.
    fn compare(drawing: &str, floors: &[f32], plain: &str) -> f64 {
        let mesh = drawn(&svg(drawing));
        let tree = usvg::Tree::from_str(&svg(plain), &usvg::Options::default()).unwrap();
        [0.7, 2.6, 9.]
            .map(|zoom| {
                let runs = visible(&mesh.parts, view(zoom), SIZE, floors);
                let actual = software::draw(&mesh, &runs, view(zoom), [SIDE; 2]);
                difference(&actual, &expected(&tree, zoom))
            })
            .into_iter()
            .fold(0., f64::max)
    }

    fn check(shapes: &str) {
        let difference = compare(shapes, &[], shapes);
        assert!(difference < LIMIT, "{difference}: {shapes}");
    }

    #[test]
    fn fills_keep_their_holes_curves_and_colors() {
        // The same square inside of another one, a hole only for one of the rules.
        let square = "M8 8H40V40H8Z M16 16H32V32H16Z";
        check(&format!(r##"<path fill="#76808a" d="{square}"/>"##));
        check(&format!(
            r##"<path fill="#76808a" fill-rule="evenodd" d="{square}"/>"##
        ));
        check(
            r##"<path fill="#76808a" d="M8 8H50V50H8Z M16 16V44H44V16Z"/>
            <path fill="#ff0000" fill-opacity=".6" d="M12 30C12 5 40 60 48 30Q30 10 12 30Z"/>
            <circle cx="30" cy="30" r="9" fill="#c4c0be"/>"##,
        );
    }

    #[test]
    fn lines_have_the_joins_caps_and_limit_of_the_drawing() {
        // A slight and a sharp turn, a curve, a closed line, one that also ends on
        // its first point, two short segments, two lines without length, and a move
        // to a place where no line starts.
        let path = "M12 36L30 27L48 36L16 42L44 46 M36 6C56 16 32 28 52 30 M8 8h14v14h-14z
            M20 51h7v7h-7V51z M30 14v-1h4 M30 20.5h0 M54 38z M10 29";
        for (join, cap) in [("miter", "butt"), ("round", "round"), ("bevel", "square")] {
            for width in [0.3, 1.5, 5.] {
                check(&format!(
                    r##"<path fill="none" stroke="#c4c0be" stroke-width="{width}"
                    stroke-linejoin="{join}" stroke-linecap="{cap}" d="{path}"/>"##
                ));
            }
        }
        for limit in [1.2, 2., 10.] {
            check(&format!(
                r##"<path fill="none" stroke="#c4c0be" stroke-width="4"
                stroke-miterlimit="{limit}" d="M10 20L40 14L16 40L46 40L46 50"/>"##
            ));
        }
        // There and back on the same way, and a curve that folds back. The soft
        // edges are drawn twice.
        for join in ["miter", "round", "bevel"] {
            for (width, path) in [
                (0.01, "M20 20V40V20"),
                (4., "M20 20L40 34L20 20"),
                (6., "M10 30Q80 30 10 32"),
            ] {
                let line = format!(
                    r##"<path fill="none" stroke="#c4c0be" stroke-width="{width}"
                    stroke-linejoin="{join}" d="{path}"/>"##
                );
                let difference = compare(&line, &[], &line);
                assert!(difference < 15., "{difference}: {line}");
            }
        }
    }

    #[test]
    fn dashes_start_and_end_where_the_drawing_has_them() {
        for cap in ["butt", "round"] {
            check(&format!(
                r##"<path fill="none" stroke="#ff0000" stroke-width="2" stroke-dasharray="6 4"
                stroke-dashoffset="3" stroke-linecap="{cap}" d="M8 8H50V30C50 60 8 60 8 30Z"/>
                <path fill="none" stroke="#ffd700" stroke-width="3" stroke-dasharray="0 6"
                stroke-linecap="{cap}" d="M14 16H44V34"/>"##
            ));
        }
    }

    #[test]
    fn transforms_move_shapes_and_scale_lines() {
        check(
            r##"<g transform="translate(30 6) rotate(20)"><g transform="scale(.01)">
            <path fill="#76808a" stroke="#c4c0be" stroke-width="150" d="M0 0H2000V2500H0Z"/>
            </g></g>
            <path transform="translate(6 30) scale(2 .7) skewX(20)" fill="none" stroke="#ffd700"
            stroke-width="3" d="M0 0H9V20"/>"##,
        );
    }

    #[test]
    fn a_view_box_with_an_offset_and_a_scale_keeps_the_floors() {
        for opacity in [1., 0.4] {
            let mesh = drawn(&format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-20 10 30 30" width="60"
                height="60" opacity="{opacity}">
                <g id="low"><path fill="#ff0000" d="M-20 10h30v30h-30z"/></g>
                <g id="up"><path fill="#76808a" d="M-15 15h20v10h-20z"/></g></svg>"##
            ));
            let plain = svg(&format!(
                r##"<path fill="#76808a" fill-opacity="{opacity}" d="M10 10H50V30H10Z"/>"##
            ));
            let tree = usvg::Tree::from_str(&plain, &usvg::Options::default()).unwrap();
            let runs = visible(&mesh.parts, view(2.), SIZE, &[0., 1.]);
            let actual = software::draw(&mesh, &runs, view(2.), [SIDE; 2]);
            assert_eq!(mesh.size, [60., 60.]);
            let difference = difference(&actual, &expected(&tree, 2.));
            assert!(difference < LIMIT, "{difference} at {opacity}");
        }
    }

    #[test]
    fn a_group_without_an_id_keeps_its_effects_when_it_is_alone() {
        for effect in ["opacity:.4", "filter:drop-shadow(0 0 2px #ff0000)"] {
            check(&format!(
                r##"<g style="{effect}"><path fill="#76808a" d="M26 26L36 30L28 35Z"/></g>"##
            ));
        }
    }

    #[test]
    fn floors_are_hidden_dimmed_and_the_chosen_one_is_on_top() {
        let ground = r##"<path fill="#c4c0be" d="M5 5H55V40H5Z"/>
            <path fill="none" stroke="#ff0000" stroke-width="3" d="M10 10L50 50"/>"##;
        let lower = r##"<path fill="#76808a" d="M20 20H50V55H20Z"/>"##;
        let kept = r##"<path fill="#ffd700" d="M30 5H36V60H30Z"/>"##;
        let everywhere = r##"<path fill="#205054" d="M44 44H58V58H44Z"/>"##;
        let drawing = format!(
            r#"<g id="lower">{lower}</g><g id="ground">{ground}</g>{everywhere}
            <g id="gone" display="none">{lower}</g><g id="upper">{lower}</g>
            <g id="kept" data-keep-with-group="ground">{kept}</g>"#
        );
        let alone = format!("{ground}{everywhere}{kept}");
        assert!(compare(&drawing, &[0., 1., 0., 0., 1.], &alone) < LIMIT);
        // Dimmed floors fade into the background as a whole.
        let below = format!(r#"<g opacity=".45">{ground}{kept}</g>{everywhere}{lower}"#);
        assert!(compare(&drawing, &[1., 0.45, 0., 0., 0.45], &below) < LIMIT);
    }

    #[test]
    fn dimmed_floors_with_shadows_match_group_opacity() {
        // The shape fits into the closest picture. The SVG renderer blurs only
        // what it shows of a group with an opacity.
        let ground = r##"<path fill="#dd3355" d="M0 0H60V60H0Z"/>
            <g transform="rotate(7 30 30)" style="filter:drop-shadow(0 0 2px #000)">
            <path fill="#0077ef" d="M27 27L34 30L28 33Z"/></g>"##;
        let upper = r##"<path fill="none" stroke="#fefefe" stroke-width="3" d="M5 10L50 40"/>"##;
        let drawing = format!(r#"<g id="ground">{ground}</g><g id="upper">{upper}</g>"#);
        let plain = format!(r#"<g opacity=".45">{ground}</g>{upper}"#);
        assert!(compare(&drawing, &[0.45, 1.], &plain) < LIMIT);
    }

    #[test]
    fn opacity_of_groups_and_shapes_adds_up() {
        check(
            r##"<path fill="#c4c0be" d="M0 0H30V60H0Z"/><g opacity=".8"><g opacity=".5">
            <path fill="#ff0000" d="M14 14H46V30H14Z"/></g>
            <path fill="#ff0000" fill-opacity=".7" d="M14 34H46V42H14Z"/>
            <path stroke="#ffd700" stroke-width="4" stroke-opacity=".6" d="M14 46H46"/></g>"##,
        );
    }

    #[test]
    fn a_shadow_fades_around_the_shapes_and_shows_in_their_gaps() {
        let shapes = r##"<path fill="#76808a" d="M14 14H29.8V46H14Z M30.2 14H46V46H30.2Z"/>
            <g transform="translate(6 50)"><path stroke="#ffd700" d="M0 0H40"/></g>"##;
        let ground = r##"<path fill="#c4c0be" d="M0 0H60V60H0Z"/>"##;
        let style = "filter:drop-shadow(0 0 2px #000)";
        for scale in [1., 0.5] {
            let shadow = format!(
                r#"{ground}<g transform="scale({scale})"><g style="{style}">{shapes}</g></g>"#
            );
            // It follows a grid with squares of 2 units. Without the shadow, the
            // gap differs by 150 levels.
            let difference = compare(&shadow, &[], &shadow);
            assert!(difference < 18., "{difference}: {shadow}");
        }
    }

    #[test]
    fn gradients_change_color_at_their_stops() {
        check(
            r##"<linearGradient id="a" gradientUnits="userSpaceOnUse" x1="10" y1="10" x2="40" y2="30">
            <stop offset=".1" stop-color="#ff0000"/><stop offset=".5" stop-color="#ffd700"/>
            <stop offset=".5" stop-color="#205054"/><stop offset=".9" stop-color="#c4c0be" stop-opacity=".3"/>
            </linearGradient>
            <linearGradient id="b" gradientTransform="rotate(30)">
            <stop stop-color="#c4c0be"/><stop offset="1" stop-color="#205054"/></linearGradient>
            <path fill="url(#a)" fill-opacity=".8" d="M4 4H56V34H4Z"/>
            <path fill="none" stroke="url(#b)" stroke-width="6" d="M8 40H50V54H20"/>"##,
        );
    }

    #[test]
    fn effects_that_no_published_drawing_uses_are_left_out() {
        let plain = r##"<path fill="#76808a" d="M10 10H50V50H10Z"/>"##;
        let difference = compare(
            r##"<pattern id="dots" width="4" height="4" patternUnits="userSpaceOnUse">
            <circle cx="2" cy="2" r="2" fill="#ff0000"/></pattern>
            <radialGradient id="ball"><stop stop-color="#ff0000"/><stop offset="1"/></radialGradient>
            <clipPath id="clip"><path d="M0 0H20V20H0Z"/></clipPath>
            <mask id="mask"><path fill="#fff" d="M0 0H20V20H0Z"/></mask>
            <g clip-path="url(#clip)"><g mask="url(#mask)"><g style="filter:blur(3px)">
            <path fill="#76808a" d="M10 10H50V50H10Z"/></g></g></g>
            <path fill="url(#dots)" d="M10 10H50V50H10Z"/>
            <path fill="url(#ball)" d="M10 10H50V50H10Z"/>
            <image width="60" height="60" href="data:image/png;base64,iVBORw0KGgo="/>
            <path visibility="hidden" fill="#ff0000" d="M10 10H50V50H10Z"/>
            <path fill="#ff0000" stroke="#ff0000" stroke-width="2" d="M5 5H5"/>
            <path fill="#ff0000" stroke="#ff0000" stroke-width="2" d="M5 5"/>
            <g transform="scale(0)"><path fill="#ff0000" d="M10 10H50V50H10Z"/></g>"##,
            &[],
            plain,
        );
        assert!(difference < LIMIT, "{difference}");
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn text_keeps_its_glyphs_and_places() {
        #[cfg(target_os = "macos")]
        let font = std::path::PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf");
        #[cfg(windows)]
        let font = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("Fonts/arial.ttf");
        let mut options = usvg::Options::default();
        options
            .fontdb_mut()
            .load_font_data(std::fs::read(font).unwrap());
        let text = svg(
            r##"<g transform="translate(6.75 3) rotate(12)"><text font-family="Arial"
            font-size="16" x="6" y="25" fill="#c4c0be">Gate 8</text></g>"##,
        );
        let tree = usvg::Tree::from_str(&text, &options).unwrap();
        let mesh = mesh(&tree, &[]);
        assert!(!mesh.parts.is_empty());
        let runs = visible(&mesh.parts, view(3.), SIZE, &[]);
        let actual = software::draw(&mesh, &runs, view(3.), [SIDE; 2]);
        assert!(difference(&actual, &expected(&tree, 3.)) < LIMIT);
    }

    #[test]
    fn absurd_numbers_do_not_use_up_the_memory() {
        // A line that is wider than any map.
        check(
            r##"<path fill="none" stroke="#ff0000" stroke-width="2e6" stroke-linejoin="round"
            d="M10 10H50V50"/>"##,
        );
        // A curve to a place far away and back.
        let [far, near] = ["H50C1e15 10 1e15 50 50 50", "H999V50"].map(|way| {
            let style = r##"fill="#76808a" stroke="#ff0000" stroke-width="3""##;
            format!(r#"<path {style} d="M10 10{way}H10Z"/>"#)
        });
        let difference = compare(&far, &[], &near);
        assert!(difference < LIMIT, "{difference}");
        // Shapes that need too many corners are left out, here where bars cross and
        // below for the caps or the colors of dashes. The others are still drawn.
        let bars = (0..300)
            .map(|i| f64::from(i) / 10. + 15.)
            .map(|at| format!("M15 {at}h30v.01h-30zM{at} 15v30h.01v-30z"))
            .collect::<Vec<_>>()
            .concat();
        let plain = r##"<path fill="#76808a" d="M10 10H50V50H10Z"/>"##;
        let crossed = format!(r##"{plain}<path fill="#ff0000" d="{bars}"/>"##);
        assert_eq!(compare(&crossed, &[], plain), compare(plain, &[], plain));
        let stops = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
            .map(|i| format!(r##"<stop offset=".{i}" stop-color="#{i}00"/>"##))
            .concat();
        let dashes = |style: &str| {
            format!(
                r#"<linearGradient id="a" gradientUnits="userSpaceOnUse" x2="0" y2="60">{stops}
                </linearGradient><path fill="none" {style} stroke-width="900"
                stroke-dasharray=".3 .2" d="M30 30H189000"/>"#
            )
        };
        let red = r##"stroke="#ff0000""##;
        for line in [
            dashes(&format!(r#"{red} stroke-linecap="round""#)),
            dashes(r#"stroke="url(#a)""#),
        ] {
            let difference = compare(&format!("{plain}{line}"), &[], plain);
            assert!(difference < LIMIT, "{difference}: {line}");
        }
        // Three lines without caps fit on their own, but not together.
        assert!(drawn(&svg(&dashes(red).repeat(3))).corners.len() <= MOST);
    }

    #[test]
    fn a_view_draws_only_what_it_shows_of_a_large_shape() {
        let zigzag = (0..100)
            .map(|i| format!("L{} {}", i * 20, 100 + i % 2 * 1800))
            .collect::<Vec<_>>()
            .concat();
        let mesh = drawn(&format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2000 2000">
            <path fill="#76808a" fill-opacity=".5" stroke="#c4c0be" stroke-width="7" d="M0 0{zigzag}"/>
            <g fill="#ff0000"><path d="M962 1410h9v9h-9z"/><path d="M990 1440h30v35h-30z"/></g>
            <path stroke="#ffd700" stroke-width="60" d="M0 1550H2000"/></svg>"##
        ));
        let count = |runs: &[Run]| runs.iter().map(|run| run.indices.len()).sum::<usize>();
        let whole = [0.05, 0., 0., 0.05, 0., 0.];
        let all = visible(&mesh.parts, whole, SIZE, &[]);
        assert_eq!(count(&all), mesh.indices.len());
        // The same place, straight and turned by 45 degrees.
        for (a, b) in [(2., 0.), (2f64.sqrt(), 2f64.sqrt())] {
            let middle = SIDE as f64 / 2.;
            let (x, y) = (a * 1000. - b * 1500., b * 1000. + a * 1500.);
            let m = [a, b, -b, a, middle - x, middle - y];
            let seen = visible(&mesh.parts, m, SIZE, &[]);
            assert!(count(&seen) * 3 < count(&all));
            let [seen, all] = [&seen, &all].map(|runs| software::draw(&mesh, runs, m, [SIDE; 2]));
            assert!(seen == all);
        }
    }
}
