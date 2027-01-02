//! Labels share an occupancy list. Player, map controls, numbered exits and
//! squad dots reserve first. Edge arrows keep the actual bearing even after
//! sliding around a corner to find space for their text.
use super::geo::Map;
use super::paint::*;
use super::squad::Friend;
use super::{compact_distance, Camera, Hud, MapView, Point, Rect};

const LABEL_FONT: Font = Font::new(10., 600);
const EDGE_FONT: Font = Font::new(9., 700);
const EXIT_FONT: Font = Font::new(9., 800);
const METERS_FONT: Font = Font::new(9., 500);

/// The widths of an exit's number or name, the gap and the distance.
fn exit_widths(code: &str, meters: &str, measure: &mut Measure<'_>) -> [f64; 3] {
    [
        measure(code, EXIT_FONT),
        measure(" ", METERS_FONT),
        measure(meters, METERS_FONT),
    ]
}

fn sides(r: &Rect, height: f64) -> [f64; 2] {
    [r.y1 + 1., r.y0 - height - 1.]
}

/// Try local rows first, then the whole viewport for required tags. On any
/// row, the nearest slot either aligns with the marker or touches a box.
fn name_box(
    p: Point,
    width: f64,
    w: f64,
    h: f64,
    placed: &[Rect],
    height: f64,
    required: bool,
) -> Option<Rect> {
    if width > w - 4. {
        return None;
    }
    let center = p.x - width / 2.;
    let middle = p.y - height / 2.;
    let on_row = |y: f64, boxes: &[Rect], mut shift: f64| {
        let bottom = y + height;
        if y < 2. || bottom > h - 2. {
            return None;
        }
        let mut left: f64 = 2.;
        let mut best = None;
        let sentinel = Rect::new(w, y, w, bottom);
        for b in boxes
            .iter()
            .filter(|b| y < b.y1 + 1. && bottom > b.y0 - 1.)
            .chain([&sentinel])
        {
            let right = (w - 2.).min(b.x0 - 1.);
            if right - left >= width {
                let x = center.max(left).min(right - width);
                if (x - center).abs() < shift {
                    best = Some(Rect::new(x, y, x + width, bottom));
                    shift = (x - center).abs();
                }
            }
            left = left.max(b.x1 + 1.);
        }
        best
    };
    let reach = (72. + height / 2. + 1.).max(80.);
    let mut nearby: Vec<_> = placed
        .iter()
        .copied()
        .filter(|b| {
            b.x0 < p.x + width + 20.
                && b.x1 > p.x - width - 20.
                && b.y0 < p.y + reach
                && b.y1 > p.y - reach
        })
        .collect();
    nearby.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    for y in [p.y + 9., p.y - 9. - height, middle] {
        if let Some(b) = on_row(y, &nearby, width / 2. + 20.) {
            return Some(b);
        }
    }
    let mut rows: Vec<_> = nearby
        .iter()
        .flat_map(|b| sides(b, height))
        .filter(|y| (y - middle).abs() <= 72.)
        .collect();
    rows.sort_by(|a, b| (a - middle).abs().total_cmp(&(b - middle).abs()));
    for y in rows {
        if let Some(b) = on_row(y, &nearby, width / 2. + 20.) {
            return Some(b);
        }
    }
    if !required {
        return None;
    }
    let mut all = placed.to_vec();
    all.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut best = None;
    let mut distance = f64::INFINITY;
    for y in [middle, 2., h - height - 2.]
        .into_iter()
        .chain(all.iter().flat_map(|b| sides(b, height)))
    {
        if (y - middle).abs() >= distance {
            continue;
        }
        if let Some(b) = on_row(y, &all, distance) {
            let d = (b.x0 - center).hypot(y - middle);
            if d < distance {
                best = Some(b);
                distance = d;
            }
        }
    }
    best
}

struct Space<'a> {
    w: f64,
    scale: MarkerScale,
    bottom: f64,
    info_left: f64,
    info_height: f64,
    panels: &'a [Rect],
    edges: bool,
    follow: bool,
}

