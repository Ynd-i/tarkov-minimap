//! Direct2D with a BGRA Direct3D surface. The UI thread owns every COM object
//! here. A device or DPI change discards these and the map's triangles and tiles.
use crate::imagery::{scene::Scene, Pixels};
use crate::layout::{Camera, Font, Paint, Point, Rect};
use crate::timings::{self, Step};
use std::collections::HashMap;
use std::path::Path;
use windows::{
    core::{w, Interface, Result},
    Foundation::Numerics::Matrix3x2,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
        },
    },
};

mod draw;
mod map;
mod sprites;
#[cfg(test)]
mod tests;
mod text;
pub type MapScene = Scene<ID2D1Bitmap, map::Shape>;

const BACKGROUND: u32 = 0xff0a1113;

fn point(p: Point) -> D2D_POINT_2F {
    D2D_POINT_2F {
        x: p.x as f32,
        y: p.y as f32,
    }
}
fn rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x0 as f32,
        top: r.y0 as f32,
        right: r.x1 as f32,
        bottom: r.y1 as f32,
    }
}
fn color(argb: u32) -> D2D1_COLOR_F {
    let v = |shift: u32| ((argb >> shift) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: v(16),
        g: v(8),
        b: v(0),
        a: v(24),
    }
}
fn transform(origin: Point, theta: f64, zoom: f64) -> Matrix3x2 {
    let (sin, cos) = theta.sin_cos();
    Matrix3x2 {
        M11: (cos * zoom) as f32,
        M12: (sin * zoom) as f32,
        M21: (-sin * zoom) as f32,
        M22: (cos * zoom) as f32,
        M31: origin.x as f32,
        M32: origin.y as f32,
    }
}

pub struct Device {
    swap: IDXGISwapChain,
    d3d: ID3D11Device,
    context: ID3D11DeviceContext,
    factory: ID2D1Factory,
    rt: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    cone: ID2D1RadialGradientBrush,
    text: text::Text,
    sprites: Option<sprites::Atlas>,
    map: map::Canvas,
    map_layer: bool,
    dashes: HashMap<[u32; 2], ID2D1StrokeStyle>,
    paths: HashMap<Vec<i32>, ID2D1PathGeometry>,
    pub adapter: String,
    pub software: bool,
    pub feature: u32,
    pub luid: u32,
}

impl Device {
    /// HWND must remain live until this device is dropped.
    pub unsafe fn new(hwnd: HWND, width: u32, height: u32, dpi: f32, on_cpu: bool) -> Result<Self> {
        let mut drivers = [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP];
        if on_cpu {
            drivers.reverse();
        }
        Self::create(hwnd, width, height, dpi, drivers[0])
            .or_else(|_| Self::create(hwnd, width, height, dpi, drivers[1]))
    }

