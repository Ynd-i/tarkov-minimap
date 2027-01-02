//! Portable map renderer. Sync shared application snapshots on content changes.
//! Between them only motion, peer reports and the timer ticks need updating.
//! A frame is in the window's DIPs. The map lies under everything else.
mod camera;
mod controls;
mod draw;
mod geo;
mod hud;
mod items;
mod labels;
mod paint;
mod squad;
pub(crate) mod theme;
mod zoom;

#[cfg(test)]
mod tests;

pub use camera::{Camera, BUILDING_EDGE};
pub use controls::{roomy, Control, Controls, Sizes};
pub use geo::{drawing_rect, Layers, Point, Projection, Rect};
pub use hud::Hud;
pub(crate) use hud::{screenshot_action, shot_error};
pub use items::{exit_label, needs_short, Target};
pub use paint::{
    full_corner, squircle, Action, Color, Font, Frame, Hit, Kind, Marker, Paint, Stroke,
};
pub(crate) use squad::friend_status;

use camera::{Navigation, Player};
use geo::{Map, Place};
use items::{Contents, Near};
use serde_json::Value;
use squad::Squad;

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn number(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
        .unwrap_or_default()
}

fn epoch(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().map(|n| n as i64))
}

fn ended(raid: &Value) -> bool {
    epoch(&raid["endT"]).is_some_and(|v| v != 0)
}
fn started(raid: &Value) -> Option<i64> {
    epoch(&raid["startT"]).filter(|t| *t > 0 && !ended(raid))
}

// Math.round breaks negative ties towards positive infinity. These values
// also identify checked quest places in the existing progress file.
fn rounded(v: f64) -> i64 {
    let floor = v.floor();
    (floor + if v - floor >= 0.5 { 1. } else { 0. }) as i64
}

fn km(meters: f64) -> String {
    // Decimal half ties in JS toFixed(1) round up. Compare the represented
    // value with the exact decimal halfway point, including 1.25 km.
    let x = meters / 1000.;
    let tenths = (x * 10.).floor();
    let up = x.mul_add(10., -tenths) >= 0.5;
    let n = tenths as i64 + i64::from(up);
    format!("{}.{}", n / 10, n % 10)
}
fn distance(d: f64) -> String {
    if d >= 1000. {
        format!("{} km", km(d))
    } else {
        format!("{} m", rounded(d))
    }
}
fn compact_distance(d: f64) -> String {
    if d >= 1000. {
        format!("{}k", km(d))
    } else {
        rounded(d).to_string()
    }
}

