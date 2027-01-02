//! Immediate layout with a persistent interaction list. Text is measured by
//! the same DirectWrite callback used to paint it, including fallback fonts.
use super::*;
pub(super) use crate::layout::theme::{BASE, CARD, HOVER, INK, LINE, MUTED, ON, RAISE, TEXT};
use crate::layout::{Color, Stroke};

pub(super) const QUEST: Color = 0xffffd23f;
pub(super) const GOOD: Color = 0xff5fe08a;
pub(super) const BAD: Color = 0xffff7b6b;
pub(super) const AMBER: Color = 0xfff0a35e;

pub(super) const NORMAL: Font = Font::new(12., 400);
pub(super) const BOLD: Font = Font::new(12., 650);
pub(super) const SMALL: Font = Font::new(11., 400);
pub(super) const META: Font = Font::new(11., 650);
pub(super) const TITLE: Font = Font::new(13., 700);
pub(super) const LINE_H: f64 = 17.;
/// Of buttons, fields and rows.
pub(super) const CORNER: f64 = 7.;

#[derive(Debug)]
pub(super) struct Control {
    pub rect: Rect,
    pub visible: Option<Rect>,
    pub body: bool,
    pub op: Op,
    pub carets: Vec<(f64, usize)>,
}

impl Control {
    pub fn caret_at(&self, x: f64) -> usize {
        self.carets
            .iter()
            .min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()))
            .map_or(0, |(_, i)| *i)
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Scrollbar {
    pub viewport: Rect,
    pub thumb: Rect,
    pub track: Rect,
    pub offset: f64,
    pub max: f64,
}

#[derive(Default)]
pub(super) struct Page {
    pub frame: PanelFrame,
    pub controls: Vec<Control>,
    pub stale_choices: bool,
    pub scrollbar: Scrollbar,
    pub bounds: Rect,
}

#[derive(Debug)]
pub(super) struct Wrapped {
    font: Font,
    width: f64,
    lines: Vec<String>,
}

pub(super) struct Ui<'a> {
    pub model: &'a Panels,
    pub state: &'a Value,
    pub view: &'a MapView,
    pub now: i64,
    pub page: Page,
    pub stage: Rect,
    pub clip: Rect,
    pub x: f64,
    pub right: f64,
    pub y: f64,
    measure: &'a mut dyn FnMut(&str, Font) -> f64,
    wraps: &'a mut HashMap<String, Wrapped>,
    scroll: f64,
    pub body: bool,
    overlay: bool,
    tip: Option<String>,
}

pub(super) fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let r = Rect::new(
        a.x0.max(b.x0),
        a.y0.max(b.y0),
        a.x1.min(b.x1),
        a.y1.min(b.y1),
    );
    (r.width() > 0. && r.height() > 0.).then_some(r)
}

pub(super) fn box_at(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect::new(x, y, x + w, y + h)
}

