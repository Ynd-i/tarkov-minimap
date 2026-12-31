//! Get the walls of one map from the installed game. This only reads files from
//! the disk, a little at a time, and works while the game is running.
mod bundle;
mod files;
mod scene;
mod shapes;

use scene::{readable, Counts, Game, Surface};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The folder with the game's files, from any folder directly inside the game.
pub fn data_folder(inside: &Path) -> Option<PathBuf> {
    let data = inside.parent()?.join("EscapeFromTarkov_Data");
    data.join("globalgamemanagers").is_file().then_some(data)
}

fn bundle_file(data: &Path, preset: &str) -> Option<PathBuf> {
    let name = format!("{}.bundle", crate::tracking::bundle_for(preset)?);
    Some(data.join("StreamingAssets/Windows/maps").join(name))
}

/// Changes with every update of the game.
pub fn version(data: &Path) -> io::Result<String> {
    let stat = fs::metadata(data.join("globalgamemanagers"))?;
    let time = stat.modified()?.duration_since(UNIX_EPOCH);
    Ok(format!(
        "{}-{}",
        stat.len(),
        time.unwrap_or_default().as_secs()
    ))
}

fn listing(root: &Path) -> Value {
    fs::read(root.join("manifest.json"))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .filter(|v: &Value| v["maps"].is_object() && v["format"] == "TGEO" && v["version"] == 1)
        .unwrap_or_else(|| json!({"format":"TGEO","version":1,"synthetic":false,"maps":{}}))
}

/// Whether the folder lacks this map, or has it from an older game version.
pub fn wanted(data: &Path, root: &Path, preset: &str) -> bool {
    let Some(bundle) = bundle_file(data, preset).filter(|b| b.is_file()) else {
        return false;
    };
    let map = root.join("maps").join(format!("{preset}.bin"));
    let time = |path: &Path| fs::metadata(path).and_then(|m| m.modified()).ok();
    let Some(made) = time(&map) else {
        return true;
    };
    match listing(root)["maps"][preset]["game"].as_str() {
        Some(game) => version(data).is_ok_and(|now| now != game),
        // The separate exporter doesn't note the version.
        None => [bundle, data.join("globalgamemanagers")]
            .iter()
            .any(|f| time(f).is_some_and(|t| t > made)),
    }
}

/// Write the map into the folder and list it there. `next` is told how many of
/// how many scenes are done, and stops the work with false. Returns whether the
/// map is complete. A map that can't be read leaves the old one alone.
pub fn export(
    data: &Path,
    preset: &str,
    root: &Path,
    next: impl FnMut(usize, usize) -> bool,
) -> io::Result<bool> {
    let maps = root.join("maps");
    fs::create_dir_all(&maps)?;
    // The app may have closed in the middle of any map.
    let clean = || {
        for file in fs::read_dir(&maps).into_iter().flatten().flatten() {
            let path = file.path();
            if path
                .extension()
                .is_some_and(|e| e == "part" || e == "faces")
            {
                let _ = fs::remove_file(path);
            }
        }
    };
    clean();
    let parts = ["part", "faces"].map(|end| maps.join(format!("{preset}.{end}")));
    let result = write(data, preset, root, &parts, next);
    clean();
    result
}

fn write(
    data: &Path,
    preset: &str,
    root: &Path,
    parts: &[PathBuf; 2],
    mut next: impl FnMut(usize, usize) -> bool,
) -> io::Result<bool> {
    let bundle = bundle_file(data, preset).ok_or(io::ErrorKind::NotFound)?;
    let version = version(data)?;
    let scenes = bundle::scenes(&fs::read(bundle)?)?;
    let mut game = Game::new(data);
    let (numbers, layers, engine) = game.settings()?;
    let create =
        |path| -> io::Result<_> { Ok(BufWriter::with_capacity(1 << 20, File::create(path)?)) };
    let mut out = Surface {
        points: create(&parts[0])?,
        faces: create(&parts[1])?,
        vertices: 0,
        triangles: 0,
    };
    out.points.write_all(&[0; 16])?;
    let mut counts = Counts::new();
    let mut issues = vec![];
    for (i, scene) in scenes.iter().enumerate() {
        if !next(i, scenes.len()) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let result = match numbers.get(scene) {
            Some(number) => game.scene(*number, &layers, &mut out, &mut counts),
            None => Err(files::invalid("not in the game's list")),
        };
        if let Err(e) = result {
            issues.push(json!({"scene": i + 1, "reason": e.to_string()}));
            if e.kind() != io::ErrorKind::NotFound {
                readable(e)?;
            }
        }
    }
    drop(game);
    if out.triangles == 0 {
        return Err(files::invalid("The map has no walls"));
    }
    let broken = |name: &str| name == "unresolved_behaviours" || name.starts_with("errors");
    let complete = issues.is_empty() && !counts.keys().any(|name| broken(name));

    out.faces.flush()?;
    let mut map = out.points.into_inner().map_err(|e| e.into_error())?;
    io::copy(&mut File::open(&parts[1])?, &mut map)?;
    map.seek(SeekFrom::Start(0))?;
    map.write_all(b"TGEO")?;
    for n in [1, out.vertices, out.triangles] {
        map.write_all(&n.to_le_bytes())?;
    }
    map.sync_all()?;
    drop(map);

    let mut list = listing(root);
    list["created"] = json!(chrono::Utc::now().to_rfc3339());
    list["maps"][preset] = json!({
        "status": if complete { "exported" } else { "partial" },
        "unity": engine,
        "game": version,
        "layers": layers,
        "scenes": scenes.len(),
        "scene_issues": issues,
        "counts": counts,
        "vertices": out.vertices,
        "triangles": out.triangles,
    });
    let temp = root.join("manifest.part");
    fs::write(&temp, serde_json::to_vec_pretty(&list)?)?;
    // The size in the list tells a complete map from an old or missing one.
    fs::rename(&parts[0], root.join("maps").join(format!("{preset}.bin")))?;
    fs::rename(&temp, root.join("manifest.json"))?;
    Ok(complete)
}

#[cfg(test)]
mod tests;
