//! Viewport-driven rasterization. A worker belongs to a single map and floor.
//! Dropping its receiver discards late results after a map or device change.
use super::{
    tiles::{Cache, Grid, Tile},
    vector::{raster, Drawing, Indoors},
    Pixels,
};
use crate::layout::{Camera, Layers, MapView, Point, Projection, Rect};
use indexmap::IndexMap;
use serde_json::Value;
use std::sync::{mpsc, Arc};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Layer {
    Overview,
    Vector,
    Base,
    Floor,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Key(Layer, Tile);
const OVERVIEW: Key = Key(Layer::Overview, Tile { z: 0, x: 0, y: 0 });
const TILE_SIZE: u32 = 256;
const DRAWING_GRID: Grid = Grid {
    size: TILE_SIZE as f64,
    min: -8,
    max: 16,
};
const VISIBLE_LIMIT: usize = 400;
pub type Wake = Arc<dyn Fn() + Send + Sync>;

struct Reply {
    key: Key,
    pixels: Result<Option<Pixels>, String>,
    hit: Option<Indoors>,
}

struct Rasterizer {
    request: mpsc::Sender<Key>,
    results: mpsc::Receiver<Reply>,
    busy: bool,
}

fn overview(extent: Rect) -> [u32; 2] {
    let factor = 768. / extent.width().max(extent.height());
    [extent.width(), extent.height()].map(|s| (factor * s).round().max(1.) as u32)
}

impl Rasterizer {
    fn start(
        cache: Cache,
        drawing: Option<Arc<Drawing>>,
        layers: Layers,
        svg: Rect,
        wake: Wake,
    ) -> Self {
        let (request, job) = mpsc::channel::<Key>();
        let (done, results) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let tree = drawing
                .as_ref()
                .and_then(|d| d.render_tree(&layers.groups).ok());
            let mut hit = drawing
                .as_ref()
                .zip(tree.as_ref())
                .map(|(d, t)| d.indoors(t));
            while let Ok(key @ Key(layer, tile)) = job.recv() {
                let pixels = match layer {
                    Layer::Overview | Layer::Vector => Ok(tree.as_ref().and_then(|t| {
                        if layer == Layer::Overview {
                            let size = overview(svg);
                            raster(t, size, size.map(f64::from), [0.; 2])
                        } else {
                            let scale = 2f64.powi(tile.z);
                            let [x, y, ..] = tile.region(DRAWING_GRID.size);
                            raster(
                                t,
                                [TILE_SIZE; 2],
                                [svg.width() * scale, svg.height() * scale],
                                [(x - svg.x0) * scale, (y - svg.y0) * scale],
                            )
                        }
                    })),
                    Layer::Base | Layer::Floor => {
                        let tpl = if layer == Layer::Base {
                            &layers.base_tiles
                        } else {
                            &layers.floor_tiles
                        };
                        tpl.as_ref()
                            .map(|u| cache.load(&tile.url(u)))
                            .unwrap_or(Ok(None))
                    }
                };
                if done
                    .send(Reply {
                        key,
                        pixels,
                        hit: hit.take(),
                    })
                    .is_err()
                {
                    break;
                }
                wake();
            }
        });
        Self {
            request,
            results,
            busy: false,
        }
    }
}

struct Placement {
    key: Key,
    rect: Rect,
    opacity: f32,
}

pub struct Scene<B> {
    cache: Cache,
    grid: Grid,
    wake: Wake,
    drawing: Option<Arc<Drawing>>,
    floors: Option<(i32, bool, Layers)>,
    worker: Option<Rasterizer>,
    hit: Option<Indoors>,
    // Only the GPU bitmap survives the upload, never a second full CPU copy.
    bitmaps: IndexMap<Key, Option<B>>,
    draw: Vec<Placement>,
    caps: [Option<(i32, i64)>; 2],
}

impl<B> Scene<B> {
    pub fn new(bundle: &Value, cache: Cache, wake: Wake) -> Self {
        let drawing = bundle["svg"]
            .as_str()
            .and_then(|s| Drawing::parse(s, &bundle["def"]))
            .map(Arc::new);
        Self {
            cache,
            grid: Grid::new(&bundle["def"]),
            wake,
            drawing,
            floors: None,
            worker: None,
            hit: None,
            bitmaps: IndexMap::new(),
            draw: vec![],
            caps: [None, None],
        }
    }

