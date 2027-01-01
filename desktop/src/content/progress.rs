//! Evidence from corrected path legs. Only provable visits and timed plants
//! complete an objective. Weaker evidence marks the individual place as checked.

use super::{array, exits::inside_outline, num, objectives::plant_time, text, Xz};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const HEIGHT_M: f64 = 1.5;
const STILL_M: f64 = 1.5;
const STAY_MS: i64 = 1000;
const PLANT_DEFAULT_S: f64 = 30.0;
const PLANT_SLACK_S: f64 = 0.5;
const PLANT_EDGE_M: f64 = 0.5;
const ITEM_M: f64 = 2.5;

fn depth(zone: &Value, p: Xz) -> f64 {
    let outline = array(&zone["outline"]);
    if outline.len() < 3 {
        return Xz::point(zone).map_or(f64::NEG_INFINITY, |centre| 2.0 - p.distance(centre));
    }
    let mut best = f64::INFINITY;
    let Some(mut a) = Xz::pair(&outline[outline.len() - 1]) else {
        return f64::NEG_INFINITY;
    };
    for point in outline {
        let Some(b) = Xz::pair(point) else {
            return f64::NEG_INFINITY;
        };
        let (dx, dz) = (b.x - a.x, b.z - a.z);
        let len2 = dx * dx + dz * dz;
        let u = if len2 > 0.0 {
            (((p.x - a.x) * dx + (p.z - a.z) * dz) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        best = best.min(p.distance(Xz {
            x: a.x + u * dx,
            z: a.z + u * dz,
        }));
        a = b;
    }
    if inside_outline(&zone["outline"], p.x, p.z) {
        best
    } else {
        -best
    }
}

fn height_ok(zone: &Value, y: Option<f64>) -> bool {
    match (y, zone["top"].as_f64(), zone["bottom"].as_f64()) {
        (Some(y), Some(a), Some(b)) => (a.min(b) - HEIGHT_M..=a.max(b) + HEIGHT_M).contains(&y),
        _ => true,
    }
}

#[derive(Clone, Copy)]
struct Fix {
    at: Xz,
    y: Option<f64>,
    t: i64,
    slack: f64,
    real: bool,
}

impl Fix {
    fn parse(p: &Value) -> Option<Self> {
        let slack = p["slack"].as_f64()?;
        if slack < 0.0 {
            return None;
        }
        Some(Self {
            at: Xz::point(p)?,
            y: p["y"].as_f64(),
            t: p["t"].as_i64()?,
            slack,
            real: p["real"] == true,
        })
    }
}

#[derive(Clone, Copy)]
struct Stay {
    start: i64,
    end: i64,
    fix: Fix,
}

#[derive(Debug, PartialEq)]
pub(super) enum Evidence {
    Visited,
    Planted,
    Checked(String),
}

#[derive(Debug)]
pub(super) struct Event<'a> {
    pub id: &'a str,
    pub t: i64,
    pub how: Evidence,
}

#[derive(Default)]
pub(super) struct Progress {
    since: HashMap<String, i64>,
    stay: Option<Stay>,
}

impl Progress {
    pub fn reset(&mut self) {
        self.stay = None;
    }

    pub fn forget(&mut self, id: &str, now: i64) {
        self.since.insert(id.to_owned(), now);
    }

    fn stays(&mut self, leg: &Value, points: &[Fix]) -> Vec<Stay> {
        let previous = self.stay.take();
        if leg["watched"] != true || (points.len() == 2 && num(&leg["err"]) > STILL_M) {
            return vec![];
        }
        let mut out = vec![];
        for (i, pair) in points.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            if b.t.saturating_sub(a.t) < STAY_MS {
                continue;
            }
            let fix = if a.real || !b.real { a } else { b };
            if !fix.real && leg["trusted"] != true {
                continue;
            }
            let mut stay = Stay {
                start: a.t,
                end: b.t,
                fix,
            };
            if let Some(prev) = previous.filter(|s| i == 0 && fix.at.distance(s.fix.at) <= STILL_M)
            {
                stay.start = prev.start;
            }
            if i + 2 == points.len() {
                self.stay = Some(stay);
            }
            out.push(stay);
        }
        out
    }

    pub fn leg<'a>(
        &mut self,
        leg: &Value,
        objectives: impl Iterator<Item = &'a Value>,
    ) -> Vec<Event<'a>> {
        let Some(points) = array(&leg["points"])
            .iter()
            .map(Fix::parse)
            .collect::<Option<Vec<_>>>()
        else {
            self.reset();
            return vec![];
        };
        if points.is_empty() {
            return vec![];
        }
        let stays = self.stays(leg, &points);
        let mut events = vec![];
        for obj in objectives {
            let id = text(&obj["id"]);
            let zones = array(&obj["points"]);
            if zones.is_empty() || id.is_empty() {
                continue;
            }
            let fresh = |t: i64| self.since.get(id).is_none_or(|&since| t > since);
            let mut checked = HashSet::new();
            let start = events.len();
            let mut check = |zone: &Value, t: i64| {
                let Some(place) = Xz::point(zone) else { return };
                let key = place.key();
                if checked.insert(key.clone()) {
                    events.push(Event {
                        id,
                        t,
                        how: Evidence::Checked(key),
                    });
                }
            };
            let mut done = None;
            match text(&obj["type"]) {
                "visit" => {
                    'visits: for p in &points {
                        if (!p.real && leg["trusted"] != true) || !fresh(p.t) {
                            continue;
                        }
                        for z in zones {
                            if !height_ok(z, p.y) {
                                continue;
                            }
                            let d = depth(z, p.at);
                            if d >= p.slack {
                                done = Some(Event {
                                    id,
                                    t: p.t,
                                    how: Evidence::Visited,
                                });
                                break 'visits;
                            }
                            if d >= 0.0 {
                                check(z, p.t);
                            }
                        }
                    }
                }
                // Neither a long stay nor a beacon trigger proves a marker was placed.
                "plantItem" | "plantQuestItem" => {
                    let seconds = obj["plantTime"]
                        .as_f64()
                        .filter(|n| *n > 0.0)
                        .or_else(|| plant_time(id));
                    let need = (seconds.unwrap_or(PLANT_DEFAULT_S) - PLANT_SLACK_S) * 1000.0;
                    for s in &stays {
                        if !fresh(s.start) || (s.end.saturating_sub(s.start) as f64) < need {
                            continue;
                        }
                        if let Some(zone) = zones.iter().find(|z| {
                            height_ok(z, s.fix.y)
                                && depth(z, s.fix.at) >= s.fix.slack - PLANT_EDGE_M
                        }) {
                            if seconds.is_some() {
                                done = Some(Event {
                                    id,
                                    t: s.end,
                                    how: Evidence::Planted,
                                });
                                break;
                            }
                            check(zone, s.end);
                        }
                    }
                }
                "findQuestItem" => {
                    for s in &stays {
                        if !fresh(s.start) {
                            continue;
                        }
                        for place in zones {
                            if s.fix
                                .y
                                .zip(place["y"].as_f64())
                                .is_some_and(|(a, b)| (a - b).abs() > 2.0 * HEIGHT_M)
                            {
                                continue;
                            }
                            if Xz::point(place)
                                .is_some_and(|p| p.distance(s.fix.at) <= ITEM_M - s.fix.slack)
                            {
                                check(place, s.start);
                            }
                        }
                    }
                }
                _ => {}
            }
            if let Some(event) = done {
                events.truncate(start);
                events.push(event);
            }
        }
        events
    }
}
