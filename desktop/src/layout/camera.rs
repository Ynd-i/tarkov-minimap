use super::geo::Place;
use super::{number, Layers, MapView, Point, Projection, Rect};
use serde::Serialize;
use serde_json::Value;
use std::f64::consts::FRAC_PI_2;

const MAX_PPM: f64 = 16.;
const DEFAULT_SPAN: f64 = 240.;
const LOOK_AWAY_MS: i64 = 8_000;
const WHEEL_IDLE_MS: i64 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Camera {
    pub center: Point,
    pub anchor: Point,
    pub scale: f64,
    pub theta: f64,
    pub width: f64,
    pub height: f64,
    pub projection: Projection,
    pub map_rect: Rect,
    pub svg_rect: Rect,
    pub floor: i32,
    pub auto_floor: bool,
    pub use_svg: bool,
}

impl Camera {
    pub fn to_screen(&self, p: Point) -> Point {
        let dx = (p.x - self.center.x) * self.scale;
        let dy = (p.y - self.center.y) * self.scale;
        let (s, c) = self.theta.sin_cos();
        // Keep the addition order stable at half-pixel label ties.
        Point::new(
            self.anchor.x + dx * c - dy * s,
            self.anchor.y + dx * s + dy * c,
        )
    }

    pub fn to_map(&self, p: Point) -> Point {
        let dx = p.x - self.anchor.x;
        let dy = p.y - self.anchor.y;
        let (s, c) = (-self.theta).sin_cos();
        self.center.offset(
            (dx * c - dy * s) / self.scale,
            (dx * s + dy * c) / self.scale,
        )
    }

    pub fn visible_rect(&self) -> Rect {
        let viewport = Rect::new(0., 0., self.width, self.height);
        Rect::enclosing(viewport.corners().map(|p| self.to_map(p))).unwrap()
    }

    pub fn ppm(&self) -> f64 {
        self.scale * self.projection.units_per_meter()
    }

    pub fn screen_of(&self, x: f64, z: f64) -> Point {
        self.to_screen(self.projection.project(x, z))
    }

