use serde_json::{json, Value};
use std::io;
use std::path::Path;

pub const PACK_BIT: u32 = 1 << 9;
pub const EXITS_BIT: u32 = 1 << 10;
pub(super) const AIM: u32 = 1 << 11;

#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub name: String,
    pub vk: u16,
    pub double: bool,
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

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Behavior {
    pub sprint_toggle: bool,
    pub duck: Action,
    pub prone: Action,
    pub walk: Action,
    pub jump: Action,
    pub aim: Action,
}

#[derive(Clone, Debug, Default)]
pub struct Controls {
    pub sensitivity: Option<f64>,
    pub aiming_sensitivity: Option<f64>,
    pub shot: Option<Binding>,
    pub pack: Option<Binding>,
    pub exits: Option<Binding>,
    pub(super) behavior: Behavior,
    groups: [Vec<u16>; 12],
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

fn key_code(variant: &Value) -> Option<(&str, u16)> {
    let code = field(variant, "keyCode");
    let name = match code.as_array().map(Vec::as_slice) {
        Some([v]) => v.as_str()?,
        Some(_) => return None,
        None => code.as_str()?,
    };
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
    list(key, "variants").iter().find_map(|v| {
        let (name, vk) = key_code(v)?;
        if is_axis(v) || name.starts_with("Mouse") {
            return None;
        }
        Some(Binding {
            name: name.to_owned(),
            vk,
            double: field(key, "pressType") == "DoubleClick",
            timeout,
        })
    })
}

fn push_key(group: &mut Vec<u16>, value: &Value) {
    if let Some((_, vk)) = key_code(value) {
        if !group.contains(&vk) {
            group.push(vk);
        }
    }
}

impl Controls {
    pub fn from_json(data: &Value) -> Result<Self, &'static str> {
        let keys = field(data, "keyBindings").as_array().ok_or("invalid")?;
        let timeout = number(data, "DoubleClickTimeout")
            .filter(|v| *v > 0.0)
            .unwrap_or(0.3);
        let find = |name: &str| keys.iter().find(|k| field(k, "keyName") == name);
        let shot = keys
            .iter()
            .find(|key| {
                let name = field(key, "keyName").as_str().unwrap_or_default();
                ["Screenshot", "MakeScreenshot", "TakeScreenshot"]
                    .iter()
                    .any(|n| name.eq_ignore_ascii_case(n))
            })
            .filter(|key| {
                !field(key, "pressType")
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .contains("double")
            });
        let mut controls = Self {
            sensitivity: number(data, "MouseSensitivity"),
            aiming_sensitivity: number(data, "MouseAimingSensitivity"),
            shot: shot.and_then(|key| binding(key, timeout)),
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
        behavior.sprint_toggle = find("Sprint").is_some_and(|k| field(k, "pressType") == "Press");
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
        Ok(controls)
    }

    /// The bit for each group is 1 << index. Defaults cover movement only.
    pub fn groups(&self, live_move: bool, pack: bool, exits: bool) -> [Vec<u16>; 12] {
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
            out[9].push(b.vk);
        }
        if let Some(b) = self.exits.as_ref().filter(|_| exits) {
            out[10].push(b.vk);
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

/// Always clear the old screenshot key on a read failure or unsupported binding.
pub fn sync_binding(
    info: &mut Value,
    key: &mut Option<Binding>,
    result: Result<&Controls, &'static str>,
    available: bool,
) -> bool {
    *key = result.ok().and_then(|ctl| ctl.shot.clone());
    let name = key.as_ref().map(|b| b.name.as_str());
    let error = result.err().or_else(|| name.is_none().then_some("no key"));
    let changed = info["key"].as_str() != name || info["bindingError"].as_str() != error;
    if changed {
        info["key"] = json!(name);
        info["bindingError"] = json!(error);
        info["state"] = json!(error.unwrap_or(if available { "waiting" } else { "failed" }));
    }
    changed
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
        assert!(c.behavior.sprint_toggle);
        assert_eq!(c.behavior.aim, Action::Hold);
        assert_eq!(c.shot.as_ref().unwrap().vk, 123);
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
                vec![2]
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
            sync_binding(&mut info, &mut key, Ok(&c), true);
            assert_eq!(key.as_ref().unwrap().vk, 44);
            assert_eq!(info["state"], "waiting");
            assert!(!sync_binding(&mut info, &mut key, Ok(&c), true));
        }
        std::fs::write(&file, "{}").unwrap();
        assert_eq!(read_controls(&file).unwrap_err(), "invalid");
        std::fs::remove_file(&file).unwrap();
        assert!(sync_binding(
            &mut info,
            &mut key,
            read_controls(&file).as_ref().map_err(|e| *e),
            true
        ));
        assert!(key.is_none());
        assert_eq!(info["state"], "missing");
        let bad = Controls::from_json(&json!({"keyBindings":[{"keyName":"Screenshot","pressType":"DoubleClick","variants":[{"keyCode":"P"}]}]})).unwrap();
        sync_binding(&mut info, &mut key, Ok(&bad), true);
        assert_eq!(info["state"], "no key");
        assert_eq!(virtual_key("F25"), None);
        assert_eq!(virtual_key("Alpha2"), Some(50));
        assert_eq!(virtual_key("Keypad3"), Some(99));
    }
}
