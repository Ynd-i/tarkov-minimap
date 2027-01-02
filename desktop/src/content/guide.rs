//! Lead the player along ways one can walk. The route is planned with straight
//! lines first. Where the walls of the map are known, a background thread plans it
//! again with the ways on foot and draws them.

use super::exits::inside;
use super::floorplan::load_ways;
use super::route::{open, plan_route, Wish};
use super::{array, num, number, round, tenth, text, Xz};
use crate::tracking::{Spot, Ways};
use indexmap::IndexSet;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Each place is searched from once. The rest counts as straight lines.
const MOST: usize = 60;
/// Around traps without an outline, to each side and in height.
const TRAP: f64 = 2.0;
/// How far the player can be beside the way before there is a new one.
const ASTRAY: f64 = 12.0;
/// A position can be this uncertain and still be on the way.
const DOUBT: f64 = 15.0;
/// A new way is worth a search after walking this far.
const MOVED: f64 = 6.0;

/// How far it is between the places of a route.
#[derive(Default)]
pub(super) struct Table {
    places: HashMap<[u64; 2], usize>,
    /// From each place to itself and those after it. Back is as far.
    metres: Vec<Vec<Option<f64>>>,
}

fn place(p: Xz) -> [u64; 2] {
    [p.x.to_bits(), p.z.to_bits()]
}

impl Table {
    pub fn metres(&self, a: Xz, b: Xz) -> Option<f64> {
        let [a, b] = [a, b].map(|p| self.places.get(&place(p)).copied());
        let (a, b) = (a?.min(b?), a?.max(b?));
        self.metres[a][b - a]
    }

    fn new(ways: &Ways, spots: &[Value]) -> Self {
        let mut out = Self::default();
        let mut nodes = vec![];
        for spot in spots {
            let Some(p) = Xz::point(spot) else { continue };
            if nodes.len() < MOST && !out.places.contains_key(&place(p)) {
                out.places.insert(place(p), nodes.len());
                nodes.push(ways.near(self::spot(p, spot)));
            }
        }
        for (n, from) in nodes.iter().enumerate() {
            let goals: Vec<_> = nodes[n..].iter().copied().flatten().collect();
            let search = from.map(|from| ways.search(from, &goals));
            let metres = |to: &Option<usize>| ways.metres(search.as_ref()?, (*to)?);
            out.metres.push(nodes[n..].iter().map(metres).collect());
        }
        out
    }
}

fn spot(p: Xz, src: &Value) -> Spot {
    Spot {
        x: p.x,
        y: src["y"].as_f64(),
        z: p.z,
    }
}

/// What a route was planned for, to plan it again on foot.
#[derive(Clone, Debug)]
pub struct Trip {
    pub(super) tasks: Vec<Value>,
    pub(super) done: IndexSet<String>,
    pub(super) start: Value,
    pub(super) exits: Value,
    pub(super) labels: Vec<Value>,
    pub(super) picks: Value,
    pub(super) trader: String,
    /// The route with straight lines that this one replaces.
    pub(super) base: Value,
}

impl Trip {
    fn plan(&self, ways: &Ways) -> Value {
        let mut spots = vec![self.start.clone()];
        spots.extend_from_slice(array(&self.exits));
        let steps = self.tasks.iter().flat_map(|t| array(&t["objectives"]));
        let steps = steps.filter(|o| open(o, &self.done));
        let mut points: Vec<_> = steps.map(|o| array(&o["points"])).collect();
        // If there are too many, what has several places can do without one.
        points.sort_by_key(|p| p.len());
        spots.extend(points.into_iter().flatten().cloned());
        let table = Table::new(ways, &spots);
        let wish = Wish {
            tasks: &self.tasks,
            done: &self.done,
            start: &self.start,
            exits: &self.exits,
            labels: &self.labels,
            picks: &self.picks,
            trader: &self.trader,
        };
        let mut route = plan_route(wish, Some(&table));
        self.lay(ways, &mut route);
        for key in ["key", "trader", "picks"] {
            route[key] = self.base[key].clone();
        }
        route["walk"] = true.into();
        route["exits"] = ids(&self.exits);
        route
    }

