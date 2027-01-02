//! Paints the controls that float over the map. The layout decides where they
//! are. This finds the one under the pointer and says what it does.
use crate::layout::{
    full_corner, theme::*, Control, Controls, Font, Hud, Paint, Point, Rect, Sizes, Stroke,
};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Chrome {
    /// Where the window can be dragged.
    pub grips: Vec<Rect>,
    buttons: Vec<(Rect, Control)>,
    tips: Vec<(Rect, Control, String)>,
    pub focus: Option<Control>,
    pub paint: Vec<Paint>,
}

/// What a control does, where it is and which one it is.
pub(super) type Tip<'a> = (&'a str, Rect, Control);

/// An icon on a grid of 24 units, drawn with one kind of line.
fn icon(paint: &mut Vec<Paint>, control: Control, center: Point, size: f64, color: u32) {
    let unit = size / 24.;
    let at = |x: f64, y: f64| center.offset((x - 12.) * unit, (y - 12.) * unit);
    let stroke = Stroke::round(color, 2.1 * unit);
    let points = |list: &[(f64, f64)]| list.iter().map(|p| at(p.0, p.1)).collect::<Vec<_>>();
    let line = |list: &[(f64, f64)]| Paint::line(points(list), stroke);
    let circle = |r: f64, filled: bool| Paint::Circle {
        center,
        radius: r * unit,
        fill: filled.then_some(color),
        stroke: (!filled).then_some(stroke),
    };
    match control {
        Control::Quests => {
            for y in [5., 12., 19.] {
                paint.push(line(&[(13., y), (21., y)]));
            }
            for y in [7., 17.] {
                paint.push(line(&[(3., y), (5., y + 2.), (9., y - 2.)]));
            }
        }
        Control::Settings => {
            let teeth = (0..36)
                .map(|i| {
                    let turn = f64::from(i) * std::f64::consts::TAU / 36.;
                    let r = 8.9 + 1.1 * (6. * turn).cos();
                    at(12. + r * turn.sin(), 12. - r * turn.cos())
                })
                .collect();
            paint.push(Paint::polygon(teeth, None, Some(stroke)));
            paint.push(circle(3., false));
        }
        Control::Follow => {
            paint.push(circle(7., false));
            paint.push(circle(2.6, true));
            for (dx, dy) in [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)] {
                paint.push(line(&[
                    (12. + 7. * dx, 12. + 7. * dy),
                    (12. + 10. * dx, 12. + 10. * dy),
                ]));
            }
        }
        Control::Rotate => paint.push(Paint::polygon(
            points(&[(12., 2.), (19., 21.), (12., 17.), (5., 21.)]),
            None,
            Some(stroke),
        )),
        Control::Lock => {
            paint.push(Paint::Rect {
                rect: Rect::at(at(12., 16.), 16. * unit, 10. * unit),
                radius: 2. * unit,
                fill: None,
                stroke: Some(stroke),
            });
            let mut bow = vec![(8., 11.)];
            bow.extend((0..=8).map(|i| {
                let (sin, cos) = (f64::from(i) * std::f64::consts::PI / 8.).sin_cos();
                (12. - 4. * cos, 7. - 4. * sin)
            }));
            bow.push((16., 11.));
            paint.push(line(&bow));
        }
        Control::Hide => paint.push(line(&[(5., 17.), (19., 17.)])),
        Control::Close => {
            paint.push(line(&[(6., 6.), (18., 18.)]));
            paint.push(line(&[(18., 6.), (6., 18.)]));
        }
        Control::Floor => {
            paint.push(Paint::polygon(
                points(&[(12., 3.), (21., 7.5), (12., 12.), (3., 7.5)]),
                None,
                Some(stroke),
            ));
            for y in [12.2, 16.7] {
                paint.push(line(&[(3., y), (12., y + 4.5), (21., y)]));
            }
        }
        // The arrow of a list.
        Control::Map | Control::Side => paint.push(line(&[(6., 9.), (12., 15.), (18., 9.)])),
        Control::Clock | Control::Handle | Control::Friends | Control::Age => {}
    }
}

