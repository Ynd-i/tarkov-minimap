//! A map is a small asset bundle that lists its scenes. The scenes themselves
//! are ordinary files beside the game.
use super::files::{invalid, Assets, Cursor, Disk, Node};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::io;

/// Unpack an LZ4 block.
fn unpack(data: &[u8], size: usize) -> io::Result<Vec<u8>> {
    let mut c = Cursor::new(data);
    let mut out = Vec::with_capacity(size);
    let length = |c: &mut Cursor, nibble: u8| -> io::Result<usize> {
        let mut n = usize::from(nibble);
        let mut last = if nibble == 15 { 255 } else { 0 };
        while last == 255 {
            last = c.u8()?;
            n += usize::from(last);
        }
        Ok(n)
    };
    while c.left() > 0 {
        let token = c.u8()?;
        let literals = length(&mut c, token >> 4)?;
        out.extend(c.take(literals)?);
        if c.left() == 0 {
            break;
        }
        let back = usize::from(c.u16()?);
        let n = length(&mut c, token & 15)? + 4;
        if back == 0 || back > out.len() || out.len() + n > size {
            return Err(invalid("Invalid compressed block"));
        }
        for _ in 0..n {
            out.push(out[out.len() - back]);
        }
    }
    if out.len() != size {
        return Err(invalid("Invalid compressed block"));
    }
    Ok(out)
}

fn block(c: &mut Cursor, packed: u32, size: u32, flags: u32) -> io::Result<Vec<u8>> {
    if size > 64 * 1024 * 1024 {
        return Err(invalid("Oversized map list"));
    }
    let data = c.take(packed as usize)?;
    match flags & 0x3f {
        0 => Ok(data.to_vec()),
        2 | 3 => unpack(data, size as usize),
        _ => Err(io::ErrorKind::Unsupported.into()),
    }
}

/// The Unity files inside a bundle.
fn members(bundle: &[u8]) -> io::Result<Vec<Vec<u8>>> {
    let mut c = Cursor::new(bundle);
    if c.line()? != "UnityFS" || u32::swap_bytes(c.u32()?) != 8 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    c.line()?;
    c.line()?;
    c.u64()?; // size of the bundle
    let [packed, size, flags] = [(); 3].map(|()| c.u32().map(u32::swap_bytes));
    let (packed, size, flags) = (packed?, size?, flags?);
    let pad = |c: &mut Cursor| {
        c.take((bundle.len() - c.left()).wrapping_neg() % 16)
            .map(drop)
    };
    pad(&mut c)?;
    if flags & 0x80 != 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let info = block(&mut c, packed, size, flags)?;
    if flags & 0x200 != 0 {
        pad(&mut c)?;
    }
    let mut info = Cursor::new(&info);
    info.take(16)?;
    let mut data = vec![];
    for _ in 0..info.u32()?.swap_bytes() {
        let (size, packed) = (info.u32()?.swap_bytes(), info.u32()?.swap_bytes());
        let flags = info.u16()?.swap_bytes();
        data.extend(block(&mut c, packed, size, flags.into())?);
    }
    let mut files = vec![];
    for _ in 0..info.u32()?.swap_bytes() {
        let (at, size) = (info.u64()?.swap_bytes(), info.u64()?.swap_bytes());
        let flags = info.u32()?.swap_bytes();
        info.line()?;
        if flags & 4 != 0 {
            let file = usize::try_from(at)
                .ok()
                .zip(
                    at.checked_add(size)
                        .and_then(|end| usize::try_from(end).ok()),
                )
                .and_then(|(from, to)| data.get(from..to))
                .ok_or(io::ErrorKind::UnexpectedEof)?;
            files.push(file.to_vec());
        }
    }
    Ok(files)
}

