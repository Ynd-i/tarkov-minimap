//! Pointer and keyboard actions, including editing a draft without rewriting
//! the shared settings snapshot on every character.
use super::*;

#[derive(Debug)]
pub(super) enum Drag {
    Scroll(f64),
    Opacity(Rect, u8),
    Selection,
}

#[derive(Debug)]
pub(super) struct Editor {
    pub field: Field,
    pub value: String,
    pub anchor: usize,
    pub caret: usize,
    original: String,
}

impl Editor {
    fn new(field: Field, value: String) -> Self {
        let caret = value.len();
        Self {
            field,
            original: value.clone(),
            value,
            anchor: 0,
            caret,
        }
    }

    pub fn valid(&self) -> bool {
        !matches!(self.field, Field::Seconds { .. })
            || self.value.is_empty()
            || self
                .value
                .parse::<u16>()
                .is_ok_and(|s| (1..=600).contains(&s))
    }

    fn range(&self) -> std::ops::Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn insert(&mut self, s: &str) {
        let range = self.range();
        let limit: usize = match self.field {
            Field::Name => 16, // HTML maxlength counts UTF-16 code units.
            Field::Code => 128,
            Field::Search => 512,
            Field::Seconds { .. } => 16,
        };
        let used =
            self.value.encode_utf16().count() - self.value[range.clone()].encode_utf16().count();
        let mut available = limit.saturating_sub(used);
        let mut replacement = String::new();
        for ch in s.chars().filter(|c| !c.is_control()) {
            if matches!(self.field, Field::Seconds { .. }) && !ch.is_ascii_digit() {
                return;
            }
            if ch.len_utf16() > available {
                break;
            }
            replacement.push(ch);
            available -= ch.len_utf16();
        }
        if !s.is_empty() && replacement.is_empty() {
            return;
        }
        self.caret = range.start + replacement.len();
        self.anchor = self.caret;
        self.value.replace_range(range, &replacement);
    }

    fn step(&self, left: bool, word: bool) -> usize {
        let mut i = self.caret;
        let mut in_word = false;
        loop {
            let ch = if left {
                self.value[..i].chars().next_back()
            } else {
                self.value[i..].chars().next()
            };
            let Some(ch) = ch else { break };
            if in_word && ch.is_whitespace() {
                break;
            }
            if left {
                i -= ch.len_utf8();
            } else {
                i += ch.len_utf8();
            }
            if !word {
                break;
            }
            in_word |= !ch.is_whitespace();
        }
        i
    }

    fn key(&mut self, code: &str, ctrl: bool, shift: bool) -> Vec<Action> {
        let range = self.range();
        match code {
            "KeyA" if ctrl => {
                self.anchor = 0;
                self.caret = self.value.len();
            }
            "KeyV" if ctrl => return vec![Action::Paste],
            "KeyC" | "KeyX" if ctrl && !range.is_empty() => {
                let copied = self.value[range].to_owned();
                if code == "KeyX" {
                    self.insert("");
                }
                return vec![Action::Copy(copied)];
            }
            "Home" | "End" | "ArrowLeft" | "ArrowRight" => {
                self.caret = match code {
                    "Home" => 0,
                    "End" => self.value.len(),
                    "ArrowLeft" if !shift && !range.is_empty() => range.start,
                    "ArrowRight" if !shift && !range.is_empty() => range.end,
                    _ => self.step(code == "ArrowLeft", ctrl),
                };
                if !shift {
                    self.anchor = self.caret;
                }
            }
            "Backspace" | "Delete" => {
                if range.is_empty() {
                    self.anchor = self.step(code == "Backspace", ctrl);
                }
                self.insert("");
            }
            "ArrowUp" | "ArrowDown" if matches!(self.field, Field::Seconds { .. }) => {
                let current = self.value.parse::<i32>().unwrap_or(0).clamp(0, 600);
                self.value = (current + if code == "ArrowUp" { 1 } else { -1 })
                    .clamp(1, 600)
                    .to_string();
                self.anchor = 0;
                self.caret = self.value.len();
            }
            _ => (),
        }
        Vec::new()
    }
}

