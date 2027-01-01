//! Read the existing TGEO and TGI1 files in bounded pages. The directory
//! and each referenced page carry separate SHA-256 checksums.
use super::Xz;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const CELL: usize = 8;
const GLOBAL: u32 = u32::MAX;
const MIN_CELL: i32 = -32768;
const MAX_CELL: i32 = 32766;
const PAGE: usize = 4096;
const WORDS: usize = PAGE * 3;
const MAX_ROWS: usize = 32 * 1024 * 1024;
const MAX_CELLS: usize = 1 << 20;
const MAX_IDS: usize = 64 * 1024 * 1024;
const MAX_QUERY: usize = 4 * 1024 * 1024;
const HEADER: usize = 32;
const HASH: usize = 32;

pub(super) fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

pub(super) fn paths(root: &Path, preset: &str) -> io::Result<(PathBuf, PathBuf)> {
    if preset.is_empty()
        || preset.len() > 128
        || !preset.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || (i > 0 && matches!(b, b'_' | b'-'))
        })
    {
        return Err(invalid("Invalid TGEO preset name"));
    }
    Ok((
        root.join("maps").join(format!("{preset}.bin")),
        root.join("index").join(format!("{preset}.tidx")),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) struct Vertex {
    pub pos: Xz,
    pub y: f64,
}

impl Vertex {
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self {
            pos: Xz::new(x, z),
            y,
        }
    }
}

impl std::ops::Sub for Vertex {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self {
            pos: self.pos - b.pos,
            y: self.y - b.y,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Face {
    pub id: u32,
    pub points: [Vertex; 3],
}

impl Face {
    fn within(&self, center: Xz, r: f64) -> bool {
        let p = &self.points;
        !p.iter().all(|v| v.pos.x > center.x + r)
            && !p.iter().all(|v| v.pos.x < center.x - r)
            && !p.iter().all(|v| v.pos.z > center.z + r)
            && !p.iter().all(|v| v.pos.z < center.z - r)
    }
}

pub(super) trait Triangles {
    fn query(&mut self, center: Xz, r: f64, visit: impl FnMut(Face)) -> io::Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stamp {
    pub len: u64,
    modified_ns: i64,
}

impl Stamp {
    pub fn of(path: &Path) -> io::Result<Self> {
        Self::read(&File::open(path)?)
    }

