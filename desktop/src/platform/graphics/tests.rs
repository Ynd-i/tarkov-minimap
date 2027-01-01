use super::*;
use crate::imagery::mesh::{Corner, Drawn, Mesh, Run};
use crate::layout::{Projection, Stroke};
use image::RgbImage;
use std::path::PathBuf;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A hidden window lets us vary Direct2D DPI without changing a user's display
/// settings.
struct Screen {
    hwnd: HWND,
    dir: PathBuf,
}

impl Screen {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mm-{name}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                512,
                512,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        Self { hwnd, dir }
    }

    fn device(&self, size: u32, dpi: u32, software: bool) -> Device {
        let device = unsafe { Device::new(self.hwnd, size, size, dpi as f32, software) }.unwrap();
        assert_eq!(device.software, software);
        device
    }

    fn present(&self, device: &Device, name: &str) -> RgbImage {
        let path = self.dir.join(format!("{name}.png"));
        device.finish(Some(&path)).unwrap();
        device.present().unwrap();
        image::open(path).unwrap().to_rgb8()
    }

    fn close(self) {
        unsafe {
            DestroyWindow(self.hwnd).unwrap();
        }
        std::fs::remove_dir_all(self.dir).unwrap();
    }
}

const DPIS: [u32; 5] = [96, 120, 144, 168, 192];

/// Compare device pixels against the uncached path in this build.
#[test]
#[ignore = "requires an interactive Windows desktop with Direct3D"]
fn cached_markers_match_direct_draws_at_multiple_dpis() {
    let screen = Screen::new("markers");
    let star = Point::new(22.84, 23.37);
    let symbols = |scale: f64, font_size| {
        [
            Paint::polygon(
                (0..10)
                    .map(|i| {
                        let (s, c) = (i as f64 * std::f64::consts::PI / 5.).sin_cos();
                        let radius = if i % 2 == 0 { 8. } else { 3.8 } * scale;
                        star.offset(radius * s, -radius * c)
                    })
                    .collect(),
                Some(0xffcc88ff),
                Some(Stroke::new(0xff000000, scale)),
            ),
            Paint::Circle {
                center: Point::new(69.23, 23.72),
                radius: 6.5 * scale,
                fill: Some(0xff1fc3f5),
                stroke: Some(Stroke::new(0xff000000, 1.2 * scale)),
            },
            Paint::Cone {
                center: Point::new(21., 74.),
                angle: -0.8,
                half_angle: 0.51,
                radius: 20. * scale,
            },
            Paint::label(
                Rect::at(Point::new(69.71, 70.49), 42., 15.),
                "EX3",
                Font::new(font_size, 600),
                0xffe6eceb,
                true,
            ),
        ]
    };
    for (dpi, software) in [false, true]
        .into_iter()
        .flat_map(|cpu| DPIS.map(|dpi| (dpi, cpu)))
    {
        let n = dpi;
        let mut device = screen.device(n, dpi, software);
        // Change size on the same device so a cached full-size marker
        // cannot accidentally be reused for the miniature version.
        for (scale, font_size) in [(1., 11.), (0.6, 9.9), (0.6, 9.), (1., 10.)] {
            let list = symbols(scale, font_size);
            let mut render = |name: &str, cached: bool| {
                device.begin();
                if !cached {
                    device.map_layer = false;
                }
                device.paint(&list, Point::new(0., 0.5)).unwrap();
                assert!(device.sprites.is_some());
                screen.present(
                    &device,
                    &format!("{name}-{dpi}-{software}-{scale}-{font_size}"),
                )
            };
            let direct = render("direct", false);
            let atlas = render("cached", true);
            assert!(
                atlas == render("repeat", true),
                "changed cache contents at {dpi} dpi"
            );
            for (i, symbol) in ["star", "player", "cone", "exit"].into_iter().enumerate() {
                let (x0, y0) = ((i as u32 % 2) * n / 2, (i as u32 / 2) * n / 2);
                let mut ink = 0u64;
                let mut diff = 0u64;
                for x in x0..x0 + n / 2 {
                    for y in y0..y0 + n / 2 {
                        let a = direct.get_pixel(x, y);
                        let b = atlas.get_pixel(x, y);
                        for (ch, base) in [10, 17, 19].into_iter().enumerate() {
                            ink += u64::from(a[ch].abs_diff(base));
                            diff += u64::from(a[ch].abs_diff(b[ch]));
                        }
                    }
                }
                let error = diff as f64 / ink as f64;
                eprintln!("{dpi} dpi software={software} scale={scale} font={font_size} {symbol} error {error:.3}");
                if symbol == "exit" {
                    assert!(ink > 0);
                    assert_eq!(diff, 0, "text must match the original DirectWrite pixels");
                    continue;
                }
                // Rotated symbols and fractional positions have different coverage.
                assert!(
                    ink > 0 && error < 0.20,
                    "{dpi} dpi {symbol} scale={scale} error {error}"
                );
            }
        }
    }
    screen.close();
}