impl Panels {
    /// Call for direct text entry and clipboard paste. Hotkey recording is
    /// handled by key() only, keeping it independent of the keyboard layout.
    pub fn input(&mut self, text: &str) {
        if let Some(editor) = &mut self.editor {
            editor.insert(text);
            if editor.field == Field::Search {
                self.scroll[Tab::All as usize] = 0.;
            }
        }
    }

    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    /// Text entry, shortcut recording and pickers own any + or - key.
    pub fn allows_map_zoom(&self) -> bool {
        self.editor.is_none()
            && self.hotkey.is_none()
            && self.dropdown.is_none()
            && !matches!(
                self.focus.and_then(|i| self.controls.get(i)).map(|c| &c.op),
                Some(Op::Input(..) | Op::Select(_))
            )
    }

    pub(crate) fn blur(&mut self) -> Vec<Action> {
        self.hotkey = None;
        let Some(editor) = self.editor.take() else {
            return Vec::new();
        };
        if !editor.valid() || editor.original == editor.value {
            return Vec::new();
        }
        match editor.field {
            Field::Search => self.search = editor.value,
            Field::Code => self.code = editor.value,
            Field::Name => return vec![Action::Command("party", json!(["name", editor.value]))],
            Field::Seconds { mode, id } => {
                let seconds = editor.value.parse::<u16>().unwrap_or(0);
                return vec![Action::Command("plantTime", json!([id, seconds, mode]))];
            }
        }
        Vec::new()
    }

    fn dismiss_dropdown(&mut self) {
        if let Some(choices) = self.dropdown.take() {
            self.reset_focus();
            self.restore_focus = Some(Op::Select(choices));
            self.menu_scroll = 0.;
        }
    }

    fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.reset_focus();
    }

    fn set_settings_tab(&mut self, tab: SettingsTab) {
        if self.settings_tab != tab {
            self.settings_tab = tab;
            *self.offset() = 0.;
            self.reset_focus();
        }
        self.focus = Some(tab as usize);
    }

    fn plan_page(&mut self, segment: Segment) {
        self.plan.segment = segment;
        self.plan.selected = None;
        self.scroll[Tab::Plan as usize] = 0.;
        self.reset_focus();
    }

    fn activate(&mut self, index: usize, pointer: Option<Point>) -> Vec<Action> {
        let Some(control) = self.controls.get(index) else {
            return Vec::new();
        };
        let op = control.op.clone();
        let rect = control.rect;
        let caret = pointer.map(|p| control.caret_at(p.x));
        self.focus = Some(index);
        if let Op::Input(field, value) = op {
            let mut effects = vec![];
            if !self.editor.as_ref().is_some_and(|e| e.field == field) {
                effects = self.blur();
                self.editor = Some(Editor::new(field, value));
            }
            if let (Some(editor), Some(i)) = (self.editor.as_mut(), caret) {
                if i <= editor.value.len() && editor.value.is_char_boundary(i) {
                    editor.caret = i;
                    editor.anchor = i;
                }
                self.drag = Some(Drag::Selection);
            }
            return effects;
        }
        let mut effects = self.blur();
        match op {
            Op::Input(..) => unreachable!(),
            Op::Run(action) => {
                let close = matches!(self.open, Some(Panel::Map | Panel::Floor))
                    || matches!(
                        &action,
                        Action::Command("navigate" | "windowAction" | "fit", _)
                    )
                    || (self.open == Some(Panel::Quests)
                        && self.dropdown.is_none()
                        && matches!(&action, Action::Command("selectMap", _)));
                self.dismiss_dropdown();
                if close {
                    effects.extend(self.close());
                }
                effects.push(action);
            }
            Op::Tab(tab) => self.set_tab(tab),
            Op::SettingsTab(tab) => self.set_settings_tab(tab),
            Op::Group(name) => {
                if !self.toggled_groups.remove(name) {
                    self.toggled_groups.insert(name);
                }
            }
            Op::Help(name) => {
                if !self.explained.remove(name) {
                    self.explained.insert(name);
                }
            }
            Op::Close => effects.extend(self.close()),
            Op::Select(choices) => {
                let selected = choices.iter().position(|c| c.on);
                self.dropdown = Some(choices);
                self.reset_focus();
                self.focus = selected;
                self.menu_scroll = 0.;
            }
            Op::Hotkey(key) => self.hotkey = Some(key),
            Op::Opacity(value) => {
                if let Some(p) = pointer {
                    self.drag = Some(Drag::Opacity(rect, value));
                    effects.extend(self.drag(p));
                }
            }
            Op::Join => effects.push(Action::Command("party", json!(["join", self.code]))),
            Op::QuestActive(id, active) => {
                effects.push(Action::Command("questActive", json!([id, active])))
            }
            Op::Others => self.show_others = !self.show_others,
            Op::ActiveOnly | Op::MapOnly => {
                if matches!(op, Op::ActiveOnly) {
                    self.only_active = !self.only_active;
                } else {
                    self.only_map = !self.only_map;
                }
                self.scroll[Tab::All as usize] = 0.;
            }
            Op::PlanMap(key) => {
                let live = self.plan.live.as_ref() == Some(&key);
                self.plan.key = Some(key);
                self.plan_page(if live {
                    Segment::Steps
                } else {
                    Segment::Quests
                });
            }
            Op::PlanBack => {
                self.plan.key = None;
                self.plan_page(Segment::Quests);
            }
            Op::Segment(segment) => self.plan_page(segment),
            Op::Preview(id) => {
                let select = self.plan.selected.as_ref() != Some(&id);
                self.plan.selected = select.then_some(id);
                if select {
                    // Align the newly expanded card with the preview, even
                    // when it was the last partly-visible row.
                    let d = rect.y0 - self.scrollbar.viewport.y0 - 8.;
                    self.scroll[Tab::Plan as usize] = (self.scroll[Tab::Plan as usize] + d).max(0.);
                }
            }
        }
        effects
    }

    /// Left button down. Continue drag events until capture is released.
    pub fn click(&mut self, p: Point) -> Vec<Action> {
        self.keyboard = false;
        self.drag = None;
        if self.open.is_none() {
            return vec![];
        }
        let bar = self.scrollbar;
        if bar.max > 0. && bar.track.contains(p) {
            if bar.thumb.contains(p) {
                self.drag = Some(Drag::Scroll(p.y - bar.thumb.y0));
            } else {
                self.wheel(
                    if p.y < bar.thumb.y0 {
                        -bar.viewport.height()
                    } else {
                        bar.viewport.height()
                    } * 0.9,
                );
            }
            return vec![];
        }
        if let Some(i) = self
            .controls
            .iter()
            .rposition(|c| c.visible.is_some_and(|r| r.contains(p)))
        {
            return self.activate(i, Some(p));
        }
        if self.dropdown.is_some() {
            self.dismiss_dropdown();
            return vec![];
        }
        if !self.contains(p) {
            return self.close();
        }
        self.focus = None;
        self.blur()
    }

    pub fn drag(&mut self, p: Point) -> Vec<Action> {
        match &mut self.drag {
            Some(Drag::Scroll(anchor)) => {
                let bar = self.scrollbar;
                let travel = bar.track.height() - bar.thumb.height();
                if travel > 0. {
                    *self.offset() =
                        ((p.y - bar.track.y0 - *anchor) / travel).clamp(0., 1.) * bar.max;
                }
            }
            Some(Drag::Opacity(r, last)) => {
                let portion = ((p.x - r.x0 - 6.) / (r.width() - 12.).max(1.)).clamp(0., 1.);
                let value = 30 + (portion * 70.).round() as u8;
                if value != *last {
                    *last = value;
                    return vec![Action::Set("opacity".into(), json!(value as f64 / 100.))];
                }
            }
            Some(Drag::Selection) => {
                if let (Some(editor), Some(c)) = (
                    &mut self.editor,
                    self.focus.and_then(|i| self.controls.get(i)),
                ) {
                    let i = c.caret_at(p.x);
                    if editor.value.is_char_boundary(i) {
                        editor.caret = i;
                    }
                }
            }
            _ => (),
        }
        vec![]
    }

    pub fn release(&mut self) {
        self.drag = None;
    }

    /// Positive deltas move down, in DIPs.
    pub fn wheel(&mut self, delta_y: f64) {
        let max = self.scrollbar.max;
        let offset = self.offset();
        *offset = (*offset + delta_y).clamp(0., max);
        self.hover = None;
    }

    fn focus_control(&mut self, i: usize, tab: bool) -> Vec<Action> {
        let Some(c) = self.controls.get(i) else {
            return vec![];
        };
        self.focus = Some(i);
        let edit = tab && matches!(c.op, Op::Input(..) | Op::Hotkey(_));
        if c.body {
            let viewport = self.scrollbar.viewport;
            let dy = if c.rect.y0 < viewport.y0 || c.rect.height() > viewport.height() {
                c.rect.y0 - viewport.y0 - 3.
            } else if c.rect.y1 > viewport.y1 {
                c.rect.y1 - viewport.y1 + 3.
            } else {
                0.
            };
            self.wheel(dy);
        }
        if edit {
            return self.activate(i, None);
        }
        vec![]
    }

    fn next_control(&mut self, back: bool, tab: bool) -> Vec<Action> {
        let n = self.controls.len();
        if n == 0 {
            return vec![];
        }
        // The active settings tab is the only tab stop in its strip.
        let mut i = self.focus.unwrap_or(if back { 0 } else { n - 1 });
        for _ in 0..n {
            i = (i + if back { n - 1 } else { 1 }) % n;
            if !matches!(self.controls[i].op, Op::SettingsTab(t) if t != self.settings_tab) {
                return self.focus_control(i, tab);
            }
        }
        vec![]
    }

    /// Key is the physical event code (KeyA, Digit0, ArrowDown, Numpad1,
    /// F6, Escape, …). Printable characters arrive separately through input().
    pub fn key(&mut self, key: &str, ctrl: bool, alt: bool, shift: bool) -> Vec<Action> {
        if self.open.is_none() {
            return vec![];
        }
        self.keyboard = true;
        if key == "Tab" && !ctrl && !alt {
            self.hotkey = None;
        }
        if let Some(name) = self.hotkey {
            let value = match key {
                "Escape" => {
                    self.hotkey = None;
                    return vec![];
                }
                "Delete" | "Backspace" => String::new(),
                _ => match accelerator(key, ctrl, alt, shift) {
                    Some(v) => v,
                    None => return vec![],
                },
            };
            self.hotkey = None;
            return vec![Action::Set(format!("hotkeys.{name}"), json!(value))];
        }
        if key == "Escape" {
            if self.editor.take().is_some() {
                return vec![];
            }
            if self.dropdown.is_some() {
                self.dismiss_dropdown();
                return vec![];
            }
            return self.close();
        }
        if key == "Tab" && ctrl && self.open == Some(Panel::Quests) && self.dropdown.is_none() {
            let effects = self.blur();
            let next = (self.tab as usize + if shift { 3 } else { 1 }) % Tab::ALL.len();
            self.set_tab(Tab::ALL[next]);
            return effects;
        }
        if self.open == Some(Panel::Settings) && self.dropdown.is_none() {
            let i = self.settings_tab as usize;
            let count = SettingsTab::ALL.len();
            let next = if key == "Tab" && ctrl {
                Some((i + if shift { count - 1 } else { 1 }) % count)
            } else if self.focus == Some(i) {
                match key {
                    "ArrowLeft" => Some((i + count - 1) % count),
                    "ArrowRight" => Some((i + 1) % count),
                    "Home" => Some(0),
                    "End" => Some(count - 1),
                    _ => None,
                }
            } else {
                None
            };
            if let Some(next) = next {
                let effects = self.blur();
                self.set_settings_tab(SettingsTab::ALL[next]);
                return effects;
            }
        }
        if key == "KeyF" && ctrl && self.open == Some(Panel::Quests) && self.dropdown.is_none() {
            let effects = self.blur();
            self.set_tab(Tab::All);
            self.editor = Some(Editor::new(Field::Search, self.search.clone()));
            return effects;
        }
        if key == "Tab" {
            let mut effects = self.blur();
            effects.extend(self.next_control(shift, true));
            return effects;
        }
        if let Some(editor) = &mut self.editor {
            if matches!(key, "Enter" | "NumpadEnter") {
                let join = editor.field == Field::Code;
                let mut effects = self.blur();
                if join {
                    effects.push(Action::Command("party", json!(["join", self.code])));
                }
                return effects;
            }
            if editor.field == Field::Search && matches!(key, "Backspace" | "Delete" | "KeyX") {
                self.scroll[Tab::All as usize] = 0.;
            }
            return editor.key(key, ctrl, shift);
        }
        if let Some(Control {
            op: Op::Opacity(value),
            ..
        }) = self.focus.and_then(|i| self.controls.get(i))
        {
            let value = i32::from(*value);
            let next = match key {
                "Home" => Some(30),
                "End" => Some(100),
                "ArrowRight" | "ArrowUp" => Some(value + 1),
                "ArrowLeft" | "ArrowDown" => Some(value - 1),
                "PageUp" => Some(value + 10),
                "PageDown" => Some(value - 10),
                _ => None,
            };
            if let Some(next) = next {
                return vec![Action::Set(
                    "opacity".into(),
                    json!(next.clamp(30, 100) as f64 / 100.),
                )];
            }
        }
        match key {
            "Enter" | "NumpadEnter" | "Space" => {
                if let Some(i) = self.focus {
                    return self.activate(i, None);
                }
            }
            "ArrowUp" | "ArrowLeft" => return self.next_control(true, false),
            "ArrowDown" | "ArrowRight" => return self.next_control(false, false),
            "Home" | "End" => {
                let i = if key == "Home" {
                    if self.open == Some(Panel::Settings) && self.dropdown.is_none() {
                        self.settings_tab as usize
                    } else {
                        0
                    }
                } else {
                    self.controls.len().saturating_sub(1)
                };
                *self.offset() = if key == "Home" {
                    0.
                } else {
                    self.scrollbar.max
                };
                self.focus = Some(i);
            }
            "PageDown" | "PageUp" => {
                self.wheel(
                    self.scrollbar.viewport.height() * if key == "PageDown" { 0.85 } else { -0.85 },
                );
                self.focus = None;
            }
            _ => (),
        }
        vec![]
    }
}