impl<'a> Space<'a> {
    fn new(view: &MapView, camera: &Camera, hud: &'a Hud) -> Self {
        let w = camera.width;
        Self {
            w,
            scale: MarkerScale::new(camera),
            bottom: camera.height - hud.inset_bottom,
            info_left: hud
                .raid_info
                .map_or(f64::INFINITY, |b| w - b.width().ceil() - 4.),
            info_height: hud.raid_info.map_or(0., |b| b.height().ceil() + 1.),
            panels: &hud.panels,
            edges: view.player.is_some() && view.opts.edges,
            follow: view.following(),
        }
    }

    fn in_view(&self, p: Point, tagged: bool) -> bool {
        if p.x < 0. || p.x > self.w || p.y < 0. || p.y > self.bottom {
            return false;
        }
        if !self.edges {
            return true;
        }
        if tagged
            && self.follow
            && p.x
                .min(self.w - p.x)
                .min(p.y - self.info_height)
                .min(self.bottom - p.y)
                < self.scale.edge_pad()
        {
            return false;
        }
        !(self.panels.iter().any(|r| r.contains(p))
            || p.y < self.info_height && p.x > self.info_left)
    }

    fn fits(&self, r: Rect) -> bool {
        r.x0 >= 0.
            && r.x1 <= self.w
            && r.y0 >= 0.
            && r.y1 < self.bottom
            && !(r.x1 > self.info_left && r.y0 < self.info_height)
    }
}