impl<'a> Ui<'a> {
    pub fn render(
        model: &'a Panels,
        state: &'a Value,
        view: &'a MapView,
        size: Point,
        now: i64,
        measure: &'a mut dyn FnMut(&str, Font) -> f64,
        wraps: &'a mut HashMap<String, Wrapped>,
    ) -> Page {
        let stage = box_at(0., 0., size.x.max(0.), size.y.max(0.));
        let mut ui = Self {
            model,
            state,
            view,
            now,
            measure,
            wraps,
            stage,
            clip: stage,
            page: Page {
                bounds: stage,
                ..Default::default()
            },
            x: 8.,
            right: size.x - 12.,
            y: 0.,
            scroll: 0.,
            body: false,
            overlay: false,
            tip: None,
        };
        match model.open {
            Some(Panel::Map | Panel::Floor) => ui.map_menu(),
            Some(Panel::Settings | Panel::Quests) => {
                if view.size().x > stage.x1 {
                    // Beside the map, with its own outline.
                    ui.panel(stage, 14., BASE, LINE);
                } else {
                    ui.block(stage, 0., BASE);
                }
                ui.header();
                if model.open == Some(Panel::Settings) {
                    ui.start_body();
                    ui.settings();
                } else {
                    ui.quests();
                }
                ui.finish_body();
                if let Some(choices) = &model.dropdown {
                    // Control.ini or the raid can change the available choices
                    // while the list is open. Resolve its current anchor too.
                    let Some(anchor) = ui
                        .page
                        .controls
                        .iter()
                        .find(|c| matches!(&c.op, Op::Select(current) if current == choices))
                        .map(|source| source.rect)
                    else {
                        ui.page.stale_choices = true;
                        return ui.page;
                    };
                    ui.overlay = true;
                    ui.page.controls.clear();
                    ui.page.frame.hits.clear();
                    ui.page.frame.grip = None;
                    ui.tip = None;
                    ui.choices(choices, Some(anchor), "");
                }
            }
            None => (),
        }
        if now.saturating_sub(model.hover_since) >= 450 {
            if let (Some(tip), Some(at)) = (ui.tip.take(), model.hover) {
                ui.tooltip(at, &tip);
            }
        }
        ui.page
    }

    pub fn width(&self) -> f64 {
        self.right - self.x
    }

    /// Whether nothing stands above on the page.
    pub fn at_top(&self) -> bool {
        self.y + self.scroll - self.clip.y0 < 7.
    }

    pub fn row(&mut self, h: f64) -> Rect {
        let r = box_at(self.x, self.y, self.width(), h);
        self.y += h;
        r
    }

    pub fn start_body(&mut self) {
        self.start_scroll(
            Rect::new(0., self.y, self.stage.x1, self.stage.y1),
            self.model.scroll[self.model.page()],
        );
        self.y += 6.;
    }

    fn start_scroll(&mut self, viewport: Rect, offset: f64) {
        self.clip = viewport;
        self.body = true;
        self.scroll = offset;
        self.y = viewport.y0 - self.scroll;
    }

    fn finish_body(&mut self) {
        self.y += 7.;
        self.finish_scroll();
    }

    fn finish_scroll(&mut self) {
        let viewport = self.clip;
        let max = (self.y + self.scroll - viewport.y1).max(0.);
        self.body = false;
        self.clip = self.stage;
        let mut bar = Scrollbar {
            viewport,
            max,
            offset: self.scroll.clamp(0., max),
            ..Default::default()
        };
        if max > 0.5 && viewport.height() > 12. {
            let track = Rect::new(
                viewport.x1 - 10.,
                viewport.y0 + 2.,
                viewport.x1 - 1.,
                viewport.y1 - 2.,
            );
            let h = track.height();
            let thumb = (h * viewport.height() / (max + viewport.height()))
                .max(18.)
                .min(h);
            let top = track.y0 + (h - thumb) * bar.offset / max;
            bar.track = track;
            bar.thumb = box_at(track.x0, top, track.width(), thumb);
            let color = if self.hovered(track) {
                MUTED
            } else {
                0xff4a4e51
            };
            self.block(bar.thumb.expand(-2.), 2.5, color);
            self.page.frame.hits.push(PanelHit {
                rect: track,
                role: Role::Scrollbar,
                title: "Scroll".into(),
            });
        }
        self.page.scrollbar = bar;
    }

    pub fn hovered(&self, r: Rect) -> bool {
        (self.model.dropdown.is_none() || self.overlay)
            && self
                .model
                .hover
                .is_some_and(|p| self.clip.contains(p) && r.contains(p))
    }

    pub fn tip(&mut self, r: Rect, title: impl Into<String>) {
        if self.hovered(r) {
            self.tip = Some(title.into());
        }
    }

