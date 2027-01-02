//! The buttons and the status that float over the map. Their places are worked
//! out before any label, so that nothing lands underneath. The window paints
//! them and handles the clicks.
use super::hud::ellipsize;
use super::paint::Measure;
use super::{Font, Hud, MapView, Point, Rect};
use serde::Serialize;

pub(super) const MARGIN: f64 = 6.;
const INSET: f64 = 2.;
const GAP: f64 = 4.;

/// A window on a second screen rather than an overlay. It has room for larger
/// buttons, and for a panel beside the map.
pub fn roomy(window: Point) -> bool {
    window.x >= 760. && window.y >= 420.
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Sizes {
    pub button: f64,
    pub icon: f64,
    pub text: f64,
}

impl Sizes {
    pub fn of(window: Point) -> Self {
        let [button, icon, text] = if roomy(window) {
            [34., 19., 13.]
        } else if window.x < 300. {
            [24., 15., 11.5]
        } else {
            [28., 16., 12.]
        };
        Self { button, icon, text }
    }

    /// Below the groups at the top.
    pub fn top(self) -> f64 {
        MARGIN + self.button + 2. * INSET + GAP
    }

    /// Above the status at the bottom, measured from there.
    pub fn bottom(self) -> f64 {
        MARGIN + self.button + GAP
    }

    /// Beside the buttons at the lower right, measured from there.
    pub fn side(self) -> f64 {
        MARGIN + self.button + 2. * INSET + GAP
    }

    /// Beside the button with the number of quests, measured from the right.
    pub(super) fn quests(self, hud: &Hud, measure: &mut Measure<'_>) -> f64 {
        let space = if self.tight() { 12. } else { 18. };
        let wide = match count(hud).as_str() {
            "" => 0.,
            n => measure(n, self.title()) + self.icon + space,
        };
        self.side() + (wide - self.button).max(0.)
    }

    /// The smallest windows have no room to spare.
    pub fn tight(self) -> bool {
        self.button < 28.
    }

    pub fn title(self) -> Font {
        Font::new(self.text + 1., 650)
    }

    pub fn status(self) -> Font {
        Font::new(self.text - 0.5, 600)
    }
}

fn count(hud: &Hud) -> String {
    match hud.quest_count {
        0 => String::new(),
        n => n.min(99).to_string(),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Control {
    Map,
    Clock,
    Handle,
    Lock,
    Hide,
    Close,
    Quests,
    Settings,
    Rotate,
    Follow,
    Floor,
    Side,
    Friends,
    Age,
}

#[derive(Clone, Debug, Serialize)]
pub struct Part {
    pub control: Control,
    pub rect: Rect,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Controls {
    pub sizes: Sizes,
    /// Each group shares one background.
    pub groups: Vec<Rect>,
    pub parts: Vec<Part>,
}

impl Controls {
    /// The bar that shows where to grab the window.
    pub fn bar(&self) -> Option<Rect> {
        let handle = self.parts.iter().find(|p| p.control == Control::Handle)?;
        let width = (handle.rect.width() - 8.).min(30.);
        let middle = handle.rect.center().x;
        (width > 0.).then(|| Rect::at(Point::new(middle, MARGIN + 5.), width, 10.))
    }

    /// Whether they keep the pointer from the map at this point.
    pub fn cover(&self, p: Point) -> bool {
        self.groups.iter().any(|g| g.contains(p))
            || self
                .parts
                .iter()
                .any(|part| part.control == Control::Handle && part.rect.contains(p))
    }

    fn part(&mut self, control: Control, rect: Rect, text: impl Into<String>) {
        self.parts.push(Part {
            control,
            rect,
            text: text.into(),
        });
    }

    /// `corner` is where something else begins at the bottom right.
    pub(super) fn place(
        view: &MapView,
        hud: &Hud,
        mut corner: f64,
        measure: &mut Measure<'_>,
    ) -> Self {
        let mut c = Self {
            sizes: Sizes::of(view.size),
            ..Default::default()
        };
        if view.opts.mini || view.opts.compact || view.covered() {
            return c;
        }
        let end = view.open_width();
        if !view.opts.locked {
            let beside = end < view.size.x;
            c.top(end, beside, hud, measure);
            if !beside {
                corner = c.right(hud, view.viewport(), measure);
            }
        }
        let status = Rect::new(MARGIN, 0., corner.min(end) - MARGIN, view.viewport().y);
        c.status(status, view, hud, measure);
        c
    }

    fn top(&mut self, end: f64, beside: bool, hud: &Hud, measure: &mut Measure<'_>) {
        let b = self.sizes.button;
        let (y0, y1) = (MARGIN, MARGIN + b + 2. * INSET);
        let right = if beside {
            end
        } else {
            end - MARGIN - 3. * b - 2. * INSET
        };
        let font = self.sizes.title();
        let time = if hud.clock.is_empty() {
            0.
        } else {
            measure(&hud.clock, font) + 12.
        };
        // The arrow and the space around the name.
        let extra = if self.sizes.tight() { 29. } else { 38. };
        let handle = if self.sizes.tight() { 28. } else { 40. };
        let most = right - handle - MARGIN - 2. * INSET - time - extra;
        let name = ellipsize(&hud.map, most.max(8.), font, measure);
        let inner = |x0: f64, x1: f64| Rect::new(x0, y0 + INSET, x1, y1 - INSET);
        let mut x = MARGIN + INSET;
        let width = measure(&name, font) + extra;
        self.part(Control::Map, inner(x, x + width), name);
        x += width;
        if time > 0. {
            self.part(Control::Clock, inner(x, x + time), hud.clock.clone());
            x += time;
        }
        x += INSET;
        self.groups.push(Rect::new(MARGIN, y0, x, y1));
        // The whole space up to the next group moves the window.
        self.part(Control::Handle, Rect::new(x, 0., right, y1), "");
        if beside {
            return;
        }
        self.groups.push(Rect::new(right, y0, end - MARGIN, y1));
        let mut x = right + INSET;
        for control in [Control::Lock, Control::Hide, Control::Close] {
            self.part(control, inner(x, x + b), "");
            x += b;
        }
    }

    /// What opens a panel below the window buttons, and how the map moves in
    /// the lower corner. Returns where the latter begins.
    fn right(&mut self, hud: &Hud, view: Point, measure: &mut Measure<'_>) -> f64 {
        let b = self.sizes.button;
        let count = count(hud);
        let wide = self.sizes.quests(hud, measure) - MARGIN - 2. * INSET - GAP;
        let height = 2. * b + 1. + 2. * INSET;
        let mut left = 0.;
        for (top, width, controls) in [
            (self.sizes.top(), wide, [Control::Quests, Control::Settings]),
            (
                view.y - MARGIN - height,
                b,
                [Control::Rotate, Control::Follow],
            ),
        ] {
            let x1 = view.x - MARGIN;
            left = x1 - width - 2. * INSET;
            self.groups.push(Rect::new(left, top, x1, top + height));
            for (i, control) in controls.into_iter().enumerate() {
                let y = top + INSET + i as f64 * (b + 1.);
                let text = if control == Control::Quests {
                    count.as_str()
                } else {
                    ""
                };
                self.part(control, Rect::new(left + INSET, y, x1 - INSET, y + b), text);
            }
        }
        left
    }

    /// The floor, the spawn side, the friends and the age of the last fix. A
    /// long side gives way first, then the name of the floor, then the friends.
    fn status(&mut self, area: Rect, view: &MapView, hud: &Hud, measure: &mut Measure<'_>) {
        const PAD: f64 = 9.;
        let Sizes {
            button: b, icon, ..
        } = self.sizes;
        let font = self.sizes.status();
        let floors = view.map.as_ref().is_some_and(|m| m.has_floors());
        let side = match (hud.exits.as_str(), hud.mode.as_str()) {
            ("", mode) => mode.to_owned(),
            (exits, mode) if roomy(view.size) && !mode.is_empty() => format!("{mode} · {exits}"),
            (exits, _) => exits.to_owned(),
        };
        let arrow = if hud.side_choice && !view.opts.locked {
            16.
        } else {
            0.
        };
        let age = if roomy(view.size) {
            hud.age.as_str()
        } else {
            hud.age.trim_end_matches(" ago")
        };
        let mut wide = |s: &str, extra: f64| {
            if s.is_empty() {
                0.
            } else {
                measure(s, font) + 2. * PAD + extra
            }
        };
        let side_w = wide(&side, arrow);
        // Enough for the character.
        let least = side_w.min(30. + 2. * PAD + arrow);
        let age_w = wide(age, 11.);
        let friends_w = wide(&hud.friends, 0.);
        let bare = if floors { icon + 2. * PAD } else { 0. };
        let floor_w = if floors {
            wide(&hud.floor_name, icon + 6.).min(area.width() * 0.46)
        } else {
            0.
        };
        let options = [
            (floor_w, friends_w),
            (bare, friends_w),
            (floor_w, 0.),
            (bare, 0.),
        ];
        let (floor_w, friends_w) = options
            .into_iter()
            .find(|(floor, friends)| floor + friends + age_w + least <= area.width())
            .unwrap_or((bare, 0.));
        let side_w = side_w
            .min(area.width() - floor_w - friends_w - age_w)
            .max(0.);
        let named = if floor_w > bare {
            let room = floor_w - bare - 6.;
            ellipsize(&hud.floor_name, room, font, measure)
        } else {
            String::new()
        };
        let mut side = ellipsize(&side, side_w - 2. * PAD - arrow, font, measure);
        // A cut right after the dot leaves nothing to hint at.
        if let Some(kept) = side
            .strip_suffix('…')
            .and_then(|s| s.trim_end().strip_suffix('·'))
        {
            side = kept.trim_end().to_owned();
        }
        let side_w = side_w.min(measure(&side, font) + 2. * PAD + arrow);
        let (y0, y1) = (area.y1 - MARGIN - b, area.y1 - MARGIN);
        let mut x = area.x0;
        for (control, width, text) in [
            (Control::Floor, floor_w, named),
            (Control::Side, side_w, side),
            (Control::Friends, friends_w, hud.friends.clone()),
            (Control::Age, age_w, age.to_owned()),
        ] {
            if width > 0. && (control == Control::Floor || !text.is_empty()) {
                self.part(control, Rect::new(x, y0, x + width, y1), text);
                x += width;
            }
        }
        if x > area.x0 {
            self.groups.push(Rect::new(area.x0, y0, x, y1));
        }
    }
}
