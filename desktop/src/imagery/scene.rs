//! What the camera sees of a map. A drawing is loaded once, for every floor,
//! turn and zoom. Satellite tiles are loaded for the current view and floor.
//! Dropping a receiver discards late results after a map or device change.
use super::{
    mesh::{transform, visible, Drawn, Mesh, Run},
    tiles::{Cache, Grid, Tile},
    vector::{Drawing, Indoors},
    Pixels,
};
use crate::crash::spawn;
use crate::layout::{Camera, Layers, MapView, Point, Projection, Rect};
use indexmap::IndexMap;
use serde_json::Value;
use std::sync::{mpsc, Arc};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Layer {
    Base,
    Floor,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Key(Layer, Tile);
const VISIBLE_LIMIT: usize = 400;
pub type Wake = Arc<dyn Fn() + Send + Sync>;

struct Reply {
    key: Key,
    pixels: Result<Option<Pixels>, String>,
}

/// Loads the tiles of one floor.
struct TileLoader {
    request: mpsc::Sender<Key>,
    results: mpsc::Receiver<Reply>,
    busy: bool,
}

impl TileLoader {
    fn start(cache: Cache, layers: Layers, wake: Wake) -> Self {
        let (request, job) = mpsc::channel::<Key>();
        let (done, results) = mpsc::sync_channel(1);
        spawn("map tiles", move || {
            while let Ok(key @ Key(layer, tile)) = job.recv() {
                let tpl = if layer == Layer::Base {
                    &layers.base_tiles
                } else {
                    &layers.floor_tiles
                };
                let pixels = tpl
                    .as_ref()
                    .map(|u| cache.load(&tile.url(u)))
                    .unwrap_or(Ok(None));
                if done.send(Reply { key, pixels }).is_err() {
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

/// Everything the app needs of a drawing.
struct Loaded {
    groups: Vec<(String, Option<String>)>,
    mesh: Mesh,
    indoors: Indoors,
}

impl Loaded {
    /// None if this is not an SVG, or one without a usable size.
    fn read(svg: &str, def: &Value) -> Option<Self> {
        let drawing = Drawing::parse(svg, def)?;
        let tree = drawing.tree().ok()?;
        Some(Self {
            mesh: drawing.mesh(&tree),
            indoors: drawing.indoors(&tree),
            groups: drawing.groups,
        })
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
    /// Read the shapes of the buildings once, off the UI thread.
    pub fn load(bundle: &Value) -> Self {
        let Some(svg) = bundle["svg"].as_str() else {
            return Self::Ready(None);
        };
        let svg = svg.to_owned();
        let def = bundle["def"].clone();
        let (send, receive) = mpsc::channel();
        spawn("buildings", move || {
            let hit = Drawing::parse(&svg, &def).and_then(|drawing| {
                let tree = drawing.tree().ok()?;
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

pub struct Scene<B, S> {
    cache: Cache,
    grid: Grid,
    wake: Wake,
    /// The SVG and the map definition, until they are loaded.
    source: Option<(String, Value)>,
    loading: Option<mpsc::Receiver<Option<Loaded>>>,
    // Only the device keeps the corners and indices after the upload.
    drawing: Option<Loaded>,
    shape: Option<S>,
    runs: Vec<Run>,
    floors: Option<(i32, bool, Layers)>,
    worker: Option<TileLoader>,
    // Only the GPU bitmap survives the upload, never a second full CPU copy.
    bitmaps: IndexMap<Key, Option<B>>,
    draw: Vec<Placement>,
    caps: [Option<(i32, i64)>; 2],
}

impl<B, S> Scene<B, S> {
    pub fn new(bundle: &Value, cache: Cache, wake: Wake) -> Self {
        let source = bundle["svg"]
            .as_str()
            .map(|svg| (svg.to_owned(), bundle["def"].clone()));
        Self {
            cache,
            grid: Grid::new(&bundle["def"]),
            wake,
            source,
            loading: None,
            drawing: None,
            shape: None,
            runs: vec![],
            floors: None,
            worker: None,
            bitmaps: IndexMap::new(),
            draw: vec![],
            caps: [None, None],
        }
    }

    pub fn building(&self, view: &MapView) -> Option<Rect> {
        building(view, self.drawing.as_ref().map(|d| &d.indoors))
    }

    pub fn take_buildings(self) -> Option<TrayBuildings> {
        Some(TrayBuildings::Ready(Some(self.drawing?.indoors)))
    }

    pub fn ready(&self) -> bool {
        self.loading.is_none() && self.worker.as_ref().is_none_or(|w| !w.busy)
    }

    /// An expired zoom cap can switch to cached tiles without starting a worker.
    pub fn retry_due(&self, now: i64) -> bool {
        self.caps.iter().flatten().any(|&(_, retry)| now >= retry)
    }

    /// The satellite tiles, above the drawing.
    pub fn images(&self) -> impl Iterator<Item = (&B, Rect, f32)> {
        self.draw
            .iter()
            .filter_map(|p| Some((self.bitmaps.get(&p.key)?.as_ref()?, p.rect, p.opacity)))
    }

    /// What the camera sees of the drawing, once that is on the graphics device.
    pub fn drawing(&self) -> Option<Drawn<'_, S>> {
        Some(Drawn {
            shape: self.shape.as_ref().filter(|_| !self.runs.is_empty())?,
            size: self.drawing.as_ref()?.mesh.size,
            runs: &self.runs,
        })
    }

    /// Start to load the drawing when the camera first needs it, and take it in
    /// when it is there.
    fn load<E>(
        &mut self,
        camera: &Camera,
        upload: impl FnOnce(&Mesh) -> Result<S, E>,
    ) -> Result<(), E> {
        if let Some(results) = &self.loading {
            let loaded = match results.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                result => result.ok().flatten(),
            };
            self.loading = None;
            let Some(mut loaded) = loaded else {
                return Ok(());
            };
            let mesh = &mut loaded.mesh;
            if !mesh.indices.is_empty() {
                self.shape = Some(upload(mesh)?);
            }
            (mesh.corners, mesh.indices) = (vec![], vec![]);
            self.drawing = Some(loaded);
        } else if camera.use_svg {
            self.loading = self.source.take().map(|(svg, def)| {
                let (done, results) = mpsc::channel();
                let wake = self.wake.clone();
                spawn("map drawing", move || {
                    if done.send(Loaded::read(&svg, &def)).is_ok() {
                        wake();
                    }
                });
                results
            });
        }
        Ok(())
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
        // Discard the old receiver even when keeping satellite bitmaps.
        // Its last reply may contain a different floor at the same tile key.
        self.worker = None;
        if keep_base {
            self.bitmaps.retain(|key, _| key.0 == Layer::Base);
            self.caps[1] = None;
        } else {
            self.bitmaps.clear();
            self.caps = [None, None];
        }
        if layers.base_tiles.is_some() || layers.floor_tiles.is_some() {
            self.worker = Some(TileLoader::start(
                self.cache.clone(),
                layers.clone(),
                self.wake.clone(),
            ));
        }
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
        let Key(layer, tile) = reply.key;
        let bitmap = match reply.pixels {
            Ok(pixels) => pixels.map(upload).transpose()?,
            Err(_) => {
                let i = usize::from(layer == Layer::Floor);
                self.caps[i] = Some((tile.z - 1, now + 120_000));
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
        upload_mesh: impl FnOnce(&Mesh) -> Result<S, E>,
    ) -> Result<(), E> {
        self.runs.clear();
        self.load(camera, upload_mesh)?;
        if camera.use_svg && self.loading.is_some() {
            return Ok(());
        }
        self.set_layers(view, camera);
        self.receive(now, upload)?;
        let layers = &self.floors.as_ref().unwrap().2;
        if let Some(drawing) = self.drawing.as_ref().filter(|_| camera.use_svg) {
            let mesh = &drawing.mesh;
            let transform = transform(mesh.size, camera);
            self.runs = visible(&mesh.parts, transform, view.size(), &layers.groups);
        }
        let visible = camera.visible_rect();
        let scale = camera.scale * dpi;
        self.draw.clear();
        let mut next = None;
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
        self.trim_cache();
        if let Some((key, worker)) = next.zip(self.worker.as_mut().filter(|w| !w.busy)) {
            worker.busy = worker.request.send(key).is_ok();
        }
        Ok(())
    }

    /// Keep recently loaded neighbors during zoom animation, never evict the
    /// active viewport.
    fn trim_cache(&mut self) {
        if self.bitmaps.len() > self.draw.len() + 12 {
            self.bitmaps
                .retain(|key, _| self.draw.iter().any(|p| p.key == *key));
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imagery::{mesh::software, Downloads};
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
    fn a_room_behind_a_wall_keeps_the_view_of_its_building() {
        // One unit is a metre. A hall, a store room behind a wall of 30 cm and
        // a shed across the yard.
        let bundle = json!({
            "key":"city",
            "def":{"bounds":[[-128,-128],[128,128]], "svgLayer":"ground"},
            "svg":r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
                <g id="ground" class="building"><path d="M108 108h40v40h-40z
                M148.3 120h3v6h-3z M160 120h6v6h-6z"/></g></svg>"#
        });
        let mut view = MapView::default();
        view.resize(320., 320.);
        view.sync(
            &json!({
                "map":{"key":"city","detectedKey":"city"}, "bundle":bundle,
                "settings":{"raidView":"auto","zoomOnStart":false,"follow":true},
                "raid":{"key":"city","startT":1}, "player":{"x":0,"z":0,"t":2}
            }),
            2,
        );
        let loaded = Loaded::read(bundle["svg"].as_str().unwrap(), &bundle["def"]).unwrap();
        let mut now = 0;
        let mut walk = |x: f64| {
            view.live_position(x, 5., 1.);
            let mut moved = false;
            for _ in 0..3 {
                now += 500;
                moved |= view.indoor_check(building(&view, Some(&loaded.indoors)), now);
            }
            now += 1000;
            let span = view.frame(now, false, None, |_, _| 20.).hud.span;
            (moved, span.round(), view.camera().unwrap().center)
        };
        let hall = walk(0.);
        assert!(hall.0);
        assert_eq!(walk(22.), (false, hall.1, hall.2), "the store room");
        assert_eq!(walk(0.), (false, hall.1, hall.2), "back in the hall");
        let shed = walk(35.);
        assert_eq!((shed.0, shed.1), (true, 30.), "the shed");
    }

    #[test]
    fn idle_layers_can_change_at_the_first_tile_retry() {
        let mut scene = Scene::<(), ()>::new(&Value::Null, cache(), Arc::new(|| {}));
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
        let update = |s: &mut Scene<&str, ()>, v: &MapView| {
            s.update(
                v,
                &v.camera().unwrap(),
                1.,
                0,
                |_| Ok::<_, ()>("unexpected upload"),
                |_| Ok(()),
            )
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
        let (cache, tiles) = cache_with_a_tile("tile-fallback");
        for svg in [
            "<svg><path",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="0" height="0"/>"#,
        ] {
            let bundle = json!({"key":"test","svg":svg,"def":{"bounds":[[0,0],[256,-256]],"tilePath":tiles}});
            let mut view = MapView::default();
            view.resize(256., 256.);
            view.sync(&json!({"map":{"key":"test"},"bundle":bundle}), 0);
            let mut scene = Scene::new(&bundle, cache.clone(), Arc::new(|| {}));
            settle(&mut scene, &view);
            // It does not try the broken drawing again.
            let camera = view.camera().unwrap();
            scene
                .update(&view, &camera, 1., 0, Ok::<_, ()>, |_| Ok(()))
                .unwrap();
            assert!(scene.ready());
            assert_eq!(
                &scene.images().next().unwrap().0.bgra[..4],
                &[200, 140, 120, 255]
            );
        }
        std::fs::remove_dir_all(cache.dir).unwrap();
    }

    #[test]
    fn old_satellite_tiles_go_but_never_the_visible_ones() {
        let bundle = json!({"def":{"bounds":[[0,0],[256,-256]],"tilePath":"base"}});
        let mut view = MapView::default();
        view.resize(200., 200.);
        view.sync(&json!({"map":{"key":"city"},"bundle":bundle}), 0);
        let mut scene = Scene::<i32, ()>::new(&bundle, cache(), Arc::new(|| {}));
        scene.set_layers(&view, &view.camera().unwrap());
        let key = |x| Key(Layer::Base, Tile { z: 0, x, y: 0 });
        for (last, left) in [(12, 13), (13, 1)] {
            for x in 0..=last {
                scene.bitmaps.insert(key(x), Some(x));
            }
            scene
                .update(
                    &view,
                    &view.camera().unwrap(),
                    1.,
                    0,
                    |_| Ok::<_, ()>(-1),
                    |_| Ok(()),
                )
                .unwrap();
            assert_eq!(scene.bitmaps.len(), left);
            assert_eq!(scene.images().map(|(b, ..)| *b).collect::<Vec<_>>(), [0]);
        }
    }

    #[test]
    fn turning_zooming_panning_and_floors_need_no_loading() {
        // Many small shapes, so that those outside of the view are left out.
        let ground = (0..400)
            .map(|i| format!("M{} {}h50v50h-50z", i % 20 * 50, i / 20 * 50))
            .collect::<Vec<_>>()
            .concat();
        let bundle = json!({
            "def":{"bounds":[[0,0],[1000,-1000]],"svgLayer":"ground",
                "layers":[{"name":"Second","svgLayer":"up"}]},
            "svg":format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2000 2000">
                <g id="ground" transform="scale(2)"><path fill="red" d="{ground}"/></g>
                <g id="up"><path fill="blue" d="M900 900h200v200h-200z"/></g></svg>"#)
        });
        let mut view = MapView::default();
        view.resize(90., 70.);
        view.sync(&json!({"map":{"key":"city"},"bundle":bundle}), 0);
        let (wake, ready) = mpsc::channel();
        let mut scene = Scene::new(
            &bundle,
            cache(),
            Arc::new(move || {
                let _ = wake.send(());
            }),
        );
        let mut uploads = 0;
        let mut update = |scene: &mut Scene<(), Mesh>, view: &MapView, camera: &Camera| {
            let upload = |mesh: &Mesh| {
                uploads += 1;
                Ok(mesh.clone())
            };
            scene
                .update(view, camera, 1.5, 0, |_| Err("no tiles here"), upload)
                .unwrap();
            uploads
        };
        assert!(scene.ready());
        assert_eq!(update(&mut scene, &view, &view.camera().unwrap()), 0);
        assert!(!scene.ready() && scene.drawing().is_none());
        ready
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        for floor in [-1, 0, -1] {
            view.set_floor(floor, false);
            let mut camera = view.camera().unwrap();
            for turn in [0_f64, 15., 89., 232.] {
                camera.theta = turn.to_radians();
                // The map shines through a hint below the camera's view.
                camera.height = 50.;
                for scale in [0.2, 0.75, 3., 16.] {
                    camera.scale = scale;
                    camera.center = Point::new(500. + 40. / scale, 460.);
                    assert_eq!(update(&mut scene, &view, &camera), 1);
                    assert!(scene.ready());
                    let drawn = scene.drawing().unwrap();
                    let picture = software::draw(
                        drawn.shape,
                        drawn.runs,
                        transform(drawn.size, &camera),
                        [90, 70],
                    );
                    for (i, color) in picture.into_iter().enumerate() {
                        let pixel = Point::new((i % 90) as f64 + 0.5, (i / 90) as f64 + 0.5);
                        let at = camera.to_map(pixel);
                        let far = (at.x - 500.).abs().max((at.y - 500.).abs());
                        // How far outside of the second floor and of the map, in pixels.
                        let [out, gone] = [50., 500.].map(|edge| (far - edge) * scale);
                        if gone > -1. {
                            continue;
                        }
                        let expected = match floor {
                            -1 => [255, 0, 0],
                            _ if out > 1. => [120, 9, 10],
                            _ if out < -1. => [0, 0, 255],
                            _ => continue,
                        };
                        assert_eq!(color, expected, "{at:?} at {turn} degrees and {scale}");
                    }
                }
            }
        }
        assert!(ready.try_recv().is_err());
        // Only the device keeps the corners.
        assert!(scene.drawing.unwrap().mesh.corners.is_empty());
    }

    #[test]
    fn satellite_tiles_do_not_load_the_drawing() {
        let bundle = json!({
            "def":{"bounds":[[0,0],[256,-256]],"tilePath":"base"},
            "svg":r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
                <rect width="256" height="256" fill="red"/></svg>"#
        });
        let mut view = MapView::default();
        view.resize(200., 200.);
        let (wake, ready) = mpsc::channel();
        let mut scene = Scene::<(), ()>::new(
            &bundle,
            cache(),
            Arc::new(move || {
                let _ = wake.send(());
            }),
        );
        let mut update = |style: &str| {
            view.sync(
                &json!({"map":{"key":"city"},"bundle":bundle,"settings":{"style":style}}),
                0,
            );
            scene
                .update(
                    &view,
                    &view.camera().unwrap(),
                    1.,
                    0,
                    |_| Ok::<_, ()>(()),
                    |_| Ok(()),
                )
                .unwrap();
            (scene.ready(), scene.drawing().is_some())
        };
        // The drawing is not loaded for the tiles. Then it arrives while the user
        // looks at them again.
        for loaded in [false, true] {
            while update("tile") != (true, false) {
                ready
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
            }
            assert_eq!(update("svg"), (loaded, loaded));
        }
        assert!(!update("tile").1);
    }

    #[test]
    fn satellite_tiles_do_not_wait_for_a_drawing_that_still_loads() {
        // A large drawing. It loads for much longer than the user needs here.
        let drawing = "h9v9h-9v-9".repeat(9999);
        let bundle = json!({
            "def":{"bounds":[[0,0],[256,-256]],
                "tilePath":"https://assets.tarkov.dev/map/{z}/{x}/{y}.png"},
            "svg":format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
                <path d="M0 0{drawing}"/></svg>"#)
        });
        let cache = cache();
        let downloads = cache.downloads.clone();
        let mut view = MapView::default();
        view.resize(200., 200.);
        let mut scene = Scene::<(), ()>::new(&bundle, cache, Arc::new(|| {}));
        for style in ["svg", "tile"] {
            view.sync(
                &json!({"map":{"key":"city"},"bundle":bundle,"settings":{"style":style}}),
                0,
            );
            scene
                .update(
                    &view,
                    &view.camera().unwrap(),
                    1.,
                    0,
                    |_| Ok::<_, ()>(()),
                    |_| Ok(()),
                )
                .unwrap();
        }
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while downloads.blocked() == 0 {
            assert!(std::time::Instant::now() < limit, "no tile was asked for");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn the_tray_keeps_the_buildings_of_the_drawing() {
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
        let mut scene = Scene::new(&bundle, cache(), notify);
        let update = |scene: &mut Scene<(), [u8; 4]>, view: &MapView| {
            scene
                .update(
                    view,
                    &view.camera().unwrap(),
                    1.,
                    0,
                    |_| Ok::<_, ()>(()),
                    |mesh| Ok(mesh.corners[0].color),
                )
                .unwrap();
        };
        update(&mut scene, &view);
        assert!(scene.building(&view).is_none());
        ready
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        update(&mut scene, &view);
        assert_eq!(scene.drawing().unwrap().shape, &[255, 0, 0, 255]);
        assert!(scene.building(&view).is_some());
        view.set_floor(0, false);
        update(&mut scene, &view);
        assert!(scene.building(&view).is_some());
        let mut tray = scene.take_buildings().unwrap();
        assert!(tray.sample(&view).unwrap().is_some());
    }

    /// A cache with one tile, and the template of its address.
    fn cache_with_a_tile(name: &str) -> (Cache, String) {
        let dir = std::env::temp_dir().join(format!("mm-{name}-{}", std::process::id()));
        let file = dir.join("tiles/assets.tarkov.dev/up/0/0/0.png");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([120, 140, 200, 255]))
            .save(file)
            .unwrap();
        let tiles = "https://assets.tarkov.dev/up/{z}/{x}/{y}.png".to_owned();
        (Cache { dir, ..cache() }, tiles)
    }

    fn settle(scene: &mut Scene<Pixels, ()>, view: &MapView) {
        let camera = view.camera().unwrap();
        for _ in 0..10_000 {
            scene
                .update(view, &camera, 1., 0, Ok::<_, ()>, |_| Ok(()))
                .unwrap();
            if scene.ready() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the scene still loads");
    }

    #[test]
    fn a_floor_with_only_tiles_lies_on_the_dimmed_drawing() {
        let (cache, tiles) = cache_with_a_tile("tile-floor");
        let dir = cache.dir.clone();
        let bundle = json!({
            "def":{"bounds":[[0,0],[256,-256]],"svgLayer":"ground",
                "layers":[{"name":"Second","tilePath":tiles}]},
            "svg":r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
                <g id="ground"><rect width="256" height="256" fill="red"/></g></svg>"#
        });
        let mut view = MapView::default();
        view.resize(256., 256.);
        view.sync(&json!({"map":{"key":"city"},"bundle":bundle}), 0);
        view.set_floor(0, false);
        let mut scene = Scene::new(&bundle, cache, Arc::new(|| {}));
        settle(&mut scene, &view);
        let (tile, _, opacity) = scene.images().next().unwrap();
        assert_eq!((&tile.bgra[..4], opacity), (&[200, 140, 120, 255][..], 1.));
        assert_eq!(scene.drawing().unwrap().runs[0].opacity, 0.45);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn satellite_tiles_stay_until_the_drawing_is_there() {
        let (cache, tiles) = cache_with_a_tile("tile-stays");
        let dir = cache.dir.clone();
        let bundle = json!({
            "def":{"bounds":[[0,0],[256,-256]],"tilePath":tiles},
            "svg":r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
                <rect width="256" height="256" fill="red"/></svg>"#
        });
        let mut view = MapView::default();
        view.resize(256., 256.);
        let mut scene = Scene::new(&bundle, cache, Arc::new(|| {}));
        for style in ["tile", "svg"] {
            view.sync(
                &json!({"map":{"key":"city"},"bundle":bundle,"settings":{"style":style}}),
                0,
            );
            if style == "svg" {
                let camera = view.camera().unwrap();
                scene
                    .update(&view, &camera, 1., 0, Ok::<_, ()>, |_| Ok(()))
                    .unwrap();
                assert!(!scene.ready());
                assert_eq!(scene.images().count(), 1);
            }
            settle(&mut scene, &view);
            let drawn = (scene.images().count(), scene.drawing().is_some());
            assert_eq!(
                drawn,
                if style == "svg" {
                    (0, true)
                } else {
                    (1, false)
                }
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_drawing_without_shapes_is_not_uploaded() {
        let bundle = json!({
            "def":{"bounds":[[0,0],[256,-256]]},
            "svg":r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256"/>"#
        });
        let mut view = MapView::default();
        view.resize(256., 256.);
        view.sync(&json!({"map":{"key":"city"},"bundle":bundle}), 0);
        let (wake, ready) = mpsc::channel();
        let wake = Arc::new(move || {
            let _ = wake.send(());
        });
        let mut scene = Scene::<(), ()>::new(&bundle, cache(), wake);
        let camera = view.camera().unwrap();
        let mut update = || {
            let empty = |_: &Mesh| Err("a buffer cannot be empty");
            scene
                .update(&view, &camera, 1., 0, |_| Ok(()), empty)
                .unwrap();
            (scene.ready(), scene.drawing().is_some())
        };
        assert_eq!(update(), (false, false));
        ready
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        assert_eq!(update(), (true, false));
    }
}