    pub fn inside(&self, view: &MapView) -> bool {
        let (Some(camera), Some(p), Some(hit)) = (view.camera(), view.player_map(), &self.hit)
        else {
            return false;
        };
        let r = camera.svg_rect;
        camera.use_svg && hit.contains((p.x - r.x0) / r.width(), (p.y - r.y0) / r.height())
    }

    pub fn clear(&mut self) {
        self.worker = None;
        self.floors = None;
        self.hit = None;
        self.draw.clear();
        self.bitmaps.clear();
        self.caps = [None, None];
    }

    pub fn ready(&self) -> bool {
        self.worker.as_ref().is_none_or(|w| !w.busy)
    }

    pub fn images(&self) -> impl Iterator<Item = (&B, Rect, f32)> {
        self.draw
            .iter()
            .filter_map(|p| Some((self.bitmaps.get(&p.key)?.as_ref()?, p.rect, p.opacity)))
    }

    fn set_layers(&mut self, view: &MapView, camera: &Camera) {
        if self
            .floors
            .as_ref()
            .is_some_and(|(floor, svg, _)| *floor == camera.floor && *svg == camera.use_svg)
        {
            return;
        }
        self.clear();
        let groups = self
            .drawing
            .iter()
            .flat_map(|d| d.groups.iter())
            .map(|(id, keep)| (id.as_str(), keep.as_deref()))
            .collect::<Vec<_>>();
        let layers = view.layers(&groups);
        let source = if camera.use_svg {
            self.drawing.clone()
        } else {
            None
        };
        self.worker = Some(Rasterizer::start(
            self.cache.clone(),
            source,
            layers.clone(),
            camera.svg_rect,
            self.wake.clone(),
        ));
        self.floors = Some((camera.floor, camera.use_svg, layers));
    }

    fn receive<E>(
        &mut self,
        now: i64,
        upload: impl FnOnce(Pixels) -> Result<B, E>,
    ) -> Result<(), E> {
        let Some(worker) = self.worker.as_mut() else {
            return Ok(());
        };
        let Ok(reply) = worker.results.try_recv() else {
            return Ok(());
        };
        worker.busy = false;
        if reply.hit.is_some() {
            self.hit = reply.hit;
        }
        let Key(layer, tile) = reply.key;
        let bitmap = match reply.pixels {
            Ok(pixels) => pixels.map(upload).transpose()?,
            Err(_) => {
                if matches!(layer, Layer::Base | Layer::Floor) {
                    let i = usize::from(layer == Layer::Floor);
                    self.caps[i] = Some((tile.z - 1, now + 120_000));
                }
                None
            }
        };
        self.bitmaps.insert(reply.key, bitmap);
        Ok(())
    }

