//! Read the same on-disk quest format into compact records. The UI only needs
//! JSON objects for the quests and objectives it is actually showing.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, value::RawValue, Number, Value};
use std::{collections::HashMap, sync::OnceLock};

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
    count: Option<Number>,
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