pub(super) fn place(
    view: &MapView,
    map: &Map,
    camera: &Camera,
    friends: &[Friend],
    frame: &mut Frame,
    measure: &mut Measure<'_>,
) -> Vec<Paint> {
    let markers = &mut frame.markers;
    let items = &view.contents.items;
    markers.reserve(items.len() + friends.len() + 1);
    let space = Space::new(view, camera, &frame.hud);
    let scale = space.scale;
    let mut placed = Vec::new();
    let from = view.player.map(|p| camera.game(p.place.pos));
    if let Some(p) = from {
        placed.push(Rect::at(p, 18. * scale.icon, 18. * scale.icon));
    }
    placed.extend(space.panels.iter().map(|r| r.expand(4.)));
    if space.info_left.is_finite() {
        placed.push(Rect::new(space.info_left, 0., space.w, space.info_height));
    }
    let mut order = Vec::new();
    let mut dots = Vec::new();
    let mut spawns = Vec::new();
    let viewport = Rect::new(-8., -8., camera.width + 8., camera.height + 8.);
    for (i, it) in items.iter().enumerate() {
        let p = camera.game(it.pos());
        let tracked = view.tracked == Some(i);
        let mut marker = Marker::at(it.id.clone(), it.kind, p, it.label.clone());
        marker.tracked = tracked;
        marker.faded = it.faded;
        let shown = match it.kind {
            Kind::Place => map.visible_as_published(camera.floor, it.place),
            _ => map.visible(camera.floor, it.place),
        };
        marker.off_floor = !it.no_floor && !shown;
        let mut own = None;
        if it.kind != Kind::Place && !marker.off_floor && viewport.contains(p) {
            let size = 12. * scale.symbol(&it.glyph);
            let b = Rect::at(p, size, size);
            if it.number() > 0 {
                own = Some(placed.len());
                placed.push(b);
            } else if it.kind == Kind::Spawn && !map.grid {
                spawns.push(b);
            } else {
                dots.push((i, b));
            }
        }
        if !it.label.is_empty() {
            order.push((it.priority(tracked), i, own));
        }
        markers.push(marker);
    }
    for f in friends {
        let p = camera.game(f.pos);
        if viewport.contains(p) {
            placed.push(Rect::at(p, 12. * scale.icon, 12. * scale.icon));
        }
        let mut marker = Marker::at(f.id.clone(), Kind::Friend, p, f.label.clone());
        marker.faded = f.stale;
        markers.push(marker);
    }
    let mut edges = Vec::new();
    if let Some(p) = from.filter(|_| space.edges) {
        edges = draw_edges(view, friends, markers, &space, &mut placed, p, measure);
    }
    // Other dots yield to mandatory arrows. Retain the index of the exact
    // rectangle a regular label is allowed to overlap (its own marker).
    let first_dot = placed.len();
    placed.extend(dots.iter().map(|(_, b)| *b));
    for (i, f) in friends.iter().enumerate() {
        let marker = &mut markers[items.len() + i];
        let p = marker.center;
        if !space.in_view(p, true) {
            continue;
        }
        let font = Font::new(if f.close { 11.5 } else { 10. }, 700);
        let padding = if f.close { 10. } else { 2. };
        let width = (measure(&f.label, font).ceil() + padding) * scale.label;
        let mut label = name_box(p, width, space.w, space.bottom, &placed, 12., false);
        if label.is_none() {
            let short = (measure(&f.edge, font).ceil() + padding) * scale.label;
            label = name_box(p, short, space.w, space.bottom, &placed, 12., true);
            marker.text.clone_from(&f.edge);
        }
        if let Some(b) = label {
            placed.push(b);
            marker.label = Some(b);
        }
    }
    order.sort_by_key(|(priority, _, _)| *priority);
    let place_labels = view.opts.labels && (!view.opts.place_zoom || view.zoomed_in());
    for (_, i, own) in order {
        let it = &items[i];
        let marker = &mut markers[i];
        let wanted = marker.tracked
            || match it.kind {
                Kind::Quest => view.opts.quest_labels,
                Kind::Place => place_labels && !marker.off_floor,
                Kind::Pack => true,
                _ => view.opts.extract_labels,
            };
        let p = marker.center;
        let numbered = it.number() > 0;
        if !wanted || !space.in_view(p, numbered) {
            continue;
        }
        let own = own.or_else(|| {
            dots.binary_search_by_key(&i, |(j, _)| *j)
                .ok()
                .map(|j| first_dot + j)
        });
        let tracked = marker.tracked && it.kind == Kind::Quest;
        // A name without room gives way to the number of the exit.
        let code = it.code().filter(|code| *code != it.label);
        let texts = [Some(it.label.clone()), code];
        let count = texts.iter().flatten().count();
        for (n_text, text) in texts.into_iter().flatten().enumerate() {
            let last = n_text + 1 == count;
            let width = measure(&text, LABEL_FONT) + if it.kind == Kind::Place { 0. } else { 8. };
            let half = width * scale.label * if tracked { 1.1 } else { 1. } / 2. + 2.;
            let mut x = p.x;
            if 2. * half < space.w - 4. {
                x = x.clamp(2. + half, space.w - 2. - half);
            }
            let exit = matches!(it.kind, Kind::Extract | Kind::Transit);
            let size = scale.symbol(&it.glyph);
            let line = 14. * scale.label;
            let below = match it.kind {
                Kind::Quest if tracked => 11.,
                Kind::Quest | Kind::Pack => 9.,
                Kind::Extract | Kind::Transit => 5.,
                Kind::Boss => 6.,
                Kind::Start => 7.,
                _ => 8.,
            } * size;
            let above = 7. * size + line;
            let mut tops = [p.y + below, p.y - above, 0., 0.];
            let mut n = 2;
            if it.kind == Kind::Place {
                tops[0] = p.y - line / 2.;
                n = 1;
            }
            if exit && p.x + half > space.info_left && p.y - above < space.info_height {
                tops[n] = p.y + 21.;
                n += 1;
            }
            let grid = map.grid && exit;
            if grid && p.y >= 32. {
                tops[n] = p.y - 31.;
                n += 1;
            }
            let shifts: &[f64] = if it.kind == Kind::Place {
                &[0.]
            } else {
                &[0., -12., 12., -24., 24.]
            };
            let mut label = None;
            let mut over_spawn = None;
            let mut fallback = None;
            'rows: for y in &tops[..n] {
                for shift in shifts {
                    let center = x + shift;
                    if *shift != 0. && !grid && (center - p.x).abs() > half - 4. {
                        continue;
                    }
                    let rect = Rect::new(center - half, *y, center + half, y + line);
                    if !space.fits(rect) {
                        continue;
                    }
                    if fallback.is_none() && *shift == 0. {
                        fallback = Some(rect);
                    }
                    if placed
                        .iter()
                        .enumerate()
                        .any(|(j, b)| own != Some(j) && b.overlaps(rect))
                    {
                        continue;
                    }
                    // Remember the first slot clear of everything except a
                    // spawn. Reuse it if no fully unobstructed slot exists.
                    if spawns.iter().any(|b| b.overlaps(rect)) {
                        over_spawn.get_or_insert(rect);
                        continue;
                    }
                    label = Some(rect);
                    break 'rows;
                }
            }
            label = label.or(over_spawn);
            if label.is_none() && numbered {
                label = name_box(p, 2. * half, space.w, space.bottom, &placed, line, last);
            }
            if label.is_none() && last && (numbered || marker.tracked) {
                label = fallback;
            }
            if let Some(b) = label {
                marker.label = Some(b);
                marker.text = text;
                placed.push(b);
                break;
            }
        }
    }
    edges
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

