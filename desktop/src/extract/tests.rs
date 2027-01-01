use super::files::{Assets, Cursor, Disk};
use super::shapes::Shape;
use super::*;
use crate::tracking::Library;
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};

const ENGINE: &str = "6000.5.7f1";

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn i32(mut self, values: &[i32]) -> Self {
        self.0.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        self
    }
    fn f32(mut self, values: &[f32]) -> Self {
        self.0.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        self
    }
    fn raw(mut self, bytes: &[u8]) -> Self {
        self.0.extend(bytes);
        self
    }
    fn link(self, file: i32, id: i64) -> Self {
        self.i32(&[file]).raw(&id.to_le_bytes())
    }
    /// Text or an array of bytes.
    fn list(self, bytes: &[u8]) -> Self {
        self.i32(&[bytes.len() as i32]).raw(bytes).align()
    }
    fn align(mut self) -> Self {
        self.0.resize(self.0.len().next_multiple_of(4), 0);
        self
    }
}

fn new() -> Bytes {
    Bytes::default()
}

struct Object {
    class: i32,
    script: i16,
    data: Vec<u8>,
}

fn object(class: i32, data: Bytes) -> Object {
    Object {
        class,
        script: -1,
        data: data.0,
    }
}

/// A Unity file whose objects are numbered from 1. `tree` describes them all.
fn unity(
    engine: &str,
    objects: &[Object],
    scripts: &[i64],
    links: &[&str],
    tree: &[u8],
) -> Vec<u8> {
    let mut meta = new()
        .raw(engine.as_bytes())
        .raw(&[0])
        .i32(&[19])
        .raw(&[u8::from(!tree.is_empty())])
        .i32(&[objects.len() as i32]);
    for o in objects {
        meta = meta.i32(&[o.class]).raw(&[0]).raw(&o.script.to_le_bytes());
        meta = meta.raw(&[0; 32][..if o.class == 114 { 32 } else { 16 }]);
        if !tree.is_empty() {
            meta = meta
                .raw(&[0; 16])
                .i32(&[tree.len() as i32])
                .raw(tree)
                .i32(&[0]);
        }
    }
    meta = meta.i32(&[objects.len() as i32]);
    let mut data = vec![];
    for (i, o) in objects.iter().enumerate() {
        meta = meta.align().raw(&(i as i64 + 1).to_le_bytes());
        meta = meta.raw(&(data.len() as u64).to_le_bytes());
        meta = meta.i32(&[o.data.len() as i32, i as i32]);
        data.extend(&o.data);
        data.resize(data.len().next_multiple_of(8), 0);
    }
    meta = meta.i32(&[scripts.len() as i32]);
    for id in scripts {
        meta = meta.i32(&[1]).align().raw(&id.to_le_bytes());
    }
    meta = meta.i32(&[links.len() as i32]);
    for link in links {
        meta = meta.raw(&[0; 21]).raw(link.as_bytes()).raw(&[0]);
    }
    let start = (48 + meta.0.len()).next_multiple_of(16);
    let mut out = vec![0; 8];
    out.extend(23u32.to_be_bytes());
    out.extend([0; 8]);
    out.extend((meta.0.len() as u32).to_be_bytes());
    out.extend(((start + data.len()) as u64).to_be_bytes());
    out.extend((start as u64).to_be_bytes());
    out.resize(48, 0);
    out.extend(meta.0);
    out.resize(start, 0);
    out.extend(data);
    out
}

/// The parts of a scene list this app reads: name, server, children, scenes.
fn list_tree() -> Vec<u8> {
    let rows = [
        (0, "MonoBehaviour", "Base", false),
        (1, "string", "m_Name", false),
        (1, "string", "ServerName", false),
        (1, "vector", "ChildPresets", false),
        (2, "Array", "Array", false),
        (3, "int", "size", false),
        (3, "PPtr<$ScenesPreset>", "data", false),
        (4, "int", "m_FileID", false),
        (4, "SInt64", "m_PathID", false),
        (1, "SceneResourceKey", "_scenesResourceKeys", false),
        (2, "Array", "Array", false),
        (3, "int", "size", false),
        (3, "SceneResourceKey", "data", false),
        (4, "string", "path", false),
        (4, "UInt8", "_onlyOffline", true),
    ];
    let mut names = vec![];
    let mut nodes = new();
    for (level, kind, name, aligned) in rows {
        // "int" is one of the names that Unity leaves out.
        let place = |text: &str, names: &mut Vec<u8>| match text {
            "int" => (1u32 << 31 | 222) as i32,
            text => {
                let at = names.len() as i32;
                names.extend(text.as_bytes());
                names.push(0);
                at
            }
        };
        let (kind, name) = (place(kind, &mut names), place(name, &mut names));
        nodes = nodes.raw(&[1, 0, level, 0]);
        nodes = nodes.i32(&[kind, name, -1, 0, if aligned { 0x4000 } else { 0 }, 0, 0]);
    }
    new()
        .raw(b"mhtt")
        .i32(&[23, rows.len() as i32, names.len() as i32])
        .raw(&nodes.0)
        .raw(&names)
        .0
}

