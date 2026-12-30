use super::*;
use crate::layout::Stroke;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Compare device pixels against the uncached path in this build. A hidden
/// window lets us vary Direct2D DPI without changing a user's display settings.
#[test]
#[ignore = "requires an interactive Windows desktop with Direct3D"]
fn cached_markers_match_direct_draws_at_multiple_dpis() {
    let dir = std::env::temp_dir().join(format!("mm-markers-{}", std::process::id()));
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
        .flat_map(|cpu| [96, 120, 144, 168, 192].map(|dpi| (dpi, cpu)))
    {
        let n = dpi;
        let mut device = unsafe { Device::new(hwnd, n, n, dpi as f32, software) }.unwrap();
        assert_eq!(device.software, software);
        // Change size on the same device so a cached full-size marker
        // cannot accidentally be reused for the miniature version.
        for (scale, font_size) in [(1., 11.), (0.6, 9.9), (0.6, 9.), (1., 10.)] {
            let list = symbols(scale, font_size);
            let mut render = |name: &str, cached: bool| {
                let path = dir.join(format!("{name}-{dpi}-{software}-{scale}-{font_size}.png"));
                device.begin();
                if !cached {
                    device.map_layer = false;
                }
                device.paint(&list, Point::new(0., 0.5)).unwrap();
                device.present(Some(&path)).unwrap();
                assert!(device.sprites.is_some());
                image::open(path).unwrap().to_rgb8()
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
    unsafe {
        DestroyWindow(hwnd).unwrap();
    }
    std::fs::remove_dir_all(dir).unwrap();
}