#[derive(Default, Debug)]
struct Options {
    follow: bool,
    rotate: bool,
    tile: bool,
    look: bool,
    aiming: bool,
    arrow: bool,
    edges: bool,
    labels: bool,
    extract_labels: bool,
    quest_labels: bool,
    place_zoom: bool,
    trail: bool,
    walls: bool,
    exit_list: bool,
    exit_box: bool,
    clock_end: Option<i64>,
    locked: bool,
    lock_key: String,
    done_key: String,
    keys: Vec<(String, &'static str)>,
    compact: bool,
    party_on: bool,
    near_meters: f64,
    /// Metres in a minute.
    pace: f64,
    mini: bool,
}

impl Options {
    fn read(state: &Value) -> Self {
        let s = &state["settings"];
        let show = &s["show"];
        let near = number(&s["nearMeters"]);
        Self {
            follow: s["follow"] == true,
            rotate: s["rotate"] == true,
            tile: s["style"] == "tile",
            look: state["look"] == true,
            aiming: state["aiming"] == true,
            arrow: s["marker"] == "arrow",
            edges: show["edges"] != false,
            labels: show["labels"] != false,
            extract_labels: show["extractLabels"] != false,
            quest_labels: show["questLabels"] != false,
            place_zoom: s["placeZoom"] != false,
            trail: show["trail"] != false,
            walls: show["walls"] == true,
            exit_list: s["myExits"] != false && s["exitList"] != false,
            exit_box: s["exitBox"] == true,
            clock_end: epoch(&state["raid"]["clockEnd"])
                .filter(|t| *t != 0 && show["clock"] != false),
            locked: s["locked"] == true,
            lock_key: Hud::lock_key(state),
            done_key: Hud::done_key(state),
            keys: Hud::keys(state),
            compact: s["locked"] == true && s["compact"] != false,
            party_on: state["status"]["party"]["on"] == true,
            near_meters: if near > 0. { near } else { 40. },
            pace: 60. * number(&state["status"]["motion"]["using"]["walk"]),
            mini: false,
        }
    }
}

#[derive(Debug)]
struct Walls {
    pos: Point,
    radius: f64,
    floor: i32,
    lines: Vec<[Point; 2]>,
}

// Unlike the visible player, the current fix belongs to the detected map
// even while the user is browsing another map.
#[derive(Default, Debug)]
struct LiveFix {
    map: String,
    raid: Option<i64>,
    t: Option<i64>,
    confirmed: Option<Point>,
}

impl LiveFix {
    fn update(&mut self, map: &str, raid: Option<i64>, player: Option<Player>) -> bool {
        let t = player.map(|p| p.t);
        let confirmed = player.filter(|p| p.r == 0.).map(|p| p.place.pos);
        // A log fix can replace an estimate without advancing its timestamp.
        let changed = self.map != map
            || self.raid != raid
            || self.t != t
            || (confirmed.is_some() && self.confirmed != confirmed);
        map.clone_into(&mut self.map);
        self.raid = raid;
        self.t = t;
        self.confirmed = confirmed;
        changed
    }
}

#[derive(Default, Debug)]
pub struct MapView {
    key: String,
    map: Option<Map>,
    size: Point,
    /// The open panel, which can leave a part of the map free.
    cover: Option<Rect>,
    hint_height: f64,
    opts: Options,
    nav: Navigation,
    zoom: zoom::RaidZoom,
    hud: Hud,
    player: Option<Player>,
    walls: Option<Walls>,
    trail: Vec<Point>,
    live_fix: LiveFix,
    live: Vec<Point>,
    contents: Contents,
    pin: Option<String>,
    tracked: Option<usize>,
    near: Near,
    reduced_motion: bool,
    squad: Squad,
}

impl MapView {
    /// Input fields match the existing app state, including bundle, settings,
    /// quests, route, raid and player. Only the displayed map owns a camera.
    pub fn sync(&mut self, state: &Value, now: i64) {
        let key = text(&state["map"]["key"]);
        let detected = text(&state["map"]["detectedKey"]);
        let here = !key.is_empty() && key == detected;
        let raid = if here && state["raid"]["key"] == key {
            &state["raid"]
        } else {
            &Value::Null
        };
        let waiting = state["map"]["auto"] == true
            && detected.is_empty()
            && started(&state["raid"]).is_some();
        let bundle = &state["bundle"];
        let map = if !key.is_empty() && (bundle["key"].is_null() || bundle["key"] == key) {
            Map::read(bundle)
        } else {
            None
        };
        let changed = self.key != key
            || self.opts.mini
            || self.map.is_some() != map.is_some()
            || self
                .map
                .as_ref()
                .zip(map.as_ref())
                .is_some_and(|(a, b)| a.projection != b.projection || a.map_rect != b.map_rect);
        let style_changed = self.opts.tile != (state["settings"]["style"] == "tile")
            || self
                .map
                .as_ref()
                .zip(map.as_ref())
                .is_some_and(|(a, b)| a.has_svg != b.has_svg || a.svg_rect != b.svg_rect);
        self.key = key.to_owned();
        self.map = map;
        self.opts = Options::read(state);
        let width_changed = self.zoom.configure(state, raid, changed);
        let saved = if self.overview() || (!raid.is_null() && self.span() > 0.) {
            None
        } else {
            Some(number(&state["settings"]["zoom"][key])).filter(|&ppm| ppm > 0.)
        };
        if changed {
            self.pin = None;
            self.near = Near::default();
            self.hint_height = 0.;
            self.on_map(saved);
        }

        let old = self.player;
        let player = Player::read(&state["player"]).filter(|_| !detected.is_empty());
        let new_fix = self
            .live_fix
            .update(detected, started(&state["raid"]), player);
        self.player = player.filter(|_| here);
        self.trail.clear();
        if self.player.is_some() {
            self.trail
                .extend(array(&state["trail"]).iter().filter_map(Point::pair));
        }
        if new_fix || state["live"].is_array() {
            self.live.clear();
            if player.is_some() {
                self.live
                    .extend(array(&state["live"]).iter().filter_map(Point::pair));
            }
        }
        self.hud = Hud::read(
            state,
            raid,
            waiting,
            self.map.is_some(),
            self.player.is_some(),
        );
        // The floors of a map can come later than the player.
        if self.nav.auto_floor {
            self.set_floor(-1, true);
        }
        let new_raid = self.on_raid(started(raid));
        if width_changed || new_raid {
            self.reset_width(saved);
        } else if style_changed && self.nav.fitted {
            self.fit();
        }
        self.on_refocus(now);
        self.apply_follow(changed || old.is_none() || width_changed || new_raid);
        self.set_walls(&state["wallLayer"]);
        let open = self.pin_open();
        self.contents = if self.map.is_some() {
            Contents::read(state, raid, waiting, now)
        } else {
            Contents::default()
        };
        // Once the player has been there, the arrow goes on to the next place.
        if open && !self.pin_open() {
            self.pin = None;
        }
        self.tracked = None;
        self.update_target();
        self.update_friends(state, now);
        self.update_near(now);
    }

