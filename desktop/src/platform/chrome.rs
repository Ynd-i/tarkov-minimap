use crate::layout::{Font, Hud, Paint, Point, Rect, Stroke};
use serde_json::Value;

const MUTED: u32 = 0xff9bafaa;
const TEXT: u32 = 0xffe4ece9;
const ACTIVE: u32 = 0xff46d3c8;
const BAR: u32 = 0xff101b1e;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Button {
    Map,
    Quests,
    Follow,
    Rotate,
    Lock,
    Settings,
    Hide,
    Close,
    Floor,
    Side,
}

#[derive(Default)]
pub(super) struct Chrome {
    pub grip: Rect,
    buttons: Vec<(Rect, Button, String)>,
    tips: Vec<(Rect, String)>,
    pub focus: Option<Button>,
    pub paint: Vec<Paint>,
}

pub(super) fn stage(size: Point, settings: &Value) -> Rect {
    let locked = settings["locked"] == true;
    let compact = locked && settings["compact"] == true;
    Rect::new(
        0.,
        if locked { 0. } else { 30. },
        size.x,
        size.y - if compact { 0. } else { 20. },
    )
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

fn icon(paint: &mut Vec<Paint>, button: Button, at: Point, c: u32) {
    let pt = |x: f64, y: f64| at.offset(x - 8., y - 8.);
    let line = |pts: &[(f64, f64)]| {
        Paint::line(
            pts.iter().map(|(x, y)| pt(*x, *y)).collect(),
            Stroke::new(c, 1.55),
        )
    };
    let circle = |x, y, r| Paint::Circle {
        center: pt(x, y),
        radius: r,
        fill: None,
        stroke: Some(Stroke::new(c, 1.5)),
    };
    match button {
        Button::Quests => {
            for y in [4.5, 9.5] {
                paint.push(line(&[(2., y), (3.4, y + 1.3), (5.8, y - 1.3)]));
                paint.push(line(&[(8., y), (14., y)]));
            }
            paint.push(line(&[(8., 13.), (14., 13.)]));
        }
        Button::Follow => {
            paint.push(circle(8., 8., 4.));
            for (dx, dy) in [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)] {
                paint.push(line(&[
                    (8. + dx * 5., 8. + dy * 5.),
                    (8. + dx * 7., 8. + dy * 7.),
                ]));
            }
            paint.push(Paint::Circle {
                center: at,
                radius: 1.,
                fill: Some(c),
                stroke: None,
            });
        }
        Button::Rotate => paint.push(Paint::polygon(
            vec![pt(8., 2.), pt(13., 14.), pt(8., 11.), pt(3., 14.)],
            None,
            Some(Stroke::new(c, 1.5)),
        )),
        Button::Lock => {
            paint.push(Paint::Rect {
                rect: Rect::at(at.offset(0., 2.7), 9.2, 6.6),
                radius: 1.3,
                fill: None,
                stroke: Some(Stroke::new(c, 1.5)),
            });
            paint.push(line(&[
                (5.5, 7.),
                (5.5, 4.),
                (6.5, 2.4),
                (9.5, 2.4),
                (10.5, 4.),
                (10.5, 7.),
            ]));
        }
        Button::Settings => {
            for (y, x) in [(4.5, 10.), (11.5, 6.)] {
                paint.push(line(&[(2., y), (x - 2., y)]));
                paint.push(line(&[(x + 2., y), (14., y)]));
                paint.push(circle(x, y, 1.8));
            }
        }
        Button::Hide => paint.push(line(&[(3., 11.5), (13., 11.5)])),
        Button::Close => {
            paint.push(line(&[(3.7, 3.7), (12.3, 12.3)]));
            paint.push(line(&[(3.7, 12.3), (12.3, 3.7)]));
        }
        _ => {}
    }
}

impl Chrome {
    pub fn area(&self, button: Button) -> Option<Rect> {
        self.buttons.iter().find(|e| e.1 == button).map(|e| e.0)
    }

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

    pub fn finish(&mut self, floor: Option<Rect>, panel: bool) {
        if panel {
            return;
        }
        if let Some(area) = floor {
            // The map draws the floor tooltip with the current selection mode.
            self.buttons.push((area, Button::Floor, String::new()));
        }
        if let Some(area) = self.focus.and_then(|b| self.area(b)) {
            self.paint.push(Paint::Rect {
                rect: area.expand(-0.5),
                radius: 4.,
                fill: None,
                stroke: Some(Stroke::new(ACTIVE, 1.5)),
            });
        } else {
            self.focus = None;
        }
    }

