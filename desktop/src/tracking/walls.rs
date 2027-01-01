//! Manual obstacles are authoritative. Indexed geometry moves only the
//! marker and cannot train speed or stop a sprint.
use super::geometry::{camera_floor, R};
use super::solid::{outlines, Assist, Solid};
use super::tgeo::{invalid, paths, Index};
use super::{Fix, Xz};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

const PRESETS: &[(&str, &str)] = &[
    ("customs_preset", "customs"),
    ("factory_day_preset", "factory"),
    ("factory_night_preset", "factory-night"),
    ("sandbox_preset", "ground-zero"),
    ("sandbox_high_preset", "sandbox-high"),
    ("sandbox_start_preset", "sandbox-start"),
    ("icebreaker", "icebreaker"),
    ("shopping_mall", "interchange"),
    ("lighthouse_preset", "lighthouse"),
    ("rezerv_base_preset", "reserve"),
    ("shoreline_preset", "shoreline"),
    ("city_preset", "streets-of-tarkov"),
    ("terminal_preset", "terminal"),
    ("laboratory_preset", "the-lab"),
    ("laboratory_dark_preset", "laboratory-dark"),
    ("labyrinth_preset", "the-labyrinth"),
    ("woods_preset", "woods"),
    ("end_of_line_preset", "end-of-line"),
    ("laboratory_event_preset", "laboratory-event"),
    ("factory_event_preset", "factory-event"),
    ("arena_preset", "arena"),
    ("develop_preset", "develop"),
];

pub fn preset_for(scene: &str) -> Option<&'static str> {
    let name = scene
        .trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()?
        .to_ascii_lowercase();
    let stem = name.strip_suffix(".bundle").unwrap_or(&name);
    PRESETS
        .iter()
        .find_map(|&(id, preset)| (stem == id).then_some(preset))
}

/// The name of the asset bundle that lists the scenes of a map.
pub fn bundle_for(preset: &str) -> Option<&'static str> {
    PRESETS
        .iter()
        .find_map(|&(id, key)| (key == preset).then_some(id))
}

/// The name of the walls of a map. It differs for one map.
pub fn preset_of(key: &str) -> &str {
    match key {
        "end-of-the-line" => "end-of-line",
        key => key,
    }
}

pub fn event_base(preset: &str) -> Option<&'static str> {
    match preset {
        "factory-event" => Some("factory4_day"),
        "laboratory-event" => Some("laboratory"),
        _ => None,
    }
}

/// Standing camera height, for places where the export has no floor.
const EYES: f64 = 1.6;

#[derive(Clone, Copy, Debug)]
pub struct MapRow {
    pub vertices: usize,
    pub triangles: usize,
    pub partial: bool,
}

impl MapRow {
    /// The size of the complete map file.
    pub(super) fn bytes(self) -> u64 {
        16 + 12 * (self.vertices as u64 + self.triangles as u64)
    }

    fn open(self, root: &Path, preset: &str) -> io::Result<Index> {
        let index = Index::open(root, preset)?;
        if self.vertices != index.vertices || self.triangles != index.triangles {
            return Err(invalid("TGEO counts differ from the manifest"));
        }
        Ok(index)
    }
}

#[derive(Debug)]
pub struct Catalog {
    pub root: PathBuf,
    pub maps: BTreeMap<String, MapRow>,
}

/// The folder itself, or the newest export unpacked into a folder inside it.
pub(super) fn locate(folder: &Path) -> PathBuf {
    let export = |dir: &Path| dir.join("manifest.json").is_file();
    if export(folder) {
        return folder.to_owned();
    }
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|dir| export(dir))
        .max()
        .unwrap_or_else(|| folder.to_owned())
}