    pub fn update<E>(
        &mut self,
        view: &MapView,
        camera: &Camera,
        dpi: f64,
        now: i64,
        upload: impl FnOnce(Pixels) -> Result<B, E>,
    ) -> Result<(), E> {
        self.set_layers(view, camera);
        self.receive(now, upload)?;
        let layers = &self.floors.as_ref().unwrap().2;
        let visible = camera.visible_rect();
        let scale = camera.scale * dpi;
        self.draw.clear();
        let mut next = None;
        if camera.use_svg && self.drawing.is_some() {
            let bounds = camera.svg_rect;
            let mut z = DRAWING_GRID.zoom(scale);
            // Keep a viewport of drawing tiles resident, even on large displays.
            let cells = loop {
                if let Some(tiles) =
                    DRAWING_GRID.visible(z, intersection(visible, bounds), VISIBLE_LIMIT)
                {
                    break tiles;
                }
                if z <= DRAWING_GRID.min {
                    break vec![];
                }
                z -= 1;
            };
            if !self.bitmaps.contains_key(&OVERVIEW) {
                next = Some(OVERVIEW);
            }
            if cells
                .iter()
                .any(|&t| !self.bitmaps.contains_key(&Key(Layer::Vector, t)))
            {
                self.draw.push(Placement {
                    key: OVERVIEW,
                    rect: bounds,
                    opacity: 1.,
                });
            }
            for tile in cells {
                let key = Key(Layer::Vector, tile);
                if !self.bitmaps.contains_key(&key) {
                    next.get_or_insert(key);
                }
                self.draw.push(Placement {
                    key,
                    rect: region(tile, &DRAWING_GRID),
                    opacity: 1.,
                });
            }
        }
        for (i, (layer, enabled)) in [
            (Layer::Base, layers.base_tiles.is_some()),
            (Layer::Floor, layers.floor_tiles.is_some()),
        ]
        .into_iter()
        .enumerate()
        {
            if !enabled {
                continue;
            }
            let mut z = self.grid.zoom(scale);
            if let Some((cap, retry)) = self.caps[i] {
                if now >= retry {
                    self.caps[i] = None;
                    self.bitmaps.retain(|k, b| k.0 != layer || b.is_some());
                } else {
                    z = z.min(cap).max(self.grid.min);
                }
            }
            let bounds = intersection(visible, camera.map_rect);
            let Some(cells) = self.grid.visible(z, bounds, VISIBLE_LIMIT) else {
                continue;
            };
            let opacity = if i == 0 && layers.dim_base { 0.45 } else { 1. };
            if cells
                .iter()
                .any(|&t| !self.bitmaps.contains_key(&Key(layer, t)))
            {
                // Keep the last complete level visible until its replacement arrives.
                for (key, b) in &self.bitmaps {
                    if key.0 == layer && key.1.z != z && b.is_some() {
                        let rect = region(key.1, &self.grid);
                        if visible.overlaps(rect) {
                            self.draw.push(Placement {
                                key: *key,
                                rect,
                                opacity,
                            });
                        }
                    }
                }
            }
            for tile in cells {
                let key = Key(layer, tile);
                if !self.bitmaps.contains_key(&key) {
                    next.get_or_insert(key);
                }
                self.draw.push(Placement {
                    key,
                    rect: region(tile, &self.grid),
                    opacity,
                });
            }
        }
        if self.bitmaps.len() > self.draw.len() + 12 {
            self.bitmaps
                .retain(|key, _| *key == OVERVIEW || self.draw.iter().any(|p| p.key == *key));
        }
        let worker = self.worker.as_mut().unwrap();
        if let Some(key) = next.filter(|_| !worker.busy) {
            worker.busy = worker.request.send(key).is_ok();
        }
        Ok(())
    }
}

fn region(tile: Tile, grid: &Grid) -> Rect {
    let [x0, y0, x1, y1] = tile.region(grid.size);
    Rect::new(x0, y0, x1, y1)
}

fn intersection(a: Rect, b: Rect) -> [f64; 4] {
    [
        a.x0.max(b.x0),
        a.y0.max(b.y0),
        a.x1.min(b.x1),
        a.y1.min(b.y1),
    ]
}

/// The same 350-tile budget per template as the existing offline cache.
pub fn offline_jobs(defs: &[Value]) -> Vec<(String, Vec<Tile>)> {
    let mut jobs = Vec::new();
    for def in defs {
        if def["svgPath"].as_str().is_some_and(|s| !s.is_empty()) || !def["tilePath"].is_string() {
            continue;
        }
        let point = |i: usize| -> Option<Point> {
            let v = &def["bounds"][i];
            Some(Point::new(v[0].as_f64()?, v[1].as_f64()?))
        };
        let (Some(a), Some(b)) = (point(0), point(1)) else {
            continue;
        };
        let rect = Projection::new(def).rect_of(Rect::new(a.x, a.y, b.x, b.y));
        let tiles = Grid::new(def).offline([rect.x0, rect.y0, rect.x1, rect.y1]);
        for layer in std::iter::once(def).chain(def["layers"].as_array().into_iter().flatten()) {
            if let Some(tpl) = layer["tilePath"].as_str() {
                jobs.push((tpl.to_owned(), tiles.clone()));
            }
        }
    }
    jobs
}
