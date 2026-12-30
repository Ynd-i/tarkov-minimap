//! One 1 MiB premultiplied sheet shared by the device's small symbols. Fill
//! missing entries together, then draw the original list in its exact order.
use super::*;

mod local;

const SIDE: u32 = 512;
const LIMIT: usize = 128;

struct Tile {
    item: Paint,
    source: Rect,
    bounds: Rect,
}

pub(super) struct Atlas {
    target: ID2D1BitmapRenderTarget,
    bitmap: ID2D1Bitmap,
    scale: f64,
    tiles: Vec<Tile>,
    placements: Vec<Option<(usize, Point, f64)>>,
    recent_radii: [f64; 8],
    x: u32,
    y: u32,
    bottom: u32,
    full: bool,
    age: u32,
}

impl Atlas {
    pub(super) unsafe fn new(rt: &ID2D1RenderTarget, dpi: f32) -> Result<Self> {
        let target = rt.CreateCompatibleRenderTarget(
            None,
            Some(&D2D_SIZE_U {
                width: SIDE,
                height: SIDE,
            }),
            Some(&D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            }),
            D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
        )?;
        target.SetDpi(dpi, dpi);
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        Ok(Self {
            bitmap: target.GetBitmap()?,
            target,
            scale: f64::from(dpi) / 96.,
            tiles: Vec::new(),
            placements: Vec::new(),
            recent_radii: [0.; 8],
            x: 0,
            y: 0,
            bottom: 0,
            full: false,
            age: 0,
        })
    }

    unsafe fn bounds(device: &mut Device, item: &Paint) -> Result<Rect> {
        match item {
            Paint::Circle {
                center,
                radius,
                stroke,
                ..
            } => {
                let size = 2. * radius + stroke.map_or(0., |s| s.width);
                Ok(Rect::at(*center, size, size))
            }
            Paint::Cone {
                radius, half_angle, ..
            } => {
                let h = radius * half_angle.sin();
                Ok(Rect::new(0., -h, *radius, h))
            }
            Paint::Path {
                points,
                stroke,
                fill,
                ..
            } => {
                let path = device.path(points, true, fill.is_some())?;
                let r = if let Some(line) = stroke {
                    path.GetWidenedBounds(line.width as f32, None, None, 0.25)?
                } else {
                    path.GetBounds(None)?
                };
                let first = points[0];
                Ok(Rect::new(
                    first.x + f64::from(r.left),
                    first.y + f64::from(r.top),
                    first.x + f64::from(r.right),
                    first.y + f64::from(r.bottom),
                ))
            }
            Paint::Text {
                rect,
                text,
                font,
                halo,
                ..
            } => {
                let line = device.text.layout(text, *font)?;
                let at = rect.center().offset(-line.width / 2., -line.height / 2.);
                let overhang = line.layout.GetOverhangMetrics()?;
                Ok(Rect::new(
                    at.x - f64::from(overhang.left),
                    at.y - f64::from(overhang.top),
                    at.x + f64::from(line.layout.GetMaxWidth() + overhang.right)
                        + if *halo { 0.6 } else { 0. },
                    at.y + f64::from(line.layout.GetMaxHeight() + overhang.bottom)
                        + if *halo { 0.9 } else { 0. },
                ))
            }
            _ => unreachable!(),
        }
    }

    fn reserve(&mut self, bounds: Rect) -> Option<(Rect, Rect)> {
        let s = self.scale;
        // Two clear physical pixels on every side absorb coverage at the
        // edge and isolate neighboring images under linear interpolation.
        let left = (bounds.x0 * s).floor() - 2.;
        let top = (bounds.y0 * s).floor() - 2.;
        let right = (bounds.x1 * s).ceil() + 2.;
        let bottom = (bounds.y1 * s).ceil() + 2.;
        let width = (right - left) as u32;
        let height = (bottom - top) as u32;
        if width == 0 || height == 0 || width > SIDE || height > SIDE {
            return None;
        }
        if self.x + width > SIDE {
            self.x = 0;
            self.y = self.bottom;
        }
        if self.y + height > SIDE || self.tiles.len() >= LIMIT {
            self.full = true;
            return None;
        }
        let source = Rect::new(
            f64::from(self.x) / s,
            f64::from(self.y) / s,
            f64::from(self.x + width) / s,
            f64::from(self.y + height) / s,
        );
        self.x += width;
        self.bottom = self.bottom.max(self.y + height);
        Some((source, Rect::new(left / s, top / s, right / s, bottom / s)))
    }

    pub(super) unsafe fn prepare(
        &mut self,
        device: &mut Device,
        list: &[Paint],
        origin: Point,
    ) -> Result<()> {
        self.placements.clear();
        // Keep the existing working set for a while when a list alone would
        // fill the sheet, instead of rebuilding it on every frame.
        self.age = self.age.saturating_add(1);
        if self.full && self.age >= 128 {
            self.tiles.clear();
            self.x = 0;
            self.y = 0;
            self.bottom = 0;
            self.full = false;
            self.age = 0;
        }
        let start = self.tiles.len();
        for item in list {
            let Some((shape, at, angle)) = local::local(item, origin, self.scale) else {
                self.placements.push(None);
                continue;
            };
            let mut id = self.tiles.iter().position(|t| t.item == shape);
            if id.is_none() && !self.full && local::reusable(&shape, &mut self.recent_radii) {
                if let Some((source, bounds)) = self.reserve(Self::bounds(device, &shape)?) {
                    id = Some(self.tiles.len());
                    self.tiles.push(Tile {
                        item: shape,
                        source,
                        bounds,
                    });
                }
            }
            self.placements.push(id.map(|i| (i, at, angle)));
        }
        if self.tiles.len() == start {
            return Ok(());
        }

        self.target.BeginDraw();
        if start == 0 {
            self.target.Clear(Some(&color(0)));
        }
        let result = self.tiles[start..].iter().try_for_each(|tile| {
            let offset = Point::new(
                tile.source.x0 - tile.bounds.x0,
                tile.source.y0 - tile.bounds.y0,
            );
            self.target.SetTransform(&transform(offset, 0., 1.));
            device.draw(&self.target, &tile.item, offset)
        });
        self.target.EndDraw(None, None)?;
        result
    }

    pub(super) unsafe fn blit(&self, rt: &ID2D1RenderTarget, i: usize, origin: Point) -> bool {
        let Some((slot, at, angle)) = self.placements[i] else {
            return false;
        };
        let tile = &self.tiles[slot];
        if i == 0 || self.placements[i - 1].is_none() {
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let mut dst = tile.bounds;
        if angle == 0. {
            dst = Rect::new(dst.x0 + at.x, dst.y0 + at.y, dst.x1 + at.x, dst.y1 + at.y);
        } else {
            rt.SetTransform(&transform(at.offset(origin.x, origin.y), angle, 1.));
        }
        rt.DrawBitmap(
            &self.bitmap,
            Some(&rect(dst)),
            1.,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            Some(&rect(tile.source)),
        );
        if angle != 0. {
            rt.SetTransform(&transform(origin, 0., 1.));
        }
        if self.placements.get(i + 1).is_none_or(Option::is_none) {
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        true
    }
}
