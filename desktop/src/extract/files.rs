//! The game's files, read a small block at a time. The files stay open for
//! others to read, replace or delete, so the game and its launcher don't notice.
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const BLOCK: u64 = 256 * 1024;
/// All blocks together take up to 96 MB.
const BLOCKS: usize = 384;
/// The file format this reader knows. Unity can change it with each version.
const FORMAT: u32 = 23;
const ENGINE: &str = "6000.5.";

pub(super) fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

enum Source {
    File(File),
    Memory(Vec<u8>),
}

#[derive(Default)]
pub(super) struct Disk {
    sources: HashMap<u32, (Source, u64)>,
    blocks: HashMap<(u32, u64), (u64, Vec<u8>)>,
    opened: u32,
    clock: u64,
}

impl Disk {
    pub fn open(&mut self, path: &Path) -> io::Result<u32> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(self.add(Source::File(file), len))
    }

    pub fn memory(&mut self, data: Vec<u8>) -> u32 {
        let len = data.len() as u64;
        self.add(Source::Memory(data), len)
    }

    fn add(&mut self, source: Source, len: u64) -> u32 {
        self.opened += 1;
        self.sources.insert(self.opened, (source, len));
        self.opened
    }

    pub fn close(&mut self, id: u32) {
        self.sources.remove(&id);
        self.blocks.retain(|key, _| key.0 != id);
    }

    pub fn read(&mut self, id: u32, at: u64, len: usize) -> io::Result<Vec<u8>> {
        let (source, size) = self
            .sources
            .get_mut(&id)
            .ok_or_else(|| invalid("Closed file"))?;
        let end = at
            .checked_add(len as u64)
            .filter(|end| *end <= *size)
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        let file = match source {
            Source::Memory(data) => return Ok(data[at as usize..end as usize].to_vec()),
            Source::File(file) => file,
        };
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            let place = at + out.len() as u64;
            let block = place / BLOCK;
            self.clock += 1;
            if !self.blocks.contains_key(&(id, block)) {
                if self.blocks.len() >= BLOCKS {
                    let oldest = self.blocks.iter().min_by_key(|(_, (used, _))| *used);
                    let oldest = *oldest.unwrap().0;
                    self.blocks.remove(&oldest);
                }
                let mut data = vec![0; BLOCK.min(*size - block * BLOCK) as usize];
                file.seek(SeekFrom::Start(block * BLOCK))?;
                file.read_exact(&mut data)?;
                self.blocks.insert((id, block), (self.clock, data));
            }
            let (used, data) = self.blocks.get_mut(&(id, block)).unwrap();
            *used = self.clock;
            let from = (place % BLOCK) as usize;
            let to = data.len().min(from + len - out.len());
            out.extend(&data[from..to]);
        }
        Ok(out)
    }
}

pub(super) struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
}

macro_rules! number {
    ($($name:ident: $type:ty),*) => {
        $(pub fn $name(&mut self) -> io::Result<$type> {
            let bytes = self.take(size_of::<$type>())?;
            Ok(<$type>::from_le_bytes(bytes.try_into().unwrap()))
        })*
    };
}

impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    number!(u8: u8, i16: i16, u16: u16, i32: i32, u32: u32, i64: i64, u64: u64, f32: f32, f64: f64);

    pub fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let bytes = self.data[self.at..]
            .get(..n)
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        self.at += n;
        Ok(bytes)
    }

    pub fn left(&self) -> usize {
        self.data.len() - self.at
    }

    pub fn align(&mut self) -> io::Result<()> {
        self.take((4 - self.at % 4) % 4).map(drop)
    }

    /// The number of items that follow, each at least `size` bytes long.
    pub fn count(&mut self, size: usize) -> io::Result<usize> {
        let n = self.i32()?;
        usize::try_from(n)
            .ok()
            .filter(|n| n.checked_mul(size).is_some_and(|all| all <= self.left()))
            .ok_or_else(|| invalid("Invalid array length"))
    }

    /// An array of items with a fixed size.
    pub fn list(&mut self, size: usize) -> io::Result<&'a [u8]> {
        let n = self.count(size)?;
        let bytes = self.take(n * size)?;
        self.align()?;
        Ok(bytes)
    }

    pub fn text(&mut self) -> io::Result<String> {
        Ok(String::from_utf8_lossy(self.list(1)?).into_owned())
    }

    /// Text that ends with a zero byte.
    pub fn line(&mut self) -> io::Result<String> {
        let rest = &self.data[self.at..];
        let end = rest
            .iter()
            .position(|b| *b == 0)
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        self.at += end + 1;
        Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
    }

    pub fn floats<const N: usize>(&mut self) -> io::Result<[f64; N]> {
        let mut out = [0.; N];
        for v in &mut out {
            *v = self.f32()?.into();
        }
        Ok(out)
    }

    /// A reference to an object: the number of the file and the object's ID.
    pub fn link(&mut self) -> io::Result<Link> {
        Ok(Link {
            file: self.i32()?,
            id: self.i64()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Link {
    /// 0 is the same file. Others count from 1 in the list of linked files.
    pub file: i32,
    pub id: i64,
}

pub(super) struct Node {
    pub level: u8,
    pub kind: String,
    pub name: String,
    pub aligned: bool,
}

pub(super) struct Kind {
    pub class: i32,
    /// The script of a behaviour, as a place in the file's script list.
    script: i16,
    /// Only asset bundles describe their own objects.
    pub tree: Vec<Node>,
}

#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub id: i64,
    at: u64,
    len: u32,
    kind: u32,
}

/// The table of contents of one Unity file.
pub(super) struct Assets {
    pub file: u32,
    pub engine: String,
    kinds: Vec<Kind>,
    pub entries: Vec<Entry>,
    /// The entries by ID, if the file doesn't already list them that way.
    order: Vec<u32>,
    scripts: Vec<Link>,
    links: Vec<String>,
}

impl Assets {
    pub fn read(disk: &mut Disk, file: u32) -> io::Result<Self> {
        let head = disk.read(file, 0, 48)?;
        let big = |at: usize| u32::from_be_bytes(head[at..at + 4].try_into().unwrap());
        if big(8) != FORMAT || head[16] != 0 {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let start = u64::from(big(32)) << 32 | u64::from(big(36));
        let meta = disk.read(file, 48, big(20) as usize)?;
        let mut c = Cursor::new(&meta);
        let engine = c.line()?;
        if !engine.starts_with(ENGINE) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        c.i32()?; // platform
        let described = c.u8()? != 0;
        let mut kinds = vec![];
        for _ in 0..c.count(23)? {
            let class = c.i32()?;
            c.u8()?;
            let script = c.i16()?;
            c.take(if class == 114 { 32 } else { 16 })?;
            let mut tree = vec![];
            if described {
                c.take(16)?;
                let size = c.count(1)?;
                if size > 0 {
                    tree = nodes(c.take(size)?)?;
                }
                for _ in 0..c.count(4)? {
                    c.i32()?;
                }
            }
            kinds.push(Kind {
                class,
                script,
                tree,
            });
        }
        let count = c.count(24)?;
        let mut entries: Vec<Entry> = Vec::with_capacity(count);
        for _ in 0..count {
            c.align()?;
            let entry = Entry {
                id: c.i64()?,
                at: start
                    .checked_add(c.u64()?)
                    .ok_or_else(|| invalid("Invalid object position"))?,
                len: c.u32()?,
                kind: c.u32()?,
            };
            if entry.kind as usize >= kinds.len() {
                return Err(invalid("Invalid object type"));
            }
            entries.push(entry);
        }
        let mut order = vec![];
        if !entries.windows(2).all(|w| w[0].id < w[1].id) {
            order = (0..count as u32).collect();
            order.sort_by_key(|i| entries[*i as usize].id);
        }
        let mut scripts = vec![];
        for _ in 0..c.count(12)? {
            let file = c.i32()?;
            c.align()?;
            let id = c.i64()?;
            scripts.push(Link { file, id });
        }
        let mut links = vec![];
        for _ in 0..c.count(22)? {
            c.line()?;
            c.take(20)?;
            links.push(c.line()?);
        }
        Ok(Self {
            file,
            engine,
            kinds,
            entries,
            order,
            scripts,
            links,
        })
    }

    pub fn find(&self, id: i64) -> io::Result<Entry> {
        let found = if self.order.is_empty() {
            self.entries.binary_search_by_key(&id, |e| e.id)
        } else {
            self.order
                .binary_search_by_key(&id, |i| self.entries[*i as usize].id)
                .map(|i| self.order[i] as usize)
        };
        found
            .map(|i| self.entries[i])
            .map_err(|_| invalid("Missing object"))
    }

    pub fn kind(&self, entry: Entry) -> &Kind {
        &self.kinds[entry.kind as usize]
    }

    pub fn class(&self, entry: Entry) -> i32 {
        self.kind(entry).class
    }

    pub fn script(&self, entry: Entry) -> Option<Link> {
        let place = usize::try_from(self.kind(entry).script).ok()?;
        self.scripts.get(place).copied()
    }

    /// The name of the file a link points to, or none for this file.
    pub fn target(&self, link: Link) -> io::Result<Option<&str>> {
        if link.file == 0 {
            return Ok(None);
        }
        usize::try_from(link.file - 1)
            .ok()
            .and_then(|i| self.links.get(i))
            .and_then(|path| path.rsplit(['/', '\\']).next())
            .map(Some)
            .ok_or_else(|| invalid("Invalid file link"))
    }

    pub fn bytes(&self, disk: &mut Disk, entry: Entry) -> io::Result<Vec<u8>> {
        disk.read(self.file, entry.at, entry.len as usize)
    }
}

/// The names Unity leaves out of a file's own text.
const NAMES: &str = "AABB\0AnimationClip\0AnimationCurve\0AnimationState\0Array\0Base\0BitField\0\
bitset\0bool\0char\0ColorRGBA\0Component\0data\0deque\0double\0dynamic_array\0FastPropertyName\0\
first\0float\0Font\0GameObject\0Generic Mono\0GradientNEW\0GUID\0GUIStyle\0int\0list\0long long\0\
map\0Matrix4x4f\0MdFour\0MonoBehaviour\0MonoScript\0m_ByteSize\0m_Curve\0m_EditorClassIdentifier\0\
m_EditorHideFlags\0m_Enabled\0m_ExtensionPtr\0m_GameObject\0m_Index\0m_IsArray\0m_IsStatic\0\
m_MetaFlag\0m_Name\0m_ObjectHideFlags\0m_PrefabInternal\0m_PrefabParentObject\0m_Script\0\
m_StaticEditorFlags\0m_Type\0m_Version\0Object\0pair\0PPtr<Component>\0PPtr<GameObject>\0\
PPtr<Material>\0PPtr<MonoBehaviour>\0PPtr<MonoScript>\0PPtr<Object>\0PPtr<Prefab>\0PPtr<Sprite>\0\
PPtr<TextAsset>\0PPtr<Texture>\0PPtr<Texture2D>\0PPtr<Transform>\0Prefab\0Quaternionf\0Rectf\0\
RectInt\0RectOffset\0second\0set\0short\0size\0SInt16\0SInt32\0SInt64\0SInt8\0staticvector\0\
string\0TextAsset\0TextMesh\0Texture\0Texture2D\0Transform\0TypelessData\0UInt16\0UInt32\0UInt64\0\
UInt8\0unsigned int\0unsigned long long\0unsigned short\0vector\0Vector2f\0Vector3f\0Vector4f\0\
m_ScriptingClassIdentifier\0Gradient\0Type*\0int2_storage\0int3_storage\0BoundsInt\0\
m_CorrespondingSourceObject\0m_PrefabInstance\0m_PrefabAsset\0FileSize\0Hash128\0\
RenderingLayerMask\0fixed_array\0EntityId\0LoadableObjectId\0LoadableSceneId\0";

/// How the objects of one type are laid out.
fn nodes(blob: &[u8]) -> io::Result<Vec<Node>> {
    let mut c = Cursor::new(blob);
    if c.take(4)? != b"mhtt" || c.u32()? != FORMAT {
        return Err(invalid("Invalid type description"));
    }
    let count = c.count(32)?;
    let texts = c.count(1)?;
    let rows = c.take(32 * count)?;
    let own = c.take(texts)?;
    let name = |at: u32| {
        let (from, at) = match at >> 31 {
            0 => (own, at),
            _ => (NAMES.as_bytes(), at & 0x7fff_ffff),
        };
        Cursor::new(from.get(at as usize..).unwrap_or_default()).line()
    };
    rows.chunks_exact(32)
        .map(|row| {
            let word = |at: usize| u32::from_le_bytes(row[at..at + 4].try_into().unwrap());
            Ok(Node {
                level: row[2],
                kind: name(word(4))?,
                name: name(word(8))?,
                aligned: word(20) & 0x4000 != 0,
            })
        })
        .collect()
}
