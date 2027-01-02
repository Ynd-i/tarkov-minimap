use super::geo::Map;
use super::items::Item;
use super::paint::*;
use super::squad::Friend;
use super::{Camera, MapView, Point, Rect};
use std::f64::consts::FRAC_PI_2;

pub(super) fn map(
    view: &MapView,
    map: &Map,
    camera: &Camera,
    friends: &[Friend],
    frame: &mut Frame,
) {
    let cmd = &mut frame.paint;
    let markers = &mut frame.markers;
    let items = &view.contents.items;
    let viewport = Rect::new(0., 0., camera.width, camera.height);
    let ppm = camera.ppm();
    let scale = MarkerScale::new(camera);
    let icon = scale.icon;
    let player = view.player.map(|p| p.place.pos);
    if let Some(walls) = view.walls.as_ref().filter(|w| {
        view.opts.walls
            && w.floor == camera.floor
            && player.is_some_and(|p| p.distance(w.pos) <= w.radius)
    }) {
        let visible = camera.visible_rect().expand(1. / camera.scale);
        let stroke = Stroke::new(0xcc77f1df, 1.4);
        for &[a, b] in &walls.lines {
            if a.x.min(b.x) > visible.x1
                || a.x.max(b.x) < visible.x0
                || a.y.min(b.y) > visible.y1
                || a.y.max(b.y) < visible.y0
            {
                continue;
            }
            cmd.push(Paint::line(
                vec![camera.to_screen(a), camera.to_screen(b)],
                stroke,
            ));
        }
    }

    for (it, m) in items.iter().zip(markers.iter()) {
        if it.ring > 1.5 {
            cmd.push(Paint::Circle {
                center: m.center,
                radius: it.ring * ppm,
                fill: Some(fade(PACK, 0.1)),
                stroke: Some(Stroke::dashed(fade(PACK, 0.7), 1.2, 3., 3.)),
            });
        }
        if it.outline.len() >= 3 {
            let alpha = if it.faded {
                0.35
            } else if m.off_floor {
                0.4
            } else {
                1.
            };
            let points = it.outline.iter().map(|p| camera.game(*p)).collect();
            let fill = fade(QUEST, (if m.tracked { 0.22 } else { 0.10 }) * alpha);
            let line = if m.tracked {
                Stroke::new(fade(QUEST, alpha), 2.)
            } else {
                Stroke::dashed(fade(QUEST, 0.6 * alpha), 1., 4., 3.)
            };
            cmd.push(Paint::polygon(points, Some(fill), Some(line)));
        }
    }
    for (f, m) in friends.iter().zip(markers[items.len()..].iter()) {
        if f.radius > 3. {
            cmd.push(Paint::Circle {
                center: m.center,
                radius: f.radius * ppm,
                fill: None,
                stroke: Some(Stroke::dashed(fade(f.color, 0.6), 1.2, 3., 3.)),
            });
        }
    }
    if view.contents.route.len() > 1 {
        let points: Vec<_> = view
            .contents
            .route
            .iter()
            .map(|p| camera.game(*p))
            .collect();
        let dim = view.contents.dim;
        cmd.push(Paint::line(
            points.clone(),
            Stroke::new(fade(0xff0a1113, if dim { 0.3 } else { 0.7 }), 5.),
        ));
        cmd.push(Paint::line(
            points,
            Stroke::new(fade(QUEST, if dim { 0.3 } else { 0.75 }), 2.2),
        ));
    }
    if view.opts.trail && view.trail.len() > 1 {
        let points = view.trail.iter().map(|p| camera.game(*p)).collect();
        cmd.push(Paint::line(
            points,
            Stroke::dashed(fade(WHITE, 0.55), 1.6, 1., 5.),
        ));
    }
    if let Some(p) = view.player {
        let me = camera.game(p.place.pos);
        if p.r > 0. {
            if let Some(last) = view.trail.last().filter(|_| view.opts.trail) {
                let mut live = Vec::with_capacity(view.live.len() + 2);
                live.push(camera.game(*last));
                live.extend(view.live.iter().map(|p| camera.game(*p)));
                live.push(me);
                cmd.push(Paint::line(
                    live,
                    Stroke::dashed(fade(WHITE, 0.5), 1.4, 2., 4.),
                ));
            }
            cmd.push(Paint::Circle {
                center: me,
                radius: p.r * ppm,
                fill: Some(fade(WHITE, 0.07)),
                stroke: Some(Stroke::dashed(fade(WHITE, 0.55), 1.2, 4., 4.)),
            });
        }
        if let Some(i) = view.tracked {
            cmd.push(Paint::line(
                vec![me, markers[i].center],
                Stroke::dashed(fade(QUEST, 0.9), 1.6, 7., 5.),
            ));
        }
    }

    let mut order: Vec<_> = (0..items.len())
        .filter(|i| {
            markers[*i].label.is_some()
                || (items[*i].kind != Kind::Place
                    && viewport.expand(18.).contains(markers[*i].center))
        })
        .collect();
    order.sort_by_key(|i| items[*i].z_index(markers[*i].tracked));
    for index in order {
        let it = &items[index];
        let m = &mut markers[index];
        let level = it.level(
            view.player.and_then(|p| p.place.height),
            m.off_floor,
            map.grid,
        );
        marker(cmd, m, it, level, scale);
        if let Some(rect) = m.icon.filter(|_| !view.opts.mini) {
            // A small map shrinks the artwork without shrinking the click
            // target below the minimum for this type of symbol.
            let hit = if icon < 1. {
                let min = match it.kind {
                    Kind::Quest if it.quest.as_ref().is_some_and(|q| q.stop.is_some()) => 18.,
                    Kind::Quest | Kind::Pack => 16.,
                    _ => 10.,
                };
                Rect::at(m.center, rect.width().max(min), rect.height().max(min))
            } else {
                rect
            };
            frame.hits.push(it.hit(hit, player));
        }
    }

    for (f, m) in friends.iter().zip(markers[items.len()..].iter_mut()) {
        if !viewport.expand(32.).contains(m.center) && m.label.is_none() {
            continue;
        }
        if let Some(yaw) = f.yaw {
            let (fx, fz) = yaw.to_radians().sin_cos();
            let angle = camera.projection.direction(f.pos, fx, fz) + camera.theta;
            sector(
                cmd,
                m.center,
                angle,
                28. * 26. / 24. * icon,
                17_f64.atan2(22.),
                fade(f.color, 0.22),
            );
        }
        let (fill, stroke) = if f.stale {
            (CHROME, Stroke::new(f.color, 1.6 * 26. / 24. * icon))
        } else if f.close {
            (f.color, Stroke::new(WHITE, 1.6 * 26. / 24. * icon))
        } else {
            (f.color, Stroke::new(0xff06200a, 1.1 * 26. / 24. * icon))
        };
        m.icon = Some(Rect::at(m.center, 13. * icon, 13. * icon));
        cmd.push(Paint::Circle {
            center: m.center,
            radius: 5.2 * 26. / 24. * icon,
            fill: Some(fill),
            stroke: Some(stroke),
        });
        if let Some(rect) = m.label {
            if f.close {
                cmd.push(Paint::block(rect, 3., f.color));
            }
            let color = if f.close {
                0xff06200a
            } else if f.stale {
                STALE
            } else {
                f.color
            };
            cmd.push(Paint::label(
                rect,
                &m.text,
                Font::new(if f.close { 11.5 } else { 10. } * scale.label, 700),
                color,
                !f.close,
            ));
        }
    }
    if let Some(p) = player {
        let center = camera.game(p);
        let mut me = Marker::at("player".into(), Kind::Player, center, String::new());
        let angle = view.heading().map(|a| a + camera.theta);
        // A narrow beam shows that the player is taken to be aiming.
        let aiming = view.opts.aiming;
        if let Some(angle) = angle.filter(|_| aiming || !view.opts.arrow) {
            let half_angle = 35.7_f64.atan2(45.7);
            cmd.push(Paint::Cone {
                center,
                angle,
                half_angle: if aiming { 0.3 * half_angle } else { half_angle },
                radius: 72.5 * icon,
            });
        }
        if let Some(angle) = angle.filter(|_| view.opts.arrow) {
            sector(
                cmd,
                center,
                angle,
                30. * icon,
                9_f64.atan2(22.),
                fade(WHITE, 0.16),
            );
            let head = rotated(
                center,
                angle + FRAC_PI_2,
                1.25 * icon,
                &[(0., -9.), (6.5, 7.), (0., 3.6), (-6.5, 7.)],
            );
            me.icon = Rect::enclosing(head.iter().copied());
            cmd.push(Paint::polygon(
                head,
                Some(WHITE),
                Some(Stroke::new(0xff05262a, 1.3 * 1.25 * icon)),
            ));
        } else {
            me.icon = Some(Rect::at(center, 15.4 * icon, 15.4 * icon));
            cmd.push(Paint::Circle {
                center,
                radius: 7. * icon,
                fill: Some(ME),
                stroke: Some(Stroke::new(0xff04222c, 1.375 * icon)),
            });
        }
        markers.push(me);
    }
}