    /// Give each stop and the exit the way that leads there.
    fn lay(&self, ways: &Ways, route: &mut Value) {
        let mut from = Xz::point(&self.start).map(|p| spot(p, &self.start));
        let mut total = 0.0;
        let mut exit = route["exit"].take();
        let stops = route["stops"].as_array_mut().into_iter().flatten();
        for stop in stops.chain((!exit.is_null()).then_some(&mut exit)) {
            let Some(p) = Xz::point(stop) else { continue };
            let to = spot(p, stop);
            if let Some(from) = from {
                let way = walk(ways, from, to);
                let straight = Xz {
                    x: from.x,
                    z: from.z,
                }
                .distance(p);
                let metres = way.as_ref().map_or(straight, |way| length(way));
                total += round(metres);
                stop["leg"] = number(round(metres));
                stop["way"] = json!(way);
            }
            from = Some(to);
        }
        route["exit"] = exit;
        route["total"] = number(total);
    }
}

/// The ids of these exits. A route on foot holds for one choice of them.
pub(super) fn ids(exits: &Value) -> Value {
    array(exits).iter().map(|e| e["id"].clone()).collect()
}

/// The way from one position to another, or none if it is not known.
fn walk(ways: &Ways, from: Spot, to: Spot) -> Option<Vec<[f64; 2]>> {
    let (a, b) = (ways.near(from)?, ways.near(to)?);
    let mut way = ways.line(&ways.search(a, &[b]), b)?;
    way.push([to.x, to.z]);
    let tenths = way.iter().map(|p| p.map(|v| round(v * 10.0) / 10.0));
    let mut way: Vec<_> = tenths.collect();
    way.dedup();
    Some(way)
}

fn length(way: &[[f64; 2]]) -> f64 {
    let far = |p: &[[f64; 2]]| (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]);
    way.windows(2).map(far).sum()
}

#[derive(Clone, Debug)]
enum Job {
    Route(Box<Trip>),
    /// From the player to the next stop or the exit.
    Leg {
        from: Spot,
        to: Spot,
        leg: Value,
    },
}

/// One search for the background thread.
#[derive(Clone, Debug)]
pub struct Errand {
    cache: PathBuf,
    def: Value,
    conditions: Value,
    job: Job,
}

pub enum Answer {
    /// The route that it replaces, and the one on foot if there is one.
    Route(Value, Option<Value>),
    Leg(Value),
}

/// The ways of the last map, as reading them takes longer than a search.
#[derive(Default)]
pub struct Paths(Mutex<Option<(Value, Arc<Ways>)>>);

impl Paths {
    fn open(&self, errand: &Errand) -> Option<Arc<Ways>> {
        let id = json!([errand.cache, errand.def["key"], errand.conditions]);
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, ways)) = kept.as_ref().filter(|(known, _)| *known == id) {
            return Some(ways.clone());
        }
        // Not both at once. Each takes some 30 MB.
        *kept = None;
        let mut ways = load_ways(&errand.cache, &errand.def)?;
        prepare(&mut ways, &errand.conditions);
        let ways = Arc::new(ways);
        *kept = Some((id, ways.clone()));
        Some(ways)
    }

    /// Free the memory, unless a search is using it.
    pub fn clear(&self) {
        if let Ok(mut kept) = self.0.try_lock() {
            *kept = None;
        }
    }
}

impl Errand {
    pub(super) fn new(cache: PathBuf, def: Value, conditions: Value, trip: Trip) -> Self {
        let job = Job::Route(Box::new(trip));
        Self {
            cache,
            def,
            conditions,
            job,
        }
    }

    pub fn run(self, paths: &Paths) -> Answer {
        let ways = paths.open(&self);
        match self.job {
            Job::Route(trip) => {
                let route = ways.map(|ways| trip.plan(&ways));
                Answer::Route(trip.base, route)
            }
            Job::Leg { from, to, mut leg } => {
                leg["way"] = json!(ways.and_then(|ways| walk(&ways, from, to)));
                Answer::Leg(leg)
            }
        }
    }