fn scene_list(name: &str, server: &str, children: &[(i32, i64)], scenes: &[&str]) -> Object {
    let mut data = new().list(name.as_bytes()).list(server.as_bytes());
    data = data.i32(&[children.len() as i32]);
    for (file, id) in children {
        data = data.link(*file, *id);
    }
    data = data.i32(&[scenes.len() as i32]);
    for scene in scenes {
        data = data.list(scene.as_bytes()).raw(&[1]).align();
    }
    object(114, data)
}

/// Compressed blocks may hold everything as it is.
fn packed(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0xf0];
    let mut rest = data.len() - 15;
    while rest >= 255 {
        out.push(255);
        rest -= 255;
    }
    out.push(rest as u8);
    out.extend(data);
    out
}

fn bundle(lists: &[Object]) -> Vec<u8> {
    let file = unity(ENGINE, lists, &[], &[], &list_tree());
    let block = packed(&file);
    let mut info = vec![0; 16];
    for n in [1, file.len() as u32, block.len() as u32] {
        info.extend(n.to_be_bytes());
    }
    info.extend(3u16.to_be_bytes());
    info.extend(1u32.to_be_bytes());
    info.extend(0u64.to_be_bytes());
    info.extend((file.len() as u64).to_be_bytes());
    info.extend(4u32.to_be_bytes());
    info.extend(b"CAB-test\0");
    let short = packed(&info);
    let mut out = b"UnityFS\0\0\0\0\x085.x.x\0".to_vec();
    out.extend(ENGINE.as_bytes());
    out.extend([0; 9]);
    for n in [short.len(), info.len(), 0x243] {
        out.extend((n as u32).to_be_bytes());
    }
    for part in [short, block] {
        out.resize(out.len().next_multiple_of(16), 0);
        out.extend(part);
    }
    out
}

/// An object with a place and one more part, which gets the third number.
struct Thing {
    name: &'static str,
    layer: i32,
    active: bool,
    parent: i64,
    position: [f32; 3],
    scale: [f32; 3],
}

const THING: Thing = Thing {
    name: "Wall",
    layer: 0,
    active: true,
    parent: 0,
    position: [0.; 3],
    scale: [1.; 3],
};

#[derive(Default)]
struct Level {
    objects: Vec<Object>,
}

impl Level {
    /// Returns the number of its place.
    fn add(&mut self, thing: Thing, part: impl FnOnce(Bytes) -> Object) -> i64 {
        let id = self.objects.len() as i64 + 1;
        let owner = new()
            .i32(&[2])
            .link(0, id + 1)
            .link(0, id + 2)
            .i32(&[thing.layer])
            .list(thing.name.as_bytes())
            .raw(&[0, 0, u8::from(thing.active)]);
        let place = new()
            .link(0, id)
            .f32(&[0., 0., 0., 1.])
            .f32(&thing.position)
            .f32(&thing.scale)
            .i32(&[0])
            .link(0, thing.parent);
        self.objects.push(object(1, owner));
        self.objects.push(object(4, place));
        self.objects.push(part(new().link(0, id)));
        id + 1
    }

    fn write(&self, path: PathBuf) {
        // Scripts 1 to 3 are in the first linked file.
        let links = ["globalgamemanagers.assets", "gone.assets"];
        fs::write(path, unity(ENGINE, &self.objects, &[1, 2, 3], &links, &[])).unwrap();
    }
}