    fn tooltip(&mut self, at: Point, tip: &str) {
        if tip.is_empty() || self.stage.width() < 100. || self.stage.height() < 50. {
            return;
        }
        self.overlay = true;
        self.clip = self.stage;
        let w = (self.stage.width() - 12.).min(255.);
        let mut lines = self.wrap(tip, w - 16., SMALL);
        let max = ((self.stage.height() - 35.) / LINE_H).floor() as usize;
        if lines.len() > max {
            lines.truncate(max.saturating_sub(1));
            lines.push("…".into());
        }
        let h = lines.len() as f64 * LINE_H + 10.;
        let left = at.x.min(self.stage.width() - w - 5.).max(5.);
        let top = if at.y + 16. + h <= self.stage.height() - 4. {
            at.y + 16.
        } else {
            (at.y - 7. - h).max(4.)
        };
        self.panel(box_at(left, top, w, h), 8., CARD, 0xff4a4e51);
        self.lines(left + 8., top + 5., w - 16., &lines, SMALL, TEXT);
    }

    fn paint(&mut self) -> &mut Vec<Paint> {
        if self.overlay {
            &mut self.page.frame.overlay
        } else {
            &mut self.page.frame.paint
        }
    }

    pub fn block(&mut self, r: Rect, radius: f64, color: Color) {
        if let Some(rect) = intersect(r, self.clip) {
            self.paint()
                .push(Paint::block(rect, radius.min(rect.height() / 2.), color));
        }
    }

    pub fn panel(&mut self, r: Rect, radius: f64, fill: Color, stroke: Color) {
        if let Some(rect) = intersect(r, self.clip) {
            if rect.height() > 1. && rect.width() > 1. {
                self.paint().push(Paint::Rect {
                    rect: rect.expand(-0.5),
                    radius: radius.min(rect.height() / 2.),
                    fill: Some(fill),
                    stroke: Some(Stroke::new(stroke, 1.)),
                });
            }
        }
    }

    pub fn marker(&mut self, p: Point, radius: f64, color: Color) {
        if self.fits(Rect::at(p, radius * 2., radius * 2.)) {
            self.paint().push(Paint::Circle {
                center: p,
                radius,
                fill: Some(color),
                stroke: None,
            });
        }
    }

    pub fn path(&mut self, points: Vec<Point>, color: Color, width: f64) {
        let clip = self.clip.expand(-width / 2.);
        if points.iter().all(|p| clip.contains(*p)) {
            self.paint()
                .push(Paint::line(points, Stroke::new(color, width)));
        }
    }

    pub fn diamond(&mut self, p: Point, color: Color, hollow: bool) {
        if self.fits(Rect::at(p, 12., 12.)) {
            self.paint().push(Paint::polygon(
                vec![
                    p.offset(0., -5.),
                    p.offset(5., 0.),
                    p.offset(0., 5.),
                    p.offset(-5., 0.),
                ],
                (!hollow).then_some(color),
                Some(Stroke::new(color, 1.)),
            ));
        }
    }

    pub fn fits(&self, r: Rect) -> bool {
        r.y0 >= self.clip.y0 && r.y1 <= self.clip.y1 && r.x0 >= self.clip.x0 && r.x1 <= self.clip.x1
    }

    pub fn measure(&mut self, s: &str, font: Font) -> f64 {
        (self.measure)(s, font)
    }

    /// Find a UTF-8 boundary without assuming one glyph per byte, or that
    /// advances of neighbouring characters are additive (kerning, ligatures).
    fn prefix(&mut self, s: &str, w: f64, font: Font) -> usize {
        let mut lo = 0;
        let mut hi = s.len();
        while hi > lo {
            let mut end = (lo + hi).div_ceil(2);
            while !s.is_char_boundary(end) {
                end += 1;
            }
            if self.measure(&s[..end], font) <= w {
                lo = end;
            } else {
                hi = end - 1;
                while !s.is_char_boundary(hi) {
                    hi -= 1;
                }
            }
        }
        lo
    }