    pub fn hit(&self, p: Point) -> Option<Button> {
        self.buttons.iter().find(|e| e.0.contains(p)).map(|e| e.1)
    }

    pub fn render(
        &mut self,
        ui: &Value,
        hud: &Hud,
        size: Point,
        hover: Option<Point>,
        mut measure: impl FnMut(&str, Font) -> f64,
    ) {
        self.paint.clear();
        self.buttons.clear();
        self.tips.clear();
        self.grip = Rect::default();
        let s = &ui["settings"];
        let stage = stage(size, s);
        let width = size.x;
        if stage.y0 > 0. {
            self.paint
                .push(Paint::block(Rect::new(0., 0., width, 30.), 0., BAR));
            self.paint
                .push(Paint::block(Rect::new(0., 29., width, 30.), 0., 0x18ffffff));
            let btn_w = if width < 280. { 22. } else { 25. };
            let start = width - 5. - 7. * btn_w;
            let name = ui["bundle"]["name"].as_str().unwrap_or("Loading");
            let font = Font::new(12., 600);
            let pill = (measure(name, font) + 29.)
                .min((start - 21.).min(170.))
                .max(28.);
            let area = Rect::new(6., 4., 6. + pill, 26.);
            self.paint.push(Paint::Rect {
                rect: area,
                radius: 5.,
                fill: Some(0xff17262a),
                stroke: Some(Stroke::new(0x20ffffff, 1.)),
            });
            let display = clip(&mut measure, name, font, pill - 23.);
            self.paint.push(Paint::label(
                Rect::new(area.x0 + 4., 4., area.x1 - 14., 26.),
                display,
                font,
                TEXT,
                false,
            ));
            self.paint.push(Paint::line(
                vec![
                    Point::new(area.x1 - 13., 14.),
                    Point::new(area.x1 - 10., 17.),
                    Point::new(area.x1 - 7., 14.),
                ],
                Stroke::new(MUTED, 1.4),
            ));
            self.buttons.push((area, Button::Map, "Choose map".into()));
            self.grip = Rect::new(area.x1, 0., start, 30.);
            for (i, (button, tooltip)) in [
                (Button::Quests, "Quests"),
                (Button::Follow, "Keep the map centred on me"),
                (Button::Rotate, "Turn the map so the way I face is up"),
                (Button::Lock, "Lock for click-through"),
                (Button::Settings, "Settings"),
                (Button::Hide, "Hide the minimap"),
                (Button::Close, "Quit Tarkov Minimap"),
            ]
            .into_iter()
            .enumerate()
            {
                let at = Point::new(start + (i as f64 + 0.5) * btn_w, 15.);
                let area = Rect::at(at, btn_w, 24.);
                if hud.overview && matches!(button, Button::Follow | Button::Rotate) {
                    icon(&mut self.paint, button, at, 0x60889c9e);
                    continue;
                }
                let active = match button {
                    Button::Follow => s["follow"] == true,
                    Button::Rotate => s["rotate"] == true,
                    _ => false,
                };
                let over = hover.is_some_and(|p| area.contains(p));
                if over || active {
                    self.paint.push(Paint::block(
                        area,
                        5.,
                        if button == Button::Close {
                            0xffb3382c
                        } else if active {
                            0x2346d3c8
                        } else {
                            0x18ffffff
                        },
                    ));
                }
                icon(
                    &mut self.paint,
                    button,
                    at,
                    if active {
                        ACTIVE
                    } else if over {
                        TEXT
                    } else {
                        MUTED
                    },
                );
                if button == Button::Quests && hud.quest_count > 0 {
                    let text = hud.quest_count.min(99).to_string();
                    let badge = Rect::at(
                        at.offset(6., -7.),
                        if text.len() == 1 { 12. } else { 15. },
                        12.,
                    );
                    self.paint.push(Paint::block(badge, 6., 0xffffd23f));
                    self.paint.push(Paint::label(
                        badge,
                        text,
                        Font::new(9., 700),
                        0xff221b00,
                        false,
                    ));
                }
                let action = match button {
                    Button::Lock => "lock",
                    Button::Hide => "toggle",
                    _ => "",
                };
                let key = s["hotkeys"][action]
                    .as_str()
                    .filter(|_| ui["status"]["hotkeys"][action] == "ok");
                let title = match (button, key) {
                    (Button::Lock, Some(k)) => format!("{tooltip} ({k} unlocks)"),
                    (Button::Hide, Some(k)) => format!("{tooltip} ({k} shows it again)"),
                    (Button::Hide, None) => {
                        format!("{tooltip} (use the tray icon to show it again)")
                    }
                    _ => tooltip.to_string(),
                };
                self.buttons.push((area, button, title));
            }
        }
        if stage.y1 < size.y {
            let y = stage.y1;
            let font = Font::new(10.5, 500);
            self.paint
                .push(Paint::block(Rect::new(0., y, width, size.y), 0., BAR));
            self.paint.push(Paint::block(
                Rect::new(0., y, width, y + 1.),
                0.,
                0x18ffffff,
            ));
            let mut end = width - 7.;
            for (s, color, tip) in [
                (&hud.age, hud.age_color, &hud.status_tip),
                (&hud.friends, ACTIVE, &hud.friends_tip),
            ] {
                if s.is_empty() {
                    continue;
                }
                let display = clip(&mut measure, s, font, (end - 100.).max(20.));
                let w = measure(&display, font);
                self.tips
                    .push((Rect::new(end - w, y, end, size.y), tip.clone()));
                self.paint.push(Paint::label(
                    Rect::new(end - w, y, end, size.y),
                    display,
                    font,
                    color,
                    false,
                ));
                end -= w + 8.;
            }
            let w = measure(&hud.mode, font).min((end - 12.).max(0.));
            let mode = clip(&mut measure, &hud.mode, font, w);
            self.paint.push(Paint::label(
                Rect::new(7., y, 7. + w, size.y),
                mode,
                font,
                MUTED,
                false,
            ));
            if end > w + 19. {
                let left = 15. + w;
                let label = clip(&mut measure, &hud.exits, font, end - left);
                let r = Rect::new(left, y, left + measure(&label, font), size.y);
                self.paint.push(Paint::label(
                    r,
                    label,
                    font,
                    if hud.likely { 0xfff0a35e } else { TEXT },
                    false,
                ));
                if hud.side_choice {
                    self.buttons.push((r, Button::Side, hud.exits_tip.clone()));
                } else {
                    self.tips.push((r, hud.exits_tip.clone()));
                }
            }
        }
    }

