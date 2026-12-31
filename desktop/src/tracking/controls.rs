use serde_json::{json, Value};
use std::io;
use std::path::Path;

pub const PACK_BIT: u32 = 1 << 9;
pub const EXITS_BIT: u32 = 1 << 10;
pub(super) const AIM: u32 = 1 << 11;
/// Any key that makes the game lower the gun by itself.
pub(super) const HANDS: u32 = 1 << 12;
const LOWERS: [&str; 16] = [
    "ReloadWeapon",
    "QuickReloadWeapon",
    "PrimaryWeaponFirst",
    "PrimaryWeaponSecond",
    "SecondaryWeapon",
    "QuickSecondaryWeapon",
    "Knife",
    "QuickKnife",
    "ThrowGrenade",
    "Slot4",
    "Slot5",
    "Slot6",
    "Slot7",
    "Slot8",
    "Slot9",
    "Slot0",
];

/// The watched keys. The bit for each group is 1 << index.
pub type Groups = [Vec<u16>; 13];

#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub name: String,
    /// Every single key or mouse button in the game's two slots.
    pub keys: Vec<u16>,
    pub double: bool,
    /// The game acts when the key goes up.
    pub release: bool,
    pub timeout: f64,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) enum Action {
    #[default]
    None,
    Press,
    Release,
    Hold,
}

impl Action {
    fn from_key(key: &Value) -> Self {
        match field(key, "pressType").as_str() {
            Some("Press") => Self::Press,
            Some("Release") => Self::Release,
            Some("Continuous") => Self::Hold,
            _ => Self::None,
        }
    }

    pub fn fired(self, before: u32, after: u32, bit: u32) -> bool {
        (before ^ after) & bit != 0
            && match self {
                Self::Press => after & bit != 0,
                Self::Release => after & bit == 0,
                _ => false,
            }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(super) struct Behavior {
    /// Held while the key is down, or switched by each press or release.
    pub sprint: Action,
    pub duck: Action,
    pub prone: Action,
    pub walk: Action,
    pub jump: Action,
    pub aim: Action,
}

impl Behavior {
    pub fn sprint_toggles(&self) -> bool {
        matches!(self.sprint, Action::Press | Action::Release)
    }
    pub fn aim_toggles(&self) -> bool {
        matches!(self.aim, Action::Press | Action::Release)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Controls {
    pub sensitivity: Option<f64>,
    pub aiming_sensitivity: Option<f64>,
    shots: Vec<ShotKey>,
    pub pack: Option<Binding>,
    pub exits: Option<Binding>,
    pub(super) behavior: Behavior,
    groups: Groups,
}

#[derive(Clone, Debug, PartialEq)]
struct ShotKey {
    name: String,
    vk: u16,
    console_conflict: bool,
}

// Control.ini has shipped with both camel-case and Pascal-case fields.
fn field<'a>(object: &'a Value, name: &str) -> &'a Value {
    object
        .get(name)
        .or_else(|| {
            object
                .as_object()?
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v)
        })
        .unwrap_or(&Value::Null)
}

fn list<'a>(object: &'a Value, name: &str) -> &'a [Value] {
    field(object, name)
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn number(object: &Value, name: &str) -> Option<f64> {
    let v = field(object, name);
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|v| v.is_finite())
}

fn single_code(variant: &Value) -> Option<&str> {
    let code = field(variant, "keyCode");
    match code.as_array().map(Vec::as_slice) {
        Some([v]) => v.as_str(),
        Some(_) => None,
        None => code.as_str(),
    }
}

fn key_code(variant: &Value) -> Option<(&str, u16)> {
    let name = single_code(variant)?;
    Some((name, virtual_key(name)?))
}