    pub fn wrap(&mut self, s: &str, w: f64, font: Font) -> Vec<String> {
        // A narrow Settings panel can have hundreds of lines of help.
        // Reusing breaks avoids continually evicting visible DirectWrite
        // layouts with the many intermediate prefixes of off-screen text.
        if let Some(saved) = self.wraps.get(s).filter(|e| e.font == font && e.width == w) {
            return saved.lines.clone();
        }
        let mut lines = Vec::new();
        for line in s.lines() {
            let mut rest = line.trim();
            while !rest.is_empty() {
                let split = self.line_end(rest, w, font);
                lines.push(rest[..split].trim_end().into());
                rest = rest[split..].trim_start();
            }
        }
        if s.len() < 2048 {
            if self.wraps.len() >= 512 {
                self.wraps.clear();
            }
            self.wraps.insert(
                s.into(),
                Wrapped {
                    font,
                    width: w,
                    lines: lines.clone(),
                },
            );
        }
        lines
    }

    fn line_end(&mut self, s: &str, w: f64, font: Font) -> usize {
        // Start near the likely word boundary, then verify every decision
        // against actual glyph advances. Paths and CJK text can lack spaces.
        let count = (w / (font.size * 0.5)) as usize;
        let mut end = s
            .char_indices()
            .nth(count)
            .and_then(|(i, _)| s[i..].find(char::is_whitespace).map(|pos| i + pos))
            .unwrap_or(s.len());
        if self.measure(&s[..end], font) > w {
            loop {
                let Some(prev) = s[..end].rfind(char::is_whitespace) else {
                    return self
                        .prefix(&s[..end], w, font)
                        .max(s.chars().next().unwrap().len_utf8());
                };
                end = s[..prev].trim_end().len();
                if self.measure(&s[..end], font) <= w {
                    return end;
                }
            }
        }
        while end < s.len() {
            let rest = s[end..].trim_start();
            let next = rest
                .find(char::is_whitespace)
                .map_or(s.len(), |i| s.len() - rest.len() + i);
            if self.measure(&s[..next], font) > w {
                break;
            }
            end = next;
        }
        end
    }

    /// Single-line labels. Only the visible rows pay for shaping. Suppress
    /// partly scrolled lines instead of letting DirectWrite overpaint the tabs.
    fn label(&mut self, r: Rect, s: &str, font: Font, color: Color, centered: bool) {
        let h = (font.size * 1.32).ceil();
        if s.is_empty() || r.width() <= 0. || !self.fits(Rect::at(r.center(), r.width(), h)) {
            return;
        }
        let clean;
        let s = if s.contains(['\r', '\n', '\t']) {
            clean = s.replace(['\r', '\n', '\t'], " ");
            clean.as_str()
        } else {
            s
        };
        let mut width = self.measure(s, font);
        let short;
        let label = if width > r.width() {
            let suffix = self.measure("…", font);
            if suffix > r.width() {
                return;
            }
            let mut end = self.prefix(s, r.width() - suffix, font);
            short = loop {
                let t = format!("{}…", s[..end].trim_end());
                width = self.measure(&t, font);
                if width <= r.width() || end == 0 {
                    break t;
                }
                end = s[..end].char_indices().next_back().unwrap().0;
            };
            self.tip(r, s);
            &short
        } else {
            s
        };
        let x = if centered {
            r.center().x
        } else {
            r.x0 + width / 2.
        };
        let rect = Rect::at(Point::new(x, r.center().y), width, h);
        self.paint()
            .push(Paint::label(rect, label, font, color, false));
    }

    pub fn left(&mut self, r: Rect, s: &str, font: Font, color: Color) {
        self.label(r, s, font, color, false);
    }

    pub fn center(&mut self, r: Rect, s: &str, font: Font, color: Color) {
        self.label(r, s, font, color, true);
    }

    pub fn lines(
        &mut self,
        x: f64,
        mut y: f64,
        w: f64,
        lines: &[String],
        font: Font,
        color: Color,
    ) {
        for line in lines {
            self.left(box_at(x, y, w, LINE_H), line, font, color);
            y += LINE_H;
        }
    }

