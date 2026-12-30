//! Tests use only bundled public data and throwaway cache directories.

use super::*;
use indexmap::IndexSet;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

mod cache;
mod maps;
mod planning;
mod progress;
mod quests;
mod rules;

const NOW: i64 = 1_798_581_744_992;

struct Cache(PathBuf);

impl Cache {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "mm-content-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn put(&self, name: &str, value: &Value) {
        fs::write(self.0.join(name), serde_json::to_vec(value).unwrap()).unwrap();
    }

    fn data(&self, ds: &Value) -> DataStore {
        self.put("meta.json", &json!({"lang":"en","fetchedAt":NOW}));
        for mode in ["regular", "pve"] {
            self.put(&format!("dataset_{mode}.json"), ds);
        }
        DataStore::load(&self.0, "en")
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ids(names: &[&str]) -> IndexSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn tasks_data(tasks: Value) -> DataStore {
    Cache::new().data(&json!({
        "version":DATASET_VERSION,
        "maps":{
            "mC":{"id":"mC","nameId":"bigmap","normalizedName":"customs","name":"Customs"},
            "mW":{"id":"mW","nameId":"Woods","normalizedName":"woods","name":"Woods"},
            "mF":{"id":"mF","nameId":"factory4_day","normalizedName":"factory","name":"Factory"},
            "mFn":{"id":"mFn","nameId":"factory4_night","normalizedName":"night-factory","name":"Night Factory"},
            "mS":{"id":"mS","nameId":"Shoreline","normalizedName":"shoreline","name":"Shoreline"}
        },
        "tasks":tasks
    }))
}
