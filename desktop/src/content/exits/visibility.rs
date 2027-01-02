//! One set of visibility rules for map markers, the exit list and the route planner.

use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

pub fn for_character(exit: &Value, side: &str) -> bool {
    match side {
        "pmc" => exit["faction"] != "scav",
        "scav" => exit["faction"] != "pmc",
        _ => true,
    }
}

// A shared exit can be the same physical door as a side-specific one. Match
// all coordinates, including the floor. Names alone are ambiguous.
pub fn shared_duplicate(exit: &Value, extracts: &Value, side: &str) -> bool {
    !side.is_empty()
        && exit["faction"] == "shared"
        && exit["name"].as_str().is_some_and(|s| !s.is_empty())
        && exit["x"].is_number()
        && exit["z"].is_number()
        && extracts.as_array().is_some_and(|list| {
            list.iter().any(|other| {
                other["faction"] == side
                    && other["id"] != exit["id"]
                    && other["name"] == exit["name"]
                    && ["x", "y", "z", "top", "bottom"].iter().all(|&k| {
                        other.get(k) == exit.get(k)
                            || (exit[k].is_number() && other[k].as_f64() == exit[k].as_f64())
                    })
            })
        })
}

pub fn candidate(exit: &Value, info: &Value) -> bool {
    for_character(exit, info["side"].as_str().unwrap_or_default())
        && (exit["faction"] == "scav"
            || ["blocked", "hidden"].iter().all(|&k| {
                !info[k]
                    .as_array()
                    .is_some_and(|ids| ids.contains(&exit["id"]))
            }))
}

pub fn visible(exit: &Value, info: &Value, show: &Value) -> bool {
    if show[exit["faction"].as_str().unwrap_or_default()] == false {
        return false;
    }
    if info.is_null() {
        return true;
    }
    let id = exit["id"].as_str().unwrap_or_default();
    if !candidate(exit, info)
        || (show["exitsExtra"] == false
            && exit["faction"] != "scav"
            && !info["needs"][id].is_null())
    {
        return false;
    }
    show["exitsUnlisted"] == true
        || info["numbers"][id].as_u64().is_some_and(|n| n > 0)
        || info["listed"] != true && info["numbers"].as_object().is_none_or(|m| m.is_empty())
}

// A list confirmed in this raid wins even if unlisted exits are shown for
// reference. Prefer unconditional exits, then free ones, then any valid exit.
pub fn route_exits(extracts: &Value, info: &Value, show: &Value) -> Value {
    if info["side"] != "pmc" {
        return json!([]);
    }
    let mut filter = if show.is_object() {
        show.clone()
    } else {
        json!({})
    };
    filter["exitsUnlisted"] = false.into();
    let mut chosen = Vec::new();
    let mut best = 3;
    for exit in extracts
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| visible(e, info, &filter))
    {
        let id = exit["id"].as_str().unwrap_or_default();
        let rank = if !info["needs"][id].is_null() {
            2
        } else if !info["chance"][id].is_null() {
            1
        } else {
            0
        };
        if rank < best {
            chosen.clear();
            best = rank;
        }
        if rank == best {
            chosen.push(exit.clone());
        }
    }
    Value::Array(chosen)
}

pub fn short_name(name: &str) -> String {
    static PARENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\([^)]*\)").unwrap());
    let stripped = PARENS.replace_all(name, " ");
    let words: Vec<_> = stripped.split_whitespace().collect();
    let full = words.join(" ");
    let len = |s: &str| s.encode_utf16().count();
    let truncate = |s: &str| s.chars().take(15).collect::<String>();
    if len(&full) <= 15 {
        return full;
    }
    let word = |n: usize| words.get(n).copied().unwrap_or("");
    let (a, b, c) = (word(0), word(1), word(2));
    if b == "to" && !c.is_empty() {
        return match a {
            "Railroad" => format!("Rail to {c}"),
            "Passage" => truncate(&format!("{c} Pass")),
            _ => truncate(&words[2..].join(" ")),
        };
    }
    if a == "Smugglers'" && !b.is_empty() {
        return b.to_owned();
    }
    if matches!(
        b.to_ascii_lowercase().as_str(),
        "in" | "by" | "near" | "between"
    ) && !c.is_empty()
    {
        let place = if c == "the" && words.len() > 3 {
            word(3)
        } else {
            c
        };
        return if a == "Hole" {
            truncate(&format!("Hole in {place}"))
        } else {
            truncate(place)
        };
    }
    if a == "Near" && !b.is_empty() {
        return truncate(b);
    }
    let mut label = a.to_owned();
    if !b.is_empty() && len(a) + len(b) < 15 {
        label.push(' ');
        label.push_str(b);
    }
    if matches!(c, "North" | "South" | "East" | "West") {
        label.push(' ');
        label.push_str(&c[..1]);
    }
    if len(&label) > 15 {
        format!("{}…", label.chars().take(14).collect::<String>())
    } else {
        label
    }
}