    pub fn paragraph(&mut self, s: &str, font: Font, color: Color) -> Rect {
        let lines = self.wrap(s, self.width(), font);
        let r = self.row(lines.len() as f64 * LINE_H);
        self.lines(r.x0, r.y0, r.width(), &lines, font, color);
        r
    }

    pub fn note(&mut self, s: &str, color: Color) {
        self.y += 2.;
        self.paragraph(s, SMALL, color);
        self.y += 4.;
    }

    pub fn section(&mut self, label: &str) {
        self.y += 9.;
        let r = self.row(23.);
        self.left(r, &label.to_uppercase(), META, MUTED);
    }

    pub fn rule(&mut self) {
        let r = self.row(1.);
        self.block(r, 0., LINE);
    }

    pub fn hit(&mut self, r: Rect, title: &str, op: Op) {
        let visible = intersect(r, self.clip);
        if let Some(rect) = visible {
            self.page.frame.hits.push(PanelHit {
                rect,
                title: title.into(),
                role: op.role(),
            });
            if self.model.keyboard
                && (self.model.dropdown.is_none() || self.overlay)
                && self.model.focus == Some(self.page.controls.len())
                && rect.height() > 3.
            {
                self.paint().push(Paint::Rect {
                    rect: rect.expand(-0.7),
                    radius: CORNER.min(rect.height() * 0.28),
                    fill: None,
                    stroke: Some(Stroke::new(ON, 1.3)),
                });
            }
        }
        self.page.controls.push(Control {
            rect: r,
            visible,
            body: self.body,
            op,
            carets: Vec::new(),
        });
    }

    pub fn button(&mut self, r: Rect, label: &str, op: Op) {
        let fill = if self.hovered(r) { HOVER } else { RAISE };
        self.block(r, CORNER, fill);
        self.center(r.expand(-4.), label, BOLD, TEXT);
        self.hit(r, label, op);
    }

    pub fn chip(&mut self, r: Rect, label: &str, active: bool, op: Op) {
        let (bg, edge, fg) = if active {
            (ON, ON, INK)
        } else if self.hovered(r) {
            (RAISE, MUTED, TEXT)
        } else {
            (BASE, LINE, MUTED)
        };
        self.panel(r, r.height() / 2., bg, edge);
        self.center(r.expand(-4.), label, META, fg);
        self.hit(r, label, op);
    }

    pub fn checkbox(&mut self, center: Point, on: bool, color: Color) {
        let r = Rect::at(center, 14., 14.);
        if on {
            self.block(r, 3., color);
            self.path(
                vec![
                    center.offset(-4., 0.),
                    center.offset(-1., 3.),
                    center.offset(4., -3.),
                ],
                INK,
                1.8,
            );
        } else {
            self.panel(r, 3., BASE, MUTED);
        }
    }

    pub fn switch(&mut self, center: Point, on: bool, enabled: bool) {
        let color = match (enabled, on) {
            (false, _) => 0xff4a4e51,
            (_, true) => ON,
            _ => MUTED,
        };
        let track = Rect::at(center, 32., 18.);
        if on {
            self.block(track, 9., color);
            self.marker(center.offset(7., 0.), 6., INK);
        } else {
            self.panel(track, 9., BASE, color);
            self.marker(center.offset(-7., 0.), 5., color);
        }
    }

    pub fn select(&mut self, r: Rect, title: &str, choices: Vec<Choice>) {
        let s = choices
            .iter()
            .find(|c| c.on)
            .or_else(|| choices.first())
            .map_or("", |c| c.label.as_str());
        self.block(r, CORNER, if self.hovered(r) { HOVER } else { RAISE });
        self.left(
            box_at(r.x0 + 7., r.y0, r.width() - 25., r.height()),
            s,
            NORMAL,
            TEXT,
        );
        let p = Point::new(r.x1 - 10., r.center().y);
        self.path(
            vec![p.offset(-3., -1.), p.offset(0., 2.), p.offset(3., -1.)],
            MUTED,
            1.4,
        );
        self.hit(r, title, Op::Select(choices));
    }

