use super::geo::Place;
use super::{number, Layers, MapView, Point, Projection, Rect};
use serde::Serialize;
use serde_json::Value;
use std::f64::consts::FRAC_PI_2;

const MAX_PPM: f64 = 16.;
const DEFAULT_SPAN: f64 = 240.;
const LOOK_AWAY_MS: i64 = 8_000;
/// Walking this far ends a look at the next stop.
const PEEK_WALK: f64 = 3.;
const ZOOM_MS: i64 = 450;
const WHEEL_IDLE_MS: i64 = 30_000;
/// Metres to show around a building, and the least a building view can span.
pub const BUILDING_EDGE: f64 = 4.;
const BUILDING_LEAST: f64 = 30.;
/// Outlines that differ by less are the same building, such as two of its floors.
const SAME_BUILDING: f64 = 5.;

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
    center: Point,
    start: i64,
    /// Where to end up, for a view that does not follow the player.
    goal: Option<Point>,
}

impl Zoom {
    /// How far the centre has moved when the scale has reached `ppm`. The place
    /// it zooms in to or out from crosses the window at an even pace.
    fn moved(&self, ppm: f64, ease: f64) -> f64 {
        if self.to > self.from {
            1. - (1. - ease) * self.from / ppm
        } else {
            ease * self.to / ppm
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    at: Point,
    center: Point,
    moved: bool,
}

/// A short look at the next stop, away from the player's own view.
#[derive(Debug, Clone, Copy)]
pub(super) struct Peek {
    until: i64,
    /// The player's game position when it began.
    at: Point,
    /// Centre and scale to return to when the map does not follow the player.
    back: (Point, f64),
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
    /// The own zoom to return to when the player leaves the building.
    outside_ppm: Option<f64>,
    pub fitted: bool,
    pub started: Option<i64>,
    pub fit_points: Option<(Rect, f64)>,
    span_due: bool,
    zoom: Option<Zoom>,
    look_until: Option<i64>,
    pub peek: Option<Peek>,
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
        let ahead = self.opts.rotate
            && self.following()
            && self.player.is_some()
            && self.framed().is_none();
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
        !self.overview()
            && self.opts.follow
            && self.nav.look_until.is_none()
            && self.nav.peek.is_none()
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
    pub fn indoors(&self) -> bool {
        self.zoom.inside.is_some()
    }
    pub fn heading(&self) -> Option<f64> {
        self.nav.heading
    }

    pub fn floor_name(&self, idx: i32) -> &str {
        self.map.as_ref().map_or("", |map| map.floor_name(idx))
    }

    /// The group in the drawing of the floor the player is on.
    pub fn drawn_floor(&self) -> &str {
        self.map
            .as_ref()
            .zip(self.player)
            .map_or("", |(m, p)| m.drawn_floor(p.place))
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

    pub fn size(&self) -> Point {
        self.size
    }

    /// The part of the view above a hint, which the map shines through.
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
        self.recenter();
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

    /// Metres across the smaller side of the window, or 0 for a view that has
    /// no width of its own.
    pub(super) fn span(&self) -> f64 {
        if self.overview() {
            0.
        } else if self.zoom.close.is_some() {
            let size = self.viewport();
            size.x.min(size.y) / self.default_follow_ppm()
        } else {
            self.zoom.outside_span
        }
    }

    fn default_follow_ppm(&self) -> f64 {
        let size = self.viewport();
        let span = if self.zoom.outside_span > 0. {
            self.zoom.outside_span
        } else {
            DEFAULT_SPAN
        };
        let outside = size.x.min(size.y) / span;
        let ppm = match self.building_ppm() {
            // A mall can be wider than the view outside. Entering it must not
            // zoom out, unless the view outside is the whole map.
            Some(ppm) if !self.zoom.fit_outside => ppm.max(outside),
            Some(ppm) => ppm,
            None => outside,
        };
        ppm.max(self.fit_ppm()).min(MAX_PPM)
    }

    /// The scale that shows a whole building, at any angle if the map turns.
    fn building_ppm(&self) -> Option<f64> {
        let (map, r) = self.map.as_ref().zip(self.zoom.close)?;
        let size = self.viewport();
        let [w, h] = [r.width(), r.height()].map(|side| {
            let side = side / map.projection.units_per_meter() + 2. * BUILDING_EDGE;
            side.max(BUILDING_LEAST)
        });
        Some(if self.opts.rotate {
            size.x.min(size.y) / w.hypot(h)
        } else {
            (size.x / w).min(size.y / h)
        })
    }

    /// The building to centre instead of the player. A map that turns only
    /// does this while all of the building fits.
    fn framed(&self) -> Option<Rect> {
        self.zoom.framed().filter(|_| {
            !self.opts.rotate
                || self
                    .building_ppm()
                    .is_some_and(|fits| self.ppm() <= fits * 1.001)
        })
    }

    /// Hold a building still while it fits. In a larger one, or after zooming in,
    /// follow the player without showing more than its edge.
    fn follow_center(&self) -> Option<Point> {
        let map = self.map.as_ref()?;
        let p = self.player_map()?;
        let Some(r) = self.framed() else {
            return Some(p);
        };
        if self.opts.rotate {
            return Some(r.center());
        }
        let edge = BUILDING_EDGE * map.projection.units_per_meter();
        let r = r.expand(edge);
        let size = self.viewport();
        let axis = |p: f64, low: f64, high: f64, size: f64| {
            let half = size / self.nav.scale / 2.;
            let center = if high - low <= 2. * half {
                (low + high) / 2.
            } else {
                p.max(low + half).min(high - half)
            };
            // Someone running out stays in view until the exit is confirmed.
            let reach = (half - edge.min(10. / self.nav.scale)).max(0.);
            center.max(p - reach).min(p + reach)
        };
        Some(Point::new(
            axis(p.x, r.x0, r.x1, size.x),
            axis(p.y, r.y0, r.y1, size.y),
        ))
    }

    fn recenter(&mut self) {
        if let Some(center) = self.follow_center().filter(|_| self.following()) {
            self.nav.center = center;
        }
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

    /// The centre and scale that show the whole map.
    fn whole_map(&self) -> Option<(Point, f64)> {
        let (map, r) = self.map.as_ref().zip(self.fit_rect())?;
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
        Some((center, scale))
    }

    pub fn fit(&mut self) {
        let Some((center, scale)) = self.whole_map() else {
            return;
        };
        let nav = &mut self.nav;
        nav.peek = None;
        nav.center = center;
        nav.scale = scale;
        nav.theta = 0.;
        nav.fitted = true;
        self.cancel_zoom();
    }

    pub fn reset_zoom(&mut self) {
        self.drop_peek();
        self.nav.follow_ppm = None;
        self.nav.outside_ppm = None;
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
        self.drop_peek();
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
        self.nav.outside_ppm = None;
        self.drop_peek();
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
        if first || self.nav.fitted {
            self.set_ppm(self.follow_ppm());
            self.nav.fitted = false;
        }
        self.recenter();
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
        let (Some(_), Some(player)) = (&self.map, &mut self.player) else {
            return;
        };
        player.place.pos = p;
        player.r = r;
        self.recenter();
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
        if !factor.is_finite() || factor <= 0. {
            return self.ppm();
        }
        self.drop_peek();
        let Some(camera) = self.camera() else {
            return self.ppm();
        };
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
        self.recenter();
        self.ppm()
    }

    /// The key for the next quest place. A stop outside the view is shown
    /// together with the player for a moment, also while the map is locked.
    pub fn show_next(&mut self, now: i64) {
        let Some(at) = self.player.map(|p| p.place.pos) else {
            return self.cycle_target();
        };
        let looking = self.nav.peek.is_some();
        if looking || self.target_in_view() {
            self.cycle_target();
        }
        if !looking && self.target_in_view() {
            return;
        }
        let before = self.camera();
        let Some((map, target)) = self.map.as_ref().zip(self.target()) else {
            return;
        };
        let goal = Point::new(target.x, target.z);
        let away = at.distance(goal).max(1e-9);
        let middle = map
            .projection
            .project((at.x + goal.x) / 2., (at.y + goal.y) / 2.);
        let units = map.projection.units_per_meter();
        // A glide that is under way has not reached its view yet.
        let (center, ppm) = self.nav.zoom.map_or((self.nav.center, self.ppm()), |z| {
            (z.goal.unwrap_or(self.nav.center), z.to)
        });
        let back = self.nav.peek.map_or((center, ppm / units), |p| p.back);
        self.nav.peek = Some(Peek {
            until: now.saturating_add(LOOK_AWAY_MS),
            at,
            back,
        });
        let size = self.viewport();
        let fits = (size.x.min(size.y) - 44.).max(1.) / away;
        let to = self.clamp_ppm(fits.min(back.1 * units));
        self.zoom_to(before, to, Some(middle), now);
    }

    fn target_in_view(&self) -> bool {
        self.camera().zip(self.target()).is_some_and(|(c, t)| {
            let p = c.screen_of(t.x, t.z);
            (0. ..=c.width).contains(&p.x) && (0. ..=c.height).contains(&p.y)
        })
    }

    /// Glide back from a look at the next stop.
    fn end_peek(&mut self, now: i64) {
        let before = self.camera();
        let Some(peek) = self.nav.peek.take() else {
            return;
        };
        if self.following() && self.player.is_some() {
            self.glide(before, now);
        } else if let Some(map) = self.map.as_ref() {
            let ppm = peek.back.1 * map.projection.units_per_meter();
            self.zoom_to(before, ppm, Some(peek.back.0), now);
        }
    }

    fn restore(&mut self, peek: Peek) {
        self.cancel_zoom();
        (self.nav.center, self.nav.scale) = peek.back;
    }

    /// Leave a look at the next stop at once, for the view it would return to.
    fn drop_peek(&mut self) {
        let Some(peek) = self.nav.peek.take() else {
            return;
        };
        self.restore(peek);
        if self.following() && self.player.is_some() {
            self.set_ppm(self.follow_ppm());
            self.recenter();
        }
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
        // The player takes over. A glide under way only changes the scale now.
        if let Some(zoom) = &mut self.nav.zoom {
            zoom.goal = None;
        }
        if let Some(peek) = self.nav.peek.take() {
            self.cancel_zoom();
            // The look-away below glides back to the own scale, if there is one.
            if self.opts.follow && self.hud.in_raid && !self.overview() {
                self.nav.span_due = true;
            } else {
                self.nav.scale = peek.back.1;
            }
        }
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

    /// Move from an earlier view to the one that is due now. Returns whether
    /// they differ.
    fn glide(&mut self, before: Option<Camera>, now: i64) -> bool {
        let to = if self.overview() {
            self.nav.theta = 0.;
            self.fit_ppm()
        } else {
            self.clamp_ppm(self.follow_ppm())
        };
        self.zoom_to(before, to, None, now)
    }

    fn zoom_to(&mut self, before: Option<Camera>, to: f64, fixed: Option<Point>, now: i64) -> bool {
        self.cancel_zoom();
        self.nav.fitted = false;
        let from = self.ppm();
        // The player is not in the middle of a map that turns.
        let center = before
            .zip(self.camera())
            .map_or(self.nav.center, |(b, now)| b.to_map(now.anchor));
        let goal = fixed.or_else(|| self.follow_center()).unwrap_or(center);
        if !self.overview()
            && (to - from).abs() < from * 0.02
            && center.distance(goal) * self.nav.scale < 2.
        {
            self.set_ppm(to);
            self.nav.center = fixed.unwrap_or(self.nav.center);
            self.recenter();
            return false;
        }
        self.nav.zoom = Some(Zoom {
            from,
            to,
            center,
            start: now,
            goal: fixed,
        });
        self.animate_camera(if self.reduced_motion {
            now.saturating_add(ZOOM_MS)
        } else {
            now
        });
        true
    }

    pub(super) fn on_refocus(&mut self, now: i64) {
        if self.following() && self.nav.span_due {
            self.nav.span_due = false;
            if self.player.is_some() && !self.nav.fitted {
                self.glide(self.camera(), now);
            }
        }
    }

    /// Call twice per second with the outline in the drawing the player is in.
    /// Only bounded floor extents and measured floors prove a building on a tile
    /// map. A height band alone also matches hills.
    pub fn indoor_check(&mut self, drawn: Option<Rect>, now: i64) -> bool {
        if !self.watching_buildings() {
            return false;
        }
        let Some((map, player)) = self.map.as_ref().zip(self.player) else {
            return false;
        };
        let uses_svg = map.use_svg(self.opts.tile);
        let mut inside = drawn.filter(|_| uses_svg);
        // What a plan does not show as a room is outside.
        if inside.is_none() && !(uses_svg && map.planned()) {
            inside = map.indoors(player.place);
        }
        let slack = SAME_BUILDING * map.projection.units_per_meter();
        if let Some((a, b)) = self.zoom.inside.zip(inside) {
            let moved = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1];
            if moved.iter().all(|d| d.abs() < slack) {
                inside = Some(a);
            }
        }
        let before = self.camera();
        let units = map.projection.units_per_meter();
        let (overview, close) = (self.overview(), self.zoom.close.is_some());
        if !self.zoom.sample(inside) || !self.zoom.zooms() {
            return false;
        }
        // The new view replaces a look at the next stop.
        let peek = self.nav.peek.take();
        let own = peek.map_or(self.ppm(), |p| p.back.1 * units);
        let nav = &mut self.nav;
        if overview != self.zoom.overview() {
            nav.follow_ppm = None;
            nav.outside_ppm = None;
        } else {
            match (close, self.zoom.close.is_some()) {
                (false, true) => nav.outside_ppm = nav.follow_ppm.take(),
                (true, false) => nav.follow_ppm = nav.outside_ppm.take(),
                // Between buildings, or with one direction switched off, an own
                // zoom stays if it is at least as close or as wide as needed.
                (_, close) => {
                    let (now, target) = (own, self.default_follow_ppm());
                    if close == inside.is_some() && if close { now < target } else { now > target }
                    {
                        self.nav.follow_ppm = None;
                    }
                }
            }
        }
        let stays = self.overview() && overview;
        if !stays && (self.overview() || self.following()) {
            return self.glide(before, now);
        }
        if let Some(peek) = peek {
            self.restore(peek);
        }
        if stays {
            return false;
        }
        self.nav.span_due = true;
        true
    }

    pub(super) fn animate_camera(&mut self, now: i64) -> bool {
        if self.nav.look_until.is_some_and(|t| now >= t) {
            self.nav.look_until = None;
            self.on_refocus(now);
            self.apply_follow(false);
        }
        if self.nav.peek.is_some_and(|peek| {
            let walked = self.player.map(|p| p.place.pos.distance(peek.at));
            now >= peek.until || walked.is_none_or(|d| d >= PEEK_WALK)
        }) {
            self.end_peek(now);
        }
        if let Some(zoom) = self.nav.zoom {
            let k = (now.saturating_sub(zoom.start) as f64 / ZOOM_MS as f64).clamp(0., 1.);
            let ease = k * k * (3. - 2. * k);
            self.set_ppm(zoom.from * (zoom.to / zoom.from).powf(ease));
            let goal = if zoom.goal.is_some() {
                zoom.goal
            } else if self.overview() {
                self.whole_map().map(|(center, _)| center)
            } else {
                self.apply_follow(false);
                self.follow_center().filter(|_| self.following())
            };
            if k >= 1. {
                self.nav.zoom = None;
                if let Some(goal) = zoom.goal {
                    self.nav.center = goal;
                } else if self.overview() {
                    self.fit();
                }
            } else if let Some(goal) = goal {
                // Someone who drags the map meanwhile only gets the new scale.
                let (from, part) = (zoom.center, zoom.moved(self.ppm(), ease));
                self.nav.center = from.offset((goal.x - from.x) * part, (goal.y - from.y) * part);
            }
        }
        self.nav.zoom.is_some()
    }
}