fn virtual_key(name: &str) -> Option<u16> {
    Some(match name.as_bytes() {
        [letter @ b'A'..=b'Z'] => u16::from(*letter),
        [b'A', b'l', b'p', b'h', b'a', digit @ b'0'..=b'9'] => u16::from(*digit),
        [b'K', b'e', b'y', b'p', b'a', b'd', digit @ b'0'..=b'9'] => 96 + u16::from(digit - b'0'),
        [b'F', b'0'..=b'9'] | [b'F', b'0'..=b'9', b'0'..=b'9'] => {
            let n = name[1..].parse::<u16>().ok()?;
            if !(1..=24).contains(&n) {
                return None;
            }
            111 + n
        }
        _ => match name {
            "LeftShift" => 160,
            "RightShift" => 161,
            "LeftControl" => 162,
            "RightControl" => 163,
            "LeftAlt" => 164,
            "RightAlt" => 165,
            "Space" => 32,
            "CapsLock" => 20,
            "Tab" => 9,
            "UpArrow" => 38,
            "DownArrow" => 40,
            "LeftArrow" => 37,
            "RightArrow" => 39,
            "Mouse0" => 1,
            "Mouse1" => 2,
            "Mouse2" => 4,
            "Mouse3" => 5,
            "Mouse4" => 6,
            "Pause" => 19,
            "Print" | "PrintScreen" | "SysReq" => 44,
            "ScrollLock" => 145,
            "Numlock" => 144,
            "Insert" => 45,
            "Delete" => 46,
            "Home" => 36,
            "End" => 35,
            "PageUp" => 33,
            "PageDown" => 34,
            "Backspace" => 8,
            "Return" => 13,
            "BackQuote" => 192,
            "Minus" => 189,
            "Equals" => 187,
            "LeftBracket" => 219,
            "RightBracket" => 221,
            "Backslash" => 220,
            "Semicolon" => 186,
            "Quote" => 222,
            "Comma" => 188,
            "Period" => 190,
            "Slash" => 191,
            "KeypadDivide" => 111,
            "KeypadMultiply" => 106,
            "KeypadMinus" => 109,
            "KeypadPlus" => 107,
            "KeypadPeriod" => 110,
            _ => return None,
        },
    })
}

