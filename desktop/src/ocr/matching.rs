use super::text::{edit_distance, fold};
use crate::content::exits::{for_character, shared_duplicate};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

const CONFIDENT: f64 = 0.8;

fn margin(score: f64) -> f64 {
    if score >= 0.97 {
        0.03
    } else {
        0.1
    }
}

fn look_cost(a: u8, b: u8) -> f64 {
    // Different digits distinguish exits such as Gate 2 and Gate 3.
    if a.is_ascii_digit() && b.is_ascii_digit() {
        return 2.0;
    }
    const SIMILAR: [&[u8]; 12] = [
        b"0oqd",
        b"1liIjt!|",
        b"5s",
        b"8b",
        b"2z",
        b"6g",
        b"9gq",
        b"ce",
        b"uv",
        b"nh",
        b"il",
        b"rn",
    ];
    if SIMILAR.iter().any(|g| g.contains(&a) && g.contains(&b)) {
        0.25
    } else {
        1.0
    }
}

fn likeness(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let distance = edit_distance(a.as_bytes(), b.as_bytes(), look_cost);
    (1.0 - distance / a.len().max(b.len()) as f64).max(0.0)
}

fn tokens(name: &str) -> Vec<String> {
    // The tight "UN" of the game's font is often read as "IJN" or "1-IN".
    // Several maps have a V-Ex both with and without it in the name.
    static UN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(^|[\s(])(?:[Il1|]J|[Il1|]-[Il1|])N\b").unwrap());
    UN.replace_all(&fold(name), "${1}UN")
        .to_lowercase()
        .replace(['\'', '"'], "")
        .replace('&', " and ")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

struct Name {
    forms: Vec<String>,
    shortened: Vec<String>,
}

impl Name {
    fn new(name: &str) -> Self {
        static PARENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\([^)]*\)?").unwrap());
        static SUFFIX: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)(co-?op|flare)(?-u:\b)\s*$").unwrap());
        let full = tokens(name);
        let stripped = PARENS.replace_all(name, " ");
        let bare = tokens(&SUFFIX.replace(&stripped, " "));
        let mut forms = vec![full.concat()];
        let short = bare.concat();
        if !short.is_empty() && short != forms[0] {
            forms.push(short);
        }
        for words in [&full, &bare] {
            if words.len() > 2 && words[0] == "transit" && words[1] == "to" {
                let destination = words[2..].concat();
                if !forms.contains(&destination) {
                    forms.push(destination);
                }
            }
        }
        forms.retain(|s| !s.is_empty());
        // OCR can attach one or two status words to a name.
        let shortened = (1..=2)
            .filter(|&n| n < full.len())
            .map(|n| full[..full.len() - n].concat())
            .collect();
        Self { forms, shortened }
    }

    fn score(&self, known: &Self) -> f64 {
        let mut best: f64 = 0.0;
        for (i, read) in self.forms.iter().enumerate() {
            for (j, target) in known.forms.iter().enumerate() {
                let penalty = if i == 0 && j == 0 { 0.0 } else { 0.02 };
                best = best.max(likeness(read, target) - penalty);
            }
        }
        for (i, read) in self.shortened.iter().enumerate() {
            for target in &known.forms {
                best = best.max(likeness(read, target) - 0.08 * (i + 1) as f64);
            }
        }
        (best * 1000.0).round() / 1000.0
    }
}

fn name(item: &Value) -> &str {
    item["name"].as_str().unwrap_or_default()
}

struct Group<'a> {
    rows: Vec<&'a Value>,
    candidates: Vec<&'a Value>,
    scores: Vec<Vec<f64>>,
}

struct Pair<'a> {
    row: &'a Value,
    candidate: &'a Value,
    score: f64,
}

impl Pair<'_> {
    fn result(&self, exit: bool) -> Value {
        let score = if self.score == 1.0 {
            json!(1)
        } else {
            json!(self.score)
        };
        let mut item = json!({});
        if let Some(id) = self.candidate.get("id") {
            item["id"] = id.clone();
        }
        if exit {
            if let Some(key) = self.candidate.get("key") {
                item["key"] = key.clone();
            }
        }
        item["n"] = self.row["n"].clone();
        if exit {
            item["name"] = self.candidate["name"].clone();
            // The game lists it, but not as open in this raid.
            if self.row["status"].as_str().is_some_and(|s| s.contains('?')) {
                item["uncertain"] = true.into();
            }
        }
        item["score"] = score;
        item
    }
}

fn reject(row: &Value, why: &str) -> Value {
    let mut unmatched = row.clone();
    unmatched["why"] = why.into();
    unmatched
}

