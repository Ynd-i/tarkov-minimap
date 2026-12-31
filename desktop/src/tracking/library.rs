//! Keeps the walls folder ready to use. An export only holds triangles, so the
//! first time a map appears, or when it changes, build the index the tracker
//! reads. The original files are never modified.
use super::tgeo::{build, paths, Index, Stamp};
use super::walls::{locate, rows};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

type Maps = BTreeMap<String, (Stamp, Stamp)>;

pub struct Library {
    folders: Vec<PathBuf>,
    /// The maps found last time, with the map and index file they were read from.
    ready: Option<(PathBuf, Maps)>,
    /// Damaged maps wait here until their file changes.
    failed: BTreeMap<PathBuf, Stamp>,
    started: bool,
}

impl Library {
    pub fn new(folders: Vec<PathBuf>) -> Self {
        Self {
            folders,
            ready: None,
            failed: BTreeMap::new(),
            started: false,
        }
    }

    pub fn len(&self) -> usize {
        self.ready.as_ref().map_or(0, |(_, maps)| maps.len())
    }

    /// The folder with the maps that are ready.
    pub fn root(&self) -> Option<&Path> {
        self.ready.as_ref().map(|(root, _)| root.as_path())
    }

    /// Whether this map is there but can't be used.
    pub fn damaged(&self, root: &Path, map: &str) -> bool {
        paths(root, map).is_ok_and(|(map, _)| self.failed.contains_key(&map))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Look at the folders again and index what is new. `next` is told how many
    /// of how many maps are done before each one, and stops the work with false.
    /// Returns whether the maps differ from the ones the tracker has loaded.
    pub fn refresh(&mut self, mut next: impl FnMut(usize, usize) -> bool) -> bool {
        let mut found = None;
        for folder in &self.folders {
            let root = locate(folder);
            // A map that is still being copied does not have its full size yet.
            let maps: Vec<_> = rows(&root)
                .into_iter()
                .flatten()
                .filter_map(|(key, row)| {
                    let (map, index) = paths(&root, &key).ok()?;
                    let stamp = Stamp::of(&map).ok().filter(|s| s.len == row.bytes())?;
                    Some((key, row, map, index, stamp))
                })
                .collect();
            if !maps.is_empty() {
                found = Some((root, maps));
                break;
            }
        }
        let before = self.ready.take();
        let Some((root, maps)) = found else {
            self.started = true;
            return before.is_some();
        };

        let known = before.as_ref().filter(|b| b.0 == root).map(|b| &b.1);
        let mut ready = Maps::new();
        let mut todo = vec![];
        for (key, row, map, index, stamp) in maps {
            let current = Stamp::of(&index).ok().map(|index| (stamp, index));
            let checked = current.is_some() && known.and_then(|k| k.get(&key)) == current.as_ref();
            if checked || (current.is_some() && Index::open(&root, &key).is_ok()) {
                ready.insert(key, current.unwrap());
            } else if self.failed.get(&map) != Some(&stamp) {
                todo.push((key, row, map, index, stamp));
            }
        }
        let (total, mut built) = (todo.len(), false);
        for (done, (key, row, map, index, stamp)) in todo.into_iter().enumerate() {
            if !next(done, total) {
                break;
            }
            match build(&root, &key, row.vertices, row.triangles) {
                Ok(()) => {
                    if let Ok(index) = Stamp::of(&index) {
                        ready.insert(key, (stamp, index));
                        built = true;
                    }
                }
                Err(e) if busy(&e) => {}
                Err(e) => {
                    eprintln!("Could not prepare the walls of {key}: {e}");
                    self.failed.insert(map, stamp);
                }
            }
        }
        let now = (!ready.is_empty()).then_some((root, ready));
        // The tracker read the folder itself when the app started.
        let changed = built || (self.started && now != before);
        self.ready = now;
        self.started = true;
        changed
    }
}

/// Another program is still writing the file (a Windows sharing or lock violation).
fn busy(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(32 | 33))
}

#[cfg(test)]
mod tests {
    use super::super::tgeo::tests::Fixture;
    use super::super::walls::catalog;
    use super::*;
    use std::fs;

    fn refresh(library: &mut Library) -> (bool, usize) {
        let mut calls = 0;
        let changed = library.refresh(|_, _| {
            calls += 1;
            true
        });
        (changed, calls)
    }

