use super::text::{fold, read_tag, Kind, Tag};
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::LazyLock;

struct Part {
    text: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn bounds(v: &Value) -> Option<[f64; 4]> {
    let h = v["h"].as_f64()?;
    if h <= 0.0 {
        return None;
    }
    Some([v["x"].as_f64()?, v["y"].as_f64()?, v["w"].as_f64()?, h])
}

struct Word {
    text: String,
    left: f64,
    right: f64,
}

#[derive(Default)]
struct Line {
    parts: Vec<Part>,
    middle: f64,
    height: f64,
}

struct VisualRow {
    words: Vec<Word>,
    middle: f64,
    height: f64,
    boxed: bool,
}

impl Line {
    fn into_row(mut self, boxed: bool) -> VisualRow {
        self.parts.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut words = Vec::new();
        for part in self.parts {
            // A whole line may have just one box. Estimate positions using
            // the same UTF-16 text lengths as the original reader.
            let per = part.w / part.text.encode_utf16().count().max(1) as f64;
            let mut left = part.x;
            for text in part.text.split(' ') {
                let len = text.encode_utf16().count() as f64;
                words.push(Word {
                    text: text.to_owned(),
                    left,
                    right: left + per * len,
                });
                left += per * (len + 1.0);
            }
        }
        VisualRow {
            words,
            middle: self.middle,
            height: self.height,
            boxed,
        }
    }
}

fn visual_rows(lines: &Value) -> Vec<VisualRow> {
    let mut parts = Vec::new();
    let mut boxed = true;
    for line in lines.as_array().into_iter().flatten() {
        let text = fold(
            line.as_str()
                .or_else(|| line["text"].as_str())
                .unwrap_or_default(),
        );
        if text.is_empty() {
            continue;
        }
        let line_box = bounds(line);
        if line_box.is_some() {
            if let Some(words) = line["words"]
                .as_array()
                .filter(|words| !words.is_empty() && words.iter().all(|w| bounds(w).is_some()))
            {
                for word in words {
                    let text = fold(word["text"].as_str().unwrap_or_default());
                    if !text.is_empty() {
                        let [x, y, w, h] = bounds(word).unwrap();
                        parts.push(Part { text, x, y, w, h });
                    }
                }
                continue;
            }
        } else {
            boxed = false;
        }
        let [x, y, w, h] = line_box.unwrap_or_default();
        parts.push(Part { text, x, y, w, h });
    }
    if !boxed {
        return parts
            .into_iter()
            .map(|p| {
                Line {
                    parts: vec![p],
                    ..Line::default()
                }
                .into_row(false)
            })
            .collect();
    }

    // Windows may report the name, tag and clock as separate lines in any order.
    let center = |p: &Part| p.y + p.h / 2.0;
    parts.sort_by(|a, b| center(a).total_cmp(&center(b)));
    let mut rows: Vec<Line> = Vec::new();
    for part in parts {
        let y = center(&part);
        let row = rows
            .iter_mut()
            .rev()
            .take(4)
            .find(|r| (y - r.middle).abs() <= 0.45 * part.h.max(4.0).min(r.height.max(4.0)));
        if let Some(r) = row {
            let n = r.parts.len() as f64;
            r.middle = (r.middle * n + y) / (n + 1.0);
            r.height = (r.height * n + part.h) / (n + 1.0);
            r.parts.push(part);
        } else {
            rows.push(Line {
                middle: y,
                height: part.h,
                parts: vec![part],
            });
        }
    }
    rows.sort_by(|a, b| a.middle.total_cmp(&b.middle));
    rows.into_iter().map(|r| r.into_row(true)).collect()
}

// Join up to four fragments (e.g. "EX FIL 01"). Penalize joins so that
// the first word of the exit name stays separate from a legible tag.
fn find_tag(words: &[Word]) -> Option<(usize, usize, Tag)> {
    for at in 0..words.len() {
        let mut joined = String::new();
        let mut best: Option<(usize, usize, Tag)> = None;
        for (i, w) in words[at..].iter().take(4).enumerate() {
            joined.push_str(&w.text);
            if joined.encode_utf16().count() > 11 {
                break;
            }
            if let Some(mut tag) = read_tag(&joined) {
                tag.cost += 0.2 * i as f64;
                if best.as_ref().is_none_or(|(_, _, old)| tag.cost < old.cost) {
                    best = Some((at, at + i + 1, tag));
                }
            }
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

fn joined(words: &[Word]) -> String {
    words
        .iter()
        .map(|word| word.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn append_text(text: &mut String, suffix: &str) {
    if !text.is_empty() && !suffix.is_empty() {
        text.push(' ');
    }
    text.push_str(suffix);
}

fn split_status(mut text: &str) -> (String, String) {
    static TIMER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"[\s\-.,:;|·•*'"]*(?:(?:[0-9?OoIl]{1,2}\s?[:;]\s?){1,2}[0-9?OoIl]{2}|\?[\s?:;.,·•'"]*)[\s.,:;|·•*'"]*$"#
    ).unwrap()
    });
    let mut status = String::new();
    for _ in 0..3 {
        let Some(m) = TIMER.find(text) else { break };
        status = format!("{} {status}", m.as_str()).trim().to_owned();
        text = &text[..m.start()];
    }
    if !text.bytes().any(|b| b.is_ascii_alphanumeric()) {
        status = format!("{text} {status}").trim().to_owned();
        text = "";
    }
    let edge = |c: char| c.is_whitespace() || "-.,:;|·•*'\"_~=".contains(c);
    (
        text.trim_matches(edge).to_owned(),
        status.trim_matches(edge).to_owned(),
    )
}

#[derive(Serialize)]
struct Position {
    y: i64,
    h: i64,
    x: i64,
}

#[derive(Serialize)]
struct Row {
    kind: Kind,
    n: Option<u8>,
    name: String,
    extra: String,
    status: String,
    clean: bool,
    tag: String,
    #[serde(flatten)]
    pos: Option<Position>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settled: Option<&'static str>,
}

impl VisualRow {
    fn tagged_row(&self, start: usize, end: usize, tag: Tag) -> Row {
        let rest = &self.words[end..];
        let split = if self.boxed {
            rest.windows(2)
                .position(|pair| pair[1].left - pair[0].right > 4.0 * self.height.max(6.0))
                .map(|i| i + 1)
        } else {
            None
        };
        let (words, tail) = rest.split_at(split.unwrap_or(rest.len()));
        let (name, mut status) = split_status(&joined(words));
        append_text(&mut status, &joined(tail));
        let round = |v: f64| (v + 0.5).floor() as i64;
        Row {
            kind: tag.kind,
            n: tag.n,
            name,
            extra: String::new(),
            status,
            clean: tag.clean,
            tag: joined(&self.words[start..end]),
            pos: self.boxed.then(|| Position {
                y: round(self.middle),
                h: round(self.height),
                x: round(self.words[start].left),
            }),
            settled: None,
        }
    }
}

// Infer numbers in each independent sequence. Trust an OCR substitution
// only when supported by the adjacent rows. Missing numbers stay unknown.
fn settle_numbers(rows: &mut [Row], kind: Kind) {
    let seq: Vec<_> = rows.iter_mut().filter(|r| r.kind == kind).collect();
    let mut above = Some(0);
    let mut before_y = None;
    let mut rows = seq.into_iter().peekable();
    while let Some(row) = rows.next() {
        let next = rows.peek();
        let below = next.and_then(|r| r.n);
        let next_y = next.and_then(|r| r.pos.as_ref()).map(|p| p.y);
        let close = match (before_y, next_y, &row.pos) {
            (Some(y0), Some(y1), Some(pos)) => (y1 as f64 - y0 as f64) < 6.5 * pos.h.max(8) as f64,
            _ => true,
        };
        let expected = above.map(|n| n + 1);
        if close && above.zip(below).is_some_and(|(a, b)| b == a + 2) {
            if row.n != expected {
                row.settled = Some("between");
            }
            row.n = expected;
        } else if !row.clean {
            if row.n == expected && row.n.is_some_and(|n| below.is_none_or(|b| b > n)) {
                row.settled = Some("sequence");
            } else {
                row.n = None;
            }
        }
        above = row.n;
        before_y = row.pos.as_ref().map(|p| p.y);
    }
}

/// The right edge, middle and height of each tag, in picture pixels.
#[cfg(any(windows, test))]
pub(super) fn tags(lines: &Value) -> Vec<[f64; 3]> {
    visual_rows(lines)
        .iter()
        .filter(|v| v.boxed)
        .filter_map(|v| {
            let (_, end, _) = find_tag(&v.words)?;
            Some([v.words[end - 1].right, v.middle, v.height])
        })
        .collect()
}

/// A single tagged row is insufficient evidence of an exit list.
pub fn looks_like_panel(lines: &Value) -> bool {
    visual_rows(lines)
        .iter()
        .filter(|v| find_tag(&v.words).is_some())
        .nth(1)
        .is_some()
}

/// Return the rows in visual order, including uncertain reads for diagnostics.
pub fn parse_panel(lines: &Value) -> Value {
    let visual = visual_rows(lines);
    let mut rows = Vec::new();
    let mut open = None;
    for v in &visual {
        if let Some((at, end, tag)) = find_tag(&v.words) {
            rows.push(v.tagged_row(at, end, tag));
            open = Some((v, 0));
            continue;
        }
        let Some((header, taken)) = open else {
            continue;
        };
        let row = rows.last_mut().unwrap();
        let dy = v.middle - header.middle;
        let belongs = if let Some(pos) = &row.pos {
            dy > 0.0
                && dy < 2.1 * header.height.max(v.height)
                && v.words.last().unwrap().right > pos.x as f64
                && v.words[0].left > pos.x as f64 - 2.0 * header.height
        } else {
            taken == 0
        };
        if !belongs {
            if !v.boxed || dy > 2.1 * header.height {
                open = None;
            }
            continue;
        }
        let (name, status) = split_status(&joined(&v.words));
        if !v.boxed && row.name.is_empty() && !name.is_empty() {
            row.name = name;
        } else if !name.is_empty() {
            append_text(&mut row.extra, &name);
        } else if row.status.is_empty() {
            row.status = status;
        }
        open = (taken == 0).then_some((header, taken + 1));
    }
    settle_numbers(&mut rows, Kind::Exfil);
    settle_numbers(&mut rows, Kind::Transit);
    json!({ "rows": rows })
}