fn collider(owner: Bytes, trigger: bool, enabled: bool) -> Bytes {
    owner
        .link(0, 0)
        .i32(&[0, 0, 0])
        .raw(&[trigger.into(), 0, 0, 0, enabled.into(), 0, 0, 0])
}

fn cube(owner: Bytes) -> Object {
    object(
        65,
        collider(owner, false, true).f32(&[2., 4., 6., 0., 0., 0.]),
    )
}

/// One triangle that starts at the second of four points.
fn triangle() -> Object {
    let empty = |floats: bool| {
        let data = new().i32(&[0]);
        let data = if floats { data.f32(&[0., 0.]) } else { data };
        data.i32(&[0, 0]).0
    };
    let mut data = new()
        .list(b"Mesh")
        .i32(&[1, 0, 3, 0, 1, 0, 3])
        .f32(&[0.; 6]);
    data = data.i32(&[0; 4]).i32(&[0; 5]).i32(&[0]); // shapes, bones, flags
    data = data.i32(&[0]).list(&[0, 0, 1, 0, 2, 0]);
    data = data.i32(&[4]).i32(&[1]).raw(&[0, 0, 0, 3]);
    let points = [9., 9., 9., 0., 0., 0., 1., 0., 0., 0., 0., 1f32];
    data = data.list(&new().f32(&points).0);
    for floats in [
        true, true, true, true, false, false, false, true, false, false,
    ] {
        data = data.raw(&empty(floats));
    }
    data = data.i32(&[0]).f32(&[0.; 6]).i32(&[0; 4]).f32(&[0.; 2]);
    object(43, data.raw(&[0; 12]).list(b""))
}

fn ground() -> Object {
    let data = new()
        .list(b"Ground")
        .i32(&[0; 4])
        .i32(&[0, 0])
        .i32(&[0; 10]);
    let data = data.i32(&[0, 0, 0]).i32(&[0; 9]);
    let heights = [0i16, 16383, 32766, 0, 0, 0, 0, 0, 0].map(i16::to_le_bytes);
    let data = data.i32(&[9]).raw(heights.as_flattened()).align();
    let data = data.list(&[1, 0, 1, 1]).i32(&[0]).i32(&[0]).i32(&[0, 0]);
    object(156, data.i32(&[3, 1]).f32(&[2., 10., 4.]).i32(&[0]))
}

struct Fake {
    root: PathBuf,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Fake {
    fn new(level: &Level) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "mm-game-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let fake = Self {
            root: std::env::temp_dir().join(name),
        };
        let _ = fs::remove_dir_all(&fake.root);
        let data = fake.data();
        fs::create_dir_all(data.join("StreamingAssets/Windows/maps")).unwrap();
        fs::create_dir_all(fake.root.join("Logs")).unwrap();
        fake.list(&[scene_list(
            "a.ScenesPreset",
            "x",
            &[],
            &["Assets/Yard.unity"],
        )]);
        let scenes = new().i32(&[2]).list(b"").list(b"Assets/Yard.unity");
        let tags = new().i32(&[0]).i32(&[5]);
        let layers = [
            "Default",
            "Water",
            "Terrain",
            "LowPolyCollider",
            "Level Border",
        ];
        let layers = layers
            .iter()
            .fold(tags, |all, name| all.list(name.as_bytes()));
        let settings = [object(141, scenes), object(78, layers)];
        fs::write(
            data.join("globalgamemanagers"),
            unity(ENGINE, &settings, &[], &[], &[]),
        )
        .unwrap();
        let script = |name: &str| {
            object(
                115,
                new()
                    .list(name.as_bytes())
                    .raw(&[0; 20])
                    .list(name.as_bytes()),
            )
        };
        let scripts = ["Door", "WindowBreaker", "Lamp"].map(script);
        fs::write(
            data.join("globalgamemanagers.assets"),
            unity(ENGINE, &scripts, &[], &[], &[]),
        )
        .unwrap();
        level.write(data.join("level1"));
        fake
    }

    fn data(&self) -> PathBuf {
        self.root.join("EscapeFromTarkov_Data")
    }

    fn walls(&self) -> PathBuf {
        self.root.join("walls")
    }

    fn list(&self, lists: &[Object]) {
        let maps = self.data().join("StreamingAssets/Windows/maps");
        fs::write(maps.join("factory_day_preset.bundle"), bundle(lists)).unwrap();
    }

    fn export(&self) -> io::Result<bool> {
        export(&self.data(), "factory", &self.walls(), |_, _| true)
    }

    /// The corners of each face, and how often each kind was counted.
    fn read(&self) -> (Vec<[[f32; 3]; 3]>, Value) {
        let bytes = fs::read(self.walls().join("maps/factory.bin")).unwrap();
        let row = listing(&self.walls())["maps"]["factory"].clone();
        let mut c = Cursor::new(&bytes);
        assert_eq!(c.take(4).unwrap(), b"TGEO");
        assert_eq!(c.u32().unwrap(), 1);
        let (vertices, triangles) = (c.u32().unwrap(), c.u32().unwrap());
        assert_eq!(row["vertices"], vertices);
        assert_eq!(row["triangles"], triangles);
        let points: Vec<[f32; 3]> = (0..vertices)
            .map(|_| [(); 3].map(|()| c.f32().unwrap()))
            .collect();
        let faces = (0..triangles)
            .map(|_| [(); 3].map(|()| points[c.u32().unwrap() as usize]))
            .collect();
        assert_eq!(c.left(), 0);
        (faces, row["counts"].clone())
    }
}