    pub fn select_row(&mut self, label: &str, choices: Vec<Choice>) {
        let current = choices
            .iter()
            .find(|c| c.on)
            .map_or("", |c| c.label.as_str());
        let w = (self.measure(current, NORMAL) + 32.)
            .clamp(96., 160.)
            .min(self.width());
        let mut x = self.right - w;
        if x - self.x < 93. {
            self.paragraph(label, NORMAL, TEXT);
            self.y += 3.;
            x = self.x;
        } else {
            let lines = self.wrap(label, x - self.x - 7., NORMAL);
            let h = (lines.len() as f64 * LINE_H).max(25.);
            self.lines(
                self.x,
                self.y + 3. + (h - lines.len() as f64 * LINE_H) / 2.,
                x - self.x - 7.,
                &lines,
                NORMAL,
                TEXT,
            );
            self.y += (h - 25.) / 2. + 3.;
            self.select(box_at(x, self.y, self.right - x, 25.), label, choices);
            self.y += (h + 25.) / 2. + 3.;
            return;
        }
        self.select(box_at(x, self.y, self.right - x, 25.), label, choices);
        self.y += 30.;
    }

    pub fn input(&mut self, r: Rect, label: &str, field: Field, current: &str, placeholder: &str) {
        let edit = self.model.editor.as_ref().filter(|e| e.field == field);
        let s = edit.map_or(current, |e| e.value.as_str());
        let invalid = edit.is_some_and(|e| !e.valid());
        let stroke = if invalid {
            BAD
        } else if edit.is_some() {
            ON
        } else {
            LINE
        };
        self.panel(r, CORNER, RAISE, stroke);
        let line = r.expand(-6.);
        let mut carets = vec![];
        if r.overlaps(self.clip) {
            let caret = edit.map_or(0, |e| e.caret);
            let mut start = 0;
            let w = (line.width() - 2.).max(1.);
            if self.measure(&s[..caret], NORMAL) > w {
                // A long paste should not shape every possible suffix.
                let mut end = caret;
                while start < end {
                    let mut mid = (start + end) / 2;
                    while !s.is_char_boundary(mid) {
                        mid -= 1;
                    }
                    if self.measure(&s[mid..caret], NORMAL) <= w {
                        end = mid;
                    } else {
                        start = mid + s[mid..].chars().next().unwrap().len_utf8();
                    }
                }
            }
            let end = start + self.prefix(&s[start..], w, NORMAL);
            for i in s[start..end]
                .char_indices()
                .map(|(i, _)| start + i)
                .chain([end])
            {
                let x = line.x0 + self.measure(&s[start..i], NORMAL);
                carets.push((x, i));
            }
            if let Some(editor) = edit {
                let x = |index: usize| {
                    carets
                        .iter()
                        .find(|(_, i)| *i >= index)
                        .or_else(|| carets.last())
                        .map_or(line.x0, |&(x, _)| x)
                };
                let (a, b) = (x(editor.anchor), x(editor.caret));
                self.block(
                    box_at(a.min(b), r.y0 + 4., (a - b).abs(), r.height() - 8.),
                    1.,
                    0xff565b5e,
                );
                self.block(box_at(b, r.y0 + 4., 1., r.height() - 8.), 0., TEXT);
            }
            if s.is_empty() {
                self.left(line, placeholder, SMALL, MUTED);
            } else {
                self.left(
                    line,
                    &s[start..end],
                    NORMAL,
                    if invalid { BAD } else { TEXT },
                );
            }
        }
        self.hit(r, label, Op::Input(field, current.into()));
        self.page.controls.last_mut().unwrap().carets = carets;
    }