    pub fn tooltip(&self, point: Point) -> Option<&str> {
        self.buttons
            .iter()
            .find(|e| e.0.contains(point))
            .map(|e| e.2.as_str())
            .or_else(|| {
                self.tips
                    .iter()
                    .find(|e| e.0.contains(point))
                    .map(|e| e.1.as_str())
            })
            .filter(|s| !s.is_empty())
    }
}

pub(super) fn notice(
    area: Rect,
    text: &str,
    top: bool,
    mut measure: impl FnMut(&str, Font) -> f64,
) -> Vec<Paint> {
    let font = Font::new(11.5, 600);
    let mut lines = Vec::new();
    for part in text.lines() {
        let mut line = String::new();
        for word in part.split_whitespace() {
            if !line.is_empty() && measure(&format!("{line} {word}"), font) > area.width() - 42. {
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
    lines.truncate(((area.height() - 36.) / 16.).max(1.) as usize);
    let w =
        (lines.iter().map(|s| measure(s, font)).fold(0., f64::max) + 22.).min(area.width() - 16.);
    let h = lines.len() as f64 * 16. + 12.;
    let y = if top { area.y0 + 6. } else { area.y1 - h - 10. };
    let x = area.center().x;
    let mut list = vec![Paint::Rect {
        rect: Rect::at(Point::new(x, y + h / 2.), w, h),
        radius: 7.,
        fill: Some(0xf8101b1e),
        stroke: Some(Stroke::new(0x526ba49d, 1.)),
    }];
    for (i, line) in lines.iter().enumerate() {
        let s = clip(&mut measure, line, font, w - 16.);
        list.push(Paint::label(
            Rect::at(Point::new(x, y + 14. + i as f64 * 16.), w, 16.),
            s,
            font,
            TEXT,
            false,
        ));
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_wraps_in_both_directions_and_skips_a_covered_floor_picker() {
        let mut chrome = Chrome::default();
        let floor = Rect::new(4., 40., 65., 65.);
        chrome
            .buttons
            .push((Rect::default(), Button::Map, "Map".into()));
        chrome.finish(Some(floor), true);
        assert!(chrome.hit(floor.center()).is_none());
        chrome.finish(Some(floor), false);
        chrome.tab(true);
        assert_eq!(chrome.focus, Some(Button::Floor));
        assert_eq!(chrome.tooltip(floor.center()), None);
        chrome.tab(false);
        assert_eq!(chrome.focus, Some(Button::Map));
        chrome.tab(true);
        assert_eq!(chrome.focus, Some(Button::Floor));
        chrome.buttons.clear();
        chrome.finish(None, false);
        assert_eq!(chrome.focus, None);
    }
}
