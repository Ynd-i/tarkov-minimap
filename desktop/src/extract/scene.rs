//! Collect the solid, unmoving surfaces of a map from its scene files.
use super::files::{invalid, Assets, Cursor, Disk, Entry, Link};
use super::shapes::{self, apply, combine, mirrored, Matrix, Shape};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

const TRANSFORMS: [i32; 2] = [4, 224];
const RIGIDBODY: i32 = 54;
const MESH: i32 = 64;
const BOX: i32 = 65;
const BEHAVIOUR: i32 = 114;
const SPHERE: i32 = 135;
const CAPSULE: i32 = 136;
const TERRAIN: i32 = 154;

/// Doors move, and the others mark a place without blocking it.
const NOT_SOLID: [&str; 10] = [
    "Door",
    "BrokenDoor",
    "KeycardDoor",
    "ExfiltrationPoint",
    "ScavExfiltrationPoint",
    "SharedExfiltrationPoint",
    "SecretExfiltrationPoint",
    "ExperienceTrigger",
    "PlaceItemTrigger",
    "StencilShadow",
];
const PANES: [&str; 3] = [
    "Obstructive Collider",
    "Obstructive_Collider",
    "Obstacle Collider",
];

/// Decoded meshes and tables of shared files stay in memory up to these sizes.
const MESHES: usize = 48 * 1024 * 1024;
const TABLES: usize = 1_000_000;

/// Writes the points and the faces to files of their own, as their numbers are
/// only known at the end.
pub(super) struct Surface {
    pub points: BufWriter<File>,
    pub faces: BufWriter<File>,
    pub vertices: u32,
    pub triangles: u32,
}

impl Surface {
    fn add(&mut self, m: &Matrix, shape: &Shape) -> io::Result<()> {
        let count = shape.points.len() as u32;
        let full = || io::Error::from(io::ErrorKind::FileTooLarge);
        let vertices = self.vertices.checked_add(count).ok_or_else(full)?;
        let triangles = self
            .triangles
            .checked_add(shape.faces.len() as u32)
            .ok_or_else(full)?;
        let points: Vec<_> = shape.points.iter().map(|p| apply(m, *p)).collect();
        if !points.iter().flatten().all(|v| v.is_finite()) {
            return Err(invalid("Invalid position"));
        }
        for v in points.iter().flatten() {
            self.points.write_all(&v.to_le_bytes())?;
        }
        let flip = mirrored(m);
        for &[a, b, c] in &shape.faces {
            for i in if flip { [a, c, b] } else { [a, b, c] } {
                self.faces.write_all(&(self.vertices + i).to_le_bytes())?;
            }
        }
        self.vertices = vertices;
        self.triangles = triangles;
        Ok(())
    }
}

pub(super) type Counts = BTreeMap<&'static str, u64>;

/// An object that holds the others, such as a wall with its shape and place.
struct Owner {
    parts: Vec<Link>,
    layer: u32,
    name: String,
    active: bool,
}

impl Owner {
    fn read(data: &[u8]) -> io::Result<Self> {
        let mut c = Cursor::new(data);
        let parts = (0..c.count(12)?)
            .map(|_| c.link())
            .collect::<io::Result<_>>()?;
        Ok(Self {
            parts,
            layer: c.u32()?,
            name: c.text()?,
            active: {
                c.u16()?;
                c.u8()? != 0
            },
        })
    }
}

/// The start all colliders share, without the flags of its kind.
struct Collider {
    owner: i64,
    solid: bool,
}

impl Collider {
    fn read(c: &mut Cursor, class: i32) -> io::Result<Self> {
        let owner = c.link()?.id;
        c.take(12 + 12)?;
        let trigger = class != TERRAIN && c.u8()? != 0;
        c.u8()?;
        c.align()?;
        let enabled = c.u8()? != 0;
        c.align()?;
        Ok(Self {
            owner,
            solid: enabled && !trigger,
        })
    }
}

/// The files of one installed game.
pub(super) struct Game {
    data: PathBuf,
    disk: Disk,
    shared: HashMap<String, Rc<Assets>>,
    streams: HashMap<String, u32>,
    scripts: HashMap<(String, i64), Rc<str>>,
    meshes: HashMap<(String, i64), Rc<Shape>>,
    used: usize,
}

impl Game {
    pub fn new(data: &Path) -> Self {
        Self {
            data: data.to_owned(),
            disk: Disk::default(),
            shared: HashMap::new(),
            streams: HashMap::new(),
            scripts: HashMap::new(),
            meshes: HashMap::new(),
            used: 0,
        }
    }