    #[test]
    fn prepares_maps_as_they_arrive_and_leaves_ready_ones_alone() {
        let f = Fixture::new();
        f.factory();
        let (map, index) = paths(&f.0, "factory").unwrap();
        let bytes = fs::read(&map).unwrap();
        fs::remove_file(&index).unwrap();
        fs::remove_file(&map).unwrap();
        let mut library = Library::new(vec![f.0.join("none"), f.0.clone()]);
        assert_eq!(refresh(&mut library), (false, 0));

        // Half a copy has to wait.
        fs::write(&map, &bytes[..40]).unwrap();
        assert_eq!(refresh(&mut library), (false, 0));
        fs::write(&map, &bytes).unwrap();
        assert!(catalog(&f.0).is_none());
        assert_eq!(refresh(&mut library), (true, 1));
        assert_eq!(library.len(), 1);
        assert!(catalog(&f.0).is_some());
        assert_eq!(refresh(&mut library), (false, 0));

        // A new export of the same map, then a damaged index.
        let mut moved = bytes.clone();
        moved[16..20].copy_from_slice(&(-21f32).to_le_bytes());
        fs::write(&map, &moved).unwrap();
        assert_eq!(refresh(&mut library), (true, 1));
        Index::open(&f.0, "factory").unwrap();
        fs::write(&index, b"TGI1").unwrap();
        assert_eq!(refresh(&mut library), (true, 1));
        Index::open(&f.0, "factory").unwrap();
        fs::remove_file(&map).unwrap();
        assert_eq!(refresh(&mut library), (true, 0));
        assert!(library.is_empty());
    }

    #[test]
    fn an_app_that_starts_with_a_ready_folder_has_nothing_to_reload() {
        let f = Fixture::new();
        f.factory();
        let mut library = Library::new(vec![f.0.clone()]);
        assert_eq!(refresh(&mut library), (false, 0));
        assert_eq!(library.len(), 1);
    }

    #[test]
    fn finds_an_export_in_a_folder_of_its_own_and_gives_up_on_damaged_maps() {
        let f = Fixture::new();
        let inner = f.0.join("Tarkov-geometry-20261231");
        fs::create_dir(&inner).unwrap();
        let export = Fixture::new();
        export.factory();
        fs::rename(export.0.join("maps"), inner.join("maps")).unwrap();
        fs::rename(export.0.join("manifest.json"), inner.join("manifest.json")).unwrap();
        let mut library = Library::new(vec![f.0.clone()]);
        assert_eq!(refresh(&mut library), (true, 1));
        assert!(catalog(&inner).is_some());

        let (map, index) = paths(&inner, "factory").unwrap();
        let previous = fs::read(&index).unwrap();
        let mut bytes = fs::read(&map).unwrap();
        bytes[16..20].copy_from_slice(&f32::NAN.to_le_bytes());
        fs::write(&map, bytes).unwrap();
        assert_eq!(refresh(&mut library), (true, 1));
        assert_eq!(refresh(&mut library), (false, 0));
        assert_eq!(fs::read(index).unwrap(), previous);
    }

    #[test]
    #[cfg(windows)]
    fn waits_for_a_map_that_another_program_is_still_writing() {
        let f = Fixture::new();
        f.factory();
        let (map, index) = paths(&f.0, "factory").unwrap();
        fs::remove_file(index).unwrap();
        let writer = fs::OpenOptions::new().append(true).open(&map).unwrap();
        let mut library = Library::new(vec![f.0.clone()]);
        assert_eq!(refresh(&mut library), (false, 1));
        drop(writer);
        assert_eq!(refresh(&mut library), (true, 1));
    }

    #[test]
    fn stops_between_maps() {
        let f = Fixture::new();
        f.factory();
        fs::remove_file(paths(&f.0, "factory").unwrap().1).unwrap();
        let mut library = Library::new(vec![f.0.clone()]);
        assert!(!library.refresh(|_, _| false));
        assert!(library.is_empty());
    }

    /// Set MINIMAP_GEOMETRY to an indexed export. Builds every index again in a
    /// temporary folder and compares it byte by byte.
    #[test]
    #[ignore]
    fn rebuilds_a_real_export() {
        let root = PathBuf::from(std::env::var("MINIMAP_GEOMETRY").unwrap());
        let f = Fixture::new();
        for (key, row) in rows(&root).unwrap() {
            let (map, index) = paths(&root, &key).unwrap();
            let (copy, built) = paths(&f.0, &key).unwrap();
            let begin = std::time::Instant::now();
            // A link keeps the timestamp and leaves the export alone.
            fs::hard_link(&map, &copy).unwrap();
            build(&f.0, &key, row.vertices, row.triangles).unwrap();
            println!("{key} {:.2} s", begin.elapsed().as_secs_f64());
            assert!(
                fs::read(index).unwrap() == fs::read(&built).unwrap(),
                "{key}"
            );
            fs::remove_file(copy).unwrap();
            fs::remove_file(built).unwrap();
        }
    }
}