    fn read(file: &File) -> io::Result<Self> {
        let stat = file.metadata()?;
        if !stat.is_file() {
            return Err(invalid("Expected a TGEO file"));
        }
        let ns = match stat.modified()?.duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_nanos() as i128,
            Err(e) => -(e.duration().as_nanos() as i128),
        };
        let modified_ns = i64::try_from(ns).map_err(|_| invalid("Invalid TGEO file timestamp"))?;
        Ok(Self {
            len: stat.len(),
            modified_ns,
        })
    }
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn read_at(file: &mut File, offset: usize, len: usize) -> io::Result<Vec<u8>> {
    let mut data = vec![0; len];
    file.seek(SeekFrom::Start(offset as u64))?;
    file.read_exact(&mut data)?;
    Ok(data)
}

/// Open a map for indexing. Fails while another program is still writing it.
fn settled(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

/// Read `rows` groups of three words in order, a few megabytes at a time. Each
/// call gets one page and the number of its first row.
fn pages(
    file: &mut File,
    offset: usize,
    rows: usize,
    mut visit: impl FnMut(usize, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    file.seek(SeekFrom::Start(offset as u64))?;
    let mut data = vec![0; 64 * 4 * WORDS];
    let mut first = 0;
    while first < rows {
        let n = (rows - first).min(64 * PAGE);
        file.read_exact(&mut data[..12 * n])?;
        for page in data[..12 * n].chunks(4 * WORDS) {
            visit(first, page)?;
            first += page.len() / 12;
        }
    }
    Ok(())
}

/// Visit the grid cells a triangle touches. Keep huge or out-of-range surfaces
/// in one shared cell instead of filling millions of ordinary ones.
fn cells(points: [[f32; 3]; 3], mut visit: impl FnMut(u32) -> io::Result<()>) -> io::Result<()> {
    let range = |axis: usize| {
        let [a, b, c] = points.map(|p| p[axis]);
        let cell = |v: f32| (v as f64 / CELL as f64).floor() as i64;
        (cell(a.min(b).min(c)), cell(a.max(b).max(c)))
    };
    let ((x1, x2), (z1, z2)) = (range(0), range(2));
    let (low, high) = (MIN_CELL as i64, MAX_CELL as i64);
    if x1 < low || x2 > high || z1 < low || z2 > high || (x2 - x1 + 1) * (z2 - z1 + 1) > 64 {
        return visit(GLOBAL);
    }
    for x in x1..=x2 {
        for z in z1..=z2 {
            visit(((x - low) * 65536 + z - low) as u32)?;
        }
    }
    Ok(())
}

/// Write the index of one map next to it. An existing index is replaced only
/// by a complete new one.
pub(super) fn build(
    root: &Path,
    preset: &str,
    vertices: usize,
    triangles: usize,
) -> io::Result<()> {
    let (map, index) = paths(root, preset)?;
    let mut file = settled(&map)?;
    let stamp = Stamp::read(&file)?;
    let header = read_at(&mut file, 0, 16)?;
    if &header[..4] != b"TGEO" || word(&header, 4) != 1 {
        return Err(invalid("Expected TGEO version 1"));
    }
    if word(&header, 8) as usize != vertices
        || word(&header, 12) as usize != triangles
        || !(3..=MAX_ROWS).contains(&vertices)
        || !(1..=MAX_ROWS).contains(&triangles)
        || stamp.len != (16 + 12 * (vertices + triangles)) as u64
    {
        return Err(invalid("Invalid TGEO counts or size"));
    }

    let mut digests = vec![];
    let mut points: Vec<[f32; 3]> = Vec::with_capacity(vertices);
    pages(&mut file, 16, vertices, |_, page| {
        digests.extend(Sha256::digest(page));
        for row in page.chunks_exact(12) {
            let point = [0, 4, 8].map(|at| f32::from_bits(word(row, at)));
            if !point.iter().all(|v| v.is_finite()) {
                return Err(invalid("Nonfinite TGEO vertex"));
            }
            points.push(point);
        }
        Ok(())
    })?;
    let corners = |row: &[u8]| -> io::Result<[[f32; 3]; 3]> {
        let mut out = [[0.; 3]; 3];
        for (i, corner) in out.iter_mut().enumerate() {
            *corner = *points
                .get(word(row, 4 * i) as usize)
                .ok_or_else(|| invalid("Invalid TGEO vertex index"))?;
        }
        Ok(out)
    };

    // Count first, then fill one array. Large maps have tens of millions of rows.
    let faces = 16 + 12 * vertices;
    let mut counts: HashMap<u32, u32> = HashMap::new();
    let mut total = 0;
    pages(&mut file, faces, triangles, |_, page| {
        digests.extend(Sha256::digest(page));
        for row in page.chunks_exact(12) {
            cells(corners(row)?, |key| {
                total += 1;
                *counts.entry(key).or_default() += 1;
                Ok(())
            })?;
        }
        if total > MAX_IDS || counts.len() > MAX_CELLS {
            return Err(invalid("Too many TGEO cells"));
        }
        Ok(())
    })?;
    let mut meta = b"TGI1".to_vec();
    for n in [vertices, triangles, counts.len(), total, CELL] {
        meta.extend((n as u32).to_le_bytes());
    }
    meta.extend(stamp.modified_ns.to_le_bytes());
    let mut next = 0u32;
    for (key, count) in BTreeMap::from_iter(&counts) {
        meta.extend(key.to_le_bytes());
        meta.extend(next.to_le_bytes());
        next += count;
    }
    meta.extend(next.to_le_bytes());
    // From here on the counts are the place of each cell's next row.
    for row in meta[HEADER..].chunks_exact(8) {
        counts.insert(word(row, 0), word(row, 4));
    }
    let mut ids = vec![0; 4 * total];
    pages(&mut file, faces, triangles, |first, page| {
        for (i, row) in page.chunks_exact(12).enumerate() {
            cells(corners(row)?, |key| {
                let at = counts.get_mut(&key).unwrap();
                let place = 4 * *at as usize;
                ids[place..place + 4].copy_from_slice(&((first + i) as u32).to_le_bytes());
                *at += 1;
                Ok(())
            })?;
        }
        Ok(())
    })?;
    for page in ids.chunks(4 * WORDS) {
        digests.extend(Sha256::digest(page));
    }
    meta.extend(digests);
    meta.extend(Sha256::digest(&meta));

    fs::create_dir_all(index.parent().unwrap())?;
    let temp = index.with_extension("tmp");
    let write = || {
        let mut out = File::create(&temp)?;
        out.write_all(&meta)?;
        out.write_all(&ids)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&temp, &index)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

struct Pages {
    offset: usize,
    words: usize,
    hashes: Vec<u8>,
    limit: usize,
    vertices: bool,
    // At most 8192 slots. Index directly on the hot per-vertex path,
    // while storing bytes only for the bounded FIFO of recent pages.
    cache: Vec<Option<Box<[u8]>>>,
    order: VecDeque<usize>,
}

impl Pages {
    fn new(offset: usize, words: usize, hashes: &[u8], limit: usize, vertices: bool) -> Self {
        Self {
            offset,
            words,
            hashes: hashes.to_vec(),
            limit,
            vertices,
            cache: vec![None; words.div_ceil(WORDS)],
            order: VecDeque::new(),
        }
    }

    fn page(&mut self, file: &mut File, n: usize) -> io::Result<&[u8]> {
        let first = n * WORDS;
        if first >= self.words {
            return Err(invalid("Invalid TGEO page"));
        }
        if self.cache[n].is_none() {
            let bytes = read_at(
                file,
                self.offset + first * 4,
                (self.words - first).min(WORDS) * 4,
            )?;
            if Sha256::digest(&bytes)[..] != self.hashes[n * HASH..(n + 1) * HASH] {
                return Err(invalid("Corrupt or stale TGEO page"));
            }
            if self.vertices
                && bytes
                    .chunks_exact(4)
                    .any(|b| !f32::from_le_bytes(b.try_into().unwrap()).is_finite())
            {
                return Err(invalid("Nonfinite TGEO vertex"));
            }
            if self.order.len() == self.limit {
                self.cache[self.order.pop_front().unwrap()] = None;
            }
            self.order.push_back(n);
            self.cache[n] = Some(bytes.into_boxed_slice());
        }
        Ok(self.cache[n].as_deref().unwrap())
    }

    fn triple(&mut self, file: &mut File, id: usize) -> io::Result<[u32; 3]> {
        if id >= self.words / 3 {
            return Err(invalid("Invalid TGEO triangle or vertex index"));
        }
        let page = self.page(file, id / PAGE)?;
        let offset = id % PAGE * 12;
        Ok([
            word(page, offset),
            word(page, offset + 4),
            word(page, offset + 8),
        ])
    }
}

pub(super) struct Index {
    pub vertices: usize,
    pub triangles: usize,
    map: File,
    index: File,
    map_stamp: Stamp,
    index_stamp: Stamp,
    directory: Vec<(u32, u32)>,
    points: Pages,
    faces: Pages,
    ids: Pages,
}

impl Index {
    pub fn open(root: &Path, preset: &str) -> io::Result<Self> {
        let (map, index) = paths(root, preset)?;
        let mut map = File::open(map)?;
        let mut index = File::open(index)?;
        let map_stamp = Stamp::read(&map)?;
        let index_stamp = Stamp::read(&index)?;
        let source = read_at(&mut map, 0, 16)?;
        if &source[..4] != b"TGEO" || word(&source, 4) != 1 {
            return Err(invalid("Expected TGEO version 1"));
        }
        let vertices = word(&source, 8) as usize;
        let triangles = word(&source, 12) as usize;
        if !(3..=MAX_ROWS).contains(&vertices)
            || !(1..=MAX_ROWS).contains(&triangles)
            || map_stamp.len != (16 + 12 * (vertices + triangles)) as u64
        {
            return Err(invalid("Invalid TGEO counts or size"));
        }

        let header = read_at(&mut index, 0, HEADER)?;
        if &header[..4] != b"TGI1" || word(&header, 20) as usize != CELL {
            return Err(invalid("Invalid TGEO index"));
        }
        if word(&header, 4) as usize != vertices
            || word(&header, 8) as usize != triangles
            || i64::from_le_bytes(header[24..32].try_into().unwrap()) != map_stamp.modified_ns
        {
            return Err(invalid("Stale TGEO index"));
        }
        let cells = word(&header, 12) as usize;
        let ids = word(&header, 16) as usize;
        if !(1..=MAX_CELLS).contains(&cells) || !(triangles..=MAX_IDS).contains(&ids) {
            return Err(invalid("Invalid TGEO index counts"));
        }
        let hashes = HEADER + 8 * cells + 4;
        let face_hash = hashes + vertices.div_ceil(PAGE) * HASH;
        let id_hash = face_hash + triangles.div_ceil(PAGE) * HASH;
        let checksum = id_hash + ids.div_ceil(WORDS) * HASH;
        let data = checksum + HASH;
        if index_stamp.len != (data + 4 * ids) as u64 {
            return Err(invalid("Invalid TGEO index size"));
        }
        let meta = read_at(&mut index, 0, data)?;
        if header != meta[..HEADER] || Sha256::digest(&meta[..checksum])[..] != meta[checksum..] {
            return Err(invalid("Corrupt TGEO index directory"));
        }
        let mut directory = Vec::with_capacity(cells);
        for row in meta[HEADER..hashes - 4].chunks_exact(8) {
            let (key, start) = (word(row, 0), word(row, 4));
            if let Some(&(prev, offset)) = directory.last() {
                if prev >= key || offset >= start {
                    return Err(invalid("Unsorted TGEO index directory"));
                }
            } else if start != 0 {
                return Err(invalid("Invalid TGEO index offsets"));
            }
            if start as usize >= ids {
                return Err(invalid("Invalid TGEO index offsets"));
            }
            directory.push((key, start));
        }
        if word(&meta, hashes - 4) as usize != ids {
            return Err(invalid("Invalid TGEO index offsets"));
        }
        Ok(Self {
            vertices,
            triangles,
            map,
            index,
            map_stamp,
            index_stamp,
            directory,
            points: Pages::new(16, 3 * vertices, &meta[hashes..face_hash], 96, true),
            faces: Pages::new(
                16 + 12 * vertices,
                3 * triangles,
                &meta[face_hash..id_hash],
                96,
                false,
            ),
            ids: Pages::new(data, ids, &meta[id_hash..checksum], 32, false),
        })
    }

    /// Keep this many pages in memory, for a caller that reads the whole map.
    pub fn keep(mut self, pages: usize) -> Self {
        for part in [&mut self.points, &mut self.faces, &mut self.ids] {
            part.limit = pages;
        }
        self
    }

    pub fn triangle(&mut self, id: usize) -> io::Result<[Vertex; 3]> {
        let indices = self.faces.triple(&mut self.map, id)?;
        let mut points = [Vertex::default(); 3];
        for (p, i) in points.iter_mut().zip(indices) {
            let [x, y, z] = self
                .points
                .triple(&mut self.map, i as usize)?
                .map(|bits| f32::from_bits(bits) as f64);
            *p = Vertex::new(x, y, z);
        }
        Ok(points)
    }

    /// The triangles of each mesh. The exporter writes one mesh after the
    /// other, each with its own range of vertices.
    pub fn meshes(&mut self) -> io::Result<Vec<Range<usize>>> {
        // The first vertex of each triangle, and the last one up to it.
        let mut first = Vec::with_capacity(self.triangles);
        let mut last = Vec::with_capacity(self.triangles);
        let mut most = 0;
        for id in 0..self.triangles {
            let [a, b, c] = self.faces.triple(&mut self.map, id)?;
            most = most.max(a).max(b).max(c);
            first.push(a.min(b).min(c));
            last.push(most);
        }
        let mut out = vec![];
        let (mut end, mut least) = (self.triangles, u32::MAX);
        for id in (0..self.triangles).rev() {
            least = least.min(first[id]);
            if id == 0 || least > last[id - 1] {
                out.push(id..end);
                end = id;
            }
        }
        out.reverse();
        Ok(out)
    }

    fn candidates(&mut self, center: Xz, r: f64) -> io::Result<Vec<u32>> {
        let mut ranges = Vec::new();
        let mut total = 0;
        let mut include = |key| -> io::Result<()> {
            let Ok(i) = self.directory.binary_search_by_key(&key, |row| row.0) else {
                return Ok(());
            };
            let start = self.directory[i].1 as usize;
            let end = self
                .directory
                .get(i + 1)
                .map_or(self.ids.words, |row| row.1 as usize);
            total += end - start;
            if total > MAX_QUERY {
                return Err(invalid("Too many TGEO candidates"));
            }
            ranges.push((start, end));
            Ok(())
        };
        include(GLOBAL)?;
        let cells = |v: f64| {
            let start = (((v - r) / CELL as f64).floor() as i32).max(MIN_CELL);
            let end = (((v + r) / CELL as f64).floor() as i32).min(MAX_CELL);
            start..=end
        };
        for x in cells(center.x) {
            for z in cells(center.z) {
                include((((x - MIN_CELL) as u32) << 16) | (z - MIN_CELL) as u32)?;
            }
        }
        let mut result = Vec::with_capacity(total);
        for (mut start, end) in ranges {
            while start < end {
                let page = self.ids.page(&mut self.index, start / WORDS)?;
                let begin = start % WORDS;
                let n = (end - start).min(page.len() / 4 - begin);
                result.extend(
                    page[4 * begin..4 * (begin + n)]
                        .chunks_exact(4)
                        .map(|p| word(p, 0)),
                );
                start += n;
            }
        }
        result.sort_unstable();
        result.dedup();
        Ok(result)
    }
}

impl Triangles for Index {
    fn query(&mut self, center: Xz, r: f64, mut visit: impl FnMut(Face)) -> io::Result<()> {
        if !center.x.is_finite() || !center.z.is_finite() || !(0.0..=256.0).contains(&r) {
            return Err(invalid("Expected finite X/Z and a radius of 0–256 m"));
        }
        if Stamp::read(&self.map)? != self.map_stamp
            || Stamp::read(&self.index)? != self.index_stamp
        {
            return Err(invalid("TGEO files changed during use"));
        }
        for id in self.candidates(center, r)? {
            let points = self.triangle(id as usize)?;
            let face = Face { id, points };
            if face.within(center, r) {
                visit(face);
            }
        }
        Ok(())
    }
}
#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    fn words(bytes: &mut Vec<u8>, values: &[u32]) {
        bytes.extend(values.iter().flat_map(|x| x.to_le_bytes()));
    }

    pub struct Fixture(pub PathBuf);

    impl Fixture {
        pub fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let name = format!(
                "mm-tgeo-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let root = std::env::temp_dir().join(name);
            fs::create_dir(&root).unwrap();
            fs::create_dir(root.join("maps")).unwrap();
            fs::create_dir(root.join("index")).unwrap();
            Self(root)
        }

        // Tiny tests may place all faces in GLOBAL. Production reading also
        // has to merge duplicate source IDs found in ordinary cells.
        pub fn write(
            &self,
            name: &str,
            points: &[[f32; 3]],
            faces: &[[u32; 3]],
            cells: &[(u32, Vec<u32>)],
        ) {
            let (map, index) = paths(&self.0, name).unwrap();
            let counts = [points.len() as u32, faces.len() as u32];
            let mut src = b"TGEO".to_vec();
            words(&mut src, &[1, counts[0], counts[1]]);
            for point in points {
                words(&mut src, &point.map(f32::to_bits));
            }
            for face in faces {
                words(&mut src, face);
            }
            fs::write(&map, &src).unwrap();
            let stamp = Stamp::read(&File::open(map).unwrap()).unwrap();
            let mut meta = b"TGI1".to_vec();
            let ids = cells.iter().map(|(_, ids)| ids.len()).sum::<usize>();
            words(
                &mut meta,
                &[counts[0], counts[1], cells.len() as u32, ids as u32, 8],
            );
            meta.extend(stamp.modified_ns.to_le_bytes());
            let mut refs = vec![];
            for (key, list) in cells {
                words(&mut meta, &[*key, (refs.len() / 4) as u32]);
                words(&mut refs, list);
            }
            words(&mut meta, &[ids as u32]);
            let (pts, tri) = src[16..].split_at(12 * points.len());
            for data in [pts, tri, &refs] {
                for page in data.chunks(WORDS * 4) {
                    meta.extend(Sha256::digest(page));
                }
            }
            meta.extend(Sha256::digest(&meta));
            meta.extend(refs);
            fs::write(index, meta).unwrap();
        }

        /// Write meshes as the exporter does, each with its own vertices.
        pub fn export(&self, name: &str, meshes: &[Vec<Tri>]) {
            let (mut points, mut faces) = (vec![], vec![]);
            for mesh in meshes {
                let at = |v: &Vertex| [v.pos.x, v.y, v.pos.z].map(|n| n as f32);
                let mut own: Vec<_> = mesh.iter().flatten().map(at).collect();
                own.sort_by(|a, b| a.partial_cmp(b).unwrap());
                own.dedup();
                let start = points.len() as u32;
                let id = |v: Vertex| {
                    let order = |p: &[f32; 3]| p.partial_cmp(&at(&v)).unwrap();
                    own.binary_search_by(order).unwrap() as u32
                };
                faces.extend(mesh.iter().map(|face| face.map(|v| start + id(v))));
                points.extend(own);
            }
            let ids = (0..faces.len() as u32).collect();
            self.write(name, &points, &faces, &[(GLOBAL, ids)]);
        }

        pub fn factory(&self) {
            self.write(
                "factory",
                &[
                    [-20., 0., -20.],
                    [20., 0., -20.],
                    [0., 0., 20.],
                    [-5., 0., 1.],
                    [5., 0., 1.],
                    [5., 2., 1.],
                    [-5., 2., 1.],
                ],
                &[[0, 1, 2], [3, 4, 5], [3, 5, 6]],
                &[(GLOBAL, vec![0, 1, 2])],
            );
            fs::write(self.0.join("manifest.json"),r#"{"format":"TGEO","version":1,"synthetic":false,"maps":{"factory":{"vertices":7,"triangles":3,"status":"partial"}}}"#).unwrap();
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub type Tri = [Vertex; 3];

    pub fn cuboid([left, right, bottom, top, back, front]: [f64; 6]) -> Vec<Tri> {
        let v = [back, front]
            .into_iter()
            .flat_map(|z| {
                [
                    Vertex::new(left, bottom, z),
                    Vertex::new(right, bottom, z),
                    Vertex::new(right, top, z),
                    Vertex::new(left, top, z),
                ]
            })
            .collect::<Vec<_>>();
        [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
            [0, 1, 5],
            [0, 5, 4],
            [2, 3, 7],
            [2, 7, 6],
        ]
        .map(|face| face.map(|id| v[id]))
        .to_vec()
    }

    pub fn floor(y: f64, left: f64, right: f64, back: f64, front: f64) -> Vec<Tri> {
        let a = Vertex::new(left, y, back);
        let b = Vertex::new(left, y, front);
        let c = Vertex::new(right, y, front);
        let d = Vertex::new(right, y, back);
        vec![[a, b, c], [a, c, d]]
    }

    pub fn ground() -> Vec<Tri> {
        floor(-0.05, -4.0, 4.0, -4.0, 4.0)
    }

    #[derive(Default)]
    pub struct Mesh(pub Vec<Tri>);
    impl Triangles for Mesh {
        fn query(&mut self, center: Xz, r: f64, mut visit: impl FnMut(Face)) -> io::Result<()> {
            for (id, &points) in self.0.iter().enumerate() {
                let face = Face {
                    id: id as u32,
                    points,
                };
                if face.within(center, r) {
                    visit(face);
                }
            }
            Ok(())
        }
    }

    #[test]
    fn bounded_fifo_reloads_and_rechecks_an_evicted_page() {
        let f = Fixture::new();
        let data = f.0.join("pages.bin");
        let mut bytes = vec![0; 2 * WORDS * 4 + 12];
        bytes[WORDS * 4] = 1;
        bytes[2 * WORDS * 4] = 2;
        fs::write(&data, &bytes).unwrap();
        let mut reader = File::open(&data).unwrap();
        let mut hashes = Vec::new();
        for page in bytes.chunks(WORDS * 4) {
            hashes.extend(Sha256::digest(page));
        }
        let mut pages = Pages::new(0, bytes.len() / 4, &hashes, 2, false);
        for n in 0..3 {
            assert_eq!(pages.page(&mut reader, n).unwrap()[0], n as u8);
        }
        assert!(pages.cache[0].is_none());
        assert_eq!(pages.order.len(), 2);
        bytes[0] ^= 1;
        fs::write(&data, bytes).unwrap();
        assert!(pages.page(&mut reader, 0).is_err());
        assert_eq!(pages.order.len(), 2);
    }

    #[test]
    fn rejects_bad_names_ranges_and_invalid_data() {
        let f = Fixture::new();
        for name in [
            "..\\other",
            "../other",
            "a/b",
            "x.bin",
            "",
            "_a",
            "foo:A",
            "CAP",
        ] {
            assert!(paths(&f.0, name).is_err());
        }
        f.factory();
        let mut reader = Index::open(&f.0, "factory").unwrap();
        for (x, z, r) in [
            (0.0, 0.0, 257.0),
            (0.0, 0.0, -0.01),
            (f64::NAN, 0.0, 0.0),
            (0.0, f64::INFINITY, 0.0),
        ] {
            assert!(reader.query(Xz::new(x, z), r, |_| panic!()).is_err());
        }
        for (p, face, id) in [(f32::NAN, 2, 0), (0.0, 3, 0), (0.0, 2, 1)] {
            f.write(
                "bad",
                &[[p, 0.0, 0.0]; 3],
                &[[0, 1, face]],
                &[(GLOBAL, vec![id])],
            );
            let mut index = Index::open(&f.0, "bad").unwrap();
            assert!(index.query(Xz::default(), 1.0, |_| panic!()).is_err());
        }
        f.write(
            "order",
            &[[0.0; 3]; 3],
            &[[0, 1, 2]],
            &[(3, vec![0]), (1, vec![0])],
        );
        assert!(Index::open(&f.0, "order").is_err());
    }

    #[test]
    fn merges_source_ids_across_cells_and_reads_partial_pages_lazily() {
        let f = Fixture::new();
        let mut points = vec![[100.0, 4.0, 100.0]; 70000];
        points[0] = [1.0, 0.0, 1.0];
        points[21000] = [2.0, 1.0, 2.0];
        points[69999] = [3.0, 2.0, 3.0];
        let mut faces = vec![[0, 21000, 69999]; 12300];
        faces.push([4, 5, 6]);
        f.write(
            "yard",
            &points,
            &faces,
            &[
                (0x80008000, (0..12300).rev().collect()),
                (0x800c800c, vec![12300]),
                (GLOBAL, vec![1, 0, 2]),
            ],
        );
        let mut index = Index::open(&f.0, "yard").unwrap();
        let mut count = 0;
        index
            .query(Xz::new(1.0, 1.0), 1.0, |face| {
                assert_eq!(face.id, count);
                assert_eq!(face.points[2].y, 2.0);
                count += 1;
            })
            .unwrap();
        assert_eq!(count, 12300);
        assert_eq!(index.points.order.len(), 3);
        assert_eq!(index.ids.order.len(), 2);
        let mut ids = vec![];
        index
            .query(Xz::new(100.0, 100.0), 0.0, |face| ids.push(face.id))
            .unwrap();
        assert_eq!(ids, [12300]);
    }

    #[test]
    fn tells_which_triangles_make_a_mesh() {
        let f = Fixture::new();
        let shed = [
            cuboid([0., 1., 0., 2., 0., 9.]),
            cuboid([0., 9., 2., 3., 0., 9.]),
        ]
        .concat();
        f.export("yard", &[ground(), shed, ground(), ground()]);
        let mut index = Index::open(&f.0, "yard").unwrap();
        assert_eq!(index.meshes().unwrap(), [0..2, 2..26, 26..28, 28..30]);
    }

    #[test]
    fn a_built_index_matches_a_full_scan_at_cell_edges_and_for_very_large_faces() {
        let points = [
            [-16., 3., -9.],
            [8., 3., -8.],
            [-7., 3., 10.],
            [0., -12., -8.],
            [0., -7., 4.],
            [8., 30., 0.],
            [-1000., 0., 5.],
            [1000., 1., 5.],
            [0., 7., 5.],
            [400_000., 1., -8.],
            [400_001., 2., -8.],
            [400_000., 1., -9.],
        ];
        let faces = [[0, 1, 2], [3, 4, 5], [0, 1, 2], [6, 7, 8], [9, 10, 11]];
        let f = Fixture::new();
        f.write("yard", &points, &faces, &[(GLOBAL, vec![0, 1, 2, 3, 4])]);
        let old = fs::read(paths(&f.0, "yard").unwrap().1).unwrap();
        // Wrong counts leave the previous index alone.
        assert!(build(&f.0, "yard", 11, 5).is_err());
        assert_eq!(fs::read(paths(&f.0, "yard").unwrap().1).unwrap(), old);
        build(&f.0, "yard", points.len(), faces.len()).unwrap();
        let mut index = Index::open(&f.0, "yard").unwrap();
        assert!(index.directory.len() > 5);
        for x in [-25., -16., -8., 0., 8., 17., 400_000.] {
            for z in [-8., 0., 5., 10., 12.] {
                for r in [0., 0.5, 4., 12.] {
                    let center = Xz::new(x, z);
                    let expected: Vec<_> = (0..faces.len())
                        .filter(|&id| {
                            let points = faces[id].map(|i| {
                                let [x, y, z] = points[i as usize].map(f64::from);
                                Vertex::new(x, y, z)
                            });
                            let id = id as u32;
                            Face { id, points }.within(center, r)
                        })
                        .map(|id| id as u32)
                        .collect();
                    let mut found = vec![];
                    index.query(center, r, |face| found.push(face.id)).unwrap();
                    assert_eq!(found, expected, "at {x}, {z} within {r}");
                }
            }
        }
    }

    #[test]
    fn rejects_stale_metadata_and_corrupt_directory_source_and_reference_pages() {
        let f = Fixture::new();
        f.factory();
        let (map, index) = paths(&f.0, "factory").unwrap();
        let open = || Index::open(&f.0, "factory");
        let saved = fs::read(&index).unwrap();
        for offset in [0, 12, 32] {
            let mut bad = saved.clone();
            bad[offset] ^= 1;
            fs::write(&index, bad).unwrap();
            assert!(open().is_err());
        }
        fs::write(&index, &saved[..saved.len() - 1]).unwrap();
        assert!(open().is_err());
        let mut bad = saved.clone();
        *bad.last_mut().unwrap() ^= 1;
        fs::write(&index, bad).unwrap();
        assert!(open()
            .unwrap()
            .query(Xz::default(), 1.0, |_| panic!())
            .is_err());
        fs::write(&index, &saved).unwrap();
        let original = fs::read(&map).unwrap();
        let stamp = fs::metadata(&map).unwrap().modified().unwrap();
        for offset in [16, original.len() - 1] {
            let mut bad = original.clone();
            bad[offset] ^= 1;
            fs::write(&map, bad).unwrap();
            File::options()
                .write(true)
                .open(&map)
                .unwrap()
                .set_modified(stamp)
                .unwrap();
            assert!(open()
                .unwrap()
                .query(Xz::default(), 1.0, |_| panic!())
                .is_err());
        }
        fs::write(&map, &original).unwrap();
        let file = File::options().write(true).open(map).unwrap();
        file.set_modified(stamp).unwrap();
        let mut reader = open().unwrap();
        reader.query(Xz::default(), 1.0, |_| {}).unwrap();
        file.set_modified(stamp + Duration::from_secs(2)).unwrap();
        assert!(reader.query(Xz::default(), 1.0, |_| panic!()).is_err());
        assert!(open().is_err());
    }
}
