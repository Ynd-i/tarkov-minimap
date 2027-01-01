//! The map's own Direct3D drawing. Direct2D puts the finished picture below
//! the markers.
use super::{color, Device, BACKGROUND};
use crate::{
    imagery::mesh::{transform, Corner, Drawn, Mesh, Run},
    layout::{Camera, Rect},
};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    LazyLock,
};
use windows::{
    core::{s, Interface, Result, PCSTR},
    Win32::{
        Foundation::{RECT, TRUE},
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::{Fxc::*, *},
            Direct3D11::*,
            Dxgi::{Common::*, IDXGISurface},
        },
    },
};

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

/// The vertex and the pixel shader. Every resize makes a new device, so the
/// compiled code outlives them.
static SHADERS: LazyLock<Result<[Vec<u8>; 2]>> = LazyLock::new(|| unsafe {
    Ok([
        compile(s!("corner"), s!("vs_4_0"))?,
        compile(s!("pixel"), s!("ps_4_0"))?,
    ])
});

unsafe fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    let source = include_str!("map.hlsl");
    let mut code = None;
    D3DCompile(
        source.as_ptr().cast(),
        source.len(),
        None,
        None,
        None,
        entry,
        target,
        D3DCOMPILE_OPTIMIZATION_LEVEL3,
        0,
        &mut code,
        None,
    )?;
    let code = code.unwrap();
    let bytes = code.GetBufferPointer().cast::<u8>();
    Ok(std::slice::from_raw_parts(bytes, code.GetBufferSize()).to_vec())
}

/// A mesh in the memory of the graphics card.
pub struct Shape {
    /// Never used again, unlike the address of a buffer.
    id: u64,
    corners: ID3D11Buffer,
    indices: ID3D11Buffer,
}

/// The constants in map.hlsl.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct View {
    abcd: [f32; 4],
    ef: [f32; 2],
    size: [f32; 2],
    background: [f32; 3],
    opacity: f32,
}

/// Everything a picture depends on. It names the mesh instead of holding it, so
/// that a map leaves the graphics card with its scene.
#[derive(PartialEq)]
struct Content {
    shape: u64,
    runs: Vec<Run>,
    view: View,
    area: RECT,
}

/// Draws meshes into a picture as large as the window. Each of its pixels is
/// one of the window, so that nothing resamples the map.
pub(super) struct Canvas {
    size: [u32; 2],
    scale: f64,
    corner: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    view: ID3D11Buffer,
    raster: ID3D11RasterizerState,
    blend: ID3D11BlendState,
    target: ID3D11RenderTargetView,
    /// Resolved into the picture, unless the device has no multisampling.
    samples: Option<ID3D11Texture2D>,
    picture: ID3D11Texture2D,
    bitmap: ID2D1Bitmap,
    content: Option<Content>,
}

