//! Translate the shared map/raid/task payloads once per content change. The
//! hot path works on these map objects without touching the map SVG or JSON.
use super::geo::Place;
use super::paint::*;
use super::{array, distance, epoch, number, rounded, started, text, MapView, Point};
use crate::content::exits::{short_name, visible};
use chrono::{Local, TimeZone};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub fn needs_short(key: &str) -> &str {
    match key {
        "coop" => "co-op",
        "nopack" => "no backpack",
        _ => key,
    }
}

pub fn exit_label(name: &str, tag: &str) -> String {
    if tag.is_empty() || name.to_lowercase().contains(&format!("({tag})")) {
        name.to_owned()
    } else {
        format!("{name} · {tag}")
    }
}

fn needs_description(key: &str) -> &str {
    match key {
        "paid" => "car, costs money",
        "coop" => "needs a Scav and a PMC together",
        "flare" => "needs a green flare",
        "switch" => "needs the power or a switch first",
        "nopack" => "no backpack allowed",
        "train" => "train, leaves on its timetable",
        "gear" => "needs special gear",
        "secret" => "secret, has to be found first",
        _ => key,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Target {
    pub id: String,
    pub title: String,
    pub objective: Option<String>,
    pub x: f64,
    pub z: f64,
}

#[derive(Default, Debug)]
pub(super) struct Quest {
    pub objective: String,
    pub optional: bool,
    /// The number of the route stop here.
    pub stop: Option<i64>,
    pub out: bool,
    pub next: bool,
    pub on_route: bool,
    pub selected: bool,
    pub task: Rc<Brief>,
}

/// What to do at a quest place, in the words the player needs on arrival.
#[derive(Default, Debug)]
pub(super) struct Brief {
    pub quest: String,
    pub action: String,
    pub needs: String,
    pub count: i64,
    pub got: i64,
    pub places: usize,
    pub any: bool,
    /// Each place is used once, unlike an area where several kills count.
    pub once: bool,
}

fn brief(task: &Value, obj: &Value, quests: &Value, route: &Value) -> Brief {
    let bring = &obj["bring"];
    let name = |id: &Value| {
        let item = &route["items"][text(id)];
        let name = [&item["name"], &item["short"]].into_iter().map(text);
        name.into_iter().find(|s| !s.is_empty()).map(str::to_owned)
    };
    let count = rounded(number(&obj["count"]));
    let got = rounded(number(&quests["tally"][text(&obj["id"])]));
    let mut needs = Vec::new();
    for key in array(&bring["keys"]) {
        needs.extend(name(if key.is_array() { &key[0] } else { key }));
    }
    if let Some(mut item) = array(&bring["items"]).first().and_then(name) {
        if array(&bring["items"]).len() > 1 {
            item.push_str(" or similar");
        }
        let n = rounded(number(&bring["n"]));
        let left = if n == count { n - got } else { n };
        if left > 1 {
            item.push_str(&format!(" ×{left}"));
        }
        needs.push(item);
    }
    needs.extend(array(&bring["gear"]).iter().take(3).filter_map(name));
    let mut lines = Vec::new();
    if !needs.is_empty() {
        lines.push(format!("Use: {}", needs.join(", ")));
    }
    let seconds = number(&obj["plantTime"]);
    if seconds > 0. {
        lines.push(format!("Stay for {seconds} s"));
    }
    if !bring["from"].is_null() {
        lines.push(format!(
            "Between {}:00 and {}:00",
            number(&bring["from"]),
            number(&bring["to"])
        ));
    }
    Brief {
        quest: text(&task["name"]).into(),
        action: text(&obj["text"]).into(),
        needs: lines.join(" · "),
        count,
        got,
        places: array(&obj["points"]).len(),
        any: obj["anyOf"] == true,
        once: matches!(
            text(&obj["type"]),
            "mark" | "plantItem" | "plantQuestItem" | "findQuestItem"
        ),
    }
}

#[derive(Debug)]
pub(super) struct Exit {
    pub id: String,
    pub number: i64,
    pub conditional: bool,
    pub short: String,
    pub tag: String,
    pub can_hide: bool,
}

#[derive(Debug)]
pub(super) struct Item {
    pub id: String,
    pub kind: Kind,
    pub place: Place,
    pub no_floor: bool,
    pub label: String,
    pub color: Color,
    title: String,
    detail: String,
    pub glyph: String,
    pub quest: Option<Quest>,
    pub exit: Option<Exit>,
    /// The route has gone on from here, or the player crossed it off.
    pub faded: bool,
    pub crossed: bool,
    pub ring: f64,
    pub outline: Vec<Point>,
}

impl Item {
    fn new(kind: Kind, id: String, place: Place, color: Color) -> Self {
        Self {
            id,
            kind,
            place,
            color,
            no_floor: true,
            label: String::new(),
            title: String::new(),
            detail: String::new(),
            glyph: String::new(),
            quest: None,
            exit: None,
            faded: false,
            crossed: false,
            ring: 0.,
            outline: Vec::new(),
        }
    }

    pub fn pos(&self) -> Point {
        self.place.pos
    }
    pub fn number(&self) -> i64 {
        self.exit.as_ref().map_or(0, |e| e.number)
    }
    /// The game's number for this exit, such as EX2.
    pub fn code(&self) -> Option<String> {
        Some(self.number())
            .filter(|n| *n > 0)
            .map(|n| format!("EX{n}"))
    }
    pub fn conditional(&self) -> bool {
        self.exit.as_ref().is_some_and(|e| e.conditional)
    }
    /// Names this place when an objective asks for one thing at each of several.
    pub fn part(&self) -> Option<String> {
        let what = &self.quest.as_ref()?.task;
        (what.once && what.count > 1 && what.places > 1).then(|| {
            let p = self.pos();
            format!("{}:{}", rounded(p.x), rounded(p.y))
        })
    }
    pub fn live_quest(&self) -> Option<&Quest> {
        self.quest.as_ref().filter(|_| !self.crossed)
    }
    pub fn level(&self, player_y: Option<f64>, off: bool, grid: bool) -> &'static str {
        let Some((height, reference)) = self.place.height.zip(player_y) else {
            return "";
        };
        let gap = if off {
            1.5
        } else if self.kind == Kind::Quest || grid {
            3.
        } else {
            return "";
        };
        if height > reference + gap {
            "▲"
        } else if height < reference - gap {
            "▼"
        } else {
            ""
        }
    }

    pub fn priority(&self, target: bool) -> i32 {
        match self.kind {
            Kind::Quest if target => -2,
            Kind::Pack => -1,
            Kind::Quest => 0,
            Kind::Extract => 1,
            Kind::Transit => 2,
            Kind::Place => 3,
            _ => 4,
        }
    }

    pub fn z_index(&self, target: bool) -> i32 {
        match self.kind {
            Kind::Pack => 5,
            Kind::Quest if self.quest.as_ref().is_some_and(|q| q.selected) => 6,
            Kind::Quest if target || self.quest.as_ref().is_some_and(|q| q.stop.is_some()) => 4,
            Kind::Quest if !self.faded => 3,
            Kind::Quest | Kind::Extract => 2,
            Kind::Transit | Kind::Start => 0,
            _ => 1,
        }
    }

    pub fn hit(&self, rect: super::Rect, player: Option<Point>) -> Hit {
        let mut detail = self.detail.clone();
        let mut tip = "";
        let mut action = Action::Info;
        if let Some(q) = &self.quest {
            if let Some(p) = player {
                detail.push_str(&format!(" · {}", distance(self.pos().distance(p))));
            }
            tip = if self.crossed {
                "You crossed this off · Right-click: done"
            } else if self.faded {
                "Not ticked yet · Right-click: done"
            } else {
                "Click: set as destination · Right-click: done"
            };
            action = Action::Pin(q.objective.clone(), self.part());
        } else if let Some(exit) = self.exit.as_ref().filter(|e| e.can_hide) {
            tip = "Right-click to hide this exit for the raid";
            action = Action::Exit(exit.id.clone());
        } else if self.kind == Kind::Pack {
            tip = "Right-click: remove";
            action = Action::Pack;
        }
        Hit {
            rect,
            title: self.title.clone(),
            detail,
            action,
            tip: tip.to_owned(),
        }
    }

    fn destination(&self) -> Target {
        Target {
            id: self.id.clone(),
            title: self.title.clone(),
            objective: self.quest.as_ref().map(|q| q.objective.clone()),
            x: self.pos().x,
            z: self.pos().y,
        }
    }
}

/// The part of a route on foot that leads to the next stop.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lead {
    /// The number of the stop, or 0 for the exit.
    pub stop: i64,
    points: usize,
    /// Whether the route ends at an exit.
    pub exit: bool,
}