    /// The way from the player to where the route goes on, if the known one does
    /// not lead there from here.
    pub fn leg(
        cache: &Path,
        def: &Value,
        conditions: impl FnOnce() -> Value,
        [route, player, known]: [&Value; 3],
    ) -> Option<Self> {
        let goal = goal(route)?;
        let (at, to) = (Xz::point(player)?, Xz::point(goal)?);
        let same = ["key", "n", "x", "z"];
        let mut leg =
            json!({"key":route["key"],"n":num(&goal["n"]) as u64,"x":goal["x"],"z":goal["z"]});
        if same.iter().all(|&k| known[k] == leg[k]) {
            let moved = Xz::pair(&known["from"]).is_none_or(|from| from.distance(at) > MOVED);
            let way: Vec<_> = array(&known["way"]).iter().filter_map(Xz::pair).collect();
            let doubt = num(&player["r"]).clamp(0.0, DOUBT);
            if !moved || (!way.is_empty() && beside(&way, at) <= ASTRAY + doubt) {
                return None;
            }
        }
        leg["from"] = json!([tenth(at.x), tenth(at.z)]);
        Some(Self {
            cache: cache.to_owned(),
            def: def.clone(),
            conditions: conditions(),
            job: Job::Leg {
                from: spot(at, player),
                to: spot(to, goal),
                leg,
            },
        })
    }
}

/// The next stop, or the exit after the last one.
fn goal(route: &Value) -> Option<&Value> {
    let stops = array(&route["stops"]);
    let next = stops.iter().find(|s| s["passed"] != true);
    next.or_else(|| Some(&route["exit"]).filter(|e| !stops.is_empty() && e.is_object()))
}

/// How far a position is beside a way.
fn beside(way: &[Xz], p: Xz) -> f64 {
    let to_part = |ab: &[Xz]| {
        let (dx, dz) = (ab[1].x - ab[0].x, ab[1].z - ab[0].z);
        let along = (p.x - ab[0].x) * dx + (p.z - ab[0].z) * dz;
        let t = (along / (dx * dx + dz * dz).max(1e-9)).clamp(0.0, 1.0);
        p.distance(Xz {
            x: ab[0].x + dx * t,
            z: ab[0].z + dz * t,
        })
    };
    let parts = way.windows(2).map(to_part);
    parts.fold(p.distance(way[0]), f64::min)
}

/// What a search has to know of a map besides its walls: where players start,
/// danger zones, and locked doors without the key.
pub fn conditions(rules: &Value, packed: &Value) -> Value {
    let keys: Vec<_> = super::entries(packed)
        .filter_map(|(key, _)| key.strip_prefix("k:"))
        .flat_map(|ids| ids.split(','))
        .collect();
    let locks = array(&rules["locks"]).iter();
    let locks: Vec<_> = locks.filter(|l| !keys.contains(&text(&l["key"]))).collect();
    json!({"spawns":rules["spawns"],"hazards":rules["hazards"],"locks":locks})
}

