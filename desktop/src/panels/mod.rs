//! Interactive overlays. Positions, hit tests and paint are in stage-local DIPs.
//! The shell owns the shared JSON snapshot, focus at the OS boundary, and effects.
//! Only transient UI state (drafts, tab, selection and scroll offsets) lives here.
mod draw;
mod input;
mod quests;
mod route;
mod settings;
mod status;

use crate::layout::{Font, MapView, Paint, Point, Rect};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

use draw::{Control, Scrollbar, Ui};
use input::{Drag, Editor};
use route::{Plan, Segment};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Panel {
    Map,
    Floor,
    Quests,
    Settings,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Action {
    /// Dotted setting path and the typed value to store.
    Set(String, Value),
    /// Original preload API name and positional argument array. Additional
    /// local commands are setFloor(index, auto), fit() and navigate(objective_id).
    Command(&'static str, Value),
    Copy(String),
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Role {
    Button,
    Input,
    Slider,
    Scrollbar,
}

#[derive(Clone, Debug, Serialize)]
pub struct PanelHit {
    pub rect: Rect,
    pub title: String,
    pub role: Role,
}

#[derive(Clone, Debug, Serialize)]
pub struct Icon {
    pub id: String,
    pub rect: Rect,
    pub clip: Rect,
}

#[derive(Clone, Debug, Serialize)]
pub struct Mini {
    pub rect: Rect,
    pub clip: Rect,
    pub key: String,
    pub selected: Option<String>,
}

/// Paint background and controls first, then icons and the route preview
/// (clipped at their respective scroll boundaries), then floating menus.
#[derive(Clone, Debug, Default, Serialize)]
pub struct PanelFrame {
    pub paint: Vec<Paint>,
    pub icons: Vec<Icon>,
    pub mini: Option<Mini>,
    pub overlay: Vec<Paint>,
    pub hits: Vec<PanelHit>,
}

impl PanelFrame {
    pub fn hit(&self, p: Point) -> Option<&PanelHit> {
        self.hits.iter().rev().find(|h| h.rect.contains(p))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Map,
    All,
    Plan,
    Exits,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Map, Tab::All, Tab::Plan, Tab::Exits];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SettingsTab {
    #[default]
    Preferences,
    Map,
    Ui,
    Advanced,
}

impl SettingsTab {
    const ALL: [Self; 4] = [Self::Preferences, Self::Map, Self::Ui, Self::Advanced];

    fn label(self) -> &'static str {
        match self {
            Self::Preferences => "Preferences",
            Self::Map => "Map",
            Self::Ui => "UI",
            Self::Advanced => "Advanced",
        }
    }
}

#[derive(Clone, Debug)]
struct Choice {
    label: String,
    on: bool,
    action: Action,
}

impl Choice {
    fn new(label: impl Into<String>, on: bool, action: Action) -> Self {
        Self {
            label: label.into(),
            on,
            action,
        }
    }
}

#[derive(Debug)]
enum Dropdown {
    Map,
    Choices {
        choices: Vec<Choice>,
        anchor: Rect,
        source: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Field {
    Search,
    Name,
    Code,
    Seconds { mode: String, id: String },
}

#[derive(Clone, Debug)]
enum Op {
    Run(Action),
    Tab(Tab),
    SettingsTab(SettingsTab),
    Group(&'static str),
    Close,
    Select(Vec<Choice>),
    Hotkey(&'static str),
    Input(Field, String),
    Opacity(u8),
    Join,
    QuestActive(String, bool),
    Others,
    ActiveOnly,
    MapOnly,
    PlanMap(String),
    PlanBack,
    Segment(Segment),
    Preview(String),
}

impl Op {
    fn command(name: &'static str, args: Value) -> Self {
        Self::Run(Action::Command(name, args))
    }

    fn set(key: &str, value: impl Into<Value>) -> Self {
        Self::Run(Action::Set(key.into(), value.into()))
    }

    fn role(&self) -> Role {
        match self {
            Self::Input(..) => Role::Input,
            Self::Opacity(_) => Role::Slider,
            _ => Role::Button,
        }
    }
}

#[derive(Default, Debug)]
pub struct Panels {
    open: Option<Panel>,
    tab: Tab,
    settings_tab: SettingsTab,
    // Keep disclosure choices when switching tabs or reopening Settings.
    toggled_groups: HashSet<&'static str>,
    search: String,
    only_active: bool,
    only_map: bool,
    show_others: bool,
    plan: Plan,
    code: String,
    editor: Option<Editor>,
    hotkey: Option<&'static str>,
    dropdown: Option<Dropdown>,
    focus: Option<usize>,
    drag: Option<Drag>,
    scroll: [f64; 5],
    menu_scroll: f64,
    controls: Vec<Control>,
    scrollbar: Scrollbar,
    bounds: Rect,
    hover: Option<Point>,
    hover_since: i64,
    wraps: HashMap<String, draw::Wrapped>,
    alphabetic: Vec<(usize, String)>,
}

impl Panels {
    pub fn open(&self) -> Option<Panel> {
        self.open
    }

    /// The map and floor menus leave the rest of the stage visible.
    pub fn contains(&self, p: Point) -> bool {
        self.open.is_some() && self.bounds.contains(p)
    }

    pub fn toggle(&mut self, panel: Panel) -> Vec<Action> {
        if panel == Panel::Map && matches!(self.open, Some(Panel::Quests | Panel::Settings)) {
            let actions = self.blur();
            self.dropdown =
                (!matches!(self.dropdown, Some(Dropdown::Map))).then_some(Dropdown::Map);
            self.menu_scroll = 0.;
            self.reset_focus();
            return actions;
        }
        let show = self.open != Some(panel);
        let actions = self.close();
        if show {
            self.open = Some(panel);
            if panel == Panel::Settings {
                self.focus = Some(self.settings_tab as usize);
            }
        }
        actions
    }

    pub fn close(&mut self) -> Vec<Action> {
        let actions = self.blur();
        self.open = None;
        self.dropdown = None;
        self.wraps.clear();
        self.alphabetic.clear();
        self.menu_scroll = 0.;
        self.reset_focus();
        self.bounds = Rect::default();
        actions
    }

    fn reset_focus(&mut self) {
        self.focus = None;
        self.controls.clear();
        self.drag = None;
        self.scrollbar = Scrollbar::default();
        self.hover = None;
    }

    /// A preview for a different map uses state.planRoute. The main map
    /// always keeps its own state.route and camera.
    pub fn route_key(&self) -> Option<&str> {
        if self.open == Some(Panel::Quests) && self.tab == Tab::Plan {
            self.plan.key.as_deref()
        } else {
            None
        }
    }

    fn menu(&self) -> bool {
        self.dropdown.is_some() || matches!(self.open, Some(Panel::Map | Panel::Floor))
    }

    fn page(&self) -> usize {
        if self.open == Some(Panel::Settings) {
            4
        } else {
            self.tab as usize
        }
    }

    fn offset(&mut self) -> &mut f64 {
        if self.menu() {
            &mut self.menu_scroll
        } else {
            &mut self.scroll[self.page()]
        }
    }

    /// Supply the same state as MapView, plus index (all quests), plan
    /// (ranked maps) and planRoute if route_key() differs from map.key.
    pub fn frame(
        &mut self,
        state: &Value,
        view: &MapView,
        size: Point,
        now: i64,
        hover: Option<Point>,
        mut measure: impl FnMut(&str, Font) -> f64,
    ) -> PanelFrame {
        let Some(panel) = self.open else {
            return PanelFrame::default();
        };
        if state["settings"]["locked"] == true {
            self.close();
            return PanelFrame::default();
        }
        if panel == Panel::Quests && self.tab == Tab::Plan && self.plan.sync(&state["route"]) {
            self.scroll[Tab::Plan as usize] = 0.;
            self.reset_focus();
        }
        if panel == Panel::Quests && self.tab == Tab::All {
            self.order_quests(array(&state["index"]));
        }
        if state["status"]["party"]["on"] == true {
            self.code.clear();
        }
        // Control.ini can change while the chooser is open. Never offer an
        // old key after the game has removed it from the screenshot action.
        if let Some(Dropdown::Choices { choices, .. }) = &self.dropdown {
            if matches!(choices.first().map(|c| &c.action), Some(Action::Set(key, _)) if key == "autoShotKey")
            {
                let keys = array(&state["status"]["autoShot"]["keys"]);
                if !choices
                    .iter()
                    .map(|c| c.label.as_str())
                    .eq(keys.iter().map(text))
                {
                    self.dropdown = None;
                    self.menu_scroll = 0.;
                    self.reset_focus();
                }
            }
        }
        if hover != self.hover {
            self.hover_since = now;
            self.hover = hover;
        }
        // A shorter list or a larger window can put a saved offset beyond
        // the end. Reflow once in that case, before publishing any hits.
        let mut wraps = std::mem::take(&mut self.wraps);
        let mut page = Ui::render(self, state, view, size, now, &mut measure, &mut wraps);
        if *self.offset() != page.scrollbar.offset {
            *self.offset() = page.scrollbar.offset;
            page = Ui::render(self, state, view, size, now, &mut measure, &mut wraps);
        }
        self.wraps = wraps;
        self.controls = page.controls;
        if let Some(edit) = &self.editor {
            self.focus = self
                .controls
                .iter()
                .position(|c| matches!(&c.op, Op::Input(field, _) if *field == edit.field));
            if self.focus.is_none() {
                // Progress can remove an objective, or a log event can switch
                // to another character with the same objective.
                self.editor = None;
            }
        }
        self.scrollbar = page.scrollbar;
        self.bounds = page.bounds;
        if self.focus.is_some_and(|i| i >= self.controls.len()) {
            self.focus = None;
        }
        page.frame
    }
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn num(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
        .unwrap_or_default()
}

fn map_name<'a>(state: &'a Value, key: &'a str) -> &'a str {
    array(&state["maps"])
        .iter()
        .find(|m| m["key"] == key)
        .map_or(key, |m| text(&m["name"]))
}

fn setting<'a>(state: &'a Value, key: &str) -> &'a Value {
    key.split('.').fold(&state["settings"], |v, k| &v[k])
}

fn option_text(value: &Value) -> String {
    if value.is_number() {
        num(value).to_string()
    } else {
        text(value).to_owned()
    }
}

#[cfg(test)]
mod tests;
