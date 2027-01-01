use crate::profile;
use serde_json::{json, Value};
use windows::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::*};

const ACTIONS: [(&str, &[&str]); 8] = [
    ("toggle", &["Ctrl+Alt+H", "Ctrl+Shift+M", "Alt+Shift+M"]),
    ("lock", &["Ctrl+Alt+K", "Ctrl+Shift+L", "Alt+Shift+L"]),
    ("zoomIn", &["Ctrl+Alt+PageUp", "Ctrl+Alt+Right"]),
    ("zoomOut", &["Ctrl+Alt+PageDown", "Ctrl+Alt+Left"]),
    ("nextTarget", &["Ctrl+Alt+B", "Ctrl+Shift+N"]),
    ("done", &["Ctrl+Alt+J", "Ctrl+Shift+K"]),
    ("side", &["Ctrl+Alt+X", "Ctrl+Shift+E"]),
    ("aim", &["Ctrl+Alt+Z", "Ctrl+Shift+A"]),
];

const KEYS: &[(u16, &str, &str)] = &[
    (8, "Backspace", "Backspace"),
    (9, "Tab", "Tab"),
    (13, "Enter", "Enter"),
    (27, "Escape", "Escape"),
    (32, "Space", "Space"),
    (33, "PageUp", "PageUp"),
    (34, "PageDown", "PageDown"),
    (35, "End", "End"),
    (36, "Home", "Home"),
    (37, "Left", "ArrowLeft"),
    (38, "Up", "ArrowUp"),
    (39, "Right", "ArrowRight"),
    (40, "Down", "ArrowDown"),
    (45, "Insert", "Insert"),
    (46, "Delete", "Delete"),
    (106, "nummult", "NumpadMultiply"),
    (107, "numadd", "NumpadAdd"),
    (109, "numsub", "NumpadSubtract"),
    (110, "numdec", "NumpadDecimal"),
    (111, "numdiv", "NumpadDivide"),
    (186, ";", "Semicolon"),
    (187, "=", "Equal"),
    (188, ",", "Comma"),
    (189, "-", "Minus"),
    (190, ".", "Period"),
    (191, "/", "Slash"),
    (192, "`", "Backquote"),
    (219, "[", "BracketLeft"),
    (220, "\\", "Backslash"),
    (221, "]", "BracketRight"),
    (222, "'", "Quote"),
];

pub(super) fn code(vk: u16) -> String {
    match vk {
        48..=57 => format!("Digit{}", vk - 48),
        65..=90 => format!("Key{}", vk as u8 as char),
        96..=105 => format!("Numpad{}", vk - 96),
        112..=135 => format!("F{}", vk - 111),
        _ => KEYS
            .iter()
            .find(|row| row.0 == vk)
            .map_or("", |row| row.2)
            .to_owned(),
    }
}

fn accelerator(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut parts = s.trim().split('+').rev();
    let key = parts.next()?.to_ascii_lowercase();
    let mut mods = MOD_NOREPEAT;
    for s in parts {
        mods |= match s.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "commandorcontrol" => MOD_CONTROL,
            "alt" => MOD_ALT,
            "shift" => MOD_SHIFT,
            "super" | "win" => MOD_WIN,
            _ => return None,
        };
    }
    let vk = if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() {
        key.as_bytes()[0].to_ascii_uppercase() as u16
    } else if let Some(n) = key
        .strip_prefix('f')
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|n| (1..=24).contains(n))
    {
        111 + n
    } else if let Some(n) = key
        .strip_prefix("num")
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|n| *n <= 9)
    {
        96 + n
    } else {
        KEYS.iter()
            .find(|(_, s, _)| s.eq_ignore_ascii_case(&key))?
            .0
    };
    if mods == MOD_NOREPEAT && !(96..=135).contains(&vk) {
        return None;
    }
    Some((mods, vk as u32))
}

pub(super) fn action(id: usize) -> Option<&'static str> {
    ACTIONS.get(id.checked_sub(1)?).map(|p| p.0)
}

pub(super) fn unregister(hwnd: HWND) {
    for id in 1..=ACTIONS.len() {
        unsafe {
            let _ = UnregisterHotKey(hwnd, id as i32);
        }
    }
}

pub(super) fn register(hwnd: HWND, settings: &mut Value) -> (Value, bool) {
    unregister(hwnd);
    let mut status = json!({});
    let defaults = profile::defaults();
    let mut changed = false;
    for (i, (name, others)) in ACTIONS.iter().enumerate() {
        let try_key = |text: &str| {
            accelerator(text).is_some_and(|(mods, vk)| unsafe {
                RegisterHotKey(hwnd, (i + 1) as i32, mods, vk).is_ok()
            })
        };
        let value = settings["hotkeys"][*name].as_str().unwrap_or("").trim();
        if value.is_empty() {
            status[*name] = "off".into();
            continue;
        }
        let mut ok = try_key(value);
        if !ok && defaults["hotkeys"][*name] == value {
            for &alt in *others {
                if settings["hotkeys"].as_object().is_some_and(|map| {
                    map.values()
                        .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(alt)))
                }) {
                    continue;
                }
                if try_key(alt) {
                    settings["hotkeys"][*name] = alt.into();
                    changed = true;
                    ok = true;
                    break;
                }
            }
        }
        status[*name] = if ok { "ok" } else { "failed" }.into();
    }
    (status, changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hotkeys_preserve_letters_and_reject_bare_typing() {
        assert_eq!(accelerator("M"), None);
        assert_eq!(
            accelerator("Ctrl+Alt+M"),
            Some((MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 77))
        );
        assert_eq!(accelerator("PageUp"), None);
        assert_eq!(accelerator("F24").unwrap().1, 135);
        assert!(accelerator("F25").is_none());
        for (vk, name, js) in KEYS {
            assert_eq!(code(*vk), *js);
            assert_eq!(accelerator(&format!("Ctrl+{name}")).unwrap().1, *vk as u32);
        }
    }
}