/// The usable maps the manifest lists. Only trusted scene names count.
pub(super) fn rows(root: &Path) -> Option<BTreeMap<String, MapRow>> {
    if !root.is_absolute() {
        return None;
    }
    let manifest = root.join("manifest.json");
    let stat = fs::metadata(&manifest).ok()?;
    if !stat.is_file() || stat.len() > 16 * 1024 * 1024 {
        return None;
    }
    let data: Value = serde_json::from_slice(&fs::read(manifest).ok()?).ok()?;
    if data["format"] != "TGEO" || data["version"] != 1 || data["synthetic"] != false {
        return None;
    }
    let entries = data["maps"].as_object()?;
    let mut maps = BTreeMap::new();
    for &(_, key) in PRESETS {
        let Some(row) = entries.get(key) else {
            continue;
        };
        let partial = match row["status"].as_str() {
            Some("exported") => false,
            Some("partial") => true,
            _ => continue,
        };
        let count = |field: &str| {
            row[field]
                .as_u64()
                .filter(|n| *n <= 9_007_199_254_740_991)
                .and_then(|n| usize::try_from(n).ok())
        };
        let (Some(vertices), Some(triangles)) = (count("vertices"), count("triangles")) else {
            continue;
        };
        if vertices < 3 || triangles < 1 {
            continue;
        }
        maps.insert(
            key.to_owned(),
            MapRow {
                vertices,
                triangles,
                partial,
            },
        );
    }
    Some(maps)
}

/// The maps that are ready to use. Validate the selected index on first fix.
pub fn catalog(root: &Path) -> Option<Catalog> {
    let mut maps = rows(root)?;
    maps.retain(|key, _| {
        paths(root, key).is_ok_and(|(map, index)| map.is_file() && index.is_file())
    });
    (!maps.is_empty()).then(|| Catalog {
        root: root.to_owned(),
        maps,
    })
}

#[derive(Deserialize, Clone, Copy)]
struct Bounds {
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
    z1: f64,
    z2: f64,
}

#[derive(Default, Deserialize)]
struct Manual {
    maps: BTreeMap<String, Vec<Bounds>>,
    #[serde(default, rename = "sessions")]
    _sessions: BTreeMap<String, String>,
}

impl Manual {
    fn load(user_data: &Path) -> io::Result<Self> {
        let file = match fs::File::open(user_data.join("collisions.json")) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let data: Self = serde_json::from_reader(io::BufReader::new(file))
            .map_err(|_| invalid("Invalid collisions.json"))?;
        if data
            .maps
            .values()
            .flatten()
            .any(|b| b.x1 >= b.x2 || b.y1 >= b.y2 || b.z1 >= b.z2)
        {
            return Err(invalid("Invalid wall bounds in collisions.json"));
        }
        Ok(data)
    }

    fn at(&self, key: &str, y: f64) -> Vec<Bounds> {
        self.maps
            .get(key)
            .into_iter()
            .flatten()
            .filter(|b| y >= b.y1 && y < b.y2)
            .copied()
            .collect()
    }
}

fn entry(
    p: f64,
    d: f64,
    edges: [f64; 2],
    q: f64,
    across: f64,
    [low, high]: [f64; 2],
) -> (f64, f64) {
    let edge = if d > 0.0 { edges[0] } else { edges[1] };
    if d.abs() < 1e-12 {
        return (1.0, edge);
    }
    let gap = edge - p;
    let t = if gap.abs() < 1e-9 { 0.0 } else { gap / d };
    if !(0.0..1.0).contains(&t) {
        return (1.0, edge);
    }
    let at = q + t * across;
    if (at > low || (at == low && across > 0.0)) && (at < high || (at == high && across < 0.0)) {
        (t, edge)
    } else {
        (1.0, edge)
    }
}

fn constrain(boxes: &[Bounds], mut pos: Xz, mut delta: Xz) -> Option<Xz> {
    for pass in 0..2 {
        let mut x = (1.0, 0.0);
        let mut z = (1.0, 0.0);
        for b in boxes {
            let horizontal = [b.x1 - R, b.x2 + R];
            let vertical = [b.z1 - R, b.z2 + R];
            let a = entry(pos.x, delta.x, horizontal, pos.z, delta.z, vertical);
            let b = entry(pos.z, delta.z, vertical, pos.x, delta.x, horizontal);
            if a.0 < x.0 {
                x = a;
            }
            if b.0 < z.0 {
                z = b;
            }
        }
        if x.0 == 1.0 && z.0 == 1.0 {
            return (pass > 0).then_some(pos + delta);
        }
        if x.0 < z.0 {
            pos.x = x.1;
            pos.z += delta.z * x.0;
            delta.x = 0.0;
            delta.z *= 1.0 - x.0;
        } else {
            pos.z = z.1;
            pos.x += delta.x * z.0;
            delta.z = 0.0;
            delta.x *= 1.0 - z.0;
        }
    }
    Some(pos)
}