fn accelerator(code: &str, ctrl: bool, alt: bool, shift: bool) -> Option<String> {
    let raw = code.as_bytes();
    let key = match code {
        _ if raw.len() == 4 && code.starts_with("Key") && raw[3].is_ascii_uppercase() => {
            code[3..].into()
        }
        _ if raw.len() == 6 && code.starts_with("Digit") && raw[5].is_ascii_digit() => {
            code[5..].into()
        }
        _ if raw.len() == 7 && code.starts_with("Numpad") && raw[6].is_ascii_digit() => {
            format!("num{}", &code[6..])
        }
        _ if code
            .strip_prefix('F')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=24).contains(&n)) =>
        {
            code.into()
        }
        "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" => code[5..].into(),
        "Space" | "Tab" | "Home" | "End" | "PageUp" | "PageDown" | "Insert" => code.into(),
        "Minus" => "-".into(),
        "Equal" => "=".into(),
        "BracketLeft" => "[".into(),
        "BracketRight" => "]".into(),
        "Semicolon" => ";".into(),
        "Quote" => "'".into(),
        "Comma" => ",".into(),
        "Period" => ".".into(),
        "Slash" => "/".into(),
        "Backslash" => "\\".into(),
        "Backquote" => "\x60".into(),
        "NumpadAdd" => "numadd".into(),
        "NumpadSubtract" => "numsub".into(),
        "NumpadMultiply" => "nummult".into(),
        "NumpadDivide" => "numdiv".into(),
        "NumpadDecimal" => "numdec".into(),
        _ => return None,
    };
    if !(ctrl || alt || shift || code.starts_with('F') || key.starts_with("num")) {
        return None;
    }
    let mut parts = vec![];
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    parts.push(&key);
    Some(parts.join("+"))
}