    fn open(&mut self, name: &str) -> io::Result<u32> {
        // Unity's own resources have a folder to themselves.
        match self.disk.open(&self.data.join(name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.disk.open(&self.data.join("Resources").join(name))
            }
            file => file,
        }
    }

    fn assets(&mut self, name: &str) -> io::Result<Rc<Assets>> {
        let key = name.to_lowercase();
        if let Some(found) = self.shared.get(&key) {
            return Ok(found.clone());
        }
        if self.shared.values().map(|a| a.entries.len()).sum::<usize>() > TABLES {
            for (_, old) in self.shared.drain() {
                self.disk.close(old.file);
            }
        }
        let file = self.open(name)?;
        let assets = Rc::new(Assets::read(&mut self.disk, file)?);
        self.shared.insert(key, assets.clone());
        Ok(assets)
    }

    /// The names of all scenes by the number of their file, the layers that
    /// stop a player, and the version of the game's engine.
    pub fn settings(&mut self) -> io::Result<(HashMap<String, usize>, BTreeSet<u32>, String)> {
        let assets = self.assets("globalgamemanagers")?;
        let mut scenes = HashMap::new();
        let mut layers = BTreeSet::new();
        for &entry in &assets.entries {
            let class = assets.class(entry);
            if class != 141 && class != 78 {
                continue;
            }
            let data = assets.bytes(&mut self.disk, entry)?;
            let mut c = Cursor::new(&data);
            if class == 141 {
                for i in 0..c.count(4)? {
                    let key = super::bundle::normalized(&c.text()?);
                    if !key.is_empty() {
                        scenes.entry(key).or_insert(i);
                    }
                }
                continue;
            }
            for _ in 0..c.count(4)? {
                c.text()?;
            }
            for i in 0..c.count(4)? {
                let name = c.text()?.to_lowercase().replace(' ', "");
                if ["default", "terrain", "lowpolycollider", "levelborder"].contains(&&*name) {
                    layers.insert(i as u32);
                }
            }
        }
        if scenes.is_empty() {
            return Err(invalid("The game lists no scenes"));
        }
        if layers.len() != 4 {
            layers = BTreeSet::from([0, 11, 18, 29]);
        }
        Ok((scenes, layers, assets.engine.clone()))
    }

    fn script(&mut self, scene: &Scene, link: Link) -> io::Result<Rc<str>> {
        let (name, assets) = self.linked(scene, link)?;
        let key = (name, link.id);
        if let Some(found) = self.scripts.get(&key) {
            return Ok(found.clone());
        }
        let data = assets.bytes(&mut self.disk, assets.find(link.id)?)?;
        let mut c = Cursor::new(&data);
        c.text()?;
        c.take(20)?;
        let class: Rc<str> = c.text()?.into();
        self.scripts.insert(key, class.clone());
        Ok(class)
    }

    fn linked(&mut self, scene: &Scene, link: Link) -> io::Result<(String, Rc<Assets>)> {
        Ok(match scene.assets.target(link)? {
            None => (scene.name.clone(), scene.assets.clone()),
            Some(name) => (name.to_lowercase(), self.assets(name)?),
        })
    }

    fn mesh(&mut self, scene: &Scene, link: Link) -> io::Result<Rc<Shape>> {
        let (name, assets) = self.linked(scene, link)?;
        let key = (name, link.id);
        if let Some(found) = self.meshes.get(&key) {
            return Ok(found.clone());
        }
        let entry = assets.find(link.id)?;
        if assets.class(entry) != 43 {
            return Err(invalid("Expected a mesh"));
        }
        let data = assets.bytes(&mut self.disk, entry)?;
        let shape = Rc::new(shapes::mesh(&data, |path, at, size| {
            let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
            let file = match self.streams.get(name) {
                Some(file) => *file,
                None => {
                    let file = self.open(name)?;
                    self.streams.insert(name.to_owned(), file);
                    file
                }
            };
            self.disk.read(file, at, size)
        })?);
        let size = 24 * shape.points.len() + 12 * shape.faces.len();
        if self.used + size > MESHES {
            self.meshes.clear();
            self.used = 0;
        }
        self.used += size;
        self.meshes.insert(key, shape.clone());
        Ok(shape)
    }