#[derive(Clone, Copy, Debug)]
struct Spot {
    at: Point,
    side: Side,
    bounds: Rect,
    text: Rect,
    icon_scale: f64,
}

impl Spot {
    fn new(at: Point, side: Side, length: f64, w: f64, scale: MarkerScale) -> Self {
        let Point { x, y } = at;
        let r = scale.edge_radius();
        let gap = r + 3.;
        let (bounds, text) = match side {
            Side::Top | Side::Bottom => {
                let half = (length / 2.).max(r);
                let c = x.clamp((half + 2.).min(w / 2.), (w - half - 2.).max(w / 2.));
                let top = if side == Side::Top {
                    y - r
                } else {
                    y - r - 12.
                };
                let b = Rect::new(
                    (c - half).min(x - r),
                    top,
                    (c + half).max(x + r),
                    top + 2. * r + 12.,
                );
                let ty = if side == Side::Top {
                    y + r
                } else {
                    y - r - 11.
                };
                (b, Rect::new(c - length / 2., ty, c + length / 2., ty + 11.))
            }
            Side::Right => (
                Rect::new(x - gap - length, y - r, x + r, y + r),
                Rect::new(x - gap - length, y - 5.5, x - gap, y + 5.5),
            ),
            Side::Left => (
                Rect::new(x - r, y - r, x + gap + length, y + r),
                Rect::new(x + gap, y - 5.5, x + gap + length, y + 5.5),
            ),
        };
        Self {
            at,
            side,
            bounds,
            text,
            icon_scale: scale.icon,
        }
    }

    fn emit(
        self,
        paint: &mut Vec<Paint>,
        angle: f64,
        marker: &Marker,
        // An exit with its number or name as shown in front of the distance.
        exit: Option<(&super::items::Exit, &str)>,
        color: Color,
        measure: &mut Measure<'_>,
    ) {
        let friend = marker.kind == Kind::Friend;
        let stale = friend && marker.faded;
        let shape = arrow(self.at, angle, self.icon_scale);
        let (fill, stroke) = if stale {
            (
                Some(CHROME),
                Some(Stroke::new(color, 1.6 * self.icon_scale)),
            )
        } else if exit.is_some_and(|(e, _)| e.conditional) {
            (None, Some(Stroke::new(color, 2. * self.icon_scale)))
        } else {
            (Some(color), Some(Stroke::new(0xb0000000, self.icon_scale)))
        };
        paint.push(Paint::polygon(shape, fill, stroke));
        if let Some((_, code)) = exit {
            let meters = marker
                .edge_text
                .strip_prefix(code)
                .unwrap_or_default()
                .trim_start();
            let [a, gap, b] = exit_widths(code, meters, measure);
            let width = a + gap + b;
            let x = match self.side {
                Side::Left => self.text.x0,
                Side::Right => self.text.x1 - width,
                _ => self.text.center().x - width / 2.,
            };
            let first = Rect::new(x, self.text.y0, x + a, self.text.y1);
            let second = Rect::new(x + a + gap, self.text.y0, x + width, self.text.y1);
            paint.push(Paint::label(first, code, EXIT_FONT, color, true));
            paint.push(Paint::label(second, meters, METERS_FONT, WHITE, true));
        } else {
            let color = if stale {
                STALE
            } else if friend {
                color
            } else {
                WHITE
            };
            paint.push(Paint::label(
                self.text,
                &marker.edge_text,
                EDGE_FONT,
                color,
                true,
            ));
        }
    }
}

