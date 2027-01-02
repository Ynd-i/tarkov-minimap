//! Interactive overlays. Positions, hit tests and paint are in stage-local DIPs.
//! The shell owns the shared JSON snapshot, focus at the OS boundary, and effects.
//! Only transient UI state (drafts, tab, selection and scroll offsets) lives here.
mod draw;
mod input;
mod quests;
mod route;
mod settings;
mod status;

use crate::layout::{roomy, Font, MapView, Paint, Point, Rect, Sizes};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

use draw::{Control, Scrollbar, Ui};
use input::{Drag, Editor};
use route::{Plan, Segment};

pub const RELEASES: &str = "https://github.com/Ynd-i/tarkov-minimap/releases/latest";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Panel {
    Map,
    Floor,
    Quests,
    Settings,
}

impl Panel {
    /// Where it opens. The lists leave the button they belong to in view, and a
    /// large window has room for the map beside the others.
    pub fn area(self, window: Point) -> Rect {
        let Point { x, y } = window;
        let sizes = Sizes::of(window);
        match self {
            Self::Map => Rect::new(2., sizes.top() - 4., x, y),
            Self::Floor => Rect::new(2., 0., x, y - sizes.bottom() + 4.),
            _ if roomy(window) => Rect::new(x - 358., 8., x - 8., y - 8.),
            _ => Rect::new(0., 0., x, y),
        }
    }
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
    /// The free part of the header, which moves the window.
    pub grip: Option<Rect>,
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

#[derive(Clone, Debug, PartialEq)]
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

#[derive(Clone, Debug, PartialEq, Eq)]
enum Field {
    Search,
    Name,
    Code,
    Seconds { mode: String, id: String },
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Run(Action),
    Tab(Tab),
    SettingsTab(SettingsTab),
    Group(&'static str),
    Help(&'static str),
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
    // A setting's value can change while the same control retains focus.
    // Distinguish the target from its value, including the selected option.
    fn same_control(&self, next: &Self) -> bool {
        match (self, next) {
            (
                Self::Run(Action::Set(a, Value::Bool(_))),
                Self::Run(Action::Set(b, Value::Bool(_))),
            ) => a == b,
            (Self::Input(a, _), Self::Input(b, _)) => a == b,
            (Self::QuestActive(a, _), Self::QuestActive(b, _)) => a == b,
            (Self::Opacity(_), Self::Opacity(_)) => true,
            (Self::Select(a), Self::Select(b)) => {
                a.iter().map(|c| &c.action).eq(b.iter().map(|c| &c.action))
            }
            _ => self == next,
        }
    }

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
    explained: HashSet<&'static str>,
    search: String,
    only_active: bool,
    only_map: bool,
    show_others: bool,
    plan: Plan,
    code: String,
    editor: Option<Editor>,
    hotkey: Option<&'static str>,
    dropdown: Option<Vec<Choice>>,
    // Until the frame after a menu closes, its underlying controls are absent.
    restore_focus: Option<Op>,
    focus: Option<usize>,
    /// The focus only shows while the keyboard moves it.
    keyboard: bool,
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

    pub fn covers(&self, area: Rect) -> bool {
        self.open.is_some() && self.bounds.overlaps(area)
    }

    pub fn toggle(&mut self, panel: Panel) -> Vec<Action> {
        let show = self.open != Some(panel);
        let actions = self.close();
        self.keyboard = false;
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
        self.restore_focus = None;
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

    fn reconcile_focus(&mut self, controls: &[Control]) {
        if let Some(edit) = &self.editor {
            self.focus = controls
                .iter()
                .position(|c| matches!(&c.op, Op::Input(field, _) if *field == edit.field));
            if self.focus.is_none() {
                // Progress can remove an objective, or a log event can switch
                // to another character with the same objective.
                self.editor = None;
            }
        } else if let Some(target) = self
            .restore_focus
            .as_ref()
            .or_else(|| self.focus.and_then(|i| self.controls.get(i)).map(|c| &c.op))
        {
            let same = |c: &Control| c.op.same_control(target);
            self.focus = self
                .focus
                .filter(|&i| controls.get(i).is_some_and(same))
                .or_else(|| controls.iter().position(same));
        } else {
            self.focus = self.focus.filter(|&i| i < controls.len());
        }
        self.restore_focus = None;
        if self.focus.is_none() {
            self.hotkey = None;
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
        if hover != self.hover {
            self.hover_since = now;
            self.hover = hover;
        }
        // A live update can insert or remove rows. Keep focus on the same
        // action, then paint its new highlight before publishing any hits.
        let mut wraps = std::mem::take(&mut self.wraps);
        let mut page = Ui::render(self, state, view, size, now, &mut measure, &mut wraps);
        let previous = self.focus;
        if page.stale_choices {
            self.dropdown = None;
            self.menu_scroll = 0.;
            self.reset_focus();
        } else {
            self.reconcile_focus(&page.controls);
        }
        if page.stale_choices || previous != self.focus || *self.offset() != page.scrollbar.offset {
            *self.offset() = page.scrollbar.offset;
            page = Ui::render(self, state, view, size, now, &mut measure, &mut wraps);
        }
        self.wraps = wraps;
        self.controls = page.controls;
        self.scrollbar = page.scrollbar;
        self.bounds = page.bounds;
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
