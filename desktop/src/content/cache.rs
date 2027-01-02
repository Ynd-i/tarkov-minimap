//! Disk and HTTP boundaries for the public map cache. The caller runs refresh
//! on a worker and swaps the completed store into the UI.

use super::{
    catalog::Task,
    data_mode,
    dataset::{build_dataset, item_ids, translate},
    maps, num, text, Dataset, DATASET_OLDEST, DATASET_VERSION, MODES,
};
use indexmap::IndexSet;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::Duration;

const API: &str = "https://json.tarkov.dev/";
const MAPDEFS_URL: &str =
    "https://raw.githubusercontent.com/the-hideout/tarkov-dev/main/src/data/maps.json";
const HOUR: i64 = 3_600_000;

type Fetch<'a> = dyn Fn(&str) -> Result<Vec<u8>, String> + 'a;

#[derive(Clone)]
pub struct DataStore {
    pub cache_dir: PathBuf,
    pub lang: String,
    pub meta: Value,
    pub map_defs: Arc<Vec<Value>>,
    /// Whether drawings use the floor plans made from the local export.
    pub floor_plans: bool,
    datasets: HashMap<&'static str, Arc<Dataset>>,
    pub(super) items: Arc<Value>,
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn fetch_json(fetch: &Fetch<'_>, url: &str) -> Result<Value, String> {
    serde_json::from_slice(&fetch(url)?).map_err(|e| format!("{url}: {e}"))
}

fn fetch_data(fetch: &Fetch<'_>, path: &str) -> Result<Value, String> {
    let mut response = fetch_json(fetch, &format!("{API}{path}"))?;
    Ok(response
        .get_mut("data")
        .map(Value::take)
        .unwrap_or_else(|| json!({})))
}

fn fetch_mode(mode: &str, lang: &str, fetch: &Fetch<'_>) -> Result<Value, String> {
    let mut raw = json!({});
    for part in ["maps", "tasks", "traders"] {
        let path = format!("{mode}/{part}");
        raw[part] = match fetch_data(fetch, &path) {
            Ok(data) => data,
            Err(_) if part == "traders" => json!({}),
            Err(err) => return Err(err),
        };
        let english = fetch_data(fetch, &format!("{path}_en")).ok();
        let names = if lang == "en" {
            None
        } else {
            fetch_data(fetch, &format!("{path}_{lang}")).ok()
        };
        if part == "tasks" && names.is_none() && english.is_none() {
            return Err("Could not download quest names".to_owned());
        }
        raw[format!("{part}En")] = english.unwrap_or_default();
        raw[format!("{part}Lang")] = names.unwrap_or_default();
    }
    Ok(build_dataset(&raw))
}

fn usable(ds: &Dataset) -> bool {
    (DATASET_OLDEST..=DATASET_VERSION).contains(&ds.version)
        && ds.maps.as_object().is_some_and(|m| !m.is_empty())
        && !ds.tasks.is_empty()
}

fn load_dataset(path: &Path) -> Option<Dataset> {
    let mut dataset = serde_json::from_slice(&fs::read(path).ok()?)
        .ok()
        .filter(usable)?;
    dataset.count_unlocks();
    Some(dataset)
}

fn download_dataset(
    mode: &str,
    lang: &str,
    fetch: &Fetch<'_>,
) -> Result<(Dataset, Vec<u8>), String> {
    let data = fetch_mode(mode, lang, fetch)?;
    let bytes = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
    let mut dataset: Dataset = serde_json::from_value(data).map_err(|e| e.to_string())?;
    if !usable(&dataset) {
        return Err(format!("Empty maps or quests for {mode}"));
    }
    dataset.count_unlocks();
    Ok((dataset, bytes))
}

/// tarkov.dev can list a new quest for the season before PvE and PvP. Add it
/// there too, because an unknown quest stays hidden even while it is active.
/// Only the id counts, because different quests can share a name.
fn add_season_quests(datasets: &mut HashMap<&'static str, Arc<Dataset>>) {
    let Some(season) = datasets.get("pvp-season").cloned() else {
        return;
    };
    for mode in ["regular", "pve"] {
        let Some(ds) = datasets.get_mut(mode) else {
            continue;
        };
        let known = |new: &Task| ds.tasks.iter().any(|t| t.id == new.id);
        let missing: Vec<_> = season.tasks.iter().filter(|t| !known(t)).cloned().collect();
        if !missing.is_empty() {
            let ds = Arc::make_mut(ds);
            ds.tasks = ds.tasks.iter().cloned().chain(missing).collect();
        }
    }
}

// Stage every file before replacing the old generation. Keep the previous
// files for rollback if Windows denies a rename partway through publication.
fn publish(dir: &Path, files: &[(String, Option<Vec<u8>>)]) -> io::Result<()> {
    static JOB: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(dir)?;
    let stage = dir.join(format!(
        ".refresh-{}-{}",
        std::process::id(),
        JOB.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&stage)?;
    let mut keep_backups = false;
    let result = (|| {
        for (i, (file, bytes)) in files.iter().enumerate() {
            let path = dir.join(file);
            if path.try_exists()? {
                if !path.is_file() {
                    return Err(io::Error::other(format!(
                        "{} is not a cache file",
                        path.display()
                    )));
                }
                fs::copy(&path, stage.join(format!("old-{i}")))?;
            }
            if let Some(bytes) = bytes {
                fs::write(stage.join(format!("new-{i}")), bytes)?;
            }
        }
        for (i, (file, bytes)) in files.iter().enumerate() {
            let path = dir.join(file);
            let change = if bytes.is_some() {
                fs::rename(stage.join(format!("new-{i}")), &path)
            } else if stage.join(format!("old-{i}")).exists() {
                fs::remove_file(&path)
            } else {
                Ok(())
            };
            if let Err(err) = change {
                for (j, (name, written)) in files[..i].iter().enumerate().rev() {
                    let backup = stage.join(format!("old-{j}"));
                    let restored = if backup.exists() {
                        fs::rename(backup, dir.join(name))
                    } else if written.is_some() {
                        fs::remove_file(dir.join(name))
                    } else {
                        Ok(())
                    };
                    if restored.is_err() {
                        keep_backups = true;
                    }
                }
                return Err(err);
            }
        }
        Ok(())
    })();
    if keep_backups {
        return Err(io::Error::other(format!(
            "Could not restore all cache files. Backups in {}",
            stage.display()
        )));
    }
    let _ = fs::remove_dir_all(stage);
    result
}

fn encoded(data: &Value) -> Result<Option<Vec<u8>>, String> {
    serde_json::to_vec(data)
        .map(Some)
        .map_err(|e| e.to_string())
}

impl DataStore {
    /// Keep the last complete catalog available while a new translation
    /// downloads, including on an offline restart.
    pub fn load_for_session(cache_dir: PathBuf, requested: &str) -> Self {
        let current = Self::load(&cache_dir, requested);
        if !current.has_data() {
            if let Some(lang) = current.meta["lang"]
                .as_str()
                .filter(|&lang| lang != requested && crate::profile::LANGUAGES.contains(&lang))
            {
                let cached = Self::load(cache_dir, lang);
                if cached.has_data() {
                    return cached;
                }
            }
        }
        current
    }

    pub fn load(cache_dir: impl Into<PathBuf>, lang: &str) -> Self {
        let cache_dir = cache_dir.into();
        let lang = if lang.is_empty() { "en" } else { lang };
        let map_defs = read_json(&cache_dir.join("mapdefs.json"))
            .and_then(|v| maps::definitions(&v))
            .unwrap_or_else(maps::bundled_definitions);
        let mut meta = read_json(&cache_dir.join("meta.json"))
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({"fetchedAt":0,"lang":null}));
        meta["error"] = Value::Null;
        let mut datasets = HashMap::new();
        if meta["lang"] == lang {
            for mode in MODES {
                if let Some(ds) = load_dataset(&cache_dir.join(format!("dataset_{mode}.json"))) {
                    datasets.insert(mode, Arc::new(ds));
                }
            }
        }
        add_season_quests(&mut datasets);
        let items = read_json(&cache_dir.join("items.json"))
            .filter(|v| v["lang"] == lang && v["items"].is_object())
            .unwrap_or_else(|| json!({"lang":null,"fetchedAt":0,"items":{}}));
        Self {
            cache_dir,
            lang: lang.into(),
            meta,
            map_defs: Arc::new(map_defs),
            floor_plans: true,
            datasets,
            items: Arc::new(items),
        }
    }

    pub fn dataset(&self, mode: &str) -> Option<&Dataset> {
        self.datasets
            .get(data_mode(mode))
            .or_else(|| self.datasets.get("regular"))
            .map(Arc::as_ref)
    }

    pub fn has_data(&self) -> bool {
        !self.map_defs.is_empty() && self.datasets.contains_key("regular")
    }

    // The download worker reuses unchanged Arc values, so the UI can
    // distinguish a catalog change from an item-only or metadata update.
    pub(crate) fn same_catalog(&self, other: &Self) -> bool {
        self.lang == other.lang
            && Arc::ptr_eq(&self.map_defs, &other.map_defs)
            && self.datasets.len() == other.datasets.len()
            && self.datasets.iter().all(|(mode, data)| {
                other
                    .datasets
                    .get(mode)
                    .is_some_and(|v| Arc::ptr_eq(v, data))
            })
    }

    pub(crate) fn same_items(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.items, &other.items)
    }