/// A shape of a small test map, and how it should look. Lengths are in units of
/// the drawing.
struct Item {
    form: Form,
    color: [u8; 4],
    /// The opacity of its floor.
    opacity: f32,
}

enum Form {
    /// The corners of a convex shape, in either direction.
    Fill(Vec<Point>),
    /// The points of a line, and half its width.
    Line(Vec<Point>, f64),
}

/// The directions of a line before and after each of its points.
fn turns(points: &[Point]) -> Vec<[Point; 2]> {
    let direction = |p: &[Point]| {
        let length = p[0].distance(p[1]);
        Point::new((p[1].x - p[0].x) / length, (p[1].y - p[0].y) / length)
    };
    let parts: Vec<_> = points.windows(2).map(direction).collect();
    (0..points.len())
        .map(|i| [parts[i.saturating_sub(1)], parts[i.min(parts.len() - 1)]])
        .collect()
}

/// Every item becomes a run of triangles.
fn mesh(items: &[Item]) -> (Mesh, Vec<Run>) {
    let mut mesh = Mesh::default();
    let mut runs = vec![];
    for item in items {
        let (first, start) = (mesh.corners.len() as u32, mesh.indices.len() as u32);
        let corner = |p: Point| Corner {
            at: [p.x as f32, p.y as f32],
            color: item.color,
            ..Corner::default()
        };
        match &item.form {
            Form::Fill(points) => {
                mesh.corners.extend(points.iter().map(|&p| corner(p)));
                for i in 2..points.len() as u32 {
                    mesh.indices.extend([0, i - 1, i].map(|i| first + i));
                }
            }
            Form::Line(points, half) => {
                for (&p, [a, b]) in points.iter().zip(turns(points)) {
                    // Where two parts meet, they share the corners of a miter.
                    let length = 1. + a.x * b.x + a.y * b.y;
                    mesh.corners.extend([1., -1.].map(|side| Corner {
                        out: [-a.y - b.y, a.x + b.x].map(|v| (v / length * side) as f32),
                        half: *half as f32,
                        side: side as f32,
                        ..corner(p)
                    }));
                }
                for i in 0..points.len() as u32 - 1 {
                    let corners = [0, 1, 2, 2, 1, 3].map(|k| first + 2 * i + k);
                    mesh.indices.extend(corners);
                }
            }
        }
        runs.push(Run {
            indices: start..mesh.indices.len() as u32,
            opacity: item.opacity,
        });
    }
    (mesh, runs)
}

