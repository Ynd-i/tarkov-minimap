//! CPU-side preparation of map imagery. The graphics device owns the uploaded
//! triangles and satellite tiles.
pub mod mesh;
pub mod scene;
pub mod tiles;
pub mod vector;

use std::io::Read;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;
use url::Url;

pub struct Pixels {
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA, one contiguous row per width.
    pub bgra: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct Downloads(Option<ureq::Agent>, Arc<AtomicUsize>);

impl Downloads {
    pub fn online() -> Self {
        Self(
            Some(
                ureq::AgentBuilder::new()
                    .timeout_connect(Duration::from_secs(8))
                    .timeout(Duration::from_secs(30))
                    .redirects(0)
                    .build(),
            ),
            Arc::default(),
        )
    }

    pub fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
        self.get(url, 64 << 20)?
            .ok_or_else(|| format!("No map data at {url}"))
    }

    pub fn blocked(&self) -> usize {
        self.1.load(Ordering::Relaxed)
    }

    fn get(&self, location: &str, max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
        let Some(agent) = self.0.as_ref() else {
            self.1.fetch_add(1, Ordering::Relaxed);
            return Err("Offline".into());
        };
        let mut url = Url::parse(location).map_err(|e| e.to_string())?;
        for _ in 0..4 {
            if !allowed(&url) {
                return Err("Unsupported map data URL".into());
            }
            let res = match agent.get(url.as_str()).call() {
                Ok(res) => res,
                Err(ureq::Error::Status(403 | 404, _)) => return Ok(None),
                Err(e) => return Err(e.to_string()),
            };
            if (300..400).contains(&res.status()) {
                url = url
                    .join(res.header("Location").ok_or("No redirect URL")?)
                    .map_err(|e| e.to_string())?;
                continue;
            }
            let mut bytes = vec![];
            res.into_reader()
                .take(max_bytes + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() as u64 > max_bytes {
                return Err("Map download too large".into());
            }
            return Ok(Some(bytes));
        }
        Err("Too many redirects for map data".into())
    }
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && match url.host_str() {
            Some("assets.tarkov.dev" | "maps.tarkov.dev" | "json.tarkov.dev") => true,
            Some("raw.githubusercontent.com") => {
                url.path() == "/the-hideout/tarkov-dev/main/src/data/maps.json"
            }
            _ => false,
        }
}