fn sector(
    cmd: &mut Vec<Paint>,
    center: Point,
    angle: f64,
    radius: f64,
    half_angle: f64,
    color: Color,
) {
    let mut points = Vec::with_capacity(14);
    points.push(center);
    for i in 0..=12 {
        let (s, c) = (angle + half_angle * (i as f64 / 6. - 1.)).sin_cos();
        points.push(center.offset(c * radius, s * radius));
    }
    cmd.push(Paint::polygon(points, Some(color), None));
}

fn marker(cmd: &mut Vec<Paint>, m: &mut Marker, it: &Item, level: &str, scale: MarkerScale) {
    let p = m.center;
    let size = scale.symbol(&it.glyph);
    let bounds = |w: f64, h: f64| Rect::at(p, w * size, h * size);
    let outline = |color, width: f64| Stroke::new(color, width * size);
    let q = it.quest.as_ref();
    let stop = q.is_some_and(|q| q.stop.is_some());
    let alpha = if q.is_some_and(|q| q.out) {
        0.4
    } else if it.faded {
        0.45
    } else if m.off_floor {
        0.6
    } else {
        1.
    };
    let tint = |c| fade(c, alpha);
    let mut label_color = tint(it.color);
    let mut font = Font::new(10., 600);
    let coded = it.code().is_some_and(|code| code == m.text);
    let shadow = outline(tint(0xcc000000), 1.2);
    match it.kind {
        Kind::Place => {}
        Kind::Quest => {
            if m.tracked {
                label_color = tint(TRACKED);
                font = Font::new(11., 600);
            } else if it.faded {
                label_color = tint(0xffb9c2be);
            }
            let width = if stop {
                18.
            } else if m.tracked {
                20.
            } else {
                15.
            };
            m.icon = Some(bounds(width, width));
            if stop {
                let stroke = if m.tracked {
                    outline(tint(TRACKED), 2.)
                } else {
                    shadow
                };
                cmd.push(Paint::Circle {
                    center: p,
                    radius: 9. * size,
                    fill: Some(tint(if it.faded { 0xff9aa39f } else { QUEST })),
                    stroke: Some(stroke),
                });
            } else {
                let fill = if it.faded {
                    0xff9aa39f
                } else if m.tracked {
                    TRACKED
                } else if q.is_some_and(|q| q.optional) {
                    0xffcdb96a
                } else {
                    QUEST
                };
                let points = rotated(
                    p,
                    0.,
                    width * size / 2.,
                    &[(0., -1.), (1., 0.), (0., 1.), (-1., 0.)],
                );
                cmd.push(Paint::polygon(
                    points,
                    Some(tint(fill)),
                    (!it.faded).then_some(shadow),
                ));
            }
            if !it.glyph.is_empty() {
                let ink = if it.faded {
                    0xff10201c
                } else if stop {
                    0xff221b00
                } else {
                    0xff241d00
                };
                let glyph_font = Font::new(if stop { 11. } else { 9. } * size, 800);
                cmd.push(Paint::label(
                    bounds(width.max(22.), width),
                    &it.glyph,
                    glyph_font,
                    tint(ink),
                    false,
                ));
            }
            if m.tracked {
                m.icon = Some(Rect::at(p, 30. * scale.icon, 30. * scale.icon));
                cmd.push(Paint::Circle {
                    center: p,
                    radius: 14.25 * scale.icon,
                    fill: None,
                    stroke: Some(Stroke::new(tint(fade(QUEST, 0.75)), 1.5 * scale.icon)),
                });
            }
        }
        Kind::Extract | Kind::Transit => {
            m.icon = Some(bounds(9., 9.));
            if it.conditional() {
                cmd.push(Paint::Circle {
                    center: p,
                    radius: 3.5 * size,
                    fill: None,
                    stroke: Some(outline(tint(it.color), 2.)),
                });
                if !coded {
                    font = Font::new(10., 500);
                    label_color = fade(label_color, 0.8);
                }
            } else {
                let stroke = Some(outline(0xff06100f, 1.5));
                let rim = Some(outline(0x40ffffff, 1.));
                if it.kind == Kind::Transit {
                    cmd.push(Paint::Rect {
                        rect: bounds(10., 10.),
                        radius: 2. * size,
                        fill: None,
                        stroke: rim,
                    });
                    cmd.push(Paint::Rect {
                        rect: bounds(7.5, 7.5),
                        radius: 1.5 * size,
                        fill: Some(it.color),
                        stroke,
                    });
                } else {
                    cmd.push(Paint::Circle {
                        center: p,
                        radius: 5. * size,
                        fill: None,
                        stroke: rim,
                    });
                    cmd.push(Paint::Circle {
                        center: p,
                        radius: 3.75 * size,
                        fill: Some(it.color),
                        stroke,
                    });
                }
            }
            if coded {
                font = Font::new(10., 800);
            }
        }
        Kind::Spawn => {
            let points = rotated(
                p,
                std::f64::consts::FRAC_PI_4,
                3.25 * size,
                &[(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)],
            );
            m.icon = Some(bounds(11.3, 11.3));
            cmd.push(Paint::polygon(
                points.clone(),
                None,
                Some(outline(0x8c000000, 3.5)),
            ));
            cmd.push(Paint::polygon(
                points,
                Some(fade(SPAWN, 0.28)),
                Some(outline(SPAWN, 1.5)),
            ));
        }
        Kind::Boss => {
            m.icon = Some(bounds(12., 12.));
            let points = rotated(
                p,
                0.,
                6. * size,
                &[
                    (0., -1.),
                    (0.24, -0.28),
                    (1., -0.24),
                    (0.4, 0.2),
                    (0.6, 1.),
                    (0., 0.52),
                    (-0.6, 1.),
                    (-0.4, 0.2),
                    (-1., -0.24),
                    (-0.24, -0.28),
                ],
            );
            cmd.push(Paint::polygon(points, Some(BOSS), Some(shadow)));
        }
        Kind::Pack => {
            m.icon = Some(bounds(14., 16.));
            font = Font::new(10., 700);
            cmd.push(Paint::Rect {
                rect: Rect::at(p.offset(0., -9. * size), 6. * size, 4. * size),
                radius: 2. * size,
                fill: None,
                stroke: Some(outline(PACK, 1.5)),
            });
            cmd.push(Paint::Rect {
                rect: bounds(14., 16.),
                radius: 3.5 * size,
                fill: Some(PACK),
                stroke: Some(shadow),
            });
            cmd.push(Paint::block(
                Rect::at(p.offset(0., -5.5 * size), 13. * size, 5. * size),
                2. * size,
                0x38000000,
            ));
            cmd.push(Paint::block(
                Rect::at(p.offset(0., 6. * size), 13. * size, 4. * size),
                2. * size,
                0x2effffff,
            ));
        }
        Kind::Start => {
            m.icon = Some(bounds(10., 10.));
            font = Font::new(10., 700);
            cmd.push(Paint::Circle {
                center: p,
                radius: 4.25 * size,
                fill: Some(ME),
                stroke: Some(outline(WHITE, 1.5)),
            });
        }
        Kind::Player | Kind::Friend => return,
    }
    if !level.is_empty() && it.kind != Kind::Place {
        cmd.push(Paint::label(
            Rect::at(
                p.offset(4. + 6. * scale.icon, -2. - 6. * scale.icon),
                8.,
                10.,
            ),
            level,
            Font::new(8., 700),
            tint(WHITE),
            true,
        ));
    }
    if let Some(rect) = m.label {
        font.size *= scale.label;
        cmd.push(Paint::label(rect, &m.text, font, label_color, true));
        if it.crossed {
            let y = rect.center().y;
            cmd.push(Paint::line(
                vec![Point::new(rect.x0 + 5., y), Point::new(rect.x1 - 5., y)],
                Stroke::new(label_color, 1.),
            ));
        }
    }
}
