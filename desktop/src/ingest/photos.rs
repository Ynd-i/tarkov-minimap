use super::rx;
use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, Serialize)]
pub struct Photo {
    pub file: String,
    pub t: i64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub q: [f64; 4],
}
impl Photo {
    pub fn parse(name: &str, t: i64) -> Option<Self> {
        let fields=rx!(r"(?i)^\d{4}-\d\d-\d\d\[\d\d-\d\d\]_([^_]+)_([^_]+?)(?:_-?\d+(?:[.,]\d+)?)?(?:\s*\(\d+\))?\.png$").captures(name)?;
        fn parts<const N: usize>(text: &str) -> Option<[f64; N]> {
            let parts = text.split(", ").map(|s| s.trim()).collect::<Vec<_>>();
            let parts = if parts.len() == N {
                parts
            } else {
                text.split(',').map(str::trim).collect()
            };
            if parts.len() != N {
                return None;
            }
            let mut out = [0.; N];
            for (dest, raw) in out.iter_mut().zip(parts) {
                if !rx!(r"^-?\d+(?:[.,]\d+)?$").is_match(raw) {
                    return None;
                }
                *dest = raw
                    .replace(',', ".")
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())?;
            }
            Some(out)
        }
        let [x, y, z] = parts(&fields[1])?;
        Some(Self {
            file: name.to_owned(),
            t,
            x,
            y,
            z,
            q: parts(&fields[2])?,
        })
    }
}
pub struct Photos {
    pub root: PathBuf,
    known: BTreeSet<String>,
}
impl Photos {
    pub fn start(
        root: &Path,
        raid_start: Option<i64>,
        now: i64,
    ) -> (Self, Option<Photo>, Option<Photo>) {
        let mut reader = Self {
            root: root.into(),
            known: BTreeSet::new(),
        };
        let mut shots = reader.scan(now, true);
        let first = raid_start
            .and_then(|start| shots.iter().find(|p| p.t >= start))
            .cloned();
        let latest = shots.pop().filter(|p| now - p.t < 900_000);
        (reader, first, latest)
    }
    pub fn poll(&mut self, now: i64) -> Vec<Photo> {
        self.scan(now, false)
    }
    fn scan(&mut self, now: i64, initial: bool) -> Vec<Photo> {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return vec![];
        };
        let mut present = BTreeSet::new();
        let mut out = vec![];
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let previously_seen = self.known.contains(&name);
            if previously_seen {
                present.insert(name);
                continue;
            }
            let Some(mut photo) = Photo::parse(&name, now) else {
                continue;
            };
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() || meta.is_symlink() {
                continue;
            }
            present.insert(name);
            let time = if initial {
                meta.modified()
            } else {
                meta.created()
            };
            if let Some(ms) = time
                .ok()
                .and_then(|v| v.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
            {
                if initial || (ms > now - 60_000 && ms <= now) {
                    photo.t = ms;
                }
            }
            out.push(photo);
        }
        self.known = present;
        out.sort_by(|a, b| a.t.cmp(&b.t).then(a.file.cmp(&b.file)));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_legacy_and_decimal_comma_names() {
        let a=Photo::parse("2026-06-03[23-04]_-122.67, 16.28, -612.82_0.12467, 0.44491, -0.06258, 0.88464_6.48 (0).png",12).unwrap();
        assert_eq!((a.x, a.y, a.z), (-122.67, 16.28, -612.82));
        assert_eq!(
            Photo::parse(
                "2025-07-21[23-32]_-0.22, 1.26, 7.22_0.00996, 0.95883, -0.03390, 0.28177 (0).png",
                0
            )
            .unwrap()
            .q[1],
            0.95883
        );
        assert_eq!(
            Photo::parse("2026-06-03[00-00]_1,2, -2,5, 3_0, 0, 0, 1.png", 0)
                .unwrap()
                .y,
            -2.5
        );
        assert_eq!(
            Photo::parse("2026-06-03[00-00]_1,2,3_0,0,0,1.png", 0)
                .unwrap()
                .z,
            3.
        );
        for name in [
            "vacation.png",
            "2026-06-03[00-00]_1,2,NaN_0,0,0,1.png",
            "2026-06-03[00-00]_1,2,3_0,0,0,1.png.exe",
        ] {
            assert!(Photo::parse(name, 0).is_none());
        }
    }
    #[test]
    fn new_name_is_delivered_once_and_may_be_reused_after_deletion() {
        let dir = std::env::temp_dir().join(format!("mm-photo-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (mut reader, _, _) = Photos::start(&dir, None, 1000);
        let file = dir.join("2026-06-03[00-00]_1,2,3_0,0,0,1.png");
        fs::write(&file, b"").unwrap();
        assert_eq!(reader.poll(2000)[0].t, 2000);
        assert!(reader.poll(3000).is_empty());
        fs::remove_file(&file).unwrap();
        reader.poll(4000);
        fs::write(file, b"").unwrap();
        assert_eq!(reader.poll(5000).len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