fn normal([a, b, c]: [[f32; 3]; 3]) -> [f32; 3] {
    let u: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let v: [f32; 3] = std::array::from_fn(|i| c[i] - a[i]);
    std::array::from_fn(|i| u[(i + 1) % 3] * v[(i + 2) % 3] - u[(i + 2) % 3] * v[(i + 1) % 3])
}

fn faces_outward(faces: &[[[f32; 3]; 3]], center: [f32; 3]) -> bool {
    faces.iter().all(|face| {
        let n = normal(*face);
        (0..3).map(|i| n[i] * (face[0][i] - center[i])).sum::<f32>() > 0.
    })
}

#[test]
fn places_walls_through_their_parents_and_keeps_mirrored_ones_facing_out() {
    let mut level = Level::default();
    let parent = level.add(
        Thing {
            position: [100., 10., -20.],
            scale: [2., 1., 1.],
            ..THING
        },
        |owner| object(23, owner),
    );
    for scale in [[1., 1., 1.], [-1., 1., 1.]] {
        level.add(
            Thing {
                parent,
                position: [5., 1., 3.],
                scale,
                ..THING
            },
            cube,
        );
    }
    let fake = Fake::new(&level);
    assert!(fake.export().unwrap());
    let (faces, counts) = fake.read();
    assert_eq!(counts, json!({"BoxCollider":2,"seen":2}));
    assert_eq!(faces.len(), 24);
    for wall in faces.chunks(12) {
        assert!(faces_outward(wall, [110., 11., -17.]));
        for (axis, (low, high)) in [(108., 112.), (9., 13.), (-20., -14.)].iter().enumerate() {
            let values = || wall.iter().flatten().map(|p| p[axis]);
            assert_eq!(values().fold(f32::MAX, f32::min), *low);
            assert_eq!(values().fold(f32::MIN, f32::max), *high);
        }
    }
}

#[test]
fn leaves_out_what_does_not_block_a_player() {
    let mut level = Level::default();
    level.add(THING, |owner| {
        object(65, collider(owner, true, true).f32(&[1.; 6]))
    });
    level.add(THING, |owner| {
        object(65, collider(owner, false, false).f32(&[1.; 6]))
    });
    level.add(Thing { layer: 1, ..THING }, cube);
    let off = level.add(
        Thing {
            active: false,
            ..THING
        },
        |owner| object(23, owner),
    );
    level.add(
        Thing {
            parent: off,
            ..THING
        },
        cube,
    );
    let behaviour = |script: i16| {
        move |owner: Bytes| Object {
            script,
            ..object(
                114,
                owner
                    .raw(&[1, 0, 0, 0])
                    .link(1, script as i64 + 1)
                    .list(b""),
            )
        }
    };
    let door = level.add(THING, behaviour(0));
    level.add(
        Thing {
            parent: door,
            ..THING
        },
        cube,
    );
    let lamp = level.add(THING, behaviour(2));
    level.add(
        Thing {
            parent: lamp,
            ..THING
        },
        cube,
    );
    for kinematic in [0, 1] {
        let body = level.add(THING, |owner| {
            object(
                54,
                owner
                    .f32(&[0.; 13])
                    .i32(&[0, 0])
                    .raw(&[0, 0, 0, kinematic])
                    .i32(&[0; 3]),
            )
        });
        level.add(
            Thing {
                parent: body,
                ..THING
            },
            cube,
        );
    }
    // The pane of a window breaks. The frame beside it doesn't.
    let pane = level.objects.len() as i64 + 6;
    let window = level.add(THING, |owner| {
        let mut window = behaviour(1)(owner);
        window
            .data
            .extend(new().list(b"id").i32(&[7]).link(0, pane).0);
        window
    });
    for _ in 0..2 {
        level.add(
            Thing {
                name: "Obstacle Collider",
                parent: window,
                ..THING
            },
            cube,
        );
    }
    let fake = Fake::new(&level);
    assert!(fake.export().unwrap());
    let (_, counts) = fake.read();
    assert_eq!(
        counts,
        json!({"BoxCollider":3,"breakable_window":1,"disabled_or_trigger":2,
            "inactive_or_dynamic":3,"other_layer":1,"seen":10})
    );
}