/// Read an object the way its file describes it.
fn value(tree: &[Node], c: &mut Cursor) -> io::Result<Value> {
    let node = tree.first().ok_or_else(|| invalid("Empty type"))?;
    let children = |tree: &[Node]| {
        let level = tree[0].level + 1;
        let mut starts: Vec<_> = (1..tree.len())
            .filter(|i| tree[*i].level == level)
            .collect();
        starts.push(tree.len());
        starts
    };
    let out = match node.kind.as_str() {
        "string" => json!(c.text()?),
        "int" | "SInt32" => json!(c.i32()?),
        "unsigned int" | "UInt32" => json!(c.u32()?),
        "SInt64" | "long long" => json!(c.i64()?),
        "UInt64" | "unsigned long long" => json!(c.u64()?),
        "UInt8" | "char" | "bool" | "SInt8" => json!(c.u8()?),
        "SInt16" | "short" => json!(c.i16()?),
        "UInt16" | "unsigned short" => json!(c.u16()?),
        "float" => json!(c.f32()?),
        "double" => json!(c.f64()?),
        "Array" => {
            let parts = children(tree);
            if parts.len() != 3 {
                return Err(invalid("Invalid array type"));
            }
            let items = (0..c.count(1)?).map(|_| value(&tree[parts[1]..], c));
            Value::Array(items.collect::<io::Result<_>>()?)
        }
        _ => {
            let parts = children(tree);
            if parts.len() == 2 && tree[1].kind == "Array" {
                value(&tree[1..], c)?
            } else {
                let mut fields = Map::new();
                for part in parts.windows(2) {
                    let tree = &tree[part[0]..part[1]];
                    fields.insert(tree[0].name.clone(), value(tree, c)?);
                }
                Value::Object(fields)
            }
        }
    };
    if node.aligned {
        c.align()?;
    }
    Ok(out)
}

fn text<'a>(row: &'a Value, name: &str) -> &'a str {
    row[name].as_str().unwrap_or_default()
}

/// A bundle can also hold the list of another map, left over from the editor.
/// Follow the links from the one list the game starts with.
fn used(lists: &BTreeMap<i64, Value>) -> io::Result<HashSet<i64>> {
    // None stands for a list in another file.
    let children = |row: &Value| -> Vec<Option<i64>> {
        let links = row["ChildPresets"].as_array().into_iter().flatten();
        links
            .map(|link| link["m_PathID"].as_i64().filter(|_| link["m_FileID"] == 0))
            .collect()
    };
    let named = |row: &Value, end: &str| text(row, "m_Name").to_lowercase().ends_with(end);
    let linked: HashSet<_> = lists.values().flat_map(children).flatten().collect();
    let roots: Vec<_> = lists
        .iter()
        .filter(|(id, row)| !linked.contains(id) && named(row, ".scenespreset"))
        .map(|(id, _)| *id)
        .collect();
    let [root] = roots[..] else {
        return Err(invalid("No unique scene list"));
    };
    let mut found = HashSet::new();
    let mut todo = vec![Some(root)];
    while let Some(id) = todo.pop() {
        let id = id.ok_or_else(|| invalid("Scene list in another file"))?;
        if found.insert(id) {
            let row = lists
                .get(&id)
                .ok_or_else(|| invalid("Missing scene list"))?;
            todo.extend(children(row));
        }
    }
    let server = text(&lists[&root], "ServerName").to_lowercase();
    for (id, row) in lists {
        let other = text(row, "ServerName").to_lowercase();
        let foreign = !server.is_empty() && !other.is_empty() && other != server;
        if !found.contains(id) && !(foreign && named(row, ".editor")) {
            return Err(invalid("Unknown scene list"));
        }
    }
    Ok(found)
}

pub(super) fn normalized(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

/// The scenes of a map, in the order the bundle lists them.
pub(super) fn scenes(bundle: &[u8]) -> io::Result<Vec<String>> {
    let mut disk = Disk::default();
    let mut lists = BTreeMap::new();
    let mut order = vec![];
    for data in members(bundle)? {
        let file = disk.memory(data);
        let assets = Assets::read(&mut disk, file)?;
        for &entry in assets.entries.iter().filter(|e| assets.class(**e) == 114) {
            let bytes = assets.bytes(&mut disk, entry)?;
            // Other behaviours don't matter, readable or not.
            let Ok(row) = value(&assets.kind(entry).tree, &mut Cursor::new(&bytes)) else {
                continue;
            };
            if row["_scenesResourceKeys"].is_array() {
                if lists.insert(entry.id, row).is_some() {
                    return Err(invalid("Duplicate scene list"));
                }
                order.push(entry.id);
            }
        }
    }
    let used = used(&lists)?;
    let mut scenes: Vec<String> = vec![];
    for id in order.iter().filter(|id| used.contains(id)) {
        for scene in lists[id]["_scenesResourceKeys"].as_array().unwrap() {
            let path = normalized(text(scene, "path"));
            // These only hold the routes of the bots.
            if !path.is_empty() && !path.ends_with("_ai.unity") && !scenes.contains(&path) {
                scenes.push(path);
            }
        }
    }
    if scenes.is_empty() {
        return Err(invalid("The map lists no scenes"));
    }
    Ok(scenes)
}