    pub(super) fn game(&self, p: Point) -> Point {
        self.screen_of(p.x, p.y)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Player {
    pub place: Place,
    pub q: Option<[f64; 4]>,
    pub t: i64,
    pub r: f64,
}

fn quaternion(q: &Value) -> Option<[f64; 4]> {
    Some([
        q[0].as_f64()?,
        q[1].as_f64()?,
        q[2].as_f64()?,
        q[3].as_f64()?,
    ])
}

impl Player {
    pub fn read(value: &Value) -> Option<Self> {
        Some(Self {
            place: Place::read(value)?,
            q: quaternion(&value["q"]),
            t: super::epoch(&value["t"]).unwrap_or(0),
            r: number(&value["r"]),
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct Zoom {
    from: f64,
    to: f64,
    start: i64,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    at: Point,
    center: Point,
    moved: bool,
}

#[derive(Default, Debug)]
pub(super) struct Navigation {
    pub center: Point,
    pub scale: f64,
    pub heading: Option<f64>,
    pub theta: f64,
    pub floor: i32,
    pub auto_floor: bool,
    pub follow_ppm: Option<f64>,
    pub fitted: bool,
    pub started: Option<i64>,
    pub fit_points: Option<(Rect, f64)>,
    span_due: bool,
    zoom: Option<Zoom>,
    look_until: Option<i64>,
    drag: Option<Drag>,
    mouse: Option<(Point, i64)>,
    follow_change: Option<bool>,
}

pub(super) fn raid_span(setting: &Value, key: &str) -> f64 {
    if setting != "auto" {
        return number(setting).max(0.);
    }
    match key {
        "the-labyrinth" | "icebreaker" => 80.,
        "factory" => 95.,
        "the-lab" => 120.,
        "end-of-the-line" => 140.,
        "ground-zero" => 145.,
        "interchange" | "streets-of-tarkov" => 175.,
        "shoreline" | "lighthouse" => 265.,
        "woods" => 295.,
        _ => 200.,
    }
}

impl MapView {
    pub fn camera(&self) -> Option<Camera> {
        let map = self.map.as_ref()?;
        let Point {
            x: width,
            y: height,
        } = self.viewport();
        let ahead = self.opts.rotate && self.following() && self.player.is_some();
        let nav = &self.nav;
        Some(Camera {
            width,
            height,
            center: nav.center,
            scale: nav.scale,
            theta: nav.theta,
            anchor: Point::new(width / 2., if ahead { height * 0.6 } else { height / 2. }),
            floor: nav.floor,
            auto_floor: nav.auto_floor,
            projection: map.projection,
            map_rect: map.map_rect,
            svg_rect: map.svg_rect,
            use_svg: map.use_svg(self.opts.tile),
        })
    }

    pub fn layers(&self, groups: &[(&str, Option<&str>)]) -> Layers {
        self.map
            .as_ref()
            .map(|map| map.layers(self.nav.floor, map.use_svg(self.opts.tile), groups))
            .unwrap_or_default()
    }

    pub(crate) fn tile_layers(&self) -> Layers {
        self.map
            .as_ref()
            .map(|map| map.layers(self.nav.floor, false, &[]))
            .unwrap_or_default()
    }

    pub fn player_map(&self) -> Option<Point> {
        let p = self.player?.place.pos;
        Some(self.map.as_ref()?.projection.project(p.x, p.y))
    }

    pub fn ppm(&self) -> f64 {
        self.map
            .as_ref()
            .map_or(1., |map| self.nav.scale * map.projection.units_per_meter())
    }

    pub fn following(&self) -> bool {
        !self.overview() && self.opts.follow && self.nav.look_until.is_none()
    }

    pub fn overview(&self) -> bool {
        self.zoom.overview()
    }

    pub fn raid_span(&self) -> f64 {
        self.zoom.outside_span
    }

    pub fn watching_buildings(&self) -> bool {
        self.zoom.watch && self.player.is_some() && self.map.is_some()
    }
    pub fn heading(&self) -> Option<f64> {
        self.nav.heading
    }

    pub fn floor_name(&self, idx: i32) -> &str {
        self.map.as_ref().map_or("", |map| map.floor_name(idx))
    }

    pub fn set_floor(&mut self, idx: i32, auto: bool) {
        self.nav.auto_floor = auto;
        self.nav.floor = if auto {
            self.map
                .as_ref()
                .zip(self.player)
                .map_or(-1, |(m, p)| m.floor_for(p.place))
        } else if idx < 0 || self.floor_name(idx).is_empty() {
            -1
        } else {
            idx
        };
    }

    pub fn resize(&mut self, w: f64, h: f64) {
        if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. || self.size == Point::new(w, h) {
            return;
        }
        let initial_size = self.size == Point::default();
        self.size = Point::new(w, h);
        if initial_size && self.following() && self.player.is_some() {
            self.apply_follow(true);
        } else {
            self.rescale();
        }
    }

    pub(super) fn viewport(&self) -> Point {
        Point::new(
            self.size.x.max(1.),
            (self.size.y - self.hint_height).max(1.),
        )
    }

    pub(super) fn rescale(&mut self) {
        if self.nav.fitted || self.overview() {
            self.fit();
        } else if self.following()
            && self.player.is_some()
            && self.span() > 0.
            && self.nav.follow_ppm.is_none()
        {
            self.cancel_zoom();
            self.set_ppm(self.default_follow_ppm());
        } else {
            self.set_ppm(self.ppm());
        }
    }

    fn fit_rect(&self) -> Option<Rect> {
        let map = self.map.as_ref()?;
        let t = map.map_rect;
        if !map.use_svg(self.opts.tile) {
            return Some(t);
        }
        // The Terminal drawing extends beyond the tile bounds.
        let s = map.svg_rect;
        Some(Rect::new(
            t.x0.min(s.x0),
            t.y0.min(s.y0),
            t.x1.max(s.x1),
            t.y1.max(s.y1),
        ))
    }

    fn fit_ppm(&self) -> f64 {
        let Some((map, r)) = self.map.as_ref().zip(self.fit_rect()) else {
            return 1.;
        };
        let size = self.viewport();
        (size.x / r.width()).min(size.y / r.height()) * 0.96 * map.projection.units_per_meter()
    }

    fn clamp_ppm(&self, ppm: f64) -> f64 {
        ppm.max(self.fit_ppm() * 0.6).min(MAX_PPM)
    }

    fn set_ppm(&mut self, ppm: f64) {
        if let Some(map) = self.map.as_ref() {
            self.nav.scale = self.clamp_ppm(ppm) / map.projection.units_per_meter();
        }
    }

    pub(super) fn span(&self) -> f64 {
        self.zoom.span()
    }

    fn default_follow_ppm(&self) -> f64 {
        let size = self.viewport();
        let span = if self.span() > 0. {
            self.span()
        } else {
            DEFAULT_SPAN
        };
        (size.x.min(size.y) / span).max(self.fit_ppm()).min(MAX_PPM)
    }

    fn follow_ppm(&self) -> f64 {
        self.nav
            .follow_ppm
            .unwrap_or_else(|| self.default_follow_ppm())
    }

    pub(super) fn zoomed_in(&self) -> bool {
        let size = self.viewport();
        let threshold = if self.span() > 0. {
            (self.span() * 0.76).min(120.)
        } else {
            120.
        };
        size.x.min(size.y) / self.ppm() <= threshold
    }

    pub fn fit(&mut self) {
        let Some((map, r)) = self.map.as_ref().zip(self.fit_rect()) else {
            return;
        };
        let units = map.projection.units_per_meter();
        let mut center = Point::new(r.x0 + r.width() / 2., r.y0 + r.height() / 2.);
        let mut scale = self.fit_ppm() / units;
        if let Some((r, span)) = self.nav.fit_points {
            let size = self.viewport();
            let least = span * units;
            center = r.center();
            scale = ((size.x - 44.).max(1.) / r.width().max(least))
                .min((size.y - 44.).max(1.) / r.height().max(least * size.y / size.x));
        }
        let nav = &mut self.nav;
        nav.center = center;
        nav.scale = scale;
        nav.theta = 0.;
        nav.fitted = true;
        self.cancel_zoom();
    }

    pub fn reset_zoom(&mut self) {
        self.nav.follow_ppm = None;
        self.cancel_zoom();
        self.nav.fitted = true;
        if self.player.is_some() && self.following() {
            self.apply_follow(true);
        } else {
            self.fit();
        }
    }

    pub(super) fn on_map(&mut self, saved_ppm: Option<f64>) {
        self.nav = Navigation {
            floor: -1,
            auto_floor: true,
            fitted: true,
            follow_ppm: saved_ppm,
            mouse: self.nav.mouse,
            look_until: if self.overview() {
                None
            } else {
                self.nav.look_until
            },
            started: self.nav.started,
            ..Default::default()
        };
        self.fit();
    }

    pub(super) fn on_raid(&mut self, start: Option<i64>) -> bool {
        if self.map.is_none() || start.is_none() || self.nav.started == start {
            return false;
        }
        self.nav.started = start;
        self.nav.look_until = None;
        if self.zoom.enabled && !self.opts.follow {
            self.opts.follow = true;
            self.nav.follow_change = Some(true);
        }
        true
    }

    pub(super) fn reset_width(&mut self, saved: Option<f64>) {
        self.cancel_zoom();
        self.nav.follow_ppm = saved;
        if self.overview() {
            self.nav.look_until = None;
        }
        if self.player.is_none() || self.overview() {
            self.fit();
        } else if !self.following() {
            self.nav.span_due = true;
        }
    }

    pub(super) fn apply_follow(&mut self, first: bool) {
        let Some(map) = self.map.as_ref() else {
            return;
        };
        let Some(player) = self.player else {
            self.nav.theta = 0.;
            self.nav.heading = None;
            return;
        };
        self.nav.heading = player
            .q
            .and_then(|q| map.projection.heading(player.place.pos, q));
        self.nav.theta = self
            .nav
            .heading
            .filter(|_| self.opts.rotate && !self.overview())
            .map_or(0., |a| -FRAC_PI_2 - a);
        if !self.following() {
            return;
        }
        self.nav.center = map
            .projection
            .project(player.place.pos.x, player.place.pos.y);
        if first || self.nav.fitted {
            self.set_ppm(self.follow_ppm());
            self.nav.fitted = false;
        }
    }

    pub fn live_position(&mut self, x: f64, z: f64, r: f64) {
        if self.live_fix.t.is_none() || !x.is_finite() || !z.is_finite() || !r.is_finite() {
            return;
        }
        let p = Point::new(x, z);
        self.live_fix.confirmed = (r == 0.).then_some(p);
        if self.live.last().is_none_or(|last| last.distance(p) >= 1.) {
            self.live.push(p);
        }
        let (Some(map), Some(player)) = (&self.map, &mut self.player) else {
            return;
        };
        player.place.pos = p;
        player.r = r;
        if self.following() {
            self.nav.center = map.projection.project(x, z);
        }
        self.update_target();
    }

    pub fn live_facing(&mut self, q: &Value) {
        let (Some(map), Some(player)) = (&self.map, &mut self.player) else {
            return;
        };
        player.q = quaternion(q);
        if let Some(a) = player
            .q
            .and_then(|q| map.projection.heading(player.place.pos, q))
        {
            self.nav.heading = Some(a);
            if self.opts.rotate && !self.overview() {
                self.nav.theta = -FRAC_PI_2 - a;
            }
        }
    }

    pub fn set_aiming(&mut self, on: bool) {
        self.opts.aiming = on;
    }

    pub fn set_look(&mut self, on: bool) {
        self.opts.look = on;
    }

    pub fn zoom_by(&mut self, factor: f64, cursor: Option<Point>) -> f64 {
        let Some(camera) = self.camera() else {
            return self.ppm();
        };
        if !factor.is_finite() || factor <= 0. {
            return self.ppm();
        }
        self.cancel_zoom();
        self.set_ppm(self.ppm() * factor);
        if let Some(p) = cursor.filter(|_| !self.following() || self.player.is_none()) {
            let before = camera.to_map(p);
            let after = self.camera().unwrap().to_map(p);
            self.nav.center = self
                .nav
                .center
                .offset(before.x - after.x, before.y - after.y);
        }
        self.nav.fitted = false;
        self.nav.follow_ppm = Some(self.ppm());
        self.ppm()
    }

    pub fn pointer_moved(&mut self, p: Point, now: i64) {
        if self.nav.mouse.is_none_or(|(last, _)| last != p) {
            self.nav.mouse = Some((p, now));
        }
    }

    /// The caller converts the native scroll direction to DOM deltaY.
    pub fn wheel(&mut self, delta_y: f64, p: Point, now: i64) -> Option<f64> {
        let (_, t) = self.nav.mouse?;
        if self.opts.look || self.map.is_none() || now.saturating_sub(t) >= WHEEL_IDLE_MS {
            return None;
        }
        Some(self.zoom_by((-delta_y * 0.0016).exp(), Some(p)))
    }

    fn look_away(&mut self, now: i64) {
        if !self.opts.follow || self.overview() {
            return;
        }
        if self.hud.in_raid {
            self.nav.look_until = Some(now.saturating_add(LOOK_AWAY_MS));
        } else {
            self.opts.follow = false;
            self.nav.follow_change = Some(false);
        }
    }

    pub fn take_follow_change(&mut self) -> Option<bool> {
        self.nav.follow_change.take()
    }

    pub fn center_on(&mut self, x: f64, z: f64, now: i64) {
        if self.map.is_none() || !x.is_finite() || !z.is_finite() {
            return;
        }
        self.look_away(now);
        self.nav.center = self.map.as_ref().unwrap().projection.project(x, z);
    }

    pub fn pan_start(&mut self, p: Point) {
        self.nav.drag = self.map.as_ref().map(|_| Drag {
            at: p,
            center: self.nav.center,
            moved: false,
        });
    }

    pub fn pan_to(&mut self, p: Point, now: i64) -> bool {
        let Some(mut drag) = self.nav.drag else {
            return false;
        };
        if !drag.moved {
            if drag.at.distance(p) < 4. {
                return false;
            }
            self.look_away(now);
            drag.moved = true;
            self.nav.drag = Some(drag);
        }
        let (s, c) = (-self.nav.theta).sin_cos();
        let dx = p.x - drag.at.x;
        let dy = p.y - drag.at.y;
        let scale = self.nav.scale;
        self.nav.center = drag
            .center
            .offset(-(dx * c - dy * s) / scale, -(dx * s + dy * c) / scale);
        self.nav.fitted = false;
        true
    }

    pub fn pan_end(&mut self) -> bool {
        self.nav.drag.take().is_some_and(|d| d.moved)
    }

    pub(super) fn dragging(&self) -> bool {
        self.nav.drag.is_some_and(|d| d.moved)
    }

    fn cancel_zoom(&mut self) {
        self.nav.zoom = None;
        self.nav.span_due = false;
    }

    fn zoom_to_follow(&mut self, now: i64) {
        self.cancel_zoom();
        let from = self.ppm();
        let to = self.clamp_ppm(self.follow_ppm());
        if (to - from).abs() < from * 0.02 || self.reduced_motion {
            self.set_ppm(to);
        } else {
            self.nav.zoom = Some(Zoom {
                from,
                to,
                start: now,
            });
        }
    }

    pub(super) fn on_refocus(&mut self, now: i64) {
        if self.following() && self.nav.span_due {
            self.nav.span_due = false;
            if self.player.is_some() && !self.nav.fitted {
                self.zoom_to_follow(now);
            }
        }
    }

    /// Call twice per second. Only bounded floor extents and measured floors
    /// prove a building on a tile map. A height band alone also matches hills.
    pub fn indoor_check(&mut self, svg_hit: bool, now: i64) -> bool {
        if !self.watching_buildings() {
            return false;
        }
        let inside = self
            .map
            .as_ref()
            .zip(self.player)
            .is_some_and(|(m, p)| m.indoors(p.place) || (svg_hit && m.use_svg(self.opts.tile)));
        let was = self.span();
        let overview = self.overview();
        if !self.zoom.sample(inside) {
            return false;
        }
        if overview || self.overview() {
            self.reset_width(None);
            self.apply_follow(true);
            return true;
        }
        let span = self.span();
        if span == was {
            // Repeated crossings in a single enabled direction must not
            // multiply a custom zoom or undo a closer manual view.
            let target = self.default_follow_ppm();
            if (inside && self.ppm() >= target) || (!inside && self.ppm() <= target) {
                return false;
            }
            self.nav.follow_ppm = None;
        } else if let Some(ppm) = &mut self.nav.follow_ppm {
            *ppm *= was / span;
        }
        if self.player.is_some() && !self.nav.fitted {
            if self.following() {
                self.zoom_to_follow(now);
            } else {
                self.nav.span_due = true;
            }
        }
        true
    }

    pub(super) fn animate_camera(&mut self, now: i64) -> bool {
        if self.nav.look_until.is_some_and(|t| now >= t) {
            self.nav.look_until = None;
            self.on_refocus(now);
            self.apply_follow(false);
        }
        if let Some(zoom) = self.nav.zoom {
            let k = (now.saturating_sub(zoom.start) as f64 / 450.).clamp(0., 1.);
            let ease = k * k * (3. - 2. * k);
            self.set_ppm(zoom.from * (zoom.to / zoom.from).powf(ease));
            if self.following() {
                self.apply_follow(false);
            }
            if k >= 1. {
                self.nav.zoom = None;
            }
        }
        self.nav.zoom.is_some()
    }
}