#[test]
fn reads_meshes_and_the_ground_and_reports_missing_files() {
    let mut level = Level::default();
    level.objects.push(triangle());
    level.objects.push(ground());
    let mesh = |file: i32, id: i64| {
        move |owner| {
            let data = collider(owner, false, true).raw(&[0; 8]);
            object(64, data.link(file, id))
        }
    };
    level.add(THING, mesh(0, 1));
    level.add(THING, mesh(0, 0));
    level.add(THING, |owner| {
        let data = owner
            .link(0, 0)
            .i32(&[0, 0, 0])
            .raw(&[0, 0, 0, 0, 1, 0, 0, 0]);
        object(154, data.link(0, 2).raw(&[1]))
    });
    let fake = Fake::new(&level);
    assert!(fake.export().unwrap());
    let (faces, counts) = fake.read();
    assert_eq!(
        counts,
        json!({"MeshCollider":1,"TerrainCollider":1,"empty_reference":1,"seen":3})
    );
    assert_eq!(faces[0], [[0., 0., 0.], [1., 0., 0.], [0., 0., 1.]]);
    let ground = &faces[1..];
    assert_eq!(ground.len(), 6);
    assert_eq!(ground[0], [[0., 0., 0.], [0., 0., 4.], [2., 5., 0.]]);
    assert!(ground.iter().all(|face| normal(*face)[1] > 0.));
    // One cell is a hole, as the entrance of a cellar.
    assert!(!ground.iter().flatten().any(|p| *p == [4., 10., 0.]));

    level.add(THING, mesh(2, 1));
    level.write(fake.data().join("level1"));
    assert!(!fake.export().unwrap());
    let row = listing(&fake.walls())["maps"]["factory"].clone();
    assert_eq!(row["status"], "partial");
    assert_eq!(row["counts"]["errors_missing_file"], 1);
}

#[test]
fn balls_and_capsules_have_the_right_size() {
    let bounds = |shape: &Shape, axis: usize| {
        let values = || shape.points.iter().map(|p| p[axis]);
        [
            values().fold(f64::MAX, f64::min),
            values().fold(f64::MIN, f64::max),
        ]
    };
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
    for (stretch, long) in [
        (None, 3),
        (Some((1., 0)), 3),
        (Some((10., 0)), 0),
        (Some((10., 1)), 1),
        (Some((10., 2)), 2),
    ] {
        let shape = shapes::round(2., stretch, [4., -2., 1.]).unwrap();
        // The floor plan tells trees and balls by these numbers.
        assert_eq!(shape.faces.len(), if long < 3 { 256 } else { 224 });
        for (axis, center) in [4., -2., 1.].into_iter().enumerate() {
            let half = if axis == long { 5. } else { 2. };
            assert!(near(bounds(&shape, axis), [center - half, center + half]));
        }
        let faces: Vec<_> = shape
            .faces
            .iter()
            .map(|f| f.map(|i| shape.points[i as usize].map(|v| v as f32)))
            .collect();
        assert!(faces_outward(&faces, [4., -2., 1.]));
    }
    assert!(shapes::round(f64::NAN, None, [0.; 3]).is_err());
    assert!(shapes::round(1., Some((6., 3)), [0.; 3]).is_err());
    assert!(shapes::cuboid([1., 0., 1.], [0.; 3]).is_err());
}