impl Chrome {
    pub fn tab(&mut self, back: bool) {
        let n = self.buttons.len();
        if n == 0 {
            self.focus = None;
            return;
        }
        let current = self.buttons.iter().position(|b| self.focus == Some(b.1));
        let index = match (current, back) {
            (None, true) => n - 1,
            (None, false) => 0,
            (Some(i), true) => (i + n - 1) % n,
            (Some(i), false) => (i + 1) % n,
        };
        self.focus = Some(self.buttons[index].1);
    }

    pub fn hit(&self, p: Point) -> Option<Control> {
        self.buttons.iter().find(|e| e.0.contains(p)).map(|e| e.1)
    }

    pub fn render(
        &mut self,
        ui: &Value,
        hud: &Hud,
        hover: Option<Point>,
        mut measure: impl FnMut(&str, Font) -> f64,
    ) {
        self.paint.clear();
        self.buttons.clear();
        self.tips.clear();
        self.grips.clear();
        let Controls {
            sizes,
            groups,
            parts,
        } = &hud.controls;
        let s = &ui["settings"];
        let locked = s["locked"] == true;
        for &group in groups {
            let rect = group.expand(-0.5);
            self.paint.push(Paint::Rect {
                rect,
                radius: full_corner(rect.width().min(rect.height())),
                fill: Some(GLASS),
                stroke: Some(Stroke::new(EDGE, 1.)),
            });
        }
        for part in parts {
            let (control, r) = (part.control, part.rect);
            let corner = full_corner(r.height());
            let middle = r.center().y;
            let active = match control {
                Control::Follow => s["follow"] == true,
                Control::Rotate => s["rotate"] == true,
                _ => false,
            };
            // The whole map has nothing to follow or to turn.
            let idle = hud.overview && matches!(control, Control::Follow | Control::Rotate);
            let button = !locked
                && !idle
                && match control {
                    Control::Clock | Control::Handle | Control::Friends | Control::Age => false,
                    Control::Side => hud.side_choice,
                    _ => true,
                };
            let over = button && hover.is_some_and(|p| r.contains(p));
            let status = matches!(
                control,
                Control::Floor | Control::Side | Control::Friends | Control::Age
            );
            if active && !idle {
                self.paint.push(Paint::block(r, corner, ON));
            } else if over {
                let color = if control == Control::Close {
                    0xffb3382c
                } else {
                    RAISE
                };
                let inside = if status { r.expand(-2.) } else { r };
                let corner = full_corner(inside.height());
                self.paint.push(Paint::block(inside, corner, color));
            }
            let ink = if idle {
                0xff5d6163
            } else if active {
                INK
            } else if over {
                TEXT
            } else {
                MUTED
            };
            let mut text = |x: f64, font: Font, color: u32, paint: &mut Vec<Paint>| {
                let rect = Rect::new(x, r.y0, x + measure(&part.text, font), r.y1);
                paint.push(Paint::label(rect, &part.text, font, color, false));
            };
            let small = sizes.tight();
            let paint = &mut self.paint;
            let first = groups
                .iter()
                .any(|g| (g.x0 - r.x0).abs() < 1. && g.y1 == r.y1);
            if status && !first {
                let x = r.x0.round();
                let split = Rect::new(x, r.y0 + 7., x + 1., r.y1 - 7.);
                paint.push(Paint::block(split, 0., 0x3dffffff));
            }
            match control {
                Control::Map => {
                    text(
                        r.x0 + if small { 7. } else { 10. },
                        sizes.title(),
                        TEXT,
                        paint,
                    );
                    let x = r.x1 - if small { 11. } else { 14. };
                    icon(paint, control, Point::new(x, middle), 14., ink);
                }
                Control::Clock => text(r.x0 + 4., sizes.title(), hud.clock_color, paint),
                Control::Handle => {
                    if let Some(bar) = hud.controls.bar() {
                        paint.push(Paint::block(bar, 5., GLASS));
                        paint.push(Paint::block(bar.expand(-3.5), 1.5, MUTED));
                    }
                }
                Control::Quests => {
                    let pad = if small { 4. } else { 7. };
                    let x = if part.text.is_empty() {
                        r.center().x
                    } else {
                        r.x0 + pad + sizes.icon / 2.
                    };
                    icon(paint, control, Point::new(x, middle), sizes.icon, ink);
                    let x = r.x0 + pad + sizes.icon + 4.;
                    text(x, sizes.title(), 0xffffd23f, paint);
                }
                Control::Settings => {
                    icon(paint, control, r.center(), sizes.icon, ink);
                }
                Control::Floor => {
                    let at = Point::new(r.x0 + 9. + sizes.icon / 2., middle);
                    icon(paint, control, at, sizes.icon, ink);
                    text(r.x0 + 15. + sizes.icon, sizes.status(), TEXT, paint);
                }
                Control::Side => {
                    let color = if hud.likely { 0xfff0a35e } else { TEXT };
                    text(r.x0 + 9., sizes.status(), color, paint);
                    if button {
                        icon(paint, control, Point::new(r.x1 - 14., middle), 13., ink);
                    }
                }
                Control::Friends => text(r.x0 + 9., sizes.status(), TEXT, paint),
                Control::Age => {
                    paint.push(Paint::Circle {
                        center: Point::new(r.x0 + 12., middle),
                        radius: 3.,
                        fill: Some(hud.age_color),
                        stroke: None,
                    });
                    text(r.x0 + 20., sizes.status(), hud.age_color, paint);
                }
                _ => icon(paint, control, r.center(), sizes.icon, ink),
            }
            if button {
                self.buttons.push((r, control));
            } else if !locked && !idle {
                self.grips.push(r);
            }
            let tip = self.describe(ui, hud, control);
            if !tip.is_empty() && !idle {
                self.tips.push((r, control, tip));
            }
        }
        if let Some(area) = self
            .focus
            .and_then(|f| self.buttons.iter().find(|b| b.1 == f))
            .map(|b| b.0)
        {
            self.paint.push(Paint::Rect {
                rect: area.expand(-0.5),
                radius: full_corner(area.height() - 1.),
                fill: None,
                stroke: Some(Stroke::new(ON, 1.5)),
            });
        } else {
            self.focus = None;
        }
    }