#[derive(Default, Debug)]
pub(super) struct Contents {
    pub items: Vec<Item>,
    pub route: Vec<Point>,
    pub lead: Option<Lead>,
    pub dim: bool,
    pub count: usize,
    pub spawn_until: Option<i64>,
    pub near_active: bool,
    pub exit_target: Option<String>,
}

fn mark_key(id: &str, p: Point) -> String {
    format!("{id}:{}:{}", rounded(p.x), rounded(p.y))
}

fn places(bundle: &Value, mini: bool) -> Vec<Item> {
    let mut items = Vec::new();
    for (i, p) in array(&bundle["def"]["labels"]).iter().enumerate() {
        let Some(pos) = Point::game(p) else {
            continue;
        };
        let range = p["top"]
            .as_f64()
            .zip(p["bottom"].as_f64())
            .filter(|_| !mini);
        let height = range.map(|(t, b)| (t + b) / 2.);
        let place = Place::new(pos, height, range.map(|v| v.0), range.map(|v| v.1));
        let id = if mini {
            format!("pl{i}")
        } else {
            format!("pl:{i}")
        };
        let mut it = Item::new(Kind::Place, id, place, fade(WHITE, 0.78));
        it.no_floor = range.is_none();
        it.label = text(&p["text"]).to_owned();
        items.push(it);
    }
    items
}