impl Canvas {
    pub(super) unsafe fn new(
        d3d: &ID3D11Device,
        rt: &ID2D1RenderTarget,
        size: [u32; 2],
        dpi: f32,
    ) -> Result<Self> {
        let [vertex_code, pixel_code] = SHADERS.as_ref().map_err(Clone::clone)?;
        let (mut corner, mut pixel, mut layout) = (None, None, None);
        d3d.CreateVertexShader(vertex_code, None, Some(&mut corner))?;
        d3d.CreatePixelShader(pixel_code, None, Some(&mut pixel))?;
        let field = |name, format| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            Format: format,
            AlignedByteOffset: D3D11_APPEND_ALIGNED_ELEMENT,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            ..Default::default()
        };
        d3d.CreateInputLayout(
            &[
                field(s!("AT"), DXGI_FORMAT_R32G32_FLOAT),
                field(s!("OUTWARD"), DXGI_FORMAT_R32G32_FLOAT),
                field(s!("HALF_WIDTH"), DXGI_FORMAT_R32_FLOAT),
                field(s!("SIDE"), DXGI_FORMAT_R32_FLOAT),
                field(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM),
            ],
            vertex_code,
            Some(&mut layout),
        )?;
        let mut view = None;
        d3d.CreateBuffer(
            &D3D11_BUFFER_DESC {
                ByteWidth: size_of::<View>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            },
            None,
            Some(&mut view),
        )?;
        let mut raster = None;
        d3d.CreateRasterizerState(
            &D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: TRUE,
                ScissorEnable: TRUE,
                MultisampleEnable: TRUE,
                ..Default::default()
            },
            Some(&mut raster),
        )?;
        let mut over = D3D11_BLEND_DESC::default();
        over.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: TRUE,
            SrcBlend: D3D11_BLEND_SRC_ALPHA,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let mut blend = None;
        d3d.CreateBlendState(&over, Some(&mut blend))?;

        let texture = |samples, uses: D3D11_BIND_FLAG| {
            let mut texture = None;
            d3d.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: size[0],
                    Height: size[1],
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: FORMAT,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: samples,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: uses.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut texture),
            )?;
            Ok::<_, windows::core::Error>(texture.unwrap())
        };
        let picture = texture(1, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET)?;
        let samples = [4, 2]
            .into_iter()
            .find(|&n| {
                d3d.CheckMultisampleQualityLevels(FORMAT, n)
                    .is_ok_and(|levels| levels > 0)
            })
            .map(|n| texture(n, D3D11_BIND_RENDER_TARGET))
            .transpose()?;
        let mut target = None;
        d3d.CreateRenderTargetView(
            samples.as_ref().unwrap_or(&picture),
            None,
            Some(&mut target),
        )?;
        let mut bitmap = None;
        rt.CreateSharedBitmap(
            &IDXGISurface::IID,
            picture.cast::<IDXGISurface>()?.as_raw(),
            Some(&D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: FORMAT,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: dpi,
                dpiY: dpi,
            }),
            &mut bitmap,
        )?;
        Ok(Self {
            size,
            scale: f64::from(dpi) / 96.,
            corner: corner.unwrap(),
            pixel: pixel.unwrap(),
            layout: layout.unwrap(),
            view: view.unwrap(),
            raster: raster.unwrap(),
            blend: blend.unwrap(),
            target: target.unwrap(),
            samples,
            picture,
            bitmap: bitmap.unwrap(),
            content: None,
        })
    }

    /// Leaves the picture alone while it shows the same already. That saves
    /// WARP a few milliseconds per frame.
    unsafe fn draw(
        &mut self,
        context: &ID3D11DeviceContext,
        rt: &ID2D1RenderTarget,
        drawing: &Drawn<Shape>,
        camera: &Camera,
        area: Rect,
    ) -> Result<()> {
        let [a, b, c, d, e, f] = transform(drawing.size, camera);
        let pixels = |v: f64| (v * self.scale) as f32;
        let back = color(BACKGROUND);
        let [width, height] = self.size.map(|v| v as f32);
        let content = Content {
            shape: drawing.shape.id,
            runs: drawing.runs.to_vec(),
            view: View {
                abcd: [a, b, c, d].map(pixels),
                ef: [e + area.x0, f + area.y0].map(pixels),
                size: [width, height],
                background: [back.r, back.g, back.b],
                opacity: 1.,
            },
            area: RECT {
                left: pixels(area.x0).floor().max(0.) as i32,
                top: pixels(area.y0).floor().max(0.) as i32,
                right: pixels(area.x1).ceil() as i32,
                bottom: pixels(area.y1).ceil() as i32,
            },
        };
        if self.content.as_ref() == Some(&content) {
            return Ok(());
        }
        // Another view in this frame may still wait for the old picture.
        rt.Flush(None, None)?;
        // Direct2D draws with the same context.
        context.ClearState();
        context.IASetInputLayout(&self.layout);
        context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        context.IASetVertexBuffers(
            0,
            1,
            Some(&Some(drawing.shape.corners.clone())),
            Some(&(size_of::<Corner>() as u32)),
            Some(&0),
        );
        context.IASetIndexBuffer(&drawing.shape.indices, DXGI_FORMAT_R32_UINT, 0);
        context.VSSetShader(&self.corner, None);
        context.VSSetConstantBuffers(0, Some(&[Some(self.view.clone())]));
        context.RSSetState(&self.raster);
        context.RSSetViewports(Some(&[D3D11_VIEWPORT {
            Width: width,
            Height: height,
            MaxDepth: 1.,
            ..Default::default()
        }]));
        context.RSSetScissorRects(Some(&[content.area]));
        context.PSSetShader(&self.pixel, None);
        context.OMSetBlendState(&self.blend, None, u32::MAX);
        context.OMSetRenderTargets(Some(&[Some(self.target.clone())]), None);
        context.ClearRenderTargetView(&self.target, &[back.r, back.g, back.b, 1.]);
        let mut opacity = None;
        for run in &content.runs {
            if opacity != Some(run.opacity) {
                opacity = Some(run.opacity);
                let view = View {
                    opacity: run.opacity,
                    ..content.view
                };
                context.UpdateSubresource(
                    &self.view,
                    0,
                    None,
                    std::ptr::from_ref(&view).cast(),
                    0,
                    0,
                );
            }
            context.DrawIndexed(run.indices.len() as u32, run.indices.start, 0);
        }
        if let Some(samples) = &self.samples {
            context.ResolveSubresource(&self.picture, 0, samples, 0, FORMAT);
        }
        context.ClearState();
        self.content = Some(content);
        Ok(())
    }
}

impl Device {
    pub fn upload_mesh(&self, mesh: &Mesh) -> Result<Shape> {
        static UPLOADS: AtomicU64 = AtomicU64::new(0);
        Ok(Shape {
            id: UPLOADS.fetch_add(1, Ordering::Relaxed),
            corners: self.buffer(&mesh.corners, D3D11_BIND_VERTEX_BUFFER)?,
            indices: self.buffer(&mesh.indices, D3D11_BIND_INDEX_BUFFER)?,
        })
    }

    fn buffer<T: Copy>(&self, items: &[T], kind: D3D11_BIND_FLAG) -> Result<ID3D11Buffer> {
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: u32::try_from(std::mem::size_of_val(items))?,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: kind.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: items.as_ptr().cast(),
            ..Default::default()
        };
        let mut buffer = None;
        // The call copies the items before it returns.
        unsafe {
            self.d3d
                .CreateBuffer(&desc, Some(&data), Some(&mut buffer))?
        };
        Ok(buffer.unwrap())
    }

    /// Cover an area of the window with a drawing.
    pub(super) fn drawing(
        &mut self,
        drawing: &Drawn<Shape>,
        camera: &Camera,
        area: Rect,
    ) -> Result<()> {
        self.push_clip(area);
        unsafe {
            self.map
                .draw(&self.context, &self.rt, drawing, camera, area)?;
            self.rt.DrawBitmap(
                &self.map.bitmap,
                None,
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
            );
        }
        self.pop_clip();
        Ok(())
    }
}