#[derive(Clone, Debug, Serialize)]
pub struct WallLayer {
    pub key: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub radius: f64,
    #[serde(serialize_with = "serialize_lines")]
    pub lines: Vec<[f64; 4]>,
}

fn serialize_lines<S: Serializer>(lines: &[[f64; 4]], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(lines.iter().flatten())
}

struct Drawing {
    root: PathBuf,
    preset: String,
    row: MapRow,
    key: String,
    fix: Fix,
    floor: f64,
    send: mpsc::Sender<WallLayer>,
}

impl Drawing {
    fn draw(self) -> io::Result<()> {
        let mut reader = self.row.open(&self.root, &self.preset)?;
        let radius = 16.0;
        let lines = outlines(&mut reader, self.floor, self.fix.position(), radius)?;
        let Fix { x, y, z, .. } = self.fix;
        let _ = self.send.send(WallLayer {
            key: self.key,
            x,
            y,
            z,
            radius,
            lines,
        });
        Ok(())
    }
}

#[derive(Default)]
struct Layers {
    worker: Option<mpsc::Sender<Drawing>>,
    pending: Option<mpsc::Receiver<WallLayer>>,
    layer: Option<WallLayer>,
}

impl Layers {
    // Drop the reply channel on each new fix. A slow draw from an earlier
    // floor then cannot overwrite the active layer, even on the same scene.
    fn clear(&mut self) {
        self.pending = None;
        self.layer = None;
    }

    fn request(&mut self, files: &Catalog, preset: &str, key: &str, fix: Fix, floor: f64) {
        self.clear();
        let Some(&row) = files.maps.get(preset) else {
            return;
        };
        if self.worker.is_none() {
            let (tx, rx) = mpsc::channel::<Drawing>();
            let result = std::thread::Builder::new()
                .name("wall-outlines".into())
                .spawn(move || {
                    while let Ok(mut draw) = rx.recv() {
                        while let Ok(next) = rx.try_recv() {
                            draw = next;
                        }
                        if let Err(e) = draw.draw() {
                            eprintln!("Skipping wall outlines: {e}");
                        }
                    }
                });
            if result.is_err() {
                return;
            }
            self.worker = Some(tx);
        }
        let (send, recv) = mpsc::channel();
        let draw = Drawing {
            root: files.root.clone(),
            preset: preset.into(),
            key: key.into(),
            row,
            fix,
            floor,
            send,
        };
        if self.worker.as_ref().unwrap().send(draw).is_ok() {
            self.pending = Some(recv);
        } else {
            self.worker = None;
        }
    }

