use super::{allowed, Downloads, Pixels};
use crate::profile;
use serde_json::Value;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Tile {
    pub z: i32,
    pub x: i32,
    pub y: i32,
}

impl Tile {
    pub fn url(&self, template: &str) -> String {
        template
            .replace("{z}", &self.z.to_string())
            .replace("{x}", &self.x.to_string())
            .replace("{y}", &self.y.to_string())
    }

    pub fn region(&self, tile_size: f64) -> [f64; 4] {
        let span = tile_size / 2f64.powi(self.z);
        let x = self.x as f64 * span;
        let y = self.y as f64 * span;
        [x, y, x + span, y + span]
    }
}

pub struct Grid {
    pub size: f64,
    pub min: i32,
    pub max: i32,
}

impl Grid {
    pub fn new(def: &Value) -> Self {
        let min = def["minZoom"].as_i64().unwrap_or(0).clamp(-8, 18) as i32;
        Self {
            size: def["tileSize"]
                .as_f64()
                .filter(|v| (1.0..=4096.0).contains(v))
                .unwrap_or(256.),
            min,
            max: (def["maxZoom"]
                .as_i64()
                .filter(|n| *n != 0)
                .unwrap_or(5)
                .min(18) as i32)
                .max(min),
        }
    }

    pub fn zoom(&self, scale: f64) -> i32 {
        ((scale.max(0.01).log2() - 0.35).ceil() as i32).clamp(self.min, self.max)
    }

    /// The right and bottom edges are exclusive, including on negative tiles.
    pub fn visible(&self, z: i32, [u0, v0, u1, v1]: [f64; 4], limit: usize) -> Option<Vec<Tile>> {
        if u1 <= u0 || v1 <= v0 {
            return Some(Vec::new());
        }
        let span = self.size / 2f64.powi(z);
        let at = |v: f64| (v / span).floor() as i32;
        let (x0, y0, x1, y1) = (at(u0), at(v0), at(u1 - 1e-9), at(v1 - 1e-9));
        let w = (x1 as i64 - x0 as i64 + 1).max(0) as u64;
        let h = (y1 as i64 - y0 as i64 + 1).max(0) as u64;
        if w == 0 || h == 0 {
            return Some(vec![]);
        }
        if w.saturating_mul(h) > limit as u64 {
            return None;
        }
        Some(
            (x0..=x1)
                .flat_map(|x| (y0..=y1).map(move |y| Tile { z, x, y }))
                .collect(),
        )
    }

    pub fn offline(&self, rect: [f64; 4]) -> Vec<Tile> {
        let mut list = Vec::new();
        for z in self.min..=self.max {
            let Some(more) = self.visible(z, rect, 350 - list.len()) else {
                break;
            };
            list.extend(more);
        }
        list
    }
}

fn location(dir: &Path, address: &str) -> Option<PathBuf> {
    if address.contains("..") || address.contains('\\') {
        return None;
    }
    let url = Url::parse(address).ok()?;
    let host = url.host_str()?;
    if !allowed(&url) || !matches!(host, "assets.tarkov.dev" | "maps.tarkov.dev") {
        return None;
    }
    let path = url.path();
    if !path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/_-.".contains(&b))
    {
        return None;
    }
    if !matches!(
        path.rsplit('.').next()?.to_ascii_lowercase().as_str(),
        "png" | "jpeg" | "jpg" | "webp"
    ) {
        return None;
    }
    Some(
        dir.join("tiles")
            .join(host)
            .join(path.trim_start_matches('/')),
    )
}

#[derive(Clone)]
pub struct Cache {
    pub dir: PathBuf,
    pub downloads: Downloads,
}

const MISSING_FOR: Duration = Duration::from_secs(7 * 24 * 3600);
const MAX_TILE: u64 = 8 << 20;