impl Contents {
    pub fn read(state: &Value, raid: &Value, waiting: bool, now: i64) -> Self {
        let bundle = &state["bundle"];
        let key = text(&state["map"]["key"]);
        let settings = &state["settings"];
        let show = &settings["show"];
        let mut data = Self {
            items: places(bundle, false),
            ..Self::default()
        };
        if !waiting {
            data.exits(bundle, raid, settings);
        }
        if show["transits"] != false {
            for t in array(&bundle["transits"]) {
                let Some(place) = Place::read(t) else {
                    continue;
                };
                let mut it = Item::new(
                    Kind::Transit,
                    format!("tr:{}", text(&t["id"])),
                    place,
                    TRANSIT,
                );
                it.label = text(&t["name"]).to_owned();
                it.title = it.label.clone();
                it.detail = "Transit".into();
                data.items.push(it);
            }
        }
        if show["bosses"] != false {
            for (i, b) in array(&bundle["bosses"]).iter().enumerate() {
                let Some(place) = Place::read(b) else {
                    continue;
                };
                let mut it = Item::new(Kind::Boss, format!("boss:{i}"), place, BOSS);
                it.title = text(&b["boss"]).to_owned();
                let who = array(&b["who"]);
                let rolls = who
                    .iter()
                    .map(|w| {
                        let name = if who.len() > 1 {
                            format!("{} ", text(&w["boss"]))
                        } else {
                            String::new()
                        };
                        let after = number(&w["after"]);
                        let when = if w["trigger"] == true {
                            " after a trigger".into()
                        } else if after >= 60. {
                            format!(" after {} min", rounded(after / 60.))
                        } else if after > 0. {
                            format!(" after {after} s")
                        } else {
                            String::new()
                        };
                        format!("{name}{}% on this map{when}", number(&w["chance"]))
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");
                it.detail = format!("Possible spawn · {rolls}");
                data.items.push(it);
            }
        }
        let pack = &state["pack"];
        if pack["key"] == key {
            if let Some(place) = Place::read(pack) {
                let mut it = Item::new(Kind::Pack, "pack".into(), place, PACK);
                it.label = "Backpack".into();
                it.title = it.label.clone();
                it.ring = number(&pack["r"]);
                let clock = epoch(&pack["t"])
                    .and_then(|t| Local.timestamp_millis_opt(t).single())
                    .map(|t| t.format("%H:%M").to_string())
                    .unwrap_or_else(|| "--:--".into());
                it.detail = format!("Dropped {clock}");
                if it.ring > 1.5 {
                    it.detail
                        .push_str(&format!(" · within about {} m", rounded(it.ring)));
                }
                if pack["pending"] == true {
                    it.detail
                        .push_str(" · place gets exact with the next screenshot");
                }
                data.items.push(it);
            }
        }
        if show["spawns"] != false {
            let secs = number(&settings["spawnSeconds"]);
            if secs > 0. && !super::ended(raid) {
                data.spawn_until = epoch(&raid["startT"])
                    .filter(|t| *t > 0)
                    .map(|t| t.saturating_add((secs * 1000.) as i64));
            }
            if data.spawn_until.is_none_or(|t| t > now) {
                let spawns = array(&bundle["spawns"]);
                let sides = spawns
                    .iter()
                    .map(|p| text(&p["zone"]))
                    .collect::<HashSet<_>>();
                for (i, sp) in spawns.iter().enumerate() {
                    let Some(pos) = Point::game(sp) else {
                        continue;
                    };
                    let mut it = Item::new(
                        Kind::Spawn,
                        format!("sp:{i}"),
                        Place {
                            pos,
                            ..Place::default()
                        },
                        SPAWN,
                    );
                    it.title = "PMC spawn".into();
                    it.detail = "Players can start the raid here".into();
                    let zone = text(&sp["zone"]);
                    if sides.len() > 1 && !zone.is_empty() {
                        it.detail.push_str(&format!(" · {zone} side"));
                    }
                    data.items.push(it);
                }
            } else {
                data.spawn_until = None;
            }
        }
        let route = &state["route"];
        let route = if route["key"] == key {
            route
        } else {
            &Value::Null
        };
        data.quests(&state["quests"], route, settings, started(raid).is_some());
        if route["walk"] == true && route["live"] == true && show["route"] == true {
            data.on_foot(route, &state["leg"]);
        }
        data
    }

    fn exits(&mut self, bundle: &Value, raid: &Value, settings: &Value) {
        let show = &settings["show"];
        let mine = !raid.is_null() && !super::ended(raid) && settings["myExits"] != false;
        let side = text(&raid["side"]);
        for e in array(&bundle["extracts"]) {
            if !visible(e, if mine { raid } else { &Value::Null }, show) {
                continue;
            }
            let Some(place) = Place::read(e) else {
                continue;
            };
            let id = text(&e["id"]);
            let name = text(&e["name"]);
            let faction = text(&e["faction"]);
            let needs = if faction == "scav" {
                ""
            } else {
                text(&raid["needs"][id])
            };
            let chance = raid["chance"][id].as_f64().filter(|_| faction != "scav");
            if !mine && !needs.is_empty() && show["exitsExtra"] == false {
                continue;
            }
            let number = if mine {
                raid["numbers"][id].as_i64().unwrap_or(0)
            } else {
                0
            };
            let mut notes = Vec::new();
            if number > 0 {
                let source = if raid["listed"] == true {
                    "this raid"
                } else {
                    "(saved order)"
                };
                notes.push(format!("EXFIL{number:02} {source}"));
            }
            notes.push(
                match faction {
                    "pmc" => "PMC exit",
                    "scav" => "Scav exit",
                    "shared" => "Exit for PMCs and Scavs",
                    _ => "Exit",
                }
                .to_owned(),
            );
            if !needs.is_empty() {
                notes.push(needs_description(needs).to_owned());
            }
            if let Some(chance) = chance {
                notes.push(format!("not open every raid ({} in 100)", rounded(chance)));
            }
            let shown = if mine && !side.is_empty() && faction == "shared" && needs != "coop" {
                side
            } else {
                faction
            };
            let color = match shown {
                "scav" => SCAV,
                "shared" => SHARED,
                _ => PMC,
            };
            let tag = if !needs.is_empty() {
                needs_short(needs).to_owned()
            } else {
                chance
                    .map(|n| format!("{}%", rounded(n)))
                    .unwrap_or_default()
            };
            let mut it = Item::new(Kind::Extract, format!("ex:{id}"), place, color);
            it.title = name.to_owned();
            it.label = name.to_owned();
            it.detail = notes.join(" · ");
            it.exit = Some(Exit {
                id: id.into(),
                number,
                tag,
                conditional: !needs.is_empty() || chance.is_some(),
                short: short_name(name),
                can_hide: mine
                    && super::started(raid).is_some()
                    && side == "pmc"
                    && faction != "scav",
            });
            if settings["exitLabel"] != "name" {
                it.label = it.code().unwrap_or(it.label);
            }
            self.items.push(it);
        }
    }

    /// Draw the ways on foot instead of straight lines between the stops. The
    /// first one starts at the player, once it has been looked for.
    fn on_foot(&mut self, route: &Value, leg: &Value) {
        let stops = array(&route["stops"]);
        let rest = stops.iter().filter(|s| s["passed"] != true);
        let exit = Some(&route["exit"]).filter(|e| !stops.is_empty() && e.is_object());
        self.route.clear();
        for goal in rest.chain(exit) {
            let n = rounded(number(&goal["n"]));
            let first = self.lead.is_none();
            let same = ["x", "z"].iter().all(|&k| leg[k] == goal[k]);
            let here = first && same && leg["key"] == route["key"] && leg["n"] == n;
            let way = if here && leg["way"].is_array() {
                &leg["way"]
            } else {
                &goal["way"]
            };
            let start = self.route.len();
            self.route.extend(array(way).iter().filter_map(Point::pair));
            if self.route.len() == start {
                self.route.extend(Point::game(goal));
            }
            if first {
                self.lead = Some(Lead {
                    stop: n,
                    points: self.route.len(),
                    exit: exit.is_some(),
                });
            }
        }
    }

    fn quests(&mut self, quests: &Value, route: &Value, settings: &Value, running: bool) {
        let active: HashSet<_> = array(&quests["active"]).iter().map(text).collect();
        let done: HashSet<_> = array(&quests["done"]).iter().map(text).collect();
        let filter = &settings["questFilter"];
        let trader = text(&filter["trader"]);
        let show_route = settings["show"]["route"] == true;
        let live = route["live"] == true;
        let going: HashMap<_, _> = array(&route["quests"])
            .iter()
            .map(|q| (text(&q["id"]), q["in"] == true))
            .collect();
        self.near_active = live && settings["nearAlert"] != false;
        let mut marks = HashMap::new();
        let mut next = HashSet::new();
        let mut remaining = false;
        let stops = array(&route["stops"]);
        if show_route {
            for stop in stops {
                let pending = stop["done"] != true && stop["passed"] != true;
                for o in array(&stop["objs"]).iter().filter(|o| o["done"] != true) {
                    let Some(pos) = Point::game(o) else {
                        continue;
                    };
                    let key = mark_key(text(&o["id"]), pos);
                    if pending && live && !remaining {
                        next.insert(key.clone());
                    }
                    marks.insert(key, rounded(number(&stop["n"])));
                }
                if pending {
                    remaining = true;
                    if let Some(pos) = Point::game(stop) {
                        self.route.push(pos);
                    }
                }
            }
            if let Some(pos) = Point::game(&route["exit"]) {
                if remaining {
                    self.route.push(pos);
                } else if live && !stops.is_empty() {
                    self.exit_target = Some(format!("ex:{}", text(&route["exit"]["id"])));
                }
            }
        }
        for task in array(&quests["mapTasks"]) {
            let task_id = text(&task["id"]);
            if !active.contains(task_id) {
                continue;
            }
            self.count += 1;
            if (!trader.is_empty() && task["trader"] != trader)
                || (filter["loyalty"] == true && number(&task["repOwn"]) <= 0.)
            {
                continue;
            }
            let on_route = going.get(task_id) == Some(&true);
            let out = show_route && going.get(task_id) == Some(&false);
            for obj in array(&task["objectives"]) {
                let id = text(&obj["id"]);
                if done.contains(id) {
                    continue;
                }
                let [checked, own] = ["checked", "own"].map(|k| array(&quests[k][id]));
                let passed = array(&quests["passed"]).iter().any(|p| p == id);
                let points = array(&obj["points"]);
                let what = Rc::new(brief(task, obj, quests, route));
                for (i, point) in points.iter().enumerate() {
                    let Some(place) = Place::read(point) else {
                        continue;
                    };
                    let mut it =
                        Item::new(Kind::Quest, format!("q:{task_id}:{id}:{i}"), place, QUEST);
                    let key = mark_key(id, place.pos);
                    if !checked.is_empty() {
                        let spot = format!("{}:{}", rounded(place.pos.x), rounded(place.pos.y));
                        let among = |list: &[Value]| list.iter().any(|v| text(v) == spot);
                        it.crossed = among(own);
                        // For the next raid every open step is a stop again.
                        it.faded = it.crossed || (running && (passed || among(checked)));
                    }
                    let n = if it.crossed {
                        0
                    } else {
                        marks.get(&key).copied().unwrap_or(0)
                    };
                    it.no_floor = false;
                    it.label = text(&task["name"]).to_owned();
                    it.title = it.label.clone();
                    it.detail = text(&obj["text"]).to_owned();
                    it.glyph = if it.crossed {
                        "✓".into()
                    } else if n > 0 {
                        n.to_string()
                    } else if obj["anyOf"] == true && points.len() > 1 {
                        "?".into()
                    } else {
                        String::new()
                    };
                    it.outline = array(&point["outline"])
                        .iter()
                        .filter_map(Point::pair)
                        .collect();
                    it.quest = Some(Quest {
                        objective: id.to_owned(),
                        optional: obj["optional"] == true,
                        stop: (n > 0).then_some(n),
                        out: n == 0 && out,
                        next: next.contains(&key),
                        on_route,
                        selected: false,
                        task: what.clone(),
                    });
                    self.items.push(it);
                }
            }
        }
    }
}
/// How close a grey place must be to count as the one the player stands at.
const HERE_M: f64 = 15.;

#[derive(Default, Debug)]
pub(super) struct Near {
    pub since: i64,
    pub current: String,
    /// Objectives within reach, nearest first, by their index on the map.
    pub items: Vec<usize>,
    seen: HashSet<String>,
}

/// A part of the way this much farther than the nearest one still counts as here.
/// Else a way around a wall would go on at the other side of it.
const SAME_PART: f64 = 2.;

/// The rest of a way from where the player is.
fn ahead(way: &[Point], lead: usize, player: Point) -> Vec<Point> {
    let nearest = |ab: &[Point]| {
        let (dx, dy) = (ab[1].x - ab[0].x, ab[1].y - ab[0].y);
        let along = (player.x - ab[0].x) * dx + (player.y - ab[0].y) * dy;
        let t = (along / (dx * dx + dy * dy).max(1e-9)).clamp(0., 1.);
        ab[0].offset(dx * t, dy * t)
    };
    let parts: Vec<_> = way[..lead].windows(2).map(nearest).collect();
    let far = |p: &Point| p.distance(player);
    let least = parts.iter().map(far).fold(f64::INFINITY, f64::min);
    let part = parts.iter().position(|p| far(p) <= least + SAME_PART);
    let mut out = vec![player];
    out.extend(part.map(|i| parts[i]));
    out.extend_from_slice(&way[part.map_or(lead.saturating_sub(1), |i| i + 1)..]);
    out
}

fn length(way: &[Point]) -> f64 {
    way.windows(2).map(|ab| ab[0].distance(ab[1])).sum()
}

impl MapView {
    /// The route from here on, as it is drawn.
    pub(super) fn way(&self) -> Vec<Point> {
        let route = &self.contents.route;
        match (self.contents.lead, self.player) {
            (Some(lead), Some(player)) => ahead(route, lead.points, player.place.pos),
            _ => route.clone(),
        }
    }

    /// How far it is on foot to the next stop, and to the end of the route.
    pub(super) fn left(&self) -> Option<(Lead, f64, f64)> {
        let (lead, _) = self.contents.lead.zip(self.player)?;
        let way = self.way();
        let after = self.contents.route.len() - lead.points;
        let all = length(&way);
        Some((lead, all - length(&way[way.len() - after - 1..]), all))
    }

    /// Whether the drawn way leads to the place with the arrow.
    pub(super) fn led(&self, item: &Item) -> bool {
        self.contents.lead.is_some()
            && match &item.quest {
                Some(quest) => quest.next,
                None => self.contents.exit_target.as_ref() == Some(&item.id),
            }
    }

    pub fn target(&self) -> Option<&Target> {
        self.hud.target.as_ref()
    }
    pub fn pin(&self) -> Option<&str> {
        self.pin.as_deref()
    }

    /// The objective to tick off from here: the one you stand at, or else the
    /// one you picked. With several places it also names the nearest one.
    pub fn at_hand(&self) -> Option<(String, Option<String>)> {
        if let Some(&i) = self.near.items.first() {
            let it = &self.contents.items[i];
            let q = it.quest.as_ref()?;
            return Some((q.objective.clone(), it.part()));
        }
        self.pin().map(|id| (id.to_owned(), None))
    }

    /// Whether the picked objective has a place where the player hasn't been.
    pub(super) fn pin_open(&self) -> bool {
        self.contents.items.iter().any(|it| {
            let q = it.quest.as_ref().filter(|_| !it.faded);
            q.is_some_and(|q| self.pin() == Some(&q.objective))
        })
    }

    pub fn set_pin(&mut self, id: Option<String>) {
        self.pin = id.filter(|s| !s.is_empty());
        self.update_target();
    }

    pub fn toggle_pin(&mut self, id: &str) {
        self.set_pin((self.pin() != Some(id)).then(|| id.to_owned()));
    }

    pub fn navigate(&mut self, obj_id: &str) {
        self.set_pin(Some(obj_id.to_owned()));
        if self.player.is_none() {
            if let (Some(t), Some(map)) = (self.target(), &self.map) {
                self.nav.center = map.projection.project(t.x, t.z);
            }
        }
    }

    /// Pin the next place: the stops of the route in their order, then the
    /// other places, nearest first.
    pub fn cycle_target(&mut self) {
        let mut ids: Vec<(&str, Option<i64>, f64)> = Vec::new();
        for it in &self.contents.items {
            let Some(q) = it.quest.as_ref().filter(|_| !it.faded) else {
                continue;
            };
            let d = self.player.map_or(0., |p| p.place.pos.distance(it.pos()));
            if let Some((_, stop, best)) = ids.iter_mut().find(|(id, ..)| *id == q.objective) {
                *stop = (*stop).into_iter().chain(q.stop).min();
                *best = best.min(d);
            } else {
                ids.push((&q.objective, q.stop, d));
            }
        }
        if ids.is_empty() {
            return;
        }
        let current = self.target().and_then(|t| t.objective.as_deref());
        let at = ids
            .iter()
            .find(|(id, ..)| Some(*id) == current)
            .and_then(|c| c.1);
        let number = |stop: Option<i64>| stop.unwrap_or(i64::MAX);
        ids.sort_by(|a, b| number(a.1).cmp(&number(b.1)).then(a.2.total_cmp(&b.2)));
        // One press per stop, whatever there is to do at it.
        ids.dedup_by(|a, b| a.1.is_some() && a.1 == b.1);
        let next = ids
            .iter()
            .position(|(id, stop, _)| Some(*id) == current || (at.is_some() && *stop == at))
            .map_or(0, |i| (i + 1) % ids.len());
        self.set_pin(Some(ids[next].0.to_owned()));
    }

    pub(super) fn update_target(&mut self) {
        let items = &self.contents.items;
        let mut best = None;
        let mut best_rank = 0;
        let mut nearest = f64::INFINITY;
        for (index, it) in items.iter().enumerate() {
            let Some(q) = it.live_quest() else {
                continue;
            };
            let pinned = self.pin() == Some(&q.objective);
            if !pinned && (self.player.is_none() || it.faded) {
                continue;
            }
            let rank = if pinned {
                3 + i32::from(!it.faded)
            } else if q.next {
                2
            } else {
                1
            };
            let d = self.player.map_or(0., |p| p.place.pos.distance(it.pos()));
            if rank > best_rank || (rank == best_rank && d < nearest) {
                best = Some(index);
                best_rank = rank;
                nearest = d;
            }
        }
        if best_rank < 3 {
            self.pin = None;
            if let Some(id) = self
                .contents
                .exit_target
                .as_ref()
                .filter(|_| self.player.is_some())
            {
                if let Some(index) = items.iter().position(|it| &it.id == id && it.color != SCAV) {
                    best = Some(index);
                }
            }
        }
        if self.tracked != best {
            self.tracked = best;
            self.hud.target = best.map(|i| items[i].destination());
        }
    }

    pub(super) fn update_near(&mut self, now: i64) {
        let items = &self.contents.items;
        let current = &self.near.current;
        let mut within: Vec<(f64, usize, bool)> = Vec::new();
        if let Some(p) = self.player.filter(|_| self.hud.in_raid) {
            for (i, item) in items.iter().enumerate() {
                let Some(q) = item.live_quest() else {
                    continue;
                };
                let alert = self.contents.near_active && !q.optional && q.on_route && !item.faded;
                let reach = if alert || self.pin.as_ref() == Some(&q.objective) {
                    self.opts.near_meters * if &q.objective == current { 1.3 } else { 1. }
                } else if item.faded {
                    HERE_M
                } else {
                    continue;
                };
                let d = p.place.pos.distance(item.pos());
                if d <= reach {
                    within.push((d, i, alert));
                }
            }
        }
        within.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut listed = HashSet::new();
        within.retain(|&(_, i, _)| {
            let q = items[i].quest.as_ref();
            q.is_some_and(|q| listed.insert(&q.objective))
        });
        // The border is for the step on the card.
        let hit = within.first().filter(|(.., alert)| *alert);
        let hit = hit.and_then(|&(_, i, _)| Some(&items[i].quest.as_ref()?.objective));
        if let Some(id) = hit {
            if &self.near.current != id {
                if self.near.seen.insert(id.clone()) {
                    self.near.since = now;
                }
                self.near.current.clone_from(id);
            }
        } else {
            self.near.current.clear();
            self.near.seen.clear();
        }
        self.hud.near = hit.is_some();
        self.hud.blink = hit.is_some() && now.saturating_sub(self.near.since) < 12_000;
        self.near.items = within.into_iter().map(|(_, i, _)| i).collect();
    }

    /// The noninteractive preview used by the route panel. Highlighting a
    /// quest keeps the rest of the route dimly visible for context.
    pub fn sync_mini(
        &mut self,
        bundle: &Value,
        route: &Value,
        selected_quest: Option<&str>,
        style: &str,
    ) {
        let size = self.size;
        *self = Self {
            size,
            ..Self::default()
        };
        self.map = super::geo::Map::read(bundle);
        let Some(map) = self.map.as_ref() else {
            return;
        };
        self.key = text(&bundle["key"]).into();
        self.opts.mini = true;
        self.opts.tile = style == "tile";
        self.opts.labels = true;
        self.opts.extract_labels = true;
        self.nav.floor = -1;
        self.nav.auto_floor = true;
        let mut items = places(bundle, true);
        let chosen: Vec<_> = array(&route["quests"])
            .iter()
            .find(|q| Some(text(&q["id"])) == selected_quest)
            .into_iter()
            .flat_map(|q| array(&q["objs"]))
            .filter(|o| o["optional"] != true && o["done"] != true)
            .flat_map(|o| array(&o["points"]))
            .filter_map(|p| Some((Place::read(p)?, p)))
            .collect();
        let dim = !chosen.is_empty();
        let mut line = Vec::new();
        if let Some(from) = Point::game(&route["from"]) {
            line.push(from);
        }
        for stop in array(&route["stops"]) {
            let Some(place) = Place::read(stop) else {
                continue;
            };
            line.push(place.pos);
            let n = rounded(number(&stop["n"]));
            let mut it = Item::new(Kind::Quest, format!("s{n}"), place, QUEST);
            it.faded = stop["done"] == true;
            it.glyph = if it.faded {
                "✓".into()
            } else {
                n.to_string()
            };
            it.quest = Some(Quest {
                stop: Some(n),
                out: dim,
                ..Default::default()
            });
            items.push(it);
        }
        if let Some(place) = Place::read(&route["exit"]) {
            line.push(place.pos);
            let mut it = Item::new(Kind::Extract, "exit".into(), place, PMC);
            it.label = text(&route["exit"]["name"]).to_owned();
            items.push(it);
        }
        if let Some(place) = Place::read(&route["from"]) {
            let mut it = Item::new(Kind::Start, "from".into(), place, ME);
            it.label = "Spawn".into();
            items.push(it);
        }
        let fit: Vec<_> = if dim {
            chosen.iter().map(|(p, _)| p.pos).collect()
        } else {
            line.clone()
        };
        for (i, (place, p)) in chosen.into_iter().enumerate() {
            let mut it = Item::new(Kind::Quest, format!("c{i}"), place, QUEST);
            it.quest = Some(Quest {
                selected: true,
                ..Default::default()
            });
            it.outline = array(&p["outline"])
                .iter()
                .filter_map(Point::pair)
                .collect();
            items.push(it);
        }
        self.contents = Contents {
            items,
            route: line,
            dim,
            ..Default::default()
        };
        self.nav.fit_points =
            super::Rect::enclosing(fit.iter().map(|p| map.projection.project(p.x, p.y)))
                .map(|r| (r, if dim { 260. } else { 180. }));
        self.fit();
    }
}