fn is_axis(variant: &Value) -> bool {
    match field(variant, "isAxis") {
        Value::Null | Value::Bool(false) => false,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn binding(key: &Value, timeout: f64) -> Option<Binding> {
    let mut keys = Vec::new();
    let mut name = None;
    for v in list(key, "variants").iter().filter(|v| !is_axis(v)) {
        push_key(&mut keys, v);
        name = name.or_else(|| key_code(v).map(|(name, _)| name.to_owned()));
    }
    Some(Binding {
        name: name?,
        keys,
        double: field(key, "pressType") == "DoubleClick",
        release: field(key, "pressType") == "Release",
        timeout,
    })
}

fn push_key(group: &mut Vec<u16>, value: &Value) {
    if let Some((_, vk)) = key_code(value) {
        if !group.contains(&vk) {
            group.push(vk);
        }
    }
}

// Console bindings only supply a warning, never an additional choice.
fn console_uses(keys: &[Value], name: &str) -> bool {
    keys.iter()
        .filter(|key| {
            field(key, "keyName")
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("Console"))
        })
        .flat_map(|key| list(key, "variants"))
        .filter(|variant| !is_axis(variant))
        .any(|variant| single_code(variant).is_some_and(|s| name.eq_ignore_ascii_case(s)))
}

// Keep slot order, even when the game writes separate screenshot entries.
fn shot_keys(keys: &[Value]) -> Vec<ShotKey> {
    let mut shots: Vec<ShotKey> = Vec::new();
    for key in keys {
        let action = field(key, "keyName").as_str().unwrap_or_default();
        if !["Screenshot", "MakeScreenshot", "TakeScreenshot"]
            .iter()
            .any(|n| action.eq_ignore_ascii_case(n))
            || field(key, "pressType")
                .as_str()
                .is_some_and(|s| s.to_ascii_lowercase().contains("double"))
        {
            continue;
        }
        for variant in list(key, "variants") {
            let Some(code) = single_code(variant) else {
                continue;
            };
            if is_axis(variant) || code.starts_with("Mouse") {
                continue;
            }
            let mut name = code.to_owned();
            if matches!(name.as_bytes(), [b'f', b'0'..=b'9', ..]) {
                name.make_ascii_uppercase();
            }
            let Some(vk) = virtual_key(&name) else {
                continue;
            };
            if shots.iter().any(|k| k.vk == vk) {
                continue;
            }
            shots.push(ShotKey {
                console_conflict: console_uses(keys, &name),
                name,
                vk,
            });
        }
    }
    shots
}

impl Controls {
    pub fn from_json(data: &Value) -> Result<Self, &'static str> {
        let keys = field(data, "keyBindings").as_array().ok_or("invalid")?;
        let timeout = number(data, "DoubleClickTimeout")
            .filter(|v| *v > 0.0)
            .unwrap_or(0.3);
        let find = |name: &str| keys.iter().find(|k| field(k, "keyName") == name);
        let mut controls = Self {
            sensitivity: number(data, "MouseSensitivity"),
            aiming_sensitivity: number(data, "MouseAimingSensitivity"),
            shots: shot_keys(keys),
            pack: find("DropBackpack").and_then(|key| binding(key, timeout)),
            exits: find("WatchTimerAndExits").and_then(|key| binding(key, timeout)),
            ..Self::default()
        };
        let groups = &mut controls.groups;
        for axis in list(data, "axisBindings") {
            let (positive, negative) = match field(axis, "axisName").as_str() {
                Some("MoveY") => (0, 1),
                Some("MoveX") => (3, 2),
                _ => continue,
            };
            for pair in list(axis, "pairs") {
                push_key(&mut groups[positive], field(pair, "positive"));
                push_key(&mut groups[negative], field(pair, "negative"));
            }
        }
        let behavior = &mut controls.behavior;
        behavior.sprint = find("Sprint").map_or(Action::Hold, Action::from_key);
        for key in keys {
            let action = Action::from_key(key);
            let slot = match field(key, "keyName").as_str() {
                Some("Sprint") => 4,
                Some("Duck") => {
                    behavior.duck = action;
                    5
                }
                Some("Prone") => {
                    behavior.prone = action;
                    6
                }
                Some("Walk") => {
                    behavior.walk = action;
                    7
                }
                Some("Jump") => {
                    behavior.jump = action;
                    8
                }
                Some("Aim") => {
                    behavior.aim = action;
                    continue;
                }
                _ => continue,
            };
            for v in list(key, "variants") {
                if !is_axis(v) {
                    push_key(&mut groups[slot], v);
                }
            }
        }
        if let Some(aim) = find("Aim").filter(|k| Action::from_key(k) != Action::None) {
            for v in list(aim, "variants") {
                if !is_axis(v) {
                    push_key(&mut groups[11], v);
                }
            }
        }
        // A held aim button already tells everything.
        if behavior.aim_toggles() && !groups[11].is_empty() {
            for key in LOWERS.iter().filter_map(|name| find(name)) {
                for v in list(key, "variants").iter().filter(|v| !is_axis(v)) {
                    push_key(&mut groups[12], v);
                }
            }
        }
        Ok(controls)
    }

    /// Defaults cover movement only.
    pub fn groups(&self, live_move: bool, pack: bool, exits: bool) -> Groups {
        let mut out = if live_move {
            self.groups.clone()
        } else {
            Default::default()
        };
        if live_move {
            for (group, fallback) in out.iter_mut().zip([87, 83, 65, 68, 160]) {
                if group.is_empty() {
                    group.push(fallback);
                }
            }
        }
        if let Some(b) = self.pack.as_ref().filter(|_| pack) {
            out[9].extend(&b.keys);
        }
        if let Some(b) = self.exits.as_ref().filter(|_| exits) {
            out[10].extend(&b.keys);
        }
        out
    }
}

pub fn read_controls(file: &Path) -> Result<Controls, &'static str> {
    let bytes = std::fs::read(file).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            "missing"
        } else {
            "unreadable"
        }
    })?;
    let data: Value = if let Some(data) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let words = data
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect::<Vec<_>>();
        serde_json::from_str(&String::from_utf16_lossy(&words))
    } else {
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
    }
    .map_err(|_| "invalid")?;
    Controls::from_json(&data)
}