    fn describe(&self, ui: &Value, hud: &Hud, control: Control) -> String {
        let key = |action: &str| {
            ui["settings"]["hotkeys"][action]
                .as_str()
                .filter(|_| ui["status"]["hotkeys"][action] == "ok")
        };
        match control {
            Control::Map => "Choose map".into(),
            Control::Quests => "Quests".into(),
            Control::Settings => "Settings".into(),
            Control::Follow => "Keep the map centred on me".into(),
            Control::Rotate => "Turn the map so the way I face is up".into(),
            Control::Lock => match key("lock") {
                Some(k) => format!("Lock for click-through ({k} unlocks)"),
                None => "Lock for click-through".into(),
            },
            Control::Hide => match key("toggle") {
                Some(k) => format!("Hide the minimap ({k} shows it again)"),
                None => "Hide the minimap (use the tray icon to show it again)".into(),
            },
            Control::Close => "Quit Tarkov Minimap".into(),
            Control::Handle => "Drag to move the window".into(),
            Control::Clock => String::new(),
            Control::Floor => hud.floor_tip.into(),
            Control::Side if hud.exits_tip.is_empty() => hud.mode.clone(),
            Control::Side => format!("{}\n{}", hud.mode, hud.exits_tip),
            Control::Friends => hud.friends_tip.clone(),
            Control::Age => hud.status_tip.clone(),
        }
    }