    unsafe fn create(
        h: HWND,
        width: u32,
        height: u32,
        dpi: f32,
        driver: D3D_DRIVER_TYPE,
    ) -> Result<Self> {
        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                ..Default::default()
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            OutputWindow: h,
            Windowed: TRUE,
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            ..Default::default()
        };
        let (mut dev, mut swap, mut ctx, mut feature) =
            (None, None, None, D3D_FEATURE_LEVEL::default());
        D3D11CreateDeviceAndSwapChain(
            None,
            driver,
            None,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            // The map needs 32-bit indices. An older card leaves it to WARP.
            Some(&[
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
                D3D_FEATURE_LEVEL_10_0,
            ]),
            D3D11_SDK_VERSION,
            Some(&desc),
            Some(&mut swap),
            Some(&mut dev),
            Some(&mut feature),
            Some(&mut ctx),
        )?;
        let (d3d, swap, context) = (dev.unwrap(), swap.unwrap(), ctx.unwrap());
        let dxgi: IDXGIDevice = d3d.cast()?;
        let ad = dxgi.GetAdapter()?.GetDesc()?;
        let adapter = String::from_utf16_lossy(&ad.Description)
            .trim_end_matches('\0')
            .to_owned();
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let surface: IDXGISurface = swap.GetBuffer(0)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: dpi,
            dpiY: dpi,
            ..Default::default()
        };
        let rt = factory.CreateDxgiSurfaceRenderTarget(&surface, &props)?;
        let brush = rt.CreateSolidColorBrush(&color(0xffffffff), None)?;

        let stops = rt.CreateGradientStopCollection(
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.,
                    color: color(0x9effffff),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.55,
                    color: color(0x38ffffff),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.,
                    color: color(0x00ffffff),
                },
            ],
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        )?;
        let cone = rt.CreateRadialGradientBrush(
            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                radiusX: 1.,
                radiusY: 1.,
                ..Default::default()
            },
            None,
            &stops,
        )?;
        let text = text::Text::new()?;
        let sprites = sprites::Atlas::new(&rt, dpi).ok();
        let map = map::Canvas::new(&d3d, &rt, [width, height], dpi)?;
        Ok(Self {
            swap,
            d3d,
            context,
            factory,
            rt,
            brush,
            cone,
            text,
            sprites,
            map,
            map_layer: false,
            paths: HashMap::new(),
            dashes: HashMap::new(),
            adapter,
            software: driver == D3D_DRIVER_TYPE_WARP,
            feature: feature.0 as u32,
            luid: ad.AdapterLuid.LowPart,
        })
    }

    pub fn measure(&mut self, label: &str, font: Font) -> f64 {
        if label.is_empty() {
            return 0.;
        }
        self.text.layout(label, font).map_or_else(
            |_| label.chars().count() as f64 * font.size * 0.56,
            |l| l.width,
        )
    }

    pub fn upload(&self, pixels: Pixels) -> Result<ID2D1Bitmap> {
        let Pixels {
            width,
            height,
            bgra,
        } = pixels;
        // The FFI copies exactly pitch*height bytes before returning.
        if width == 0
            || height == 0
            || width > 4096
            || height > 4096
            || bgra.len() != (width * height * 4) as usize
        {
            return Err(E_INVALIDARG.into());
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.,
            dpiY: 96.,
        };
        unsafe {
            self.rt.CreateBitmap(
                D2D_SIZE_U { width, height },
                Some(bgra.as_ptr().cast()),
                width * 4,
                &props,
            )
        }
    }

    pub fn begin(&mut self) {
        self.map_layer = true;
        unsafe {
            self.rt.BeginDraw();
            self.rt.SetTransform(&transform(Point::default(), 0., 1.));
            self.rt.Clear(Some(&color(BACKGROUND)));
        }
    }

    pub fn image(&self, image: &ID2D1Bitmap, bounds: Rect) {
        unsafe {
            self.rt.DrawBitmap(
                image,
                Some(&rect(bounds)),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    pub fn push_clip(&self, area: Rect) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&rect(area), D2D1_ANTIALIAS_MODE_ALIASED);
        }
    }

    pub fn pop_clip(&self) {
        unsafe {
            self.rt.PopAxisAlignedClip();
        }
    }

    /// Cover an area of the window with the map, below the markers.
    pub fn background(&mut self, scene: &MapScene, camera: &Camera, area: Rect) -> Result<()> {
        if let Some(drawing) = scene.drawing() {
            self.drawing(&drawing, camera, area)?;
        }
        let at = camera.to_screen(Point::default()).offset(area.x0, area.y0);
        unsafe {
            // Adjacent image quads must share a hard edge. Filtering each
            // tile's coverage separately leaves a translucent grid during pan.
            self.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            self.rt
                .SetTransform(&transform(at, camera.theta, camera.scale));
            for (image, bounds, opacity) in scene.images() {
                self.rt.DrawBitmap(
                    image,
                    Some(&rect(bounds)),
                    opacity,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            self.rt.SetTransform(&transform(Point::default(), 0., 1.));
            self.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        Ok(())
    }

    pub fn paint(&mut self, list: &[Paint], origin: Point) -> Result<()> {
        // The map is always the first list, even when empty. Keep the sheet
        // immutable until EndDraw consumes the queued map blits. Panels and
        // window chrome continue using their original DirectWrite target.
        let map_layer = std::mem::take(&mut self.map_layer);
        if list.is_empty() {
            return Ok(());
        }
        unsafe {
            // A compatible target is optional. Revert to the original vectors
            // if creating or drawing the atlas failed on this device.
            if map_layer {
                if let Some(mut sprites) = self.sprites.take() {
                    if sprites.prepare(self, list, origin).is_ok() {
                        self.sprites = Some(sprites);
                    }
                }
            }
            let target = self.rt.clone();
            target.SetTransform(&transform(origin, 0., 1.));
            for (i, item) in list.iter().enumerate() {
                if !map_layer
                    || !self
                        .sprites
                        .as_ref()
                        .is_some_and(|s| s.blit(&target, i, origin))
                {
                    self.draw(&target, item, origin)?;
                }
            }
            target.SetTransform(&transform(Point::default(), 0., 1.));
        }
        Ok(())
    }

    /// Complete the picture. `present` then puts it on the screen.
    pub fn finish(&self, snapshot: Option<&Path>) -> Result<()> {
        unsafe {
            self.rt.EndDraw(None, None)?;
            if let Some(path) = snapshot {
                self.snapshot(path)?;
            }
        }
        Ok(())
    }

    pub fn present(&self) -> Result<()> {
        let timer = timings::start(Step::Present);
        let result = unsafe { self.swap.Present(1, DXGI_PRESENT(0)) };
        timer.stop();
        result.ok()
    }

    /// Diagnostic capture reads this application's back buffer before flip.
    /// No screen or game capture and no readback during ordinary frames.
    unsafe fn snapshot(&self, path: &Path) -> Result<()> {
        let src: ID3D11Texture2D = self.swap.GetBuffer(0)?;
        let mut spec = D3D11_TEXTURE2D_DESC::default();
        src.GetDesc(&mut spec);
        spec.Usage = D3D11_USAGE_STAGING;
        spec.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        spec.BindFlags = 0;
        spec.MiscFlags = 0;
        let mut copy = None;
        self.d3d.CreateTexture2D(&spec, None, Some(&mut copy))?;
        let copy = copy.unwrap();
        self.context.CopyResource(&copy, &src);
        let mut mapping = D3D11_MAPPED_SUBRESOURCE::default();
        self.context
            .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut mapping))?;
        let mut img = Vec::with_capacity((spec.Width * spec.Height * 3) as usize);
        for y in 0..spec.Height {
            let ptr = mapping
                .pData
                .cast::<u8>()
                .add((y * mapping.RowPitch) as usize);
            for p in std::slice::from_raw_parts(ptr, (spec.Width * 4) as usize).chunks_exact(4) {
                img.extend([p[2], p[1], p[0]]);
            }
        }
        self.context.Unmap(&copy, 0);

        image::save_buffer_with_format(
            path,
            &img,
            spec.Width,
            spec.Height,
            image::ColorType::Rgb8,
            image::ImageFormat::Png,
        )
        .map_err(|e| windows::core::Error::new(E_FAIL, e.to_string()))
    }
}