    fn settings_tabs(&mut self) {
        let w = self.stage.width();
        let (font, padding) = if w <= 300. { (META, 9.) } else { (BOLD, 16.) };
        let mut x = 5.;
        for tab in SettingsTab::ALL {
            let label = tab.label();
            let width = (self.measure(label, font) + padding).min(w - 38.);
            if x + width > w - 33. {
                self.y += 29.;
                x = 5.;
            }
            let r = box_at(x, self.y + 5., width, 27.);
            let selected = self.model.settings_tab == tab;
            let color = if selected {
                self.block(r, CORNER, RAISE);
                TEXT
            } else if self.hovered(r) {
                TEXT
            } else {
                MUTED
            };
            self.center(r.expand(-2.), label, font, color);
            self.hit(r, label, Op::SettingsTab(tab));
            x = r.x1 + 2.;
        }
        self.grip(x);
    }

    /// What is left between the tabs and the cross moves the window.
    fn grip(&mut self, left: f64) {
        let area = Rect::new(left, 0., self.stage.width() - 33., 36.);
        if self.y == 0. && area.width() > 0. && !self.overlay {
            self.page.frame.grip = Some(area);
        }
    }

    fn header(&mut self) {
        let w = self.stage.width();
        let close = box_at(w - 32., 5., 27., 27.);
        if self.model.open == Some(Panel::Settings) {
            self.settings_tabs();
        } else {
            let count = quests::active_count(self.state);
            let names = if w >= 315. {
                [
                    if count == 0 {
                        "This map".into()
                    } else {
                        format!("This map  {count}")
                    },
                    "All quests".into(),
                    "Route".into(),
                    "Exits".into(),
                ]
            } else {
                [
                    if count == 0 {
                        "Map".into()
                    } else {
                        format!("Map {count}")
                    },
                    "All".into(),
                    "Route".into(),
                    "Exits".into(),
                ]
            };
            let widths = names.each_ref().map(|s| self.measure(s, BOLD) + 18.);
            let scale = ((w - 45.) / widths.iter().sum::<f64>()).min(1.);
            let mut x = 5.;
            for (i, tab) in Tab::ALL.into_iter().enumerate() {
                let r = box_at(x, 5., widths[i] * scale, 27.);
                let selected = self.model.tab == tab;
                if selected {
                    self.block(r, CORNER, RAISE);
                }
                let font = if scale < 0.8 { META } else { BOLD };
                self.center(
                    r.expand(-2.),
                    &names[i],
                    font,
                    if selected || self.hovered(r) {
                        TEXT
                    } else {
                        MUTED
                    },
                );
                self.hit(
                    r,
                    ["This map", "All quests", "Route", "Exits"][i],
                    Op::Tab(tab),
                );
                x = r.x1 + 2.;
            }
            self.grip(x);
        }
        if self.hovered(close) {
            self.block(close, CORNER, RAISE);
        }
        let p = close.center();
        for sign in [1., -1.] {
            self.path(
                vec![p.offset(-4., -4. * sign), p.offset(4., 4. * sign)],
                MUTED,
                1.5,
            );
        }
        self.hit(close, "Close", Op::Close);
        self.y += 37.;
        self.block(box_at(0., self.y, w, 1.), 0., LINE);
        self.y += 1.;
    }

    /// The map that the game loads, by name.
    pub fn detected_map(&self) -> &str {
        match text(&self.state["map"]["detectedKey"]) {
            "" => "no raid yet",
            key => map_name(self.state, key),
        }
    }

    pub fn map_choices(&self, follow: String) -> Vec<Choice> {
        let map = &self.state["map"];
        let mut entries = vec![Choice::new(
            follow,
            map["auto"] == true,
            Action::Command("selectMap", json!([null])),
        )];
        entries.extend(array(&self.state["maps"]).iter().map(|m| {
            Choice::new(
                text(&m["name"]),
                map["auto"] != true && m["key"] == map["key"],
                Action::Command("selectMap", json!([m["key"]])),
            )
        }));
        entries
    }