#[test]
fn follows_only_the_scene_lists_the_map_uses() {
    let fake = Fake::new(&Level::default());
    let maps = fake.data().join("StreamingAssets/Windows/maps");
    let read = |lists: &[Object]| {
        fake.list(lists);
        bundle::scenes(&fs::read(maps.join("factory_day_preset.bundle")).unwrap())
    };
    let scenes = read(&[
        scene_list("base.ScenesPreset", "", &[], &["B.unity", "Bots_ai.unity"]),
        scene_list(
            "day.ScenesPreset",
            "Day",
            &[(0, 1)],
            &["A\\C.unity", "b.unity"],
        ),
        scene_list("night.editor", "Night", &[(3, 9)], &["N.unity"]),
    ]);
    assert_eq!(scenes.unwrap(), ["b.unity", "a/c.unity"]);
    let own = scene_list("day.ScenesPreset", "Day", &[], &["a.unity"]);
    let stray = scene_list("other.editor", "day", &[], &["b.unity"]);
    assert!(read(&[own, stray]).is_err());
    let far = scene_list("day.ScenesPreset", "Day", &[(1, 5)], &["a.unity"]);
    assert!(read(&[far]).is_err());
}

#[test]
fn replaces_a_map_only_with_a_complete_one_and_only_when_the_game_changed() {
    let mut level = Level::default();
    level.add(THING, cube);
    let fake = Fake::new(&level);
    let (data, walls) = (fake.data(), fake.walls());
    assert_eq!(data_folder(&fake.root.join("Logs")), Some(data.clone()));
    assert_eq!(data_folder(&data), Some(data.clone()));
    assert_eq!(data_folder(&fake.root), None);
    assert!(!wanted(&data, &walls, "woods"));
    assert!(wanted(&data, &walls, "factory"));

    let other = json!({"format":"TGEO","version":1,"synthetic":false,"maps":{"woods":{"status":"exported"}}});
    fs::create_dir_all(walls.join("maps")).unwrap();
    fs::write(walls.join("maps/woods.part"), "unfinished").unwrap();
    fs::write(walls.join("manifest.json"), other.to_string()).unwrap();
    let stopped = export(&data, "factory", &walls, |_, _| false).unwrap_err();
    assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
    assert!(wanted(&data, &walls, "factory"));
    assert!(fake.export().unwrap());
    assert!(!wanted(&data, &walls, "factory"));
    assert_eq!(listing(&walls)["maps"]["woods"]["status"], "exported");
    let mut library = Library::new(vec![walls.clone()]);
    assert!(library.refresh(|_, _| true));
    assert_eq!((library.len(), library.root()), (1, Some(&*walls)));

    // The map stays open while the marker uses it.
    let old = fs::read(walls.join("maps/factory.bin")).unwrap();
    let mut open = File::open(walls.join("maps/factory.bin")).unwrap();
    level.add(THING, cube);
    level.write(data.join("level1"));
    let globals = data.join("globalgamemanagers");
    let later =
        fs::metadata(&globals).unwrap().modified().unwrap() + std::time::Duration::from_secs(60);
    File::options()
        .write(true)
        .open(&globals)
        .unwrap()
        .set_modified(later)
        .unwrap();
    assert!(wanted(&data, &walls, "factory"));
    assert!(fake.export().unwrap());
    assert!(!wanted(&data, &walls, "factory"));
    assert_eq!(fake.read().0.len(), 24);
    let mut seen = vec![];
    open.read_to_end(&mut seen).unwrap();
    assert_eq!(seen, old);
    assert!(library.refresh(|_, _| true));

    // A map that can't be read any more leaves the last good one.
    Level::default().write(data.join("level1"));
    assert!(fake.export().is_err());
    assert_eq!(fake.read().0.len(), 24);
    let names = fs::read_dir(walls.join("maps")).unwrap();
    let names: Vec<_> = names.map(|f| f.unwrap().file_name()).collect();
    assert_eq!(names, ["factory.bin"]);
}