    pub fn tooltip(&self, point: Point) -> Option<Tip<'_>> {
        self.tips
            .iter()
            .find(|e| e.0.contains(point))
            .map(|e| (e.2.as_str(), e.0, e.1))
    }
}

fn clip(measure: &mut impl FnMut(&str, Font) -> f64, s: &str, font: Font, width: f64) -> String {
    if measure(s, font) <= width {
        return s.to_owned();
    }
    let mut out = String::new();
    for c in s.chars() {
        out.push(c);
        if measure(&out, font) + measure("…", font) > width {
            out.pop();
            break;
        }
    }
    out.push('…');
    out
}

const NOTICE: Font = Font::new(11.5, 600);

fn wrap(
    text: &str,
    width: f64,
    height: f64,
    measure: &mut impl FnMut(&str, Font) -> f64,
) -> Vec<String> {
    let mut lines = Vec::new();
    for part in text.lines() {
        let mut line = String::new();
        for word in part.split_whitespace() {
            if !line.is_empty() && measure(&format!("{line} {word}"), NOTICE) > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines.truncate((height / 16.).max(1.) as usize);
    lines
}

fn bubble(
    lines: &[String],
    place: impl FnOnce(f64, f64) -> Point,
    widest: f64,
    measure: &mut impl FnMut(&str, Font) -> f64,
) -> Vec<Paint> {
    let w = (lines.iter().map(|s| measure(s, NOTICE)).fold(0., f64::max) + 22.).min(widest);
    let h = lines.len() as f64 * 16. + 12.;
    let at = place(w, h);
    let mut list = vec![Paint::Rect {
        rect: Rect::new(at.x, at.y, at.x + w, at.y + h),
        radius: 9.,
        fill: Some(BASE),
        stroke: Some(Stroke::new(EDGE, 1.)),
    }];
    for (i, line) in lines.iter().enumerate() {
        let s = clip(measure, line, NOTICE, w - 16.);
        let y = at.y + 6. + i as f64 * 16.;
        list.push(Paint::label(
            Rect::new(at.x, y, at.x + w, y + 16.),
            s,
            NOTICE,
            TEXT,
            false,
        ));
    }
    list
}

/// A message above the status at the bottom.
pub(super) fn notice(
    size: Point,
    text: &str,
    mut measure: impl FnMut(&str, Font) -> f64,
) -> Vec<Paint> {
    let bottom = size.y - Sizes::of(size).bottom() - 4.;
    let lines = wrap(text, size.x - 42., bottom - 20., &mut measure);
    bubble(
        &lines,
        |w, h| Point::new((size.x - w) / 2., bottom - h),
        size.x - 16.,
        &mut measure,
    )
}

/// The description of a control beside it, so that both stay visible.
pub(super) fn tooltip(
    size: Point,
    (text, anchor, control): Tip<'_>,
    mut measure: impl FnMut(&str, Font) -> f64,
) -> Vec<Paint> {
    const GAP: f64 = 8.;
    let left = matches!(
        control,
        Control::Quests | Control::Settings | Control::Rotate | Control::Follow
    );
    let widest = if left {
        anchor.x0 - GAP - 4.
    } else {
        size.x - 12.
    }
    .min(300.);
    let below = anchor.center().y < size.y / 2.;
    let room = if left {
        size.y - 20.
    } else if below {
        size.y - anchor.y1 - GAP - 16.
    } else {
        anchor.y0 - GAP - 16.
    };
    let lines = wrap(text, widest - 22., room, &mut measure);
    bubble(
        &lines,
        |w, h| {
            if left {
                let y = (anchor.center().y - h / 2.).clamp(4., (size.y - h - 4.).max(4.));
                return Point::new(anchor.x0 - GAP - w, y);
            }
            let x = (anchor.center().x - w / 2.).clamp(6., (size.x - w - 6.).max(6.));
            let y = if below {
                anchor.y1 + GAP
            } else {
                anchor.y0 - GAP - h
            };
            Point::new(x, y)
        },
        widest,
        &mut measure,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::MapView;
    use serde_json::json;

    fn measure(s: &str, font: Font) -> f64 {
        s.chars().count() as f64 * font.size / 2.
    }

    fn unlocked(size: Point) -> (Value, Hud) {
        let ui = json!({
            "settings":{"follow":true,"zoomOnStart":true,"raidView":120},
            "map":{"key":"city","detectedKey":"city"},
            "bundle":{"name":"City","key":"city","def":{"bounds":[[-100,-100],[100,100]],
                "layers":[{"name":"Roof","extents":[{"height":[5,9]}]}]}},
            "raid":{"key":"city","side":"pmc","zone":"West","zones":2,"startT":900},
            "status":{"mode":"Regular"},
            "player":{"x":0,"z":0,"t":1000}
        });
        let mut view = MapView::default();
        view.resize(size.x, size.y);
        view.sync(&ui, 2000);
        let hud = view.frame(2000, false, None, measure).hud;
        (ui, hud)
    }

    #[test]
    fn tab_visits_every_button_and_wraps_in_both_directions() {
        let (ui, hud) = unlocked(Point::new(340., 372.));
        let mut chrome = Chrome::default();
        chrome.render(&ui, &hud, None, measure);
        let all: Vec<_> = chrome.buttons.iter().map(|b| b.1).collect();
        for control in [Control::Map, Control::Settings, Control::Floor] {
            assert!(all.contains(&control));
        }
        for expected in all.iter().chain([&all[0]]) {
            chrome.tab(false);
            assert_eq!(chrome.focus, Some(*expected));
        }
        chrome.tab(true);
        assert_eq!(chrome.focus, all.last().copied());
        chrome.render(&ui, &Hud::default(), None, measure);
        assert_eq!(chrome.focus, None);
        chrome.tab(false);
        assert_eq!(chrome.focus, None);
    }

    #[test]
    fn the_window_moves_by_what_is_no_button() {
        for size in [Point::new(240., 240.), Point::new(340., 372.)] {
            let (ui, hud) = unlocked(size);
            let mut chrome = Chrome::default();
            chrome.render(&ui, &hud, None, measure);
            assert!(chrome.grips.iter().any(|r| r.width() >= 27.9 && r.y0 == 0.));
            for grip in &chrome.grips {
                assert!(!chrome.buttons.iter().any(|b| b.0.overlaps(*grip)));
            }
            let mut locked = ui.clone();
            locked["settings"]["locked"] = json!(true);
            chrome.render(&locked, &hud, None, measure);
            assert!(chrome.grips.is_empty() && chrome.buttons.is_empty());
        }
    }

    #[test]
    fn descriptions_stay_in_the_window_and_off_their_button() {
        for size in [Point::new(240., 240.), Point::new(340., 372.)] {
            let (ui, mut hud) = unlocked(size);
            hud.exits_tip = "A long explanation of the side. ".repeat(8);
            let mut chrome = Chrome::default();
            chrome.render(&ui, &hud, None, measure);
            for (rect, control, _) in &chrome.tips {
                let tip = chrome.tooltip(rect.center()).unwrap();
                assert_eq!(tip.2, *control);
                let paint = tooltip(size, tip, measure);
                let Paint::Rect { rect: bubble, .. } = &paint[0] else {
                    unreachable!()
                };
                assert!(!bubble.overlaps(*rect), "{control:?} at {size:?}");
                assert!(
                    bubble.x0 >= 0.
                        && bubble.y0 >= 0.
                        && bubble.x1 <= size.x
                        && bubble.y1 <= size.y,
                    "{control:?} {bubble:?} at {size:?}"
                );
            }
        }
    }
}
