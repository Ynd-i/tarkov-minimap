//! Public map data, quest history and route planning. The shell owns the live raid,
//! HTTP transport and persistence of quest edits. The cache uses the existing JSON format.

mod bosses;
mod cache;
mod catalog;
mod dataset;
pub mod exits;
mod floorplan;
mod guide;
mod itinerary;
mod maps;
mod objectives;
mod plan;
mod progress;
mod quests;
mod route;
mod storeys;
#[cfg(test)]
mod tests;

pub use cache::DataStore;
pub use catalog::Dataset;
pub use exits::route_exits;
#[cfg(test)]
pub use floorplan::save_drawn;
pub use floorplan::{compose, has_ways, update_plan};
pub use guide::{conditions, Answer, Errand, Paths};
pub use quests::{forget_guesses, route_here, unpack_used, Quests, RouteContext};
pub(crate) use storeys::{Building, Buildings};

use serde_json::{Map, Value};

/// ICU collation keeps diacritics with their base letters in translated lists.
pub fn compare_name(a: &str, b: &str) -> std::cmp::Ordering {
    static ORDER: std::sync::LazyLock<icu_collator::CollatorBorrowed<'static>> =
        std::sync::LazyLock::new(|| {
            icu_collator::Collator::try_new(Default::default(), Default::default())
                .expect("bundled Unicode collation data")
        });
    ORDER.compare(a, b)
}

#[test]
fn localized_names_match_the_reference_order() {
    let mut names = [
        "Eclair", "Éclair", "East", "Zoo", "Álpha", "école", "ecole", "École", "A", "a",
    ];
    names.sort_by(|a, b| compare_name(a, b));
    assert_eq!(
        names,
        ["a", "A", "Álpha", "East", "Eclair", "Éclair", "ecole", "école", "École", "Zoo"]
    );
}

const MODES: [&str; 3] = ["regular", "pve", "pvp-season"];
const DATASET_VERSION: u64 = 9;
const DATASET_OLDEST: u64 = 4;

pub fn data_mode(mode: &str) -> &'static str {
    match mode.to_ascii_lowercase().as_str() {
        "pvpseason" | "pvp-season" => "pvp-season",
        "pve" => "pve",
        _ => "regular",
    }
}

fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn entries(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default()
}

// Optional API properties must stay absent on the wire when omitted.
fn fields(src: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|&key| src.get(key).map(|v| (key.to_owned(), v.clone())))
            .collect(),
    )
}

fn object(v: &mut Value) -> &mut Map<String, Value> {
    if !v.is_object() {
        *v = Value::Object(Map::new());
    }
    v.as_object_mut().unwrap()
}

// Match Math.round, including negative half metres. Coordinates are also used as keys.
fn round(n: f64) -> f64 {
    let floor = n.floor();
    if n - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < (1u64 << 53) as f64 {
        Value::from(n as i64)
    } else {
        Value::from(n)
    }
}

fn tenth(n: f64) -> Value {
    number(round(n * 10.0) / 10.0)
}

/// Names one place of an objective in the list of places already checked.
pub fn place_key(place: &Value) -> Option<String> {
    Xz::point(place).map(Xz::key)
}

#[derive(Clone, Copy, Debug, Default)]
struct Xz {
    x: f64,
    z: f64,
}

impl Xz {
    fn point(p: &Value) -> Option<Self> {
        Some(Self {
            x: p["x"].as_f64()?,
            z: p["z"].as_f64()?,
        })
    }

    fn pair(p: &Value) -> Option<Self> {
        Some(Self {
            x: p[0].as_f64()?,
            z: p[1].as_f64()?,
        })
    }

    fn distance(self, other: Self) -> f64 {
        // Match the scaled sum used by Math.hypot. A single last-bit
        // difference can reverse a pre-raid route and its numbered stops.
        let dx = (self.x - other.x).abs();
        let dz = (self.z - other.z).abs();
        let scale = dx.max(dz);
        if scale == 0.0 {
            return 0.0;
        }
        let ratio = dx.min(dz) / scale;
        (1.0 + ratio * ratio).sqrt() * scale
    }

    fn key(self) -> String {
        format!("{}:{}", round(self.x) as i64, round(self.z) as i64)
    }
}
