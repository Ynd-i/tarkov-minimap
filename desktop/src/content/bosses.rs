//! Boss spawn chances belong to the whole roll. A location's conditional
//! chance only tells us whether that location is a possible one.

use super::{array, data_mode, num, number, round, tenth, text, Xz};
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::sync::LazyLock;

pub(super) fn fallback(mode: &str, name_id: &str) -> &'static Value {
    static DATA: LazyLock<Value> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../data/boss-spawns.json"))
            .expect("bundled boss locations")
    });
    let group = match data_mode(mode) {
        "regular" => "maps",
        other => other,
    };
    &DATA[group][name_id.trim().to_ascii_lowercase()]
}

fn name(id: &str) -> Option<&'static str> {
    Some(match id {
        "bossbully" => "Reshala",
        "bosskilla" => "Killa",
        "bosskojaniy" => "Shturman",
        "bosssanitar" => "Sanitar",
        "bosstagilla" | "bosstagillaagro" => "Tagilla",
        "bossgluhar" => "Glukhar",
        "bossknight" => "The Goons",
        "bosszryachiy" => "Zryachiy",
        "bossboar" => "Kaban",
        "bosskolontay" => "Kollontay",
        "sectantpriest" => "Cultists",
        "pmcbot" => "Raiders",
        "exusec" | "exusecfree" => "Rogues",
        "bosspartisan" => "Partisan",
        "bosspovadyr" => "Povodyr",
        "bosswedge" => "The Wedge",
        "bosswedgelab" => "The Wedge (Labs)",
        "blackdivision" | "bossbullyblackdiv" | "pmcbotblackdiv" | "pmcbotblackdivseason" => {
            "Black Division"
        }
        _ => return None,
    })
}

#[derive(Default)]
struct Group {
    sum: Xz,
    height: f64,
    points: Vec<Xz>,
}

impl Group {
    fn centre(&self) -> Xz {
        let n = self.points.len() as f64;
        Xz {
            x: self.sum.x / n,
            z: self.sum.z / n,
        }
    }

    fn floor(&self) -> f64 {
        self.height / self.points.len() as f64
    }

    fn place(self, zone: &str) -> Value {
        let centre = self.centre();
        let spread = round(
            self.points
                .iter()
                .map(|&p| centre.distance(p))
                .fold(0.0, f64::max),
        );
        let mut place = json!({
            "x": tenth(centre.x), "z": tenth(centre.z),
            "y": tenth(self.floor()), "zone": zone
        });
        if spread >= 5.0 {
            place["spread"] = number(spread);
        }
        place
    }
}

fn cluster<'a>(positions: impl Iterator<Item = &'a Value>, zone: &str) -> Vec<Value> {
    let points: Vec<_> = positions
        .filter_map(|p| Some((Xz::point(p)?, p["y"].as_f64()?)))
        .collect();
    let mut reach: f64 = 25.0;
    loop {
        let mut groups: Vec<Group> = vec![];
        for &(p, y) in &points {
            let group = match groups
                .iter_mut()
                .find(|g| (g.floor() - y).abs() < 3.0 && g.centre().distance(p) <= reach)
            {
                Some(g) => g,
                None => {
                    groups.push(Group::default());
                    groups.last_mut().unwrap()
                }
            };
            group.sum.x += p.x;
            group.sum.z += p.z;
            group.height += y;
            group.points.push(p);
        }
        if groups.len() <= 8 || reach >= 120.0 {
            return groups.into_iter().map(|g| g.place(zone)).collect();
        }
        reach = (reach * 1.5).min(120.0);
    }
}

