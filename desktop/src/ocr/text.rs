use icu_normalizer::ComposingNormalizer;
use serde::Serialize;

// Windows may use a recognizer for another alphabet when English is absent.
pub(super) fn fold(text: &str) -> String {
    let normalized = ComposingNormalizer::new_nfkc().normalize(text);
    let mut out = String::new();
    let mut space = false;
    for c in normalized.chars() {
        if c.is_whitespace() || c == '\u{feff}' {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(match c {
            'А' | 'Α' => 'A',
            'В' | 'Β' => 'B',
            'Е' | 'Ε' => 'E',
            'К' | 'Κ' => 'K',
            'М' | 'Μ' => 'M',
            'Н' | 'Η' => 'H',
            'О' | 'Ο' => 'O',
            'Р' | 'Ρ' => 'P',
            'С' => 'C',
            'Т' | 'Τ' => 'T',
            'Х' | 'Χ' => 'X',
            'У' => 'Y',
            'І' | 'Ι' => 'I',
            'Ѕ' => 'S',
            'Ј' => 'J',
            'Ζ' => 'Z',
            'Ν' => 'N',
            // Tarkov's font has a slashed zero, which Windows reads as this letter.
            'Ø' | 'ø' => '0',
            'а' => 'a',
            'е' => 'e',
            'о' | 'ο' => 'o',
            'р' => 'p',
            'с' => 'c',
            'у' => 'y',
            'х' => 'x',
            'і' => 'i',
            'ѕ' => 's',
            'ј' => 'j',
            '‘' | '’' | '\u{60}' | '´' => '\'',
            '“' | '”' => '"',
            '–' | '—' | '−' | '‐' => '-',
            _ => c,
        });
    }
    out
}

// Tags and name forms have both been reduced to ASCII before this step.
pub(super) fn edit_distance(a: &[u8], b: &[u8], substitute: impl Fn(u8, u8) -> f64) -> f64 {
    let mut prev: Vec<_> = (0..=b.len()).map(|n| n as f64).collect();
    let mut row = vec![0.0; prev.len()];
    for (i, &x) in a.iter().enumerate() {
        row[0] = (i + 1) as f64;
        for (j, &y) in b.iter().enumerate() {
            let cost = if x == y { 0.0 } else { substitute(x, y) };
            row[j + 1] = (prev[j + 1].min(row[j]) + 1.0).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut row);
    }
    prev[b.len()]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Exfil,
    Transit,
}

pub(super) struct Tag {
    pub kind: Kind,
    pub n: Option<u8>,
    pub clean: bool,
    pub cost: f64,
}

fn digit(c: u8) -> Option<u8> {
    Some(match c {
        b'0'..=b'9' => c - b'0',
        b'O' | b'o' | b'Q' | b'D' => 0,
        b'I' | b'l' | b'i' | b'|' | b'!' => 1,
        b'Z' | b'z' => 2,
        b'S' | b's' => 5,
        b'G' | b'b' => 6,
        b'B' => 8,
        b'g' | b'q' => 9,
        _ => return None,
    })
}

fn tag_letter(c: u8) -> u8 {
    match c.to_ascii_uppercase() {
        b'1' | b'|' | b'!' | b'L' => b'I',
        b'0' => b'O',
        b'5' => b'S',
        b'7' => b'T',
        b'4' => b'A',
        b'8' => b'B',
        letter => letter,
    }
}

pub(super) fn read_tag(token: &str) -> Option<Tag> {
    let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '|' | '!');
    let token = token.trim_matches(|c| !valid(c));
    if !(4..=11).contains(&token.len()) || !token.chars().all(valid) {
        return None;
    }
    let bytes = token.as_bytes();
    let letters: Vec<_> = bytes.iter().copied().map(tag_letter).collect();
    let mut best: Option<Tag> = None;
    for (kind, word, slack) in [(Kind::Exfil, "EXFII", 1.0), (Kind::Transit, "TRANSIT", 2.0)] {
        for tail in 0..=3 {
            let split = bytes.len() - tail;
            if split.abs_diff(word.len()) > 1 {
                continue;
            }
            let distance = edit_distance(&letters[..split], word.as_bytes(), |_, _| 1.0);
            if distance > slack {
                continue;
            }
            let (head, end) = bytes.split_at(split);
            let number = match end {
                [a, b] => digit(*a)
                    .zip(digit(*b))
                    .map(|(a, b)| a * 10 + b)
                    .filter(|&n| n > 0),
                [b'1'..=b'9'] => Some(end[0] - b'0'),
                _ => None,
            };
            let penalty = match number {
                Some(_) if tail == 1 => 0.5,
                Some(_) if end.iter().all(u8::is_ascii_digit) => 0.0,
                Some(_) => 0.25,
                // Only capitals can be a tag without a number. The word
                // "Exfil" also occurs in names such as "Railway Exfil".
                None if head.iter().any(|&b| b.is_ascii_lowercase() && b != b'l') => continue,
                None => 3.0 + tail as f64 * 0.1,
            };
            let cost = distance + penalty;
            if best.as_ref().is_none_or(|tag| cost < tag.cost) {
                best = Some(Tag {
                    kind,
                    n: number,
                    clean: cost == 0.0,
                    cost,
                });
            }
        }
    }
    best
}