    pub fn is_stale(&self, now: i64) -> bool {
        !self.has_data()
            || !self.datasets.contains_key("pve")
            || self.meta["lang"] != self.lang
            || self
                .datasets
                .values()
                .any(|ds| ds.version < DATASET_VERSION)
            || now.saturating_sub(self.meta["fetchedAt"].as_i64().unwrap_or_default()) > 6 * HOUR
    }

    pub fn refresh(&mut self, now: i64, fetch: &Fetch<'_>) -> Result<(), String> {
        let result = self.refresh_data(now, fetch);
        if let Err(message) = &result {
            self.meta["error"] = message.clone().into();
        }
        result
    }

    fn refresh_data(&mut self, now: i64, fetch: &Fetch<'_>) -> Result<(), String> {
        let mut files = vec![];
        let defs = fetch_json(fetch, MAPDEFS_URL)
            .ok()
            .and_then(|groups| maps::definitions(&groups).map(|defs| (groups, defs)));
        if let Some((groups, _)) = &defs {
            files.push(("mapdefs.json".into(), encoded(groups)?));
        }
        let mut datasets = HashMap::new();
        let mut season_error = None;
        for mode in MODES {
            let file = format!("dataset_{mode}.json");
            match download_dataset(mode, &self.lang, fetch) {
                Ok((ds, bytes)) => {
                    files.push((file, Some(bytes)));
                    datasets.insert(mode, Arc::new(ds));
                }
                Err(_) if mode == "pvp-season" => {
                    if let Some(old) = self
                        .datasets
                        .get(mode)
                        .filter(|_| self.meta["lang"] == self.lang)
                    {
                        datasets.insert(mode, Arc::clone(old));
                        season_error = Some("Seasonal data cached");
                    } else {
                        files.push((file, None));
                        season_error = Some("Season unavailable, using PvP");
                    }
                }
                Err(err) => return Err(err),
            }
        }
        add_season_quests(&mut datasets);
        for (mode, ds) in &mut datasets {
            if let Some(old) = self.datasets.get(mode).filter(|old| *old == ds) {
                *ds = Arc::clone(old);
            }
        }
        let meta =
            json!({"fetchedAt":now,"lang":self.lang,"error":null,"seasonError":season_error});
        files.push(("meta.json".into(), encoded(&meta)?));
        publish(&self.cache_dir, &files).map_err(|e| e.to_string())?;
        if let Some((_, defs)) = defs.filter(|(_, next)| *next != *self.map_defs) {
            self.map_defs = Arc::new(defs);
        }
        if self.items["lang"].is_string() && self.items["lang"] != self.lang {
            self.items = Arc::new(json!({"lang":null,"fetchedAt":0,"items":{}}));
        }
        self.datasets = datasets;
        self.meta = meta;
        Ok(())
    }