    pub fn set_walls(&mut self, layer: &Value) {
        self.walls = None;
        let (Some(map), Some(place)) = (&self.map, Place::read(layer)) else {
            return;
        };
        if layer["key"] != self.key {
            return;
        }
        let lines = array(&layer["lines"])
            .chunks_exact(4)
            .filter_map(|line| {
                let a = map.projection.project(line[0].as_f64()?, line[1].as_f64()?);
                let b = map.projection.project(line[2].as_f64()?, line[3].as_f64()?);
                Some([a, b])
            })
            .collect();
        self.walls = Some(Walls {
            pos: place.pos,
            radius: number(&layer["radius"]),
            floor: map.floor_for(place),
            lines,
        });
    }

    pub fn update_friends(&mut self, state: &Value, now: i64) {
        let map = if self.map.is_some() {
            self.key.as_str()
        } else {
            ""
        };
        self.squad.update(state, map, now);
    }

    pub fn set_cover(&mut self, panel: Option<Rect>) {
        self.cover = panel;
    }

    /// A panel over the whole window hides the map and its controls.
    fn covered(&self) -> bool {
        self.cover.is_some_and(|r| r.x0 <= 0.)
    }

    /// How far the map reaches before a panel beside it.
    fn open_width(&self) -> f64 {
        self.cover
            .filter(|r| r.x0 > 0.)
            .map_or(self.size.x.max(1.), |r| r.x0)
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }

    /// Time until the raid clock shows its next second. Counting from the end
    /// of the raid keeps late repaints from adding up.
    pub fn next_second(&self, now: i64) -> i64 {
        self.opts
            .clock_end
            .map_or(1000, |end| end.saturating_sub(now).rem_euclid(1000) + 1)
    }

    /// The caller can cache text widths for the lifetime of a DirectWrite
    /// font collection. Paint at 1 Hz when idle and faster while animating.
    pub fn frame(
        &mut self,
        now: i64,
        panels_open: bool,
        hover: Option<Point>,
        mut measure: impl FnMut(&str, Font) -> f64,
    ) -> Frame {
        if self.contents.spawn_until.is_some_and(|until| now >= until) {
            self.contents.spawn_until = None;
            self.contents.items.retain(|it| it.kind != Kind::Spawn);
            self.tracked = None;
            self.hud.target = None;
            self.update_target();
        }
        let hint = hud::prepare_hint(self, &mut measure);
        let zooming = self.animate_camera(now);
        self.update_near(now);
        let squad = self.squad.frame(self.player, self.opts.party_on, now);
        let mut hud = self.hud.clone();
        hud.refresh(self, now);
        hud.friends = squad.status;
        hud.friends_tip = squad.tip;
        let mut frame = Frame {
            camera: self.camera(),
            animating: zooming || squad.moving || (hud.blink && !self.reduced_motion),
            hud,
            ..Default::default()
        };
        hud::controls(self, &mut frame, &hint, panels_open, now, &mut measure);
        if let (Some(camera), Some(map)) = (frame.camera, self.map.as_ref()) {
            let controls = std::mem::take(&mut frame.paint);
            let control_hits = std::mem::take(&mut frame.hits);
            let edges = labels::place(self, map, &camera, &squad.friends, &mut frame, &mut measure);
            draw::map(self, map, &camera, &squad.friends, &mut frame);
            frame.paint.extend(edges);
            frame.paint.extend(controls);
            frame.hits.extend(control_hits);
        }
        if let Some(p) = hover.filter(|_| !panels_open && !self.opts.locked && !self.dragging()) {
            hud::tooltip(&mut frame, p, self.size, &mut measure);
        }
        frame
    }
}