impl Form {
    /// How much of a pixel the form covers, at least and at most. `scale` is the
    /// number of pixels in a unit of the drawing.
    fn coverage(&self, pixel: Point, scale: f64) -> [f64; 2] {
        // How much of a pixel lies inside a hard edge this many pixels away. The
        // few samples of a pixel make it a range.
        let edge = |inside: f64| [0.15, 0.85].map(|half| (inside + half).clamp(0., 1.));
        let both = |a: [f64; 2], b: [f64; 2]| [a[0] * b[0], a[1] * b[1]];
        match self {
            Self::Fill(points) => {
                let across = |a: Point, b: Point, p: Point| {
                    ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)) / a.distance(b)
                };
                let direction = across(points[0], points[1], points[2]).signum();
                let next = points.iter().cycle().skip(1);
                points.iter().zip(next).fold([1.; 2], |sum, (a, b)| {
                    both(sum, edge(across(*a, *b, pixel) * direction * scale))
                })
            }
            Self::Line(points, half) => {
                let (turns, half) = (turns(points), half * scale);
                // Hard edges cut the line at its points, halfway between both
                // directions. Two parts that meet share such an edge.
                let past = |i: usize| {
                    let (p, [a, b]) = (points[i], turns[i]);
                    let n = a.offset(b.x, b.y);
                    ((pixel.x - p.x) * n.x + (pixel.y - p.y) * n.y) / n.x.hypot(n.y) * scale
                };
                let last = points.len() - 2;
                let parts = (0..=last).filter_map(|i| {
                    let (start, end) = (edge(past(i)), edge(-past(i + 1)));
                    // The line fades over a pixel. A line below a pixel is drawn
                    // a pixel wide and paler.
                    let (p, way) = (points[i], turns[i][1]);
                    let across = ((pixel.x - p.x) * way.y - (pixel.y - p.y) * way.x).abs() * scale;
                    let inside = half.max(0.5) + 0.5 - across;
                    let light = inside.clamp(0., 1.) * (half / 0.5).min(1.);
                    let mut covered = edge(inside).map(|v| v * light);
                    if i == 0 {
                        covered = both(covered, start);
                    }
                    if i == last {
                        covered = both(covered, end);
                    }
                    (start[1] > 0. && end[1] > 0.).then_some(covered)
                });
                // A pixel between two parts can show either.
                parts
                    .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
                    .unwrap_or_default()
            }
        }
    }
}

const MAP_SIZE: [f64; 2] = [100., 80.];
const MAP_BACKGROUND: [f64; 3] = [10., 17., 19.];

#[derive(Clone, Copy)]
struct View<'a> {
    shape: &'a map::Shape,
    items: &'a [Item],
    camera: Camera,
    area: Rect,
}

impl View<'_> {
    /// The least and the most of each color in the pixel around a point.
    fn expected(&self, at: Point, dpi: u32) -> [[f64; 2]; 3] {
        let p = self.camera.to_map(at.offset(-self.area.x0, -self.area.y0));
        let map = self.camera.svg_rect;
        let (x, y) = (map.width() / MAP_SIZE[0], map.height() / MAP_SIZE[1]);
        let pixel = Point::new((p.x - map.x0) / x, (p.y - map.y0) / y);
        let scale = self.camera.scale * (x * y).sqrt() * f64::from(dpi) / 96.;
        let mut colors = MAP_BACKGROUND.map(|v| [v, v]);
        for item in self.items {
            let coverage = item.form.coverage(pixel, scale);
            for (i, range) in colors.iter_mut().enumerate() {
                let back = MAP_BACKGROUND[i];
                let ink = back + (f64::from(item.color[i]) - back) * f64::from(item.opacity);
                let alpha = coverage.map(|v| v * f64::from(item.color[3]) / 255.);
                let mixed = alpha.map(|alpha| range.map(|v| v + (ink - v) * alpha));
                let [[a, b], [c, d]] = mixed;
                *range = [a.min(b).min(c).min(d), a.max(b).max(c).max(d)];
            }
        }
        colors
    }
}

