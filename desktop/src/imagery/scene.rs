//! Viewport-driven rasterization. A worker belongs to a single map and floor.
//! Dropping its receiver discards late results after a map or device change.
use super::{
    tiles::{Cache, Grid, Tile},
    vector::{raster, Drawing, Indoors, TILE_SIZE},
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

/// The bounds on the map of the building the player is in.
fn building(view: &MapView, hit: Option<&Indoors>) -> Option<Rect> {
    let camera = view.camera().filter(|c| c.use_svg)?;
    let (p, r) = (view.player_map()?, camera.svg_rect);
    let (w, h) = (r.width(), r.height());
    let at = Point::new((p.x - r.x0) / w, (p.y - r.y0) / h);
    let b = hit?.around(at, view.drawn_floor())?;
    Some(Rect::new(
        r.x0 + b.x0 * w,
        r.y0 + b.y0 * h,
        r.x0 + b.x1 * w,
        r.y0 + b.y1 * h,
    ))
}

/// Retain just the building paths while in the tray. Entering
/// and leaving a building can be independent, so sampling only on restore
/// would lose a crossing that happened entirely while hidden.
pub enum TrayBuildings {
    Loading(mpsc::Receiver<Option<Indoors>>),
    Ready(Option<Indoors>),
}

impl TrayBuildings {
    /// A startup in the tray may never have created a graphics device.
    /// Resolve vector fills once, off the UI thread, without rendering tiles.
    pub fn load(bundle: &Value) -> Self {
        let Some(svg) = bundle["svg"].as_str() else {
            return Self::Ready(None);
        };
        let svg = svg.to_owned();
        let def = bundle["def"].clone();
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let hit = Drawing::parse(&svg, &def).and_then(|drawing| {
                let tree = drawing.render_tree(&[]).ok()?;
                Some(drawing.indoors(&tree))
            });
            let _ = send.send(hit);
        });
        Self::Loading(receive)
    }

    /// The building the player is in, once the drawing has been read.
    pub fn sample(&mut self, view: &MapView) -> Option<Option<Rect>> {
        let hit = match self {
            Self::Ready(hit) => return Some(building(view, hit.as_ref())),
            Self::Loading(receiver) => match receiver.try_recv() {
                Ok(hit) => hit,
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => None,
            },
        };
        let sample = building(view, hit.as_ref());
        *self = Self::Ready(hit);
        Some(sample)
    }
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

    pub fn building(&self, view: &MapView) -> Option<Rect> {
        building(view, self.hit.as_ref())
    }

    pub fn take_buildings(&mut self) -> Option<TrayBuildings> {
        self.hit.take().map(|hit| TrayBuildings::Ready(Some(hit)))
    }

    pub fn clear(&mut self) {
        self.reset_layers(false);
    }

    fn reset_layers(&mut self, keep_base: bool) {
        // Discard the old receiver even when keeping satellite bitmaps.
        // Its last reply may contain a different floor at the same tile key.
        self.worker = None;
        self.floors = None;
        self.hit = None;
        self.draw.clear();
        if keep_base {
            self.bitmaps.retain(|key, _| key.0 == Layer::Base);
            self.caps[1] = None;
        } else {
            self.bitmaps.clear();
            self.caps = [None, None];
        }
    }

    pub fn ready(&self) -> bool {
        self.worker.as_ref().is_none_or(|w| !w.busy)
    }

    /// An expired zoom cap can switch to cached tiles without starting a worker.
    pub fn retry_due(&self, now: i64) -> bool {
        self.caps.iter().flatten().any(|&(_, retry)| now >= retry)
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
        let groups = self
            .drawing
            .iter()
            .flat_map(|d| d.groups.iter())
            .map(|(id, keep)| (id.as_str(), keep.as_deref()))
            .collect::<Vec<_>>();
        let layers = if camera.use_svg && self.drawing.is_none() {
            view.tile_layers()
        } else {
            view.layers(&groups)
        };
        let keep_base = layers.base_tiles.is_some()
            && self
                .floors
                .as_ref()
                .is_some_and(|(_, _, old)| old.base_tiles == layers.base_tiles);
        self.reset_layers(keep_base);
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
        if layer == Layer::Overview && bitmap.is_none() {
            // XML may be well-formed but lack a usable SVG viewport.
            self.drawing = None;
            self.clear();
        } else {
            self.bitmaps.insert(reply.key, bitmap);
        }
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
        if self.floors.is_none() {
            self.set_layers(view, camera);
        }
        let layers = &self.floors.as_ref().unwrap().2;
        let visible = camera.visible_rect();
        let scale = camera.scale * dpi;
        self.draw.clear();
        let mut next = None;
        let mut pending_vectors = Vec::new();
        if camera.use_svg && self.drawing.is_some() {
            let bounds = camera.svg_rect;
            let mut z = DRAWING_GRID.zoom(scale);
            // Keep a viewport of drawing tiles resident, even on large displays.
            let mut cells = loop {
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
            clip_corners(&mut cells, camera, z);
            if !self.bitmaps.contains_key(&OVERVIEW) {
                next = Some(OVERVIEW);
            }
            if let Some(&tile) = cells
                .iter()
                .find(|&&t| !self.bitmaps.contains_key(&Key(Layer::Vector, t)))
            {
                // Both images contain the dimmed ground. Painting even one
                // detail tile over the overview would brighten that cell.
                next.get_or_insert(Key(Layer::Vector, tile));
                pending_vectors = cells;
                self.draw.push(Placement {
                    key: OVERVIEW,
                    rect: bounds,
                    opacity: 1.,
                });
            } else {
                self.draw.extend(cells.into_iter().map(|tile| Placement {
                    key: Key(Layer::Vector, tile),
                    rect: region(tile, &DRAWING_GRID),
                    opacity: 1.,
                }));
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
        self.trim_cache(
            camera.use_svg && layers.floor_tiles.is_none(),
            &pending_vectors,
        );
        let worker = self.worker.as_mut().unwrap();
        if let Some(key) = next.filter(|_| !worker.busy) {
            worker.busy = worker.request.send(key).is_ok();
        }
        Ok(())
    }

    fn trim_cache(&mut self, vector_only: bool, pending_vectors: &[Tile]) {
        // Keep recently loaded neighbors during zoom animation. Evict just
        // the oldest surplus, never the active viewport. Eight spare vector
        // tiles cost 2 MiB. Keep downloaded imagery's existing retry policy.
        let spare = if vector_only { 8 } else { 12 };
        let mut excess = self
            .bitmaps
            .len()
            .saturating_sub(self.draw.len() + pending_vectors.len() + spare);
        if excess != 0 {
            self.bitmaps.retain(|key, _| {
                if (vector_only && excess == 0)
                    || *key == OVERVIEW
                    || (key.0 == Layer::Vector && pending_vectors.contains(&key.1))
                    || self.draw.iter().any(|p| p.key == *key)
                {
                    true
                } else {
                    excess = excess.saturating_sub(1);
                    false
                }
            });
        }
    }
}

fn clip_corners(cells: &mut Vec<Tile>, camera: &Camera, z: i32) {
    if camera.theta == 0. {
        return;
    }
    // visible_rect checked the two map axes. Also check each square's
    // screen projection, allowing a pixel for Direct2D's float transform.
    let (s, c) = camera.theta.sin_cos();
    let half = (s.abs() + c.abs()) * DRAWING_GRID.size * camera.scale / (2. * 2f64.powi(z)) + 1.;
    // Keep the bottom edge under the translucent hint below camera.height.
    cells.retain(|&t| {
        let p = camera.to_screen(region(t, &DRAWING_GRID).center());
        p.x >= -half && p.x <= camera.width + half && p.y >= -half
    });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imagery::Downloads;
    use serde_json::json;

    fn cache() -> Cache {
        Cache {
            dir: Default::default(),
            downloads: Downloads::default(),
        }
    }

    #[test]
    fn a_crossing_in_the_tray_keeps_one_way_zoom_without_rendering() {
        let bundle = json!({
            "key":"city",
            "def":{"bounds":[[-128,-128],[128,128]], "svgLayer":"ground"},
            "svg":r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
                <g id="ground" class="building"><rect x="108" y="108" width="40" height="40"/></g>
            </svg>"#
        });
        let mut view = MapView::default();
        view.resize(320., 320.);
        view.sync(
            &json!({
                "map":{"key":"city","detectedKey":"city"}, "bundle":bundle,
                "settings":{"raidView":160,"indoorZoom":true,"outdoorZoom":false,"follow":true},
                "raid":{"key":"city","startT":1}, "player":{"x":70,"z":0,"t":2}
            }),
            2,
        );
        assert!(view.watching_buildings());
        assert_eq!(view.ppm(), 2.);
        let mut tray = TrayBuildings::load(&bundle);
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while tray.sample(&view).is_none() {
            assert!(
                std::time::Instant::now() < limit,
                "tray building data timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for (i, x) in [0., 0., 0., 70., 70., 70.].into_iter().enumerate() {
            view.live_position(x, 0., 1.);
            let hit = tray.sample(&view).unwrap();
            let house = (x == 0.).then_some(Rect::new(-20., -20., 20., 20.));
            assert_eq!(hit, house);
            // The way out only moves the view from the building to the player.
            let moved = view.indoor_check(hit, 500 + i as i64 * 500);
            assert_eq!(moved, i == 2 || i == 5);
        }
        let first = view.frame(4000, false, None, |_, _| 20.);
        assert!(!first.hud.indoor);
        assert!((first.hud.span - 48.).abs() < 1e-8);
        assert!((view.ppm() - 320. / 48.).abs() < 1e-8);
    }

    #[test]
    fn idle_layers_can_change_at_the_first_tile_retry() {
        let mut scene = Scene::<()>::new(&Value::Null, cache(), Arc::new(|| {}));
        assert!(!scene.retry_due(1000));
        scene.caps = [Some((1, 2000)), Some((2, 1000))];
        assert!(scene.ready());
        assert!(!scene.retry_due(999));
        assert!(scene.retry_due(1000));
        scene.caps[1] = None;
        assert!(!scene.retry_due(1000));
        assert!(scene.retry_due(2000));
    }

    #[test]
    fn dimmed_floor_draws_once_while_panning_into_uncached_cells() {
        let bundle = json!({
            "def":{"bounds":[[0,0],[1280,-1024]],"svgLayer":"ground",
                "layers":[{"name":"Second","svgLayer":"up"}]},
            "svg":r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 1024">
                <g id="ground"><rect width="1280" height="1024" fill="red"/></g>
                <g id="up"/></svg>"#
        });
        let mut view = MapView::default();
        view.resize(1024., 1024.);
        view.sync(&json!({"map":{"key":"city"},"bundle":bundle}), 0);
        view.set_floor(0, false);
        let mut camera = view.camera().unwrap();
        camera.scale = 1.;
        let (wake, ready) = mpsc::channel();
        let mut scene = Scene::new(
            &bundle,
            cache(),
            Arc::new(move || {
                let _ = wake.send(());
            }),
        );
        // More than the cache's spare tile budget must finish even while
        // the overview is the only visible bitmap.
        for (center, requests, tiles) in [(512., 17, 16), (513., 4, 20)] {
            camera.center = Point::new(center, 512.);
            for step in 0..=requests {
                scene
                    .update(&view, &camera, 1., 0, |p| Ok::<_, ()>(p.bgra[3]))
                    .unwrap();
                if center == 513. || step != 0 {
                    let mut ground = scene
                        .images()
                        .filter(|(_, r, _)| r.contains(Point::new(32., 32.)));
                    let (alpha, _, opacity) = ground.next().unwrap();
                    assert_eq!((*alpha, opacity), (115, 1.));
                    assert!(
                        ground.next().is_none(),
                        "ground painted twice at step {step}"
                    );
                    assert_eq!(
                        scene.images().count(),
                        if step == requests { tiles } else { 1 }
                    );
                }
                if step != requests {
                    ready
                        .recv_timeout(std::time::Duration::from_secs(10))
                        .unwrap();
                }
            }
            assert!(scene.ready());
        }
    }

    #[test]
    fn satellite_floor_switch_reuses_base_and_discards_late_overlay() {
        let mut bundle = json!({"def":{"bounds":[[0,0],[256,-256]],"tilePath":"base",
            "layers":[{"name":"Upper","tilePath":"upper"},{"name":"Lower","tilePath":"lower"}]}});
        let mut view = MapView::default();
        view.resize(200., 200.);
        view.sync(&json!({"map":{"key":"city"},"bundle":bundle}), 0);
        let (wake, ready) = mpsc::channel();
        let mut scene = Scene::new(
            &bundle,
            cache(),
            Arc::new(move || {
                let _ = wake.send(());
            }),
        );
        let tile = Tile { z: 0, x: 0, y: 0 };
        let base = Key(Layer::Base, tile);
        let overlay = Key(Layer::Floor, tile);
        scene.set_layers(&view, &view.camera().unwrap());
        scene.bitmaps.insert(base, Some("base"));
        scene.caps[0] = Some((0, 1000));
        let update = |s: &mut Scene<&str>, v: &MapView| {
            s.update(v, &v.camera().unwrap(), 1., 0, |_| {
                Ok::<_, ()>("unexpected upload")
            })
            .unwrap();
        };
        view.set_floor(0, false);
        update(&mut scene, &view);
        assert_eq!(
            scene.images().map(|(b, _, a)| (*b, a)).collect::<Vec<_>>(),
            [("base", 0.45)]
        );
        // Unsupported local template fails without network access. Switch
        // before consuming the reply, so its failure cannot cap the new floor.
        ready
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        view.set_floor(1, false);
        update(&mut scene, &view);
        assert_eq!(scene.caps, [Some((0, 1000)), None]);
        assert!(!scene.bitmaps.contains_key(&overlay));
        ready
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        update(&mut scene, &view);
        assert!(scene.caps[1].is_some());
        view.set_floor(-1, false);
        update(&mut scene, &view);
        assert!(scene.ready());
        assert_eq!(scene.caps, [Some((0, 1000)), None]);
        assert_eq!(
            scene.images().map(|(b, _, a)| (*b, a)).collect::<Vec<_>>(),
            [("base", 1.)]
        );
        bundle["def"]["tilePath"] = json!("changed");
        view.sync(&json!({"map":{"key":"city"},"bundle":bundle}), 1);
        view.set_floor(0, false);
        scene.set_layers(&view, &view.camera().unwrap());
        assert!(scene.bitmaps.is_empty());
        assert_eq!(scene.caps, [None, None]);
    }

    #[test]
    fn malformed_drawing_falls_back_to_saved_satellite_tiles() {
        let dir = std::env::temp_dir().join(format!("mm-tile-fallback-{}", std::process::id()));
        let file = dir.join("tiles/assets.tarkov.dev/map/0/0/0.png");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([120, 140, 200, 255]))
            .save(file)
            .unwrap();
        for svg in [
            "<svg><path",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="0" height="0"/>"#,
        ] {
            let bundle = json!({"key":"test","svg":svg,"def":{"bounds":[[0,0],[256,-256]],"tilePath":"https://assets.tarkov.dev/map/{z}/{x}/{y}.png"}});
            let mut view = MapView::default();
            view.resize(256., 256.);
            view.sync(&json!({"map":{"key":"test"},"bundle":bundle}), 0);
            let mut scene = Scene::new(
                &bundle,
                Cache {
                    dir: dir.clone(),
                    ..cache()
                },
                Arc::new(|| {}),
            );
            let camera = view.camera().unwrap();
            for _ in 0..1000 {
                scene.update(&view, &camera, 1., 0, Ok::<_, ()>).unwrap();
                if scene.ready() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert!(scene.ready());
            assert_eq!(
                &scene.images().next().unwrap().0.bgra[..4],
                &[200, 140, 120, 255]
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rotated_corners_can_be_skipped_without_losing_any_screen_pixel() {
        let mut view = MapView::default();
        view.resize(343., 277.);
        view.sync(
            &json!({"map":{"key":"city"},"bundle":{"def":{"bounds":[[-2000,-2000],[2000,2000]]}}}),
            0,
        );
        let mut camera = view.camera().unwrap();
        camera.center = Point::new(-256.25, -127.75);
        let mut culled = 0;
        for angle in [0_f64, 15., 45., 89., 134., 232.] {
            camera.theta = angle.to_radians();
            for z in [-1, 0, 1, 3] {
                camera.scale = 0.75 * 2f64.powi(z);
                let bounds = intersection(camera.visible_rect(), camera.svg_rect);
                let mut cells = DRAWING_GRID.visible(z, bounds, VISIBLE_LIMIT).unwrap();
                let before = cells.len();
                clip_corners(&mut cells, &camera, z);
                culled += before - cells.len();
                let span = DRAWING_GRID.size / 2f64.powi(z);
                for y in 0..camera.height as i32 {
                    for x in 0..camera.width as i32 {
                        let point = camera.to_map(Point::new(x as f64 + 0.5, y as f64 + 0.5));
                        let cell = Tile {
                            z,
                            x: (point.x / span).floor() as i32,
                            y: (point.y / span).floor() as i32,
                        };
                        assert!(cells.contains(&cell), "{cell:?} at {angle} degrees");
                    }
                }
            }
        }
        assert!(culled > 0);
    }

    #[test]
    fn one_eviction_keeps_the_overview_visible_tile_and_recent_zoom() {
        let mut scene = Scene::new(&Value::Null, cache(), Arc::new(|| {}));
        let key = |x| {
            Key(
                Layer::Vector,
                Tile {
                    x,
                    y: -3,
                    z: if x == 0 { 3 } else { 4 },
                },
            )
        };
        scene.bitmaps.insert(OVERVIEW, Some(-1));
        for x in 0..9 {
            scene.bitmaps.insert(key(x), Some(x));
        }
        scene.draw.push(Placement {
            key: key(0),
            rect: Rect::default(),
            opacity: 1.,
        });
        scene.trim_cache(true, &[]);
        assert_eq!(scene.bitmaps.len(), 9);
        assert!(!scene.bitmaps.contains_key(&key(1)));
        assert!(scene.bitmaps.contains_key(&OVERVIEW));
        assert_eq!(scene.images().next().unwrap().0, &0);
        scene.draw[0].key = key(8);
        assert_eq!(scene.images().next().unwrap().0, &8);

        // During a pan, the oldest tile can still be part of the new viewport.
        scene.draw[0].key = OVERVIEW;
        scene.bitmaps.insert(key(9), Some(9));
        scene.bitmaps.insert(key(10), Some(10));
        scene.bitmaps.insert(key(11), Some(11));
        let visible = key(0).1;
        scene.trim_cache(true, &[visible, Tile { x: 1, ..visible }]);
        assert!(scene.bitmaps.contains_key(&key(0)));
        assert!(!scene.bitmaps.contains_key(&key(2)));
    }

    #[test]
    fn floor_and_map_changes_discard_pending_rasters_and_indoor_shapes() {
        let bundle = json!({
            "def":{"bounds":[[-128,-128],[128,128]],"svgLayer":"ground",
                "layers":[{"name":"Upper","svgLayer":"up"}]},
            "svg":r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
                <g id="ground" class="building"><rect width="256" height="256" fill="red"/></g>
                <g id="up"><rect width="256" height="256" fill="blue"/></g></svg>"#
        });
        let mut view = MapView::default();
        view.resize(192., 192.);
        view.sync(&json!({"map":{"key":"city","detectedKey":"city"},"bundle":bundle,"player":{"x":0,"z":0}}), 0);
        let (wake, ready) = mpsc::channel();
        let notify: Wake = Arc::new(move || {
            let _ = wake.send(());
        });
        let mut scene = Scene::new(&bundle, cache(), notify.clone());
        let update = |scene: &mut Scene<[u8; 4]>, view: &MapView| {
            scene
                .update(view, &view.camera().unwrap(), 1., 0, |p| {
                    let offset = ((p.width * p.height / 2 + p.width / 2) * 4) as usize;
                    Ok::<_, ()>(p.bgra[offset..offset + 4].try_into().unwrap())
                })
                .unwrap();
        };
        let wait = || {
            ready
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
        };
        update(&mut scene, &view);
        wait();
        update(&mut scene, &view);
        assert!(scene.building(&view).is_some());
        assert_eq!(scene.images().next().unwrap().0, &[0, 0, 255, 255]);
        let mut tray = scene.take_buildings().unwrap();
        assert!(tray.sample(&view).unwrap().is_some());
        assert!(scene.take_buildings().is_none());
        wait(); // Ground tile is queued when the user changes floor.
        view.set_floor(0, false);
        update(&mut scene, &view);
        assert!(scene.images().next().is_none());
        assert!(scene.building(&view).is_none());
        wait();
        update(&mut scene, &view);
        assert_eq!(scene.images().next().unwrap().0, &[255, 0, 0, 255]);
        wait();
        // The display replaces the scene when the map changes. Reuse tile
        // coordinates to expose any stale worker replies or cached bitmaps.
        let next = json!({
            "def":{"bounds":[[-128,-128],[128,128]]},
            "svg":r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
                <rect width="256" height="256" fill="lime"/></svg>"#
        });
        view.sync(&json!({"map":{"key":"park","detectedKey":"park"},"bundle":next,"player":{"x":0,"z":0}}), 1);
        scene = Scene::new(&next, cache(), notify);
        update(&mut scene, &view);
        assert!(scene.images().next().is_none());
        wait();
        update(&mut scene, &view);
        assert_eq!(scene.images().next().unwrap().0, &[0, 255, 0, 255]);
        assert!(scene.building(&view).is_none());
        scene.clear();
        assert!(scene.ready() && scene.images().next().is_none());
        assert!(scene.building(&view).is_none());
    }
}