struct Perimeter {
    rect: Rect,
    scale: MarkerScale,
    center: Point,
    length: f64,
}

impl Perimeter {
    fn at(&self, distance: f64) -> (Point, Side) {
        let b = self.rect;
        let (w, h) = (b.width(), b.height());
        let d = ((distance % self.length) + self.length) % self.length;
        if d < w {
            (Point::new(b.x0 + d, b.y0), Side::Top)
        } else if d < w + h {
            (Point::new(b.x1, b.y0 + (d - w)), Side::Right)
        } else if d < 2. * w + h {
            (Point::new(b.x1 - (d - w - h), b.y1), Side::Bottom)
        } else {
            (Point::new(b.x0, b.y1 - (d - 2. * w - h)), Side::Left)
        }
    }

    fn intersection(&self, point: Point, from: Point) -> Option<(Point, f64)> {
        let b = self.rect;
        let origin = if point == self.center {
            from
        } else {
            self.center
        };
        let dx = point.x - origin.x;
        let dy = point.y - origin.y;
        let Point { x: cx, y: cy } = self.center;
        let mut t = f64::INFINITY;
        if dx != 0. {
            t = t.min((if dx > 0. { b.x1 } else { b.x0 } - cx) / dx);
        }
        if dy != 0. {
            t = t.min((if dy > 0. { b.y1 } else { b.y0 } - cy) / dy);
        }
        if !t.is_finite() {
            return None;
        }
        let p = self.center.offset(dx * t, dy * t);
        let q = if (p.y - b.y0).abs() < 0.5 {
            p.x - b.x0
        } else if (p.x - b.x1).abs() < 0.5 {
            b.width() + (p.y - b.y0)
        } else if (p.y - b.y1).abs() < 0.5 {
            b.width() + b.height() + (b.x1 - p.x)
        } else {
            2. * b.width() + b.height() + (b.y1 - p.y)
        };
        Some((p, q))
    }

    fn free_spot(
        &self,
        q: f64,
        lw: f64,
        step: f64,
        required: bool,
        placed: &[Rect],
    ) -> Option<Spot> {
        let reach = if required { self.length / 2. } else { 90. };
        let mut off = 0.;
        while off <= reach {
            for sign in [1., -1.] {
                let (p, side) = self.at(q + sign * off);
                let spot = Spot::new(p, side, lw, self.rect.x1 + self.rect.x0, self.scale);
                let b = spot.bounds;
                if !placed.iter().any(|r| {
                    b.x0 < r.x1 + 3. && b.x1 > r.x0 - 3. && b.y0 < r.y1 + 2. && b.y1 > r.y0 - 2.
                }) {
                    return Some(spot);
                }
                if off == 0. {
                    break;
                }
            }
            off += step;
        }
        None
    }
}