fn prepare(ways: &mut Ways, conditions: &Value) {
    let spawns = array(&conditions["spawns"]).iter();
    let spawns: Vec<_> = spawns
        .filter_map(|s| Some(spot(Xz::point(s)?, s)))
        .collect();
    ways.settle(&spawns);
    for zone in array(&conditions["hazards"]) {
        let area: Vec<_> = array(&zone["outline"])
            .iter()
            .filter_map(Xz::pair)
            .collect();
        if area.len() < 3 {
            if let Some(p) = Xz::point(zone) {
                let around = [p.x - TRAP, p.x + TRAP, p.z - TRAP, p.z + TRAP];
                let height = zone["y"].as_f64();
                ways.avoid(around, |x, y, z| {
                    let level = height.is_none_or(|h| (h - y).abs() <= TRAP);
                    level && p.distance(Xz { x, z }) <= TRAP
                });
            }
            continue;
        }
        let edge = |of: fn(&Xz) -> f64, pick: fn(f64, f64) -> f64| {
            area.iter().map(of).reduce(pick).unwrap_or_default()
        };
        let bounds = [
            edge(|p| p.x, f64::min),
            edge(|p| p.x, f64::max),
            edge(|p| p.z, f64::min),
            edge(|p| p.z, f64::max),
        ];
        let low = zone["bottom"].as_f64().unwrap_or(f64::NEG_INFINITY);
        let high = zone["top"].as_f64().unwrap_or(f64::INFINITY);
        // The player reaches up into a zone that begins above the floor.
        ways.avoid(bounds, |x, y, z| {
            y + 1.0 >= low && y <= high && inside(&area, Xz { x, z })
        });
    }
    for lock in array(&conditions["locks"]) {
        if let Some(p) = Xz::point(lock) {
            ways.lock(spot(p, lock));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, points: Value) -> Value {
        json!({"id":id,"name":id,"trader":"T","xp":0,"rep":[{"trader":"T","standing":1}],
            "objectives":[{"id":id,"type":"visit","points":points}]})
    }

    fn trip(tasks: Vec<Value>, exits: Value) -> Trip {
        Trip {
            tasks,
            done: IndexSet::new(),
            start: json!({"x":1.5,"y":1,"z":1.5,"secs":3}),
            exits,
            labels: vec![],
            picks: Value::Null,
            trader: String::new(),
            base: json!({"key":"yard","trader":"","picks":{}}),
        }
    }

    fn order(route: &Value) -> Vec<&str> {
        let stops = array(&route["stops"]).iter();
        stops.map(|s| text(&s["objs"][0]["id"])).collect()
    }

    /// Two long rooms, side by side, with a door at the far right.
    fn rooms() -> Ways {
        let open = ".".repeat(100);
        let wall = "#".repeat(97) + "...";
        let mut rows = vec![open.as_str(); 21];
        rows[10] = &wall;
        Ways::drawn(&rows, 1.0)
    }

    #[test]
    fn the_order_and_the_exit_follow_the_way_on_foot() {
        // Right behind the wall, and in the same room but farther away.
        let tasks = vec![
            step("behind", json!([{"x":5.5,"y":1,"z":15.5}])),
            step("room", json!([{"x":60.5,"y":1,"z":1.5}])),
        ];
        let exits = json!([{"id":"near","name":"Near","x":5.5,"z":1.5},
            {"id":"back","name":"Back","x":30.5,"z":18.5}]);
        let trip = trip(tasks, exits);
        let wish = Wish {
            tasks: &trip.tasks,
            done: &trip.done,
            start: &trip.start,
            exits: &trip.exits,
            labels: &[],
            picks: &Value::Null,
            trader: "",
        };
        let straight = plan_route(wish, None);
        assert_eq!(
            array(&straight["stops"]).len(),
            1,
            "as if there were no wall"
        );

        let route = trip.plan(&rooms());
        assert_eq!(order(&route), ["room", "behind"]);
        assert_eq!(route["exit"]["id"], "back");
        assert_eq!(
            (&route["walk"], &route["exits"], &route["key"]),
            (&json!(true), &json!(["near", "back"]), &json!("yard"))
        );
        let (stops, exit) = (&route["stops"], &route["exit"]);
        assert!((58.0..62.0).contains(&num(&stops[0]["leg"])), "{stops}");
        // To the door and back again.
        assert!((130.0..145.0).contains(&num(&stops[1]["leg"])), "{stops}");
        let way: Vec<_> = array(&stops[1]["way"]).iter().collect();
        assert!(way.iter().any(|p| num(&p[0]) > 97.0), "{way:?}");
        assert_eq!(**way.last().unwrap(), json!([5.5, 15.5]));
        let legs = num(&stops[0]["leg"]) + num(&stops[1]["leg"]) + num(&exit["leg"]);
        assert_eq!(num(&route["total"]), legs);
    }

    #[test]
    fn only_places_in_the_same_room_share_a_stop() {
        // Ten metres apart, but with the wall between them.
        let tasks = vec![
            step("a", json!([{"x":20.5,"z":6.5}])),
            step("b", json!([{"x":24.5,"z":6.5}])),
            step("c", json!([{"x":20.5,"z":16.5}])),
        ];
        let route = trip(tasks, Value::Null).plan(&rooms());
        let counts: Vec<_> = array(&route["stops"])
            .iter()
            .map(|s| array(&s["objs"]).len())
            .collect();
        assert_eq!(counts, [2, 1]);
        // The stop is at one of its places, not between them.
        assert!([20.5, 24.5].contains(&num(&route["stops"][0]["x"])));
        assert!(route["exit"].is_null());
    }

    #[test]
    fn of_several_places_the_closest_on_foot_is_taken() {
        let places = json!([{"x":4.5,"z":14.5},{"x":40.5,"z":4.5}]);
        let route = trip(vec![step("any", places)], Value::Null).plan(&rooms());
        assert_eq!(route["stops"][0]["x"], 40.5);
    }

    #[test]
    fn a_place_that_nobody_gets_to_has_a_straight_line() {
        let rows = ["..........", "..........", "##########", "#........."];
        let ways = Ways::drawn(&rows, 20.0);
        let tasks = vec![step("shut", json!([{"x":130,"z":70}]))];
        let route = trip(tasks, Value::Null).plan(&ways);
        let stop = &route["stops"][0];
        assert!(stop["way"].is_null());
        assert_eq!(num(&stop["leg"]), round(128.5_f64.hypot(68.5)));
    }

    #[test]
    fn danger_zones_and_doors_without_a_key_are_avoided() {
        let rules = json!({
            "hazards":[{"x":10,"y":0,"z":5,"top":5,"bottom":-5,"outline":[[8,0],[8,15],[12,15],[12,0]]},
                {"x":10,"y":9,"z":18,"top":12,"bottom":8,"outline":[[8,15],[8,21],[12,21],[12,15]]}],
            "locks":[{"x":30.5,"y":1,"z":10.5,"key":"k1"},{"x":31.5,"y":1,"z":10.5,"key":"k2"}]
        });
        let packed = json!({"k:k1,k9":1,"i:x":1});
        let found = conditions(&rules, &packed);
        assert_eq!(array(&found["locks"]).len(), 1, "{found}");
        assert_eq!(found["locks"][0]["key"], "k2");

        let mut ways = Ways::drawn(&[&".".repeat(41)[..]; 21], 1.0);
        let at = |x: f64, z: f64| Spot { x, y: Some(1.0), z };
        let highest = |ways: &Ways| {
            let way = walk(ways, at(2.5, 2.5), at(18.5, 2.5)).unwrap();
            way.iter().map(|p| p[1]).fold(0.0, f64::max)
        };
        assert!(highest(&ways) < 3.0);
        prepare(&mut ways, &found);
        // Through the gap below the one that is higher up.
        assert!((15.0..18.0).contains(&highest(&ways)));
    }

    #[test]
    fn a_new_way_is_only_looked_for_after_leaving_the_known_one() {
        let route = json!({"key":"yard","stops":[{"n":1,"x":1,"z":1,"passed":true},
            {"n":2,"x":50,"z":0}],"exit":{"id":"e","x":90,"z":0}});
        let leg = |route: &Value, player: Value, known: &Value| {
            let none = || Value::Null;
            let found = Errand::leg(Path::new(""), &Value::Null, none, [route, &player, known]);
            found.map(|e| match e.job {
                Job::Leg { leg, .. } => leg,
                Job::Route(_) => unreachable!(),
            })
        };
        let mut known = leg(&route, json!({"x":0,"z":0}), &Value::Null).unwrap();
        assert_eq!(known, json!({"key":"yard","n":2,"x":50,"z":0,"from":[0,0]}));
        known["way"] = json!([[0, 0], [25, 0], [50, 0]]);
        for (x, z, r, again) in [
            (30, 5, 0, false),
            (30, 20, 0, true),
            (30, 20, 10, false),
            (30, 60, 200, true),
        ] {
            let found = leg(&route, json!({"x":x,"z":z,"r":r}), &known);
            assert_eq!(found.is_some(), again, "{x} {z} {r}");
        }
        // Nothing leads there from here, so try again only from somewhere else.
        known["way"] = Value::Null;
        assert!(leg(&route, json!({"x":3,"z":0}), &known).is_none());
        assert!(leg(&route, json!({"x":9,"z":0}), &known).is_some());

        let mut last = route.clone();
        last["stops"][1]["passed"] = true.into();
        let exit = leg(&last, json!({"x":0,"z":0}), &known).unwrap();
        assert_eq!((&exit["n"], &exit["x"]), (&json!(0), &json!(90)));
        last["exit"] = Value::Null;
        assert!(leg(&last, json!({"x":0,"z":0}), &known).is_none());
        assert!(leg(&route, Value::Null, &known).is_none());
    }
}