#[test]
fn a_new_file_format_is_reported_as_unknown() {
    let fake = Fake::new(&Level::default());
    let path = fake.data().join("globalgamemanagers");
    fs::write(&path, unity("6000.9.1f1", &[], &[], &[], &[])).unwrap();
    assert_eq!(
        fake.export().unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    let mut bytes = unity(ENGINE, &[], &[], &[], &[]);
    bytes[11] = 24;
    fs::write(&path, bytes).unwrap();
    assert_eq!(
        fake.export().unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    // Cut off anywhere, a file is an error and nothing worse.
    let mut level = Level::default();
    level.objects.push(triangle());
    let bytes = unity(ENGINE, &level.objects, &[1], &["x"], &[]);
    for end in 0..bytes.len() - 8 {
        let mut disk = Disk::default();
        let file = disk.memory(bytes[..end].to_vec());
        if let Ok(assets) = Assets::read(&mut disk, file) {
            assert!(assets.bytes(&mut disk, assets.entries[0]).is_err());
        }
    }
    for end in 0..level.objects[0].data.len() - 20 {
        let result = shapes::mesh(&level.objects[0].data[..end], |_, _, _| unreachable!());
        assert!(result.is_err());
    }
}

/// What the app does for a new map. Watch the memory of this process.
#[test]
#[ignore = "requires the installed game"]
fn reads_and_prepares_a_map() {
    let data = PathBuf::from(std::env::var_os("MINIMAP_GAME").unwrap());
    let root = std::env::temp_dir().join(format!("mm-prepare-{}", std::process::id()));
    for preset in std::env::var("MINIMAP_MAPS").unwrap().split(',') {
        let start = std::time::Instant::now();
        export(&data, preset, &root, |_, _| true).unwrap();
        let read = start.elapsed().as_secs_f64();
        assert!(Library::new(vec![root.clone()]).refresh(|_, _| true));
        let all = start.elapsed().as_secs_f64();
        println!(
            "{preset}: {read:.1} s to read, {:.1} s to prepare",
            all - read
        );
    }
    fs::remove_dir_all(&root).unwrap();
}

/// Set MINIMAP_GAME to EscapeFromTarkov_Data, MINIMAP_GEOMETRY to maps from the
/// separate exporter, and MINIMAP_MAPS to the maps to compare.
#[test]
#[ignore = "requires the installed game"]
fn matches_the_separate_exporter() {
    let folder = |name| PathBuf::from(std::env::var_os(name).unwrap());
    let (data, other) = (folder("MINIMAP_GAME"), folder("MINIMAP_GEOMETRY"));
    let root = std::env::temp_dir().join(format!("mm-extract-{}", std::process::id()));
    let maps = std::env::var("MINIMAP_MAPS").unwrap();
    let mut failed = vec![];
    for preset in maps.split(',') {
        assert!(wanted(&data, &root, preset));
        let start = std::time::Instant::now();
        let complete = export(&data, preset, &root, |_, _| true).unwrap();
        let time = start.elapsed().as_secs_f64();
        assert!(!wanted(&data, &root, preset));
        let (a, b) = (listing(&root), listing(&other));
        let (a, b) = (&a["maps"][preset], &b["maps"][preset]);
        let path = |root: &Path| root.join("maps").join(format!("{preset}.bin"));
        let mut mine = vec![];
        let mut theirs = vec![];
        File::open(path(&root))
            .unwrap()
            .read_to_end(&mut mine)
            .unwrap();
        File::open(path(&other))
            .unwrap()
            .read_to_end(&mut theirs)
            .unwrap();
        let points = 16 + 12 * a["vertices"].as_u64().unwrap() as usize;
        let same = mine.len() == theirs.len() && mine[..16] == theirs[..16];
        let (mut moved, mut most) = (0, 0f32);
        if same {
            let floats = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap());
            for (x, y) in mine[16..points]
                .chunks_exact(4)
                .zip(theirs[16..points].chunks_exact(4))
            {
                if x != y {
                    moved += 1;
                    most = most.max((floats(x) - floats(y)).abs());
                }
            }
        }
        let faces = same && mine[points..] == theirs[points..];
        println!(
            "{preset}: {time:.1} s, complete {complete}, size {same}, faces {faces}, {moved} of {} values differ by up to {most} m",
            (points - 16) / 4
        );
        if !faces || most > 0.001 {
            println!("  mine {}\n  other {}", a["counts"], b["counts"]);
            failed.push(preset);
        }
    }
    fs::remove_dir_all(&root).unwrap();
    assert!(failed.is_empty(), "{failed:?}");
}