fn draw_edges(
    view: &MapView,
    friends: &[Friend],
    markers: &mut [Marker],
    space: &Space<'_>,
    placed: &mut Vec<Rect>,
    from: Point,
    measure: &mut Measure<'_>,
) -> Vec<Paint> {
    let mut paint = Vec::new();
    let Some(player) = view.player else {
        return paint;
    };
    let viewport_h = view.viewport().y;
    let pad = space.scale.edge_pad();
    let rect = Rect::new(
        pad,
        pad + space.info_height,
        space.w - pad,
        space.bottom - pad,
    );
    if rect.width() < 30. || rect.height() < 30. {
        return paint;
    }
    let perimeter = Perimeter {
        rect,
        scale: space.scale,
        center: if space.follow { from } else { rect.center() },
        length: 2. * (rect.width() + rect.height()),
    };
    let items = &view.contents.items;
    let mut candidates = Vec::new();
    for (i, m) in markers.iter().enumerate() {
        let rank = match m.kind {
            Kind::Friend => -4,
            Kind::Pack => -3,
            Kind::Extract if items[i].number() > 0 => -2,
            Kind::Quest if m.tracked || !m.faded => {
                if m.tracked {
                    -1
                } else {
                    0
                }
            }
            _ => continue,
        };
        if space.in_view(m.center, matches!(m.kind, Kind::Friend | Kind::Extract)) {
            continue;
        }
        let p = if m.kind == Kind::Friend {
            friends[i - items.len()].pos
        } else {
            items[i].pos()
        };
        candidates.push((rank, player.place.pos.distance(p), i));
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let required = candidates
        .iter()
        .take_while(|(rank, _, _)| *rank < 0)
        .count();
    let extra = (((space.w + viewport_h) / 90.).floor() - (required as f64 / 2.).ceil())
        .clamp(2., 10.) as usize;
    for (rank, d, i) in candidates.into_iter().take(required + extra) {
        let m = &mut markers[i];
        let Some((point, q)) = perimeter.intersection(m.center, from) else {
            continue;
        };
        let meters = compact_distance(d);
        // What stands in front of the distance, best first.
        let mut names = vec![];
        let color = if m.kind == Kind::Friend {
            friends[i - items.len()].color
        } else {
            let it = &items[i];
            if let Some((exit, code)) = it.exit.as_ref().zip(it.code()) {
                if it.label != code && !exit.short.is_empty() {
                    names.push(exit.short.clone());
                }
                names.push(code);
            }
            if m.tracked && m.kind == Kind::Quest {
                TRACKED
            } else {
                it.color
            }
        };
        let exit = items.get(i).and_then(|it| it.exit.as_ref());
        let step = if exit.is_some() && !space.panels.is_empty() {
            2.
        } else {
            6.
        };
        if names.is_empty() {
            names.push(String::new());
        }
        let count = names.len();
        for (n, name) in names.into_iter().enumerate() {
            let last = n + 1 == count;
            let label = if m.kind == Kind::Friend {
                friends[i - items.len()].edge.clone()
            } else if name.is_empty() {
                meters.clone()
            } else {
                format!("{name} {meters}")
            };
            let text = if last {
                measure(&label, EDGE_FONT)
            } else {
                exit_widths(&name, &meters, measure).iter().sum()
            };
            let lw = text.ceil() + 2.;
            let mut spot = perimeter.free_spot(q, lw, step, rank < 0 && last, placed);
            if spot.is_none() && exit.is_some() {
                let r = space.scale.edge_radius();
                let width = 2. * r + 3. + lw;
                let (w, bottom) = (space.w, space.bottom);
                if let Some(b) = name_box(point, width, w, bottom, placed, 2. * r, last) {
                    let (x, side) = if b.x0 + b.x1 < space.w {
                        (b.x0 + r, Side::Left)
                    } else {
                        (b.x1 - r, Side::Right)
                    };
                    let at = Point::new(x, b.y0 + r);
                    spot = Some(Spot::new(at, side, lw, space.w, space.scale));
                }
            }
            let Some(spot) = spot else {
                continue;
            };
            placed.push(spot.bounds);
            m.edge = Some(spot.bounds);
            m.edge_text = label;
            let exit = exit.map(|e| (e, name.as_str()));
            spot.emit(&mut paint, from.angle_to(m.center), m, exit, color, measure);
            break;
        }
    }
    paint
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clustered_names_move_around_columns_and_offscreen_dots() {
        let mut placed = vec![
            Rect::new(0., 0., 240., 18.),
            Rect::new(110., 110., 130., 130.),
        ];
        for x in [25., 27., 24., 21., 233.] {
            let b = name_box(Point::new(x, 26.), 65., 240., 224., &placed, 12., false).unwrap();
            assert!(b.x0 >= 2. && b.x1 <= 238. && b.y0 >= 2. && b.y1 <= 222.);
            assert!(!placed.iter().any(|q| q.overlaps(b)));
            placed.push(b);
        }
        assert!(name_box(Point::new(1., 1.), 241., 240., 224., &[], 12., true).is_none());
        let column = Rect::new(110., 0., 130., 240.);
        let beside = name_box(
            Point::new(120., 120.),
            70.,
            240.,
            224.,
            &[column],
            12.,
            false,
        )
        .unwrap();
        assert!(beside.x1 < 110. || beside.x0 > 130.);
        let edge = Rect::new(242., 139., 254., 151.);
        let tag = name_box(Point::new(230., 130.), 80., 240., 224., &[edge], 12., false).unwrap();
        assert!(tag.x1 <= 238.);
    }
}