/// Draw views above each other in one frame and look at every pixel.
fn check(screen: &Screen, device: &mut Device, dpi: u32, views: &[&View], name: &str) {
    device.begin();
    for view in views {
        let drawing = Drawn {
            shape: view.shape,
            size: MAP_SIZE.map(|v| v as f32),
            runs: &mesh(view.items).1,
        };
        device.drawing(&drawing, &view.camera, view.area).unwrap();
    }
    let k = f64::from(dpi) / 96.;
    for (x, y, found) in screen.present(device, name).enumerate_pixels() {
        let at = Point::new((f64::from(x) + 0.5) / k, (f64::from(y) + 0.5) / k);
        let view = views.iter().rev().find(|view| view.area.contains(at));
        let colors = view.map_or(MAP_BACKGROUND.map(|v| [v, v]), |v| v.expected(at, dpi));
        for ([low, high], found) in colors.into_iter().zip(found.0.map(f64::from)) {
            // Every layer rounds to whole levels.
            assert!(
                found > low - 3. && found < high + 3.,
                "{name} on {}: {found} at {x}, {y} instead of {colors:.1?}",
                device.adapter
            );
        }
    }
}

fn camera(scale: f64, theta: f64, area: Rect) -> Camera {
    // The map stretches the drawing a little.
    let map = Rect::new(-20., 10., 82., 88.);
    Camera {
        center: Point::new(33.3, 47.7),
        anchor: Point::new(area.width() / 2., area.height() * 0.6),
        scale,
        theta,
        width: area.width(),
        height: area.height(),
        projection: Projection::new(&serde_json::Value::Null),
        map_rect: map,
        svg_rect: map,
        floor: -1,
        auto_floor: true,
        use_svg: true,
    }
}

/// Every kind of shape, close to what the camera looks at.
fn plan() -> Vec<Item> {
    let item = |form: fn(Vec<Point>) -> Form, points: &[[f64; 2]], color, opacity| Item {
        form: form(points.iter().map(|p| Point::new(p[0], p[1])).collect()),
        color,
        opacity,
    };
    let (gray, glass) = ([190, 180, 160, 255], [60, 160, 220, 120]);
    vec![
        item(
            Form::Fill,
            &[[18., 9.], [86., 9.], [86., 66.], [18., 66.]],
            gray,
            0.45,
        ),
        item(
            |p| Form::Line(p, 1.1),
            &[[24., 14.], [70., 60.]],
            [240, 90, 30, 255],
            0.45,
        ),
        item(
            Form::Fill,
            &[[40., 22.], [44., 50.], [76., 52.], [72., 20.]],
            gray,
            1.,
        ),
        item(
            Form::Fill,
            &[[36., 30.], [56., 33.], [55., 52.], [41., 56.]],
            glass,
            1.,
        ),
        item(
            |p| Form::Line(p, 0.7),
            &[[30., 40.], [50., 41.], [55., 36.], [80., 30.]],
            [250, 220, 90, 200],
            1.,
        ),
        item(
            |p| Form::Line(p, 0.03),
            &[[50., 24.], [51., 38.], [54., 40.], [60., 60.]],
            [20, 20, 20, 255],
            1.,
        ),
        item(
            |p| Form::Line(p, 0.004),
            &[[44., 12.], [57., 62.]],
            [255; 4],
            1.,
        ),
    ]
}

/// At any display scale, zoom and angle. The second area starts and ends
/// between two pixels.
fn check_every_pixel(software: bool) {
    let screen = Screen::new(&format!("map-{software}"));
    let items = &plan()[..];
    for dpi in DPIS {
        let mut device = screen.device(320, dpi, software);
        let shape = &device.upload_mesh(&mesh(items).0).unwrap();
        let k = f64::from(dpi) / 96.;
        for area in [[0., 0., 320., 320.], [7.3, 20.6, 311.4, 300.7]] {
            let [x0, y0, x1, y1] = area.map(|v| v / k);
            let area = Rect::new(x0, y0, x1, y1);
            for (scale, theta) in [(3., 0.), (3., 0.6), (9.3, 2.5), (16., -1.2)] {
                let view = View {
                    shape,
                    items,
                    camera: camera(scale, theta, area),
                    area,
                };
                let name = format!("{dpi}-{x0}-{scale}-{theta}");
                check(&screen, &mut device, dpi, &[&view], &name);
            }
        }
    }
    screen.close();
}