pub(super) fn api_bosses(map: &Value) -> Option<Value> {
    let mut rolls = vec![];
    for boss in map["bosses"].as_array()? {
        let id = text(&boss["mob"]).trim().to_ascii_lowercase();
        let Some(name) = name(&id) else { continue };
        let chance = num(&boss["spawnChance"]);
        if chance <= 0.0 || chance > 1.0 {
            continue;
        }
        let locations = array(&boss["spawnLocations"]);
        let mut places = vec![];
        for loc in locations {
            if loc["chance"].as_f64() == Some(0.0) {
                continue;
            }
            let zone = loc["spawnKey"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| text(&loc["name"]));
            places.extend(cluster(array(&loc["positions"]).iter(), zone));
        }
        // Only this encounter publishes its points under the map's spawns.
        if locations.is_empty()
            && id == "bosstagillaagro"
            && text(&map["nameId"])
                .trim()
                .eq_ignore_ascii_case("labyrinth")
        {
            let points = array(&map["spawns"])
                .iter()
                .filter(|s| array(&s["categories"]).iter().any(|c| c == "boss"))
                .map(|s| &s["position"]);
            places = cluster(points, "BotZone");
        }
        if places.is_empty() {
            continue;
        }
        let mut roll = json!({
            "boss": name, "chance": number(round(chance * 10000.0) / 100.0),
            "places": places
        });
        if boss["spawnTrigger"] == true
            || num(&boss["spawnTrigger"]) != 0.0
            || !text(&boss["spawnTrigger"]).is_empty()
        {
            roll["trigger"] = true.into();
        }
        let delay = num(&boss["spawnTime"]);
        let duration = num(&map["raidDuration"]) * 60.0;
        if boss["spawnTimeRandom"] != true
            && num(&boss["spawnTimeRandom"]) == 0.0
            && delay > 0.0
            && (duration <= 0.0 || delay < duration)
        {
            roll["after"] = number(delay);
        }
        rolls.push(roll);
    }
    Some(Value::Array(rolls))
}

struct Place<'a> {
    location: &'a Value,
    who: IndexMap<&'a str, &'a Value>,
}

pub(super) fn places_for_rolls(rolls: &Value) -> Vec<Value> {
    let mut at = IndexMap::new();
    for roll in array(rolls) {
        let Some(boss) = roll["boss"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        for p in array(&roll["places"]) {
            let Some(point) = Xz::point(p) else { continue };
            let key = (
                round(point.x) as i64,
                round(point.z) as i64,
                round(num(&p["y"])) as i64,
            );
            let place = at.entry(key).or_insert_with(|| Place {
                location: p,
                who: IndexMap::new(),
            });
            let prev = place.who.entry(boss).or_insert(roll);
            if (prev["trigger"] == true && roll["trigger"] != true)
                || ((prev["trigger"] == true) == (roll["trigger"] == true)
                    && num(&roll["chance"]) > num(&prev["chance"]))
            {
                *prev = roll;
            }
        }
    }
    at.into_values().map(Place::marker).collect()
}

fn by_chance(a: &Value, b: &Value) -> std::cmp::Ordering {
    num(&b["chance"])
        .total_cmp(&num(&a["chance"]))
        .then_with(|| super::compare_name(text(&a["boss"]), text(&b["boss"])))
}

impl Place<'_> {
    fn marker(self) -> Value {
        let p = self.location;
        let mut who: Vec<_> = self
            .who
            .into_values()
            .map(|roll| {
                let mut item =
                    json!({"boss": roll["boss"], "chance": number(num(&roll["chance"]))});
                if roll["trigger"] == true {
                    item["trigger"] = true.into();
                }
                if num(&roll["after"]) > 0.0 {
                    item["after"] = roll["after"].clone();
                }
                item
            })
            .collect();
        who.sort_by(by_chance);
        let names = who
            .iter()
            .map(|r| text(&r["boss"]))
            .collect::<Vec<_>>()
            .join(" / ");
        let mut marker = json!({
            "x": p["x"], "y": p["y"], "z": p["z"], "zone": text(&p["zone"]),
            "boss": names, "chance": who[0]["chance"]
        });
        if num(&p["spread"]) > 0.0 {
            marker["spread"] = p["spread"].clone();
        }
        // A shared marker has a trigger or minimum wait only if every
        // possible occupant needs it.
        if who.iter().all(|w| w["trigger"] == true) {
            marker["trigger"] = true.into();
        }
        let wait = who
            .iter()
            .map(|w| num(&w["after"]))
            .fold(f64::INFINITY, f64::min);
        if wait > 0.0 {
            marker["after"] = number(wait);
        }
        marker["who"] = Value::Array(who);
        marker
    }
}