    /// Add one scene. An unreadable object is counted and left out.
    pub fn scene(
        &mut self,
        number: usize,
        layers: &BTreeSet<u32>,
        out: &mut Surface,
        counts: &mut Counts,
    ) -> io::Result<()> {
        let name = format!("level{number}");
        let file = self.disk.open(&self.data.join(&name))?;
        let result = Assets::read(&mut self.disk, file).and_then(|assets| {
            let mut scene = Scene {
                name,
                assets: Rc::new(assets),
                excluded: HashSet::new(),
                windows: HashMap::new(),
                places: HashMap::new(),
            };
            scene.exclude(self, counts)?;
            let assets = scene.assets.clone();
            for &entry in &assets.entries {
                let class = assets.class(entry);
                if [MESH, BOX, SPHERE, CAPSULE, TERRAIN].contains(&class) {
                    *counts.entry("seen").or_default() += 1;
                    let label = match scene.collider(self, entry, layers, out) {
                        Ok(label) => label,
                        Err(e) if e.kind() == io::ErrorKind::NotFound => "errors_missing_file",
                        Err(e) => readable(e).map(|()| "errors_shape")?,
                    };
                    *counts.entry(label).or_default() += 1;
                }
            }
            Ok(())
        });
        self.disk.close(file);
        // Meshes that belong to the scene itself can't be used again.
        self.meshes.retain(|key, _| !key.0.starts_with("level"));
        self.used = self
            .meshes
            .values()
            .map(|s| 24 * s.points.len() + 12 * s.faces.len())
            .sum();
        result
    }
}

/// Whether an error only concerns the content of one object.
pub(super) fn readable(e: io::Error) -> io::Result<()> {
    match e.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => Ok(()),
        _ => Err(e),
    }
}

struct Scene {
    name: String,
    assets: Rc<Assets>,
    excluded: HashSet<i64>,
    /// Breakable windows by their object, or none if two claim the same one.
    windows: HashMap<i64, Option<Entry>>,
    /// Where each object is, or none if it is switched off or moves.
    places: HashMap<i64, Option<Matrix>>,
}

impl Scene {
    fn bytes(&self, game: &mut Game, id: i64) -> io::Result<Vec<u8>> {
        self.assets.bytes(&mut game.disk, self.assets.find(id)?)
    }

    fn exclude(&mut self, game: &mut Game, counts: &mut Counts) -> io::Result<()> {
        let assets = self.assets.clone();
        for &entry in &assets.entries {
            let class = assets.class(entry);
            if class != BEHAVIOUR && class != RIGIDBODY {
                continue;
            }
            let result = if class == RIGIDBODY {
                self.body(game, entry)
            } else {
                self.behaviour(game, entry)
            };
            if let Err(e) = result {
                if e.kind() != io::ErrorKind::NotFound {
                    readable(e)?;
                }
                *counts.entry("unresolved_behaviours").or_default() += 1;
            }
        }
        Ok(())
    }

    fn body(&mut self, game: &mut Game, entry: Entry) -> io::Result<()> {
        let data = self.assets.bytes(&mut game.disk, entry)?;
        let mut c = Cursor::new(&data);
        let owner = c.link()?.id;
        c.take(12 + 40 + 8 + 3)?;
        // Physics only moves a body that isn't kinematic.
        if c.u8()? == 0 {
            self.excluded.insert(owner);
        }
        Ok(())
    }

    fn behaviour(&mut self, game: &mut Game, entry: Entry) -> io::Result<()> {
        let Some(link) = self.assets.script(entry).filter(|link| link.id != 0) else {
            return Ok(());
        };
        let script = game.script(self, link)?;
        let window = &*script == "WindowBreaker";
        if !window && !NOT_SOLID.contains(&&*script) {
            return Ok(());
        }
        let data = self.assets.bytes(&mut game.disk, entry)?;
        let mut c = Cursor::new(&data);
        let owner = c.link()?;
        if !window {
            self.excluded.insert(owner.id);
        } else if c.u8()? != 0 && owner.file == 0 {
            // Only its pane moves. The frame around it stays.
            if let Some(window) = self.windows.get_mut(&owner.id) {
                *window = None;
                return Err(invalid("Two windows on one object"));
            }
            self.windows.insert(owner.id, Some(entry));
        }
        Ok(())
    }

    fn place(&mut self, game: &mut Game, id: i64, depth: usize) -> io::Result<Option<Matrix>> {
        if let Some(found) = self.places.get(&id) {
            return Ok(*found);
        }
        if depth > 500 {
            return Err(invalid("Endless parents"));
        }
        let data = self.bytes(game, id)?;
        let mut c = Cursor::new(&data);
        let owner = c.link()?.id;
        let place =
            if self.excluded.contains(&owner) || !Owner::read(&self.bytes(game, owner)?)?.active {
                None
            } else {
                let local = shapes::local(c.floats()?, c.floats()?, c.floats()?)?;
                c.list(12)?;
                let parent = c.link()?;
                if parent.id == 0 {
                    Some(local)
                } else if parent.file != 0 {
                    return Err(invalid("Parent in another file"));
                } else {
                    self.place(game, parent.id, depth + 1)?
                        .map(|parent| combine(&parent, &local))
                }
            };
        self.places.insert(id, place);
        Ok(place)
    }