    // Download the much larger item catalog separately. Keep only the entries
    // named by a quest, including alternate keys and equipment.
    pub fn refresh_items(&mut self, now: i64, fetch: &Fetch<'_>) -> Result<bool, String> {
        let wanted: IndexSet<_> = MODES
            .iter()
            .filter_map(|m| self.datasets.get(m))
            .flat_map(|ds| &ds.tasks)
            .flat_map(|t| &t.objectives)
            .filter_map(|o| o.bring.as_deref())
            .flat_map(item_ids)
            .collect();
        if wanted.is_empty() {
            return Ok(false);
        }
        if self.items["lang"] == self.lang
            && now.saturating_sub(self.items["fetchedAt"].as_i64().unwrap_or_default()) < 24 * HOUR
            && wanted
                .iter()
                .all(|id| self.items["items"].get(*id).is_some())
        {
            return Ok(true);
        }
        let raw = fetch_data(fetch, "regular/items")?;
        let names = if self.lang == "en" {
            None
        } else {
            fetch_data(fetch, &format!("regular/items_{}", self.lang)).ok()
        };
        let en = fetch_data(fetch, "regular/items_en").ok();
        if names.is_none() && en.is_none() {
            return Ok(false);
        }
        let (names, en) = (names.unwrap_or_default(), en.unwrap_or_default());
        let say = |key: &Value| translate(key, &names, &en);
        let mut items = json!({"lang":self.lang,"fetchedAt":now,"items":{}});
        for id in wanted {
            let it = &raw["items"][id];
            items["items"][id] = if it.is_object() {
                json!({
                    "name": say(&it["name"]), "short": say(&it["shortName"]),
                    "price": (num(&it["avg24hPrice"]) > 0.0).then_some(&it["avg24hPrice"])
                })
            } else {
                json!({})
            };
        }
        publish(&self.cache_dir, &[("items.json".into(), encoded(&items)?)])
            .map_err(|e| e.to_string())?;
        self.items = Arc::new(items);
        Ok(true)
    }
}