/// A saved preference can choose a current binding only. Manual mode
/// displays that same selection but never arms a key.
pub fn sync_binding(
    info: &mut Value,
    key: &mut Option<u16>,
    result: Result<&Controls, &'static str>,
    preferred: &str,
    enabled: bool,
) -> bool {
    let shots = result.map_or(&[][..], |c| c.shots.as_slice());
    let selected = shots
        .iter()
        .find(|s| s.name == preferred)
        .or_else(|| shots.first());
    *key = selected.filter(|_| enabled).map(|s| s.vk);
    let name = selected.map(|s| s.name.as_str());
    let error = result.err().or_else(|| name.is_none().then_some("no key"));
    let was_enabled = info["state"] != "off";
    let changed = was_enabled != enabled
        || info["key"].as_str() != name
        || info["bindingError"].as_str() != error;
    let names = Value::Array(shots.iter().map(|s| json!(s.name)).collect());
    let conflict = selected.is_some_and(|s| s.console_conflict);
    let options_changed = info["keys"] != names || info["consoleConflict"] != conflict;
    if options_changed {
        info["keys"] = names;
        info["consoleConflict"] = conflict.into();
    }
    if changed {
        info["key"] = json!(name);
        info["bindingError"] = json!(error);
        info["state"] = if enabled {
            error.unwrap_or("waiting")
        } else {
            "off"
        }
        .into();
    }
    changed || options_changed
}

#[derive(Debug, Clone)]
pub struct DoubleTap {
    single: bool,
    ms: f64,
    last: Option<i64>,
}

