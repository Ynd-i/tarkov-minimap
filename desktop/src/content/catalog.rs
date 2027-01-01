//! Read the same on-disk quest format into compact records. The UI only needs
//! JSON objects for the quests and objectives it is actually showing.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, value::RawValue, Number, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};

/// From this many quests behind it, a quest gets a star. About one in seven does.
const STAR_FROM: usize = 5;

// Keep each bundled map in the executable's read-only JSON until it is used.
// The first lookup decodes it and later lookups borrow the same value.
#[derive(Deserialize)]
#[serde(transparent)]
struct BundledMap<'a> {
    #[serde(borrow)]
    source: &'a RawValue,
    #[serde(skip)]
    decoded: OnceLock<Value>,
}

#[derive(Deserialize)]
pub(super) struct BundledMaps<'a> {
    #[serde(borrow)]
    maps: HashMap<&'a str, BundledMap<'a>>,
    #[serde(default, borrow)]
    pve: HashMap<&'a str, BundledMap<'a>>,
    #[serde(default, borrow, rename = "pvp-season")]
    season: HashMap<&'a str, BundledMap<'a>>,
}

impl BundledMaps<'_> {
    pub fn get(&self, mode: &str, name_id: &str) -> &Value {
        let group = match super::data_mode(mode) {
            "pve" => &self.pve,
            "pvp-season" => &self.season,
            _ => &self.maps,
        };
        let Some(map) = group.get(name_id.trim().to_ascii_lowercase().as_str()) else {
            return &Value::Null;
        };
        map.decoded
            .get_or_init(|| serde_json::from_str(map.source.get()).expect("bundled map records"))
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Dataset {
    pub version: u64,
    pub maps: Value,
    pub(super) tasks: Box<[Task]>,
}

impl Dataset {
    /// Count for every quest how many others wait behind it. Most quests open
    /// only the next one, so the whole chain tells more than the next step.
    pub(super) fn count_unlocks(&mut self) {
        let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
        for task in &self.tasks {
            for need in &task.needs {
                next.entry(need).or_default().push(&task.id);
            }
        }
        let counts: Vec<_> = self
            .tasks
            .iter()
            .map(|task| {
                let mut seen = HashSet::from([task.id.as_str()]);
                let mut stack = vec![task.id.as_str()];
                while let Some(id) = stack.pop() {
                    for &follower in next.get(id).into_iter().flatten() {
                        if seen.insert(follower) {
                            stack.push(follower);
                        }
                    }
                }
                seen.len() - 1
            })
            .collect();
        for (task, n) in self.tasks.iter_mut().zip(counts) {
            task.unlocks = n;
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Task {
    pub id: String,
    pub name: Option<Box<str>>,
    pub trader: Option<Box<str>>,
    pub level: Option<Number>,
    pub kappa: Option<bool>,
    pub lightkeeper: Option<bool>,
    pub faction: Option<Box<str>>,
    pub map: Option<Box<str>>,
    pub restartable: bool,
    pub needs: Box<[String]>,
    #[serde(skip)]
    pub unlocks: usize,
    pub xp: f64,
    pub rep: Box<[Value]>,
    pub rep_own: f64,
    #[serde(deserialize_with = "present")]
    pub wiki: Option<Value>,
    pub objectives: Box<[Objective]>,
}

impl Task {
    pub fn label(&self) -> Value {
        let mut out = json!({"id": self.id});
        if let Some(name) = &self.name {
            out["name"] = name.as_ref().into();
        }
        if let Some(trader) = &self.trader {
            out["trader"] = trader.as_ref().into();
        }
        if let Some(level) = &self.level {
            out["level"] = level.clone().into();
        }
        if self.unlocks >= STAR_FROM {
            out["unlocks"] = self.unlocks.into();
        }
        out
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Objective {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Box<str>>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<Box<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Box<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub optional: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bring: Option<Box<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    qid: Option<Box<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    item: Option<Box<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit: Option<Box<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_key: Option<Box<str>>,
    #[serde(skip_serializing)]
    pub plant_time: Option<f64>,
    #[serde(skip_serializing)]
    pub maps: Box<[String]>,
    #[serde(skip_serializing)]
    pub zones: Box<[Zone]>,
    #[serde(skip_serializing)]
    pub locs: Box<[Location]>,
}

impl Objective {
    /// How many times it has to be done, such as three markers or five kills.
    pub fn amount(&self) -> i64 {
        let n = self.count.as_ref().and_then(Number::as_f64);
        n.map_or(1, |n| n as i64).max(1)
    }

    pub fn label(&self) -> Value {
        let mut out = json!({});
        if let Some(id) = &self.id {
            out["id"] = id.as_ref().into();
        }
        if let Some(text) = &self.text {
            out["text"] = text.as_ref().into();
        }
        out
    }
}

// Cached coordinates and links distinguish an explicit null from an omitted
// property. An absent key gets the field's default (None).
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub(super) struct Zone {
    #[serde(skip_serializing)]
    pub id: Option<Box<str>>,
    #[serde(skip_serializing)]
    pub map: Option<Box<str>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    x: Option<Option<Number>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    y: Option<Option<Number>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    z: Option<Option<Number>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outline: Option<Box<[[Option<Number>; 2]]>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    top: Option<Option<Number>>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    bottom: Option<Option<Number>>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub(super) struct Location {
    pub map: Option<Box<str>>,
    pub pts: Box<[[Option<f64>; 3]]>,
}