impl Cache {
    /// None means a known absent tile. Transient errors must be retried
    /// (the caller can render an available lower zoom in the meantime).
    fn bytes(&self, address: &str) -> Result<Option<Vec<u8>>, String> {
        let path = location(&self.dir, address).ok_or("Unsupported tile URL")?;
        if path.metadata().is_ok_and(|m| m.len() <= MAX_TILE) {
            if let Ok(bytes) = fs::read(&path) {
                return Ok(Some(bytes));
            }
        }
        let missing = path.with_extension(format!(
            "{}.none",
            path.extension().unwrap_or_default().to_string_lossy()
        ));
        if missing
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < MISSING_FOR)
        {
            return Ok(None);
        }
        let bytes = self.downloads.get(address, MAX_TILE)?;
        if let Some(data) = &bytes {
            profile::atomic_write(&path, data).map_err(|e| e.to_string())?;
        } else {
            let _ = profile::atomic_write(&missing, &[]);
        }
        Ok(bytes)
    }

    pub fn load(&self, address: &str) -> Result<Option<Pixels>, String> {
        let Some(bytes) = self.bytes(address)? else {
            return Ok(None);
        };
        let mut reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        limits.max_alloc = Some(32 << 20);
        reader.limits(limits);
        let image = reader.decode().map_err(|e| e.to_string())?.into_rgba8();
        let (width, height) = image.dimensions();
        let mut bgra = image.into_raw();
        for p in bgra.chunks_exact_mut(4) {
            p.swap(0, 2);
            let alpha = p[3];
            if alpha < 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u16 * alpha as u16 + 127) / 255) as u8;
                }
            }
        }
        Ok(Some(Pixels {
            width,
            height,
            bgra,
        }))
    }

    pub fn prefetch(&self, jobs: &[(String, Vec<Tile>)], mut progress: impl FnMut(usize)) -> bool {
        let marker = self.dir.join("tiles/offline.json");
        let mut done = profile::read_json(&marker)
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| serde_json::json!({}));
        let mut saved = 0;
        for (template, tiles) in jobs {
            if done[template].as_u64().unwrap_or(0) > 0 {
                continue;
            }
            for tile in tiles {
                match self.bytes(&tile.url(template)) {
                    Ok(Some(_)) => {
                        saved += 1;
                        progress(saved);
                    }
                    Ok(None) => {}
                    Err(_) => return false,
                }
            }
            done[template] = tiles.len().into();
            let _ = profile::write_json(&marker, &done);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tile_paths_are_local_to_each_public_host() {
        let dir = Path::new("root");
        let file = location(dir, "https://assets.tarkov.dev/valid_a/-1/0.png").unwrap();
        assert_eq!(file, dir.join("tiles/assets.tarkov.dev/valid_a/-1/0.png"));
        for url in [
            "https://assets.tarkov.dev/../a.png",
            "http://assets.tarkov.dev/a.png",
            "https://evil.local/a.png",
            "https://json.tarkov.dev/a.png",
            "https://maps.tarkov.dev/%2e%2e%2fa.png",
            "https://maps.tarkov.dev/c:/a.png",
            "https://assets.tarkov.dev/a.html",
            "file:///c:/a.png",
        ] {
            assert!(location(dir, url).is_none(), "{url}");
        }
    }

    #[test]
    fn exclusive_edges_negative_coordinates_and_prefetch_limit() {
        let grid = Grid::new(&json!({"maxZoom":8}));
        assert_eq!(
            grid.visible(0, [-256., -256., 0., 0.], 1),
            Some(vec![Tile { z: 0, x: -1, y: -1 }])
        );
        assert_eq!(grid.zoom(1.25), 0);
        assert_eq!(grid.zoom(1.3), 1);
        assert_eq!(grid.offline([-256., -256., 256., 256.]).len(), 340);
        assert_eq!(grid.visible(0, [-1e30, -1e30, 1e30, 1e30], 400), None);
    }

    #[test]
    fn offline_tiles_have_premultiplied_color_and_negative_cache() {
        let dir = std::env::temp_dir().join(format!("mm-tile-{}", std::process::id()));
        let cache = Cache {
            dir: dir.clone(),
            downloads: Downloads::default(),
        };
        let address = "https://maps.tarkov.dev/data/0.png";
        let file = location(&dir, address).unwrap();
        profile::atomic_write(&file.with_extension("png.none"), b"").unwrap();
        assert!(cache.load(address).unwrap().is_none());
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 20, 128]));
        img.save(&file).unwrap();
        let p = cache.load(address).unwrap().unwrap();
        assert_eq!(&p.bgra[0..4], &[10, 0, 128, 128]);
        fs::remove_dir_all(dir).unwrap();
    }
}