    fn map_menu(&mut self) {
        let mut entries = vec![];
        let mut note = String::new();
        if self.model.open != Some(Panel::Floor) {
            note.push_str(self.detected_map());
            entries = self.map_choices("Follow the game".into());
        } else {
            let camera = self.view.camera();
            let auto = camera.is_none_or(|c| c.auto_floor);
            let floor = camera.map_or(-1, |c| c.floor);
            entries.push(Choice::new(
                "Follow my height",
                auto,
                Action::Command("setFloor", json!([-1, true])),
            ));
            let base = self.view.floor_name(-1);
            entries.push(Choice::new(
                if base.is_empty() { "Ground" } else { base },
                !auto && floor == -1,
                Action::Command("setFloor", json!([-1, false])),
            ));
            for (i, layer) in array(&self.state["bundle"]["def"]["layers"])
                .iter()
                .enumerate()
            {
                entries.push(Choice::new(
                    text(&layer["name"]),
                    !auto && floor == i as i32,
                    Action::Command("setFloor", json!([i, false])),
                ));
            }
        }
        self.choices(&entries, None, &note);
    }

    fn choices(&mut self, entries: &[Choice], anchor: Option<Rect>, note: &str) {
        let margin = 4.;
        let mut width = anchor.map_or(160., |r| r.width().max(150.));
        for option in entries {
            width = width.max(self.measure(&option.label, BOLD) + 47.);
        }
        width = width.min(self.stage.width() - margin * 2.).min(380.);
        let label_w = width - 41.;
        let lines: Vec<_> = entries
            .iter()
            .map(|entry| self.wrap(&entry.label, label_w, BOLD))
            .collect();
        let note_h = if note.is_empty() { 0. } else { 16. };
        let divider = if anchor.is_none() { 6. } else { 0. };
        let mut total = note_h + divider + 8.;
        let mut selected_top = 0.;
        for (i, line) in lines.iter().enumerate() {
            if entries[i].on {
                selected_top = if i == 0 { 0. } else { total - 8. };
            }
            total += line.len().max(1) as f64 * LINE_H + 9.;
        }
        let height = total.min(self.stage.height() - margin * 2.);
        let max_top = (self.stage.height() - height - margin).max(margin);
        let (left, top) = if let Some(a) = anchor {
            let top = if a.y1 + 3. <= max_top {
                a.y1 + 3.
            } else {
                a.y0 - 3. - height
            };
            let max_left = (self.stage.width() - width - margin).max(margin);
            (a.x0.clamp(margin, max_left), top.clamp(margin, max_top))
        } else {
            (
                margin,
                if self.model.open == Some(Panel::Floor) {
                    max_top
                } else {
                    margin
                },
            )
        };
        let menu = box_at(left, top, width, height);
        if anchor.is_none() {
            self.page.bounds = menu;
        }
        self.panel(menu, 10., CARD, 0xff4a4e51);
        let offset = if self.model.controls.is_empty() {
            (selected_top - height / 2. + 13.).clamp(0., (total - height).max(0.))
        } else {
            self.model.menu_scroll
        };
        self.start_scroll(menu.expand(-4.), offset);
        self.x = left + 4.;
        self.right = menu.x1 - 14.;
        for (i, entry) in entries.iter().enumerate() {
            let r = self
                .row(lines[i].len().max(1) as f64 * LINE_H + 9. + if i == 0 { note_h } else { 0. });
            if self.hovered(r) {
                self.block(r, CORNER, HOVER);
            }
            if entry.on {
                self.marker(Point::new(r.x0 + 8., r.y0 + 13.), 3., ON);
            }
            let color = if entry.on || self.hovered(r) {
                TEXT
            } else {
                MUTED
            };
            self.lines(r.x0 + 17., r.y0 + 4., label_w, &lines[i], BOLD, color);
            if i == 0 && !note.is_empty() {
                self.left(
                    box_at(r.x0 + 17., r.y1 - 20., label_w, note_h),
                    note,
                    SMALL,
                    MUTED,
                );
            }
            self.hit(r, &entry.label, Op::Run(entry.action.clone()));
            if i == 0 && divider > 0. {
                self.block(box_at(r.x0, r.y1 + 2., r.width(), 1.), 0., LINE);
                self.y += divider;
            }
        }
        self.finish_scroll();
    }
}