impl DoubleTap {
    pub fn new(binding: Option<&Binding>) -> Self {
        Self {
            single: binding.is_some_and(|k| !k.double),
            ms: binding.map_or(300.0, |k| k.timeout * 1000.0 + 60.0),
            last: None,
        }
    }
    pub fn press(&mut self, t: i64) -> bool {
        if self.single
            || self
                .last
                .is_some_and(|last| t.saturating_sub(last) as f64 <= self.ms)
        {
            self.last = None;
            true
        } else {
            self.last = Some(t);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_game_bindings_and_limits_what_is_watched() {
        let c = Controls::from_json(&json!({
            "MouseSensitivity":0.7, "mouseaimingsensitivity":0.5,
            "AxisBindings":[{"AxisName":"MoveY","Pairs":[{"Positive":{"KeyCode":"UpArrow"},"Negative":{"KeyCode":["DownArrow"]}},{"Positive":{"KeyCode":["W"]}}]}],
            "KeyBindings":[
                {"KeyName":"Sprint","PressType":"Press","Variants":[{"KeyCode":"Mouse4"},{"KeyCode":["D","LeftAlt"]}]},
                {"keyName":"Aim","pressType":"Continuous","variants":[{"keyCode":"Mouse1"},{"keyCode":"Mouse1"},{"keyCode":"W","isAxis":true}]},
                {"keyName":"WatchTimerAndExits","variants":[{"keyCode":["O"]}]},
                {"keyName":"DropBackpack","pressType":"DoubleClick","variants":[{"keyCode":"Z"}]},
                {"keyName":"TakeScreenshot","variants":[{"keyCode":"Mouse1"},{"keyCode":["LeftControl","P"]},{"keyCode":["F12"]}]}
            ]
        })).unwrap();
        assert_eq!(
            (c.sensitivity, c.aiming_sensitivity),
            (Some(0.7), Some(0.5))
        );
        assert!(c.behavior.sprint_toggles());
        assert_eq!(c.behavior.aim, Action::Hold);
        assert_eq!(c.shots[0].vk, 123);
        assert_eq!(
            c.groups(true, true, true),
            [
                vec![38, 87],
                vec![40],
                vec![65],
                vec![68],
                vec![6],
                vec![],
                vec![],
                vec![],
                vec![],
                vec![90],
                vec![79],
                vec![2],
                vec![]
            ]
        );
        assert!(c.groups(false, false, false).iter().all(Vec::is_empty));
        let mut tap = DoubleTap::new(c.pack.as_ref());
        for (t, hit) in [
            (0, false),
            (360, true),
            (380, false),
            (800, false),
            (850, true),
        ] {
            assert_eq!(tap.press(t), hit);
        }
        assert!(DoubleTap::new(c.exits.as_ref()).press(5));
    }

    #[test]
    fn follows_the_keys_that_lower_the_gun_only_while_the_aim_is_a_toggle() {
        for (kind, watched) in [
            ("Press", vec![82, 49, 52]),
            ("Release", vec![82, 49, 52]),
            ("Continuous", vec![]),
        ] {
            let c = Controls::from_json(&json!({"keyBindings":[
                {"keyName":"Aim","pressType":kind,"variants":[{"keyCode":["Mouse1"]}]},
                {"keyName":"Slot4","pressType":"Release","variants":[{"keyCode":["Alpha4"]}]},
                {"keyName":"PrimaryWeaponFirst","pressType":"Press","variants":[{"keyCode":["Alpha1"]}]},
                {"keyName":"SecondaryWeapon","pressType":"DoubleClick","variants":[{"keyCode":["Alpha1"]}]},
                {"keyName":"QuickKnife","pressType":"Release","variants":[{"keyCode":["Alpha2","Menu"]}]},
                {"keyName":"ReloadWeapon","pressType":"Release","variants":[{"keyCode":["R"]}]},
                {"keyName":"Inventory","pressType":"Press","variants":[{"keyCode":["Tab"]}]}
            ]}))
            .unwrap();
            assert_eq!(c.groups(true, true, true)[12], watched, "{kind}");
            assert!(c.groups(false, true, true)[12].is_empty());
        }
    }

    #[test]
    fn follows_every_key_and_press_type_that_can_show_the_exit_list() {
        let exits = |kind: &str, variants: Value| {
            Controls::from_json(&json!({"keyBindings":[
                {"keyName":"WatchTimerAndExits","pressType":kind,"variants":variants}
            ]}))
            .unwrap()
            .exits
        };
        let both = json!([{"keyCode":["O"]},{"keyCode":["Mouse4"]}]);
        for (kind, double, release) in [
            ("DoubleClick", true, false),
            ("Press", false, false),
            ("Release", false, true),
            ("Continuous", false, false),
        ] {
            let key = exits(kind, both.clone()).unwrap();
            assert_eq!((key.double, key.release), (double, release), "{kind}");
            assert_eq!((key.name.as_str(), key.keys), ("O", vec![79, 6]));
        }
        // An empty first slot, then a chord, which cannot be followed.
        let second = json!([{"keyCode":[]},{"keyCode":["F7"]}]);
        assert_eq!(exits("Press", second).unwrap().keys, [118]);
        assert!(exits("Press", json!([{"keyCode":["LeftAlt","O"]}])).is_none());
    }

    #[test]
    fn reads_both_encodings_and_never_keeps_a_stale_capture_key() {
        let file = std::env::temp_dir().join(format!("mm-control-{}.ini", std::process::id()));
        let mut key = None;
        let mut info = json!({});
        let text = "\u{feff}{\"KeyBindings\":[{\"KeyName\":\"MakeScreenshot\",\"Variants\":[{\"KeyCode\":\"PrintScreen\"}]}]}";
        for bytes in [
            text.as_bytes().to_vec(),
            text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ] {
            std::fs::write(&file, bytes).unwrap();
            let c = read_controls(&file).unwrap();
            sync_binding(&mut info, &mut key, Ok(&c), "", true);
            assert_eq!(key, Some(44));
            assert_eq!(info["state"], "waiting");
            assert!(!sync_binding(&mut info, &mut key, Ok(&c), "", true));
        }
        std::fs::write(&file, "{}").unwrap();
        assert_eq!(read_controls(&file).unwrap_err(), "invalid");
        std::fs::remove_file(&file).unwrap();
        assert!(sync_binding(
            &mut info,
            &mut key,
            read_controls(&file).as_ref().map_err(|e| *e),
            "",
            true
        ));
        assert!(key.is_none());
        assert_eq!(info["state"], "missing");
        let bad = Controls::from_json(&json!({"keyBindings":[{"keyName":"Screenshot","pressType":"DoubleClick","variants":[{"keyCode":"P"}]}]})).unwrap();
        assert_eq!(info["keys"], json!([]));
        sync_binding(&mut info, &mut key, Ok(&bad), "", true);
        assert_eq!(info["state"], "no key");
        assert_eq!(virtual_key("F25"), None);
        assert_eq!(virtual_key("Alpha2"), Some(50));
        assert_eq!(virtual_key("Keypad3"), Some(99));
    }

    #[test]
    fn screenshot_slots_keep_order_and_select_only_current_plain_keys() {
        let c = Controls::from_json(&json!({"keyBindings":[
            {"keyName":"Console","variants":[{"keyCode":["F12"]},{"keyCode":["LeftAlt","Print"]}]},
            {"keyName":"screenshot","pressType":"DoubleClick","variants":[{"keyCode":"P"}]},
            {"keyName":"MakeScreenshot","variants":[{"keyCode":"Print"},{"keyCode":["f12"]}]},
            {"keyName":"TakeScreenshot","variants":[{"keyCode":["SysReq"]},{"keyCode":"F12"},
                {"keyCode":["LeftControl","P"]},{"keyCode":["Mouse1"]},{"keyCode":["F11"],"isAxis":true}]}
        ]})).unwrap();
        let mut info = json!({"state":"off"});
        let mut key = None;
        assert!(sync_binding(&mut info, &mut key, Ok(&c), "F12", false));
        assert_eq!(key, None);
        assert_eq!(info["key"], "F12");
        assert_eq!(info["keys"], json!(["Print", "F12"]));
        assert_eq!(info["consoleConflict"], true);
        assert_eq!(info["state"], "off");
        assert!(sync_binding(&mut info, &mut key, Ok(&c), "F12", true));
        assert_eq!(key, Some(123));
        assert_eq!(info["state"], "waiting");
        assert!(sync_binding(&mut info, &mut key, Ok(&c), "F11", true));
        assert_eq!(key, Some(44));
        assert_eq!(info["key"], "Print");
        assert_eq!(info["consoleConflict"], false);
    }

    #[test]
    fn changing_only_the_alternate_or_console_key_does_not_resume_a_paused_binding() {
        let controls = |alternate: &str, console: &str| {
            Controls::from_json(&json!({"keyBindings":[
                {"keyName":"console","variants":[{"keyCode":console}]},
                {"keyName":"Screenshot","variants":[{"keyCode":"Pause"},{"keyCode":[alternate]}]}
            ]}))
            .unwrap()
        };
        let mut info = json!({"state":"off"});
        let mut key = None;
        sync_binding(
            &mut info,
            &mut key,
            Ok(&controls("F10", "F12")),
            "F12",
            true,
        );
        assert_eq!(key, Some(19));
        assert_eq!(info["consoleConflict"], false);
        info["state"] = "unconfirmed".into();
        assert!(sync_binding(
            &mut info,
            &mut key,
            Ok(&controls("F9", "F12")),
            "",
            true
        ));
        assert_eq!(info["keys"], json!(["Pause", "F9"]));
        assert!(sync_binding(
            &mut info,
            &mut key,
            Ok(&controls("F9", "pause")),
            "",
            true
        ));
        assert_eq!(info["consoleConflict"], true);
        assert_eq!(info["state"], "unconfirmed");
        assert!(sync_binding(&mut info, &mut key, Err("invalid"), "", false));
        assert_eq!(key, None);
        assert_eq!(info["consoleConflict"], false);
        assert!(info["key"].is_null());
        assert_eq!(info["state"], "off");
        assert_eq!(info["bindingError"], "invalid");
    }
}