impl<'a> Group<'a> {
    fn new(rows: &'a Value, kind: &str, candidates: &'a Value) -> Self {
        let rows: Vec<_> = rows
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["kind"] == kind)
            .collect();
        let candidates: Vec<_> = candidates
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| !name(c).is_empty())
            .collect();
        let known: Vec<_> = candidates.iter().map(|c| Name::new(name(c))).collect();
        let scores = rows
            .iter()
            .map(|row| {
                let read = Name::new(name(row));
                known.iter().map(|target| read.score(target)).collect()
            })
            .collect();
        Self {
            rows,
            candidates,
            scores,
        }
    }

    // Only rows with all near matches on the same side can identify the
    // character. Conflicting evidence leaves both sides in the candidate pool.
    fn side(&self) -> &'static str {
        let mut pmc = false;
        let mut scav = false;
        for scores in &self.scores {
            let top = scores.iter().copied().fold(0.0, f64::max);
            if top < CONFIDENT {
                continue;
            }
            let mut near = self
                .candidates
                .iter()
                .zip(scores)
                .filter(|(_, s)| **s >= CONFIDENT && top - **s < margin(top));
            if near.clone().all(|(c, _)| c["faction"] == "pmc") {
                pmc = true;
            } else if near.all(|(c, _)| c["faction"] == "scav") {
                scav = true;
            }
        }
        match (pmc, scav) {
            (true, false) => "pmc",
            (false, true) => "scav",
            _ => "",
        }
    }

    fn ordered(&self, unmatched: &mut Vec<Value>) -> Vec<usize> {
        let mut numbered = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            if let Some(n) = row["n"].as_f64().filter(|&n| n >= 1.0) {
                numbered.push((i, n));
            } else {
                unmatched.push(reject(row, "number"));
            }
        }
        // Both neighbors are suspect in an inversion, even if each was
        // recognized as a clean digit. Keep the original diagnostic order.
        let mut bad = vec![false; self.rows.len()];
        for pair in numbered.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if b.1 <= a.1 {
                for i in [b.0, a.0] {
                    if !bad[i] {
                        unmatched.push(reject(self.rows[i], "order"));
                        bad[i] = true;
                    }
                }
            }
        }
        numbered
            .into_iter()
            .filter_map(|(i, _)| (!bad[i]).then_some(i))
            .collect()
    }

    fn assign(&self, pool: &[usize], unmatched: &mut Vec<Value>) -> Vec<Pair<'a>> {
        let ordered = self.ordered(unmatched);
        let mut ranked = Vec::new();
        for &i in &ordered {
            for &j in pool {
                let score = self.scores[i][j];
                if score >= CONFIDENT {
                    ranked.push((i, j, score));
                }
            }
        }
        // A stable sort preserves row and map order on ties.
        ranked.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut choice = vec![None; self.rows.len()];
        let mut owner = vec![None; self.candidates.len()];
        for (i, j, _) in ranked {
            if choice[i].is_none() && owner[j].is_none() {
                choice[i] = Some(j);
                owner[j] = Some(i);
            }
        }

        let mut good = Vec::new();
        for i in ordered {
            let row = self.rows[i];
            let Some(j) = choice[i] else {
                unmatched.push(reject(row, "name"));
                continue;
            };
            let candidate = self.candidates[j];
            let score = self.scores[i][j];
            let mut rivals = Vec::new();
            for &k in pool {
                let rival = self.scores[i][k];
                if k == j || rival < CONFIDENT || score - rival >= margin(score) {
                    continue;
                }
                if owner[k].is_some_and(|other| other != i && self.scores[other][k] > rival) {
                    continue;
                }
                rivals.push(&self.candidates[k]["id"]);
            }
            if rivals.is_empty() {
                good.push(Pair {
                    row,
                    candidate,
                    score,
                });
            } else {
                let mut item = reject(row, "ambiguous");
                rivals.insert(0, &candidate["id"]);
                item["candidates"] = json!(rivals);
                unmatched.push(item);
            }
        }
        // Removing the two rows at an inversion can still leave the
        // remaining partial matches out of order (e.g. 5, 6, 1, 2).
        good.sort_by(|a, b| {
            a.row["n"]
                .as_f64()
                .unwrap()
                .total_cmp(&b.row["n"].as_f64().unwrap())
        });
        good
    }

    fn whole(&self, pairs: &[Pair<'_>]) -> bool {
        !pairs.is_empty()
            && pairs.len() == self.rows.len()
            && pairs
                .iter()
                .enumerate()
                .all(|(i, p)| p.row["n"].as_f64() == Some((i + 1) as f64))
    }
}

/// Match the rows from parse_panel against the map, preserving each rejected
/// row and its reason. Only a complete, unambiguous exit list is marked sure.
pub fn match_panel(rows: &Value, extracts: &Value, transits: &Value, faction: &str) -> Value {
    let exits = Group::new(rows, "exfil", extracts);
    let links = Group::new(rows, "transit", transits);
    let side = match faction {
        "pmc" | "scav" => faction,
        _ => exits.side(),
    };
    let pool: Vec<_> = exits
        .candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            (for_character(c, side) && !shared_duplicate(c, extracts, side)).then_some(i)
        })
        .collect();
    let mut unmatched = Vec::new();
    let matched = exits.assign(&pool, &mut unmatched);
    let linked = links.assign(
        &(0..links.candidates.len()).collect::<Vec<_>>(),
        &mut unmatched,
    );
    let pmc = matched.iter().any(|p| p.candidate["faction"] == "pmc");
    let scav = matched.iter().any(|p| p.candidate["faction"] == "scav");
    let unique = matched.iter().enumerate().all(|(i, p)| {
        matched[..i]
            .iter()
            .all(|q| p.candidate["id"] != q.candidate["id"])
    });
    json!({
        "exits": matched.iter().map(|p| p.result(true)).collect::<Vec<_>>(),
        "transits": linked.iter().map(|p| p.result(false)).collect::<Vec<_>>(),
        "unmatched": unmatched,
        "sure": exits.whole(&matched) && !(pmc && scav) && unique,
        "transitsSure": links.whole(&linked),
        "faction": (!side.is_empty()).then_some(side)
    })
}