#[test]
fn the_map_has_the_right_color_in_every_pixel() {
    check_every_pixel(true);
}

#[test]
#[ignore = "requires a graphics card"]
fn a_graphics_card_gives_every_pixel_the_right_color() {
    check_every_pixel(false);
}

/// All views share one picture on the graphics device, which stays there while
/// nothing in it changes.
fn check_every_view(software: bool) {
    let screen = Screen::new(&format!("views-{software}"));
    let items = &plan()[..];
    let mut dimmed = plan();
    let mut recolored = plan();
    for item in &mut dimmed {
        item.opacity *= 0.5;
    }
    for item in &mut recolored {
        item.color[..3].rotate_left(1);
    }
    let stage = Rect::new(0., 30., 256., 240.);
    let taller = Rect::new(0., 30., 256., 256.);
    let preview = Rect::new(25.1, 72.6, 168.2, 187.1);
    let mut device = screen.device(320, 120, software);
    let shape = &device.upload_mesh(&mesh(items).0).unwrap();
    let other = &device.upload_mesh(&mesh(&recolored).0).unwrap();
    let main = View {
        shape,
        items,
        camera: camera(4., 0.6, stage),
        area: stage,
    };
    let changed = [
        View {
            camera: camera(4., 0.7, stage),
            ..main
        },
        View {
            items: &dimmed,
            ..main
        },
        View {
            shape: other,
            items: &recolored,
            ..main
        },
        View {
            area: taller,
            ..main
        },
        View {
            shape: other,
            items: &recolored,
            camera: camera(2.3, 0., preview),
            area: preview,
        },
    ];
    for (i, second) in changed.iter().enumerate() {
        let frames: [&[&View]; 4] = [&[&main], &[second], &[&main, second], &[second, &main]];
        for (j, views) in frames.into_iter().enumerate() {
            for time in 0..2 {
                let name = format!("{i}-{j}-{time}");
                check(&screen, &mut device, 120, views, &name);
            }
        }
    }
    screen.close();
}

#[test]
fn every_view_shows_its_own_map() {
    check_every_view(true);
}

#[test]
#[ignore = "requires a graphics card"]
fn every_view_shows_its_own_map_on_a_graphics_card() {
    check_every_view(false);
}

/// WARP does not tell how much memory it uses.
#[test]
#[ignore = "requires a graphics card"]
fn a_map_leaves_the_graphics_card_with_its_scene() {
    let screen = Screen::new("memory");
    let mut device = screen.device(320, 96, false);
    let megabytes = |device: &Device| unsafe {
        let dxgi: IDXGIDevice = device.d3d.cast().unwrap();
        let adapter: IDXGIAdapter3 = dxgi.GetAdapter().unwrap().cast().unwrap();
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        adapter
            .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
            .unwrap();
        info.CurrentUsage / 1_000_000
    };
    let items = &plan()[..];
    let (mut mesh, _) = mesh(items);
    // More than anything else that takes or frees memory meanwhile.
    mesh.corners.resize(4_000_000, Corner::default());
    let shape = device.upload_mesh(&mesh).unwrap();
    let area = Rect::new(0., 0., 320., 320.);
    let view = View {
        shape: &shape,
        items,
        camera: camera(4., 0.6, area),
        area,
    };
    check(&screen, &mut device, 96, &[&view], "map");
    let shown = megabytes(&device);
    drop(shape);
    // The memory is free when no frame uses it any more.
    for _ in 0..100 {
        device.begin();
        device.finish(None).unwrap();
        device.present().unwrap();
    }
    let left = megabytes(&device);
    assert!(left + 80 < shown, "{shown} MB with the map, {left} without");
    screen.close();
}