    fn current(&mut self) -> Option<&WallLayer> {
        if let Some(recv) = &self.pending {
            match recv.try_recv() {
                Ok(layer) => {
                    self.layer = Some(layer);
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        self.layer.as_ref()
    }
}

#[derive(Default)]
pub(super) struct Walls {
    folders: Vec<PathBuf>,
    configured: Option<PathBuf>,
    files: Option<Catalog>,
    enabled: bool,
    show: bool,
    key: String,
    preset: Option<String>,
    active_preset: Option<String>,
    state: &'static str,
    reader: Option<Index>,
    manual: Manual,
    boxes: Vec<Bounds>,
    guide: Option<Solid>,
    fix: Option<Fix>,
    layers: Layers,
}

fn default_folders(user_data: &Path, exe: &Path, source: Option<PathBuf>) -> Vec<PathBuf> {
    let mut folders = vec![user_data.join("geometry")];
    if let Some(import) = source.filter(|p| p.is_absolute()) {
        folders.push(import);
    } else if let Some(dir) = exe.parent() {
        folders.push(dir.join("geometry"));
        if let Some(parent) = dir.parent() {
            folders.push(parent.join("lab").join("import"));
        }
    }
    folders
}

impl Walls {
    pub fn new(user_data: &Path, exe: &Path, settings: &Value) -> Self {
        let source = std::env::var_os("TARKOV_MINIMAP_SOURCE_GEOMETRY").map(PathBuf::from);
        let manual = Manual::load(user_data).unwrap_or_else(|e| {
            eprintln!("Skipping manual collision data: {e}");
            Manual::default()
        });
        let mut walls = Self {
            folders: default_folders(user_data, exe, source),
            manual,
            ..Self::default()
        };
        walls.configure(settings, true);
        walls
    }

    pub fn configure(&mut self, settings: &Value, force: bool) -> bool {
        let folder = settings["geometryDir"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        let enabled = settings["liveMove"] != false && settings["liveGeometry"] != false;
        let show = settings["show"]["walls"] == true;
        let reload = force || folder != self.configured || enabled != self.enabled;
        if reload {
            self.enabled = enabled;
            self.configured = folder;
            self.clear_guide();
            self.files = self
                .sources()
                .iter()
                .find_map(|folder| catalog(&locate(folder)));
        }
        if show != self.show {
            self.show = show;
            self.update_layer();
        }
        reload
    }

    /// Where to look for an export, in order.
    pub fn sources(&self) -> &[PathBuf] {
        self.configured
            .as_ref()
            .map_or(&self.folders, std::slice::from_ref)
    }

    pub fn set_map(&mut self, key: &str, preset: Option<&str>) {
        self.key = key.to_owned();
        self.preset = preset.map(str::to_owned);
    }

    pub fn status(&self) -> Value {
        let row = self
            .files
            .as_ref()
            .and_then(|f| f.maps.get(self.active_preset.as_deref()?));
        json!({"count":self.files.as_ref().map_or(0,|f|f.maps.len()),
            "root":self.files.as_ref().map(|f|&f.root),"state":self.state,
            "preset":self.active_preset,"partial":row.is_some_and(|r|r.partial)})
    }

    fn clear_guide(&mut self) {
        self.layers.clear();
        self.guide = None;
        self.reader = None;
        self.active_preset = None;
        self.state = "ready";
        self.fix = None;
    }

    pub fn reset(&mut self) {
        self.clear_guide();
        self.boxes.clear();
    }

    fn fail(&mut self, e: io::Error) {
        eprintln!(
            "Skipping local geometry for {}: {e}",
            self.active_preset.as_deref().unwrap_or_default()
        );
        self.layers.clear();
        self.reader = None;
        self.guide = None;
        self.state = "error";
    }

    fn load_guide(&mut self, fix: Fix, photo: bool) -> io::Result<Option<Solid>> {
        let Some((files, preset)) = self.files.as_ref().zip(self.active_preset.as_deref()) else {
            return Ok(None);
        };
        let Some(&row) = files.maps.get(preset) else {
            return Ok(None);
        };
        if self.reader.is_none() {
            self.reader = Some(row.open(&files.root, preset)?);
        }
        // A screenshot holds the camera's height, the game log the feet's.
        let floor = if photo {
            camera_floor(self.reader.as_mut().unwrap(), fix)?.unwrap_or(fix.y - EYES)
        } else {
            fix.y
        };
        Ok(Some(Solid::new(floor)))
    }

    // Only call after accepting a timestamp and rewinding the previous fix.
    pub fn select(&mut self, fix: Fix, photo: bool) {
        self.layers.clear();
        self.guide = None;
        self.boxes = self.manual.at(&self.key, fix.y);
        if !self.boxes.is_empty()
            || !self.enabled
            || self.key.is_empty()
            || ![fix.x, fix.y, fix.z].iter().all(|n| n.is_finite())
        {
            self.clear_guide();
            if !self.boxes.is_empty() {
                self.state = "manual";
            }
            return;
        }
        if self.preset != self.active_preset {
            self.clear_guide();
            self.active_preset = self.preset.clone();
        }
        if self.state == "error" {
            return;
        }
        self.fix = Some(fix);
        match self.load_guide(fix, photo) {
            Ok(guide) => {
                self.guide = guide;
                self.state = if self.reader.is_none() {
                    "missing"
                } else {
                    "active"
                };
                self.update_layer();
            }
            Err(e) => self.fail(e),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn guided(&self) -> bool {
        self.guide.is_some()
    }
    /// The height of the floor at the last known position.
    pub fn floor(&self) -> Option<f64> {
        self.guide.as_ref().map(|guide| guide.floor)
    }
    pub fn constrain(&self, pos: Xz, delta: Xz) -> Option<Xz> {
        constrain(&self.boxes, pos, delta)
    }

    pub fn guide(
        &mut self,
        pos: Xz,
        delta: Xz,
        previous: Option<Assist>,
        jumping: bool,
    ) -> Option<Assist> {
        let guide = self.guide.as_mut()?;
        match guide.step(self.reader.as_mut()?, pos, delta, previous, jumping) {
            Ok(assist) => Some(assist),
            Err(e) => {
                self.fail(e);
                None
            }
        }
    }

    fn update_layer(&mut self) {
        self.layers.clear();
        if self.show && self.state == "active" {
            if let (Some(files), Some(preset), Some(fix), Some(guide)) =
                (&self.files, &self.active_preset, self.fix, &self.guide)
            {
                self.layers
                    .request(files, preset, &self.key, fix, guide.floor);
            }
        }
    }

    pub fn layer(&mut self) -> Option<&WallLayer> {
        self.layers.current()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracking::{near, tgeo::tests::Fixture};
    use std::time::{Duration, UNIX_EPOCH};

    const WALL: Bounds = Bounds {
        x1: -2.0,
        x2: 2.0,
        y1: 0.0,
        y2: 2.0,
        z1: 1.0,
        z2: 1.01,
    };
    #[test]
    fn manual_sweep_clips_in_both_directions_slides_and_respects_floor() {
        let right = Bounds {
            x1: 1.8,
            x2: 2.2,
            z1: 0.2,
            z2: 1.5,
            ..WALL
        };
        for boxes in [[WALL, right], [right, WALL]] {
            let p = constrain(&boxes, Xz::default(), Xz::new(3.0, 3.0)).unwrap();
            near(p.x, 1.5);
            near(p.z, 0.7);
            assert!(constrain(&boxes, p, Xz::new(-1.0, -2.0)).is_none());
        }
        let p = constrain(&[WALL], Xz::new(-1.0, 4.0), Xz::new(0.0, -6.0)).unwrap();
        near(p.z, 1.31);
        assert!(constrain(&[WALL], Xz::new(0.0, 1.0), Xz::new(0.0, 1.0)).is_none());
        let manual = Manual {
            maps: BTreeMap::from([("map".into(), vec![WALL])]),
            ..Manual::default()
        };
        assert_eq!(manual.at("map", 0.0).len(), 1);
        assert!(manual.at("map", 2.0).is_empty());
        assert!(manual.at("other", 1.0).is_empty());
    }

    #[test]
    fn auto_prefers_profile_and_uses_only_the_launchers_fallbacks() {
        let root = std::env::temp_dir();
        let profile = root.join("profile");
        let exe = root.join("portable/app.exe");
        let source = root.join("checkout/dist/lab/import");
        assert_eq!(
            default_folders(&profile, &exe, Some(source.clone())),
            [profile.join("geometry"), source]
        );
        for source in [None, Some(PathBuf::from("dist/lab/import"))] {
            assert_eq!(
                default_folders(&profile, &exe, source),
                [
                    profile.join("geometry"),
                    root.join("portable/geometry"),
                    root.join("lab/import")
                ]
            );
        }
    }

    #[test]
    fn resolves_windows_scene_names_and_rejects_bad_manifests() {
        assert_eq!(
            preset_for(r"Maps\FACTORY_NIGHT_PRESET.bundle"),
            Some("factory-night")
        );
        assert_eq!(
            preset_for("maps/sandbox_high_preset.bundle"),
            Some("sandbox-high")
        );
        assert_eq!(preset_for("unknown.bundle"), None);
        assert_eq!(event_base("factory-event"), Some("factory4_day"));
        let f = Fixture::new();
        f.factory();
        let manifest = f.0.join("manifest.json");
        let mut data: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        assert_eq!(catalog(&f.0).unwrap().maps.len(), 1);
        data["synthetic"] = json!(true);
        fs::write(&manifest, data.to_string()).unwrap();
        assert!(catalog(&f.0).is_none());
        data["synthetic"] = json!(false);
        data["maps"]["factory"]["triangles"] = json!(5);
        fs::write(&manifest, data.to_string()).unwrap();
        let mut w = Walls::new(&f.0, &f.0.join("map.exe"), &json!({"geometryDir":f.0}));
        w.set_map("factory", Some("factory"));
        w.select(Fix::default(), false);
        assert_eq!(w.status()["state"], "error");
        assert!(w.reader.is_none());
        w.configure(&json!({"geometryDir":f.0.join("missing")}), false);
        assert_eq!(w.status()["count"], 0);
        w.select(Fix::default(), false);
        assert_eq!(w.status()["state"], "missing");
    }

    #[test]
    fn a_new_fix_drops_outlines_still_being_drawn() {
        let f = Fixture::new();
        f.factory();
        let mut w = Walls::new(
            &f.0,
            &f.0.join("map.exe"),
            &json!({"geometryDir":f.0,"show":{"walls":true}}),
        );
        w.set_map("factory", Some("factory"));
        let fix = Fix {
            y: 1.5,
            ..Fix::default()
        };
        w.select(fix, true);
        assert_eq!(w.status()["state"], "active");
        assert_eq!(w.status()["partial"], true);
        near(w.guide.as_ref().unwrap().floor, 0.0);
        let layer = w
            .layers
            .pending
            .take()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!((layer.y, layer.z, layer.radius), (1.5, 0.0, 16.0));
        assert!(!layer.lines.is_empty());
        for line in &layer.lines {
            near(line[1], 1.0);
            near(line[3], 1.0);
        }
        let data = serde_json::to_value(layer).unwrap();
        assert_eq!(data.as_object().unwrap().len(), 6);
        assert!(data["lines"][0].is_number());
        w.select(Fix { z: 0.5, ..fix }, true);
        w.reset();
        assert!(w.layer().is_none());
        assert_eq!(w.state, "ready");
    }

    #[test]
    fn drops_damaged_reader_and_retries_only_on_map_change() {
        let f = Fixture::new();
        f.factory();
        let mut w = Walls::new(&f.0, &f.0.join("map.exe"), &json!({"geometryDir":f.0}));
        w.set_map("factory", Some("factory"));
        w.select(Fix::default(), false);
        assert!(w.guided());
        let (map, _) = paths(&f.0, "factory").unwrap();
        fs::File::options()
            .write(true)
            .open(map)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(50))
            .unwrap();
        assert!(w
            .guide(Xz::new(10.0, 0.0), Xz::new(0.0, 1.0), None, false)
            .is_none());
        assert_eq!(w.state, "error");
        assert!(w.reader.is_none());
        f.factory();
        w.select(Fix::default(), false);
        assert_eq!(w.state, "error");
        w.reset();
        w.select(Fix::default(), false);
        assert_eq!(w.state, "active");
    }

    #[test]
    fn manual_walls_take_priority_and_malformed_entries_invalidate_the_file() {
        let f = Fixture::new();
        f.factory();
        let file = f.0.join("collisions.json");
        fs::write(
            &file,
            r#"{"maps":{"factory":[{"x1":1,"x2":2,"y1":0,"y2":1,"z1":0,"z2":1}]}}"#,
        )
        .unwrap();
        let mut w = Walls::new(&f.0, &f.0.join("map.exe"), &json!({"geometryDir":f.0}));
        w.set_map("factory", Some("factory"));
        w.select(Fix::default(), false);
        assert_eq!(w.state, "manual");
        assert!(w.constrain(Xz::default(), Xz::new(2.0, 0.0)).is_some());
        assert!(w.reader.is_none());
        w.select(
            Fix {
                y: 1.5,
                ..Fix::default()
            },
            true,
        );
        assert_eq!(w.state, "active");
        for bad in [
            r#"{"maps":{"m":[{"x1":2,"x2":1,"y1":0,"y2":1,"z1":0,"z2":1}]}}"#,
            r#"{"maps":{},"sessions":{"x":1}}"#,
        ] {
            fs::write(&file, bad).unwrap();
            assert!(Manual::load(&f.0).is_err());
        }
    }
}