fn svg_name(url: &str) -> Option<&str> {
    let path = url.strip_prefix("https://")?.split(['?', '#']).next()?;
    let (_, name) = path.rsplit_once('/')?;
    (name.to_ascii_lowercase().ends_with(".svg")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')))
    .then_some(name)
}

fn valid_svg(svg: &str) -> bool {
    roxmltree::Document::parse(svg).is_ok_and(|doc| doc.root_element().has_tag_name("svg"))
}

impl DataStore {
    pub(super) fn cached_svg(&self, def: &Value) -> Option<String> {
        if maps::is_grid(def) {
            return Some(maps::grid_svg());
        }
        let name = svg_name(text(&def["svgPath"]))?;
        fs::read_to_string(self.cache_dir.join("svg").join(name))
            .ok()
            .filter(|svg| valid_svg(svg))
    }

    pub fn get_svg(&self, key: &str, fetch: &Fetch<'_>) -> Option<String> {
        let def = self.def(key)?;
        let cached = self.cached_svg(def);
        if maps::is_grid(def) {
            return cached;
        }
        let url = text(&def["svgPath"]);
        let name = svg_name(url)?;
        let dir = self.cache_dir.join("svg");
        let age = fs::metadata(dir.join(name))
            .ok()
            .and_then(|s| s.modified().ok())
            .map(|modified| modified.elapsed().unwrap_or_default());
        if cached.is_some() && age.is_some_and(|a| a < Duration::from_secs(3 * 24 * 3600)) {
            return cached;
        }
        let fresh = fetch(url)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .filter(|svg| valid_svg(svg));
        if let Some(svg) = &fresh {
            let _ = publish(&dir, &[(name.to_owned(), Some(svg.as_bytes().to_vec()))]);
        }
        fresh.or(cached)
    }

    pub fn prefetch_svgs(&self, fetch: &Fetch<'_>) {
        for def in self.map_defs.iter() {
            if def["svgPath"].is_string() {
                self.get_svg(text(&def["key"]), fetch);
            }
        }
    }
}