    /// Whether this box is the pane of a breakable window.
    fn pane(&mut self, game: &mut Game, place: i64, collider: i64) -> io::Result<bool> {
        let father = |data: &[u8]| {
            let mut c = Cursor::new(data);
            c.take(12 + 40)?;
            c.list(12)?;
            c.link()
        };
        let parent = father(&self.bytes(game, place)?)?;
        if parent.file != 0 || parent.id == 0 {
            return Ok(false);
        }
        let owner = Cursor::new(&self.bytes(game, parent.id)?).link()?;
        let Some(&Some(window)) = self.windows.get(&owner.id).filter(|_| owner.file == 0) else {
            return Ok(false);
        };
        let data = self.assets.bytes(&mut game.disk, window)?;
        let mut c = Cursor::new(&data);
        // The object, a flag, the script, the names of the behaviour and of the
        // pane and another number come before the link to the pane.
        let linked = (|| {
            c.take(28)?;
            c.text()?;
            c.text()?;
            c.take(4)?;
            c.link()
        })();
        // An unreadable window proves nothing about this box, so it stays solid.
        Ok(linked.is_ok_and(|link| {
            link == Link {
                file: 0,
                id: collider,
            }
        }))
    }

    /// Add a collider if it is solid and doesn't move. Returns what it was.
    fn collider(
        &mut self,
        game: &mut Game,
        entry: Entry,
        layers: &BTreeSet<u32>,
        out: &mut Surface,
    ) -> io::Result<&'static str> {
        let class = self.assets.class(entry);
        let data = self.assets.bytes(&mut game.disk, entry)?;
        let mut c = Cursor::new(&data);
        let head = Collider::read(&mut c, class)?;
        if !head.solid {
            return Ok("disabled_or_trigger");
        }
        let owner = Owner::read(&self.bytes(game, head.owner)?)?;
        if !layers.contains(&owner.layer) {
            return Ok("other_layer");
        }
        let mut place = None;
        for part in owner.parts.iter().filter(|part| part.file == 0) {
            if TRANSFORMS.contains(&self.assets.class(self.assets.find(part.id)?)) {
                place = Some(part.id);
                break;
            }
        }
        let place = place.ok_or_else(|| invalid("Object without a place"))?;
        let Some(m) = self.place(game, place, 0)? else {
            return Ok("inactive_or_dynamic");
        };
        // The rest has to end where the object ends. Anything else means that
        // the game changed its format.
        let ends = |c: &Cursor| match c.left() {
            0..4 => Ok(()),
            _ => Err(invalid("Unknown collider format")),
        };
        match class {
            BOX => {
                let (size, center) = (c.floats::<3>()?, c.floats::<3>()?);
                ends(&c)?;
                if !self.windows.is_empty()
                    && PANES.contains(&&*owner.name)
                    && self.pane(game, place, entry.id)?
                {
                    let flat = size.iter().filter(|v| **v == 0.).count();
                    let valid = size.iter().all(|v| v.is_finite() && *v >= 0.);
                    if !valid || flat > 1 {
                        return Err(invalid("Invalid window"));
                    }
                    return Ok("breakable_window");
                }
                out.add(&m, &shapes::cuboid(size, center)?)?;
                Ok("BoxCollider")
            }
            SPHERE => {
                let radius = c.f32()?.into();
                let center = c.floats()?;
                ends(&c)?;
                out.add(&m, &shapes::round(radius, None, center)?)?;
                Ok("SphereCollider")
            }
            CAPSULE => {
                let [radius, height] = c.floats()?;
                let axis = c.i32()?;
                let center = c.floats()?;
                ends(&c)?;
                out.add(&m, &shapes::round(radius, Some((height, axis)), center)?)?;
                Ok("CapsuleCollider")
            }
            MESH => {
                c.u8()?;
                c.align()?;
                c.take(4)?;
                let link = c.link()?;
                ends(&c)?;
                if link.id == 0 {
                    return Ok("empty_reference");
                }
                out.add(&m, &*game.mesh(self, link)?)?;
                Ok("MeshCollider")
            }
            _ => {
                let link = c.link()?;
                c.u8()?;
                ends(&c)?;
                if link.id == 0 {
                    return Ok("empty_reference");
                }
                let (_, assets) = game.linked(self, link)?;
                let ground = assets.find(link.id)?;
                if assets.class(ground) != 156 {
                    return Err(invalid("Expected a terrain"));
                }
                let data = assets.bytes(&mut game.disk, ground)?;
                shapes::terrain(&data, |strip| out.add(&m, &strip))?;
                Ok("TerrainCollider")
            }
        }
    }
}
