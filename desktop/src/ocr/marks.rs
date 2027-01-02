//! Find "??:??:??" beside the exits. Windows leaves it out of the text it
//! recognizes, even in a close-up, so look for its shape: three equal pairs of
//! equal signs. This needs neither the font nor the color of the game.
use super::parser::tags;
use super::pixels::Picture;
use serde_json::Value;

/// How alike the six signs have to be, and how different what is between them.
const ALIKE: f64 = 0.75;
const OTHER: f64 = 0.5;
/// The least contrast of a sign, in grey levels.
const CONTRAST: f64 = 12.0;

/// Compares any two places in a strip of the picture.
struct Strip {
    /// Sums over the columns left of x, of the strip times itself moved by the index.
    moved: Vec<Vec<f64>>,
    sums: Vec<f64>,
    rows: f64,
}

impl Strip {
    fn new(rows: &[&[u8]], reach: usize) -> Self {
        let width = rows[0].len();
        // Fences and blinds repeat as well. Take out what a whole column or a
        // whole row has in common, which leaves little of them.
        let mean = |sum: u32, n: usize| f64::from(sum) / n as f64;
        let columns: Vec<_> = (0..width)
            .map(|x| mean(rows.iter().map(|r| u32::from(r[x])).sum(), rows.len()))
            .collect();
        let middle = columns.iter().sum::<f64>() / width as f64;
        let rows: Vec<Vec<f64>> = rows
            .iter()
            .map(|r| {
                let row = mean(r.iter().map(|&v| u32::from(v)).sum(), width);
                let rest = |(&v, column): (&u8, &f64)| f64::from(v) - column - row + middle;
                r.iter().zip(&columns).map(rest).collect()
            })
            .collect();
        let running = |values: Vec<f64>| {
            let mut sum = 0.0;
            let mut sums = vec![0.0];
            sums.extend(values.iter().map(|v| {
                sum += v;
                sum
            }));
            sums
        };
        let product = |by: usize| {
            let mut column = vec![0.0; width.saturating_sub(by)];
            for row in &rows {
                for ((sum, a), b) in column.iter_mut().zip(row).zip(row.iter().skip(by)) {
                    *sum += a * b;
                }
            }
            running(column)
        };
        Self {
            moved: (0..=reach).map(product).collect(),
            sums: running(
                (0..width)
                    .map(|x| rows.iter().map(|r| r[x]).sum())
                    .collect(),
            ),
            rows: rows.len() as f64,
        }
    }

    /// From 1 for the same shape to -1, whatever the brightness of the two.
    fn likeness(&self, x: usize, by: usize, width: usize) -> f64 {
        let over = |sums: &[f64], x: usize| sums[x + width] - sums[x];
        let n = self.rows * width as f64;
        let (a, b) = (over(&self.sums, x) / n, over(&self.sums, x + by) / n);
        let spread = |x: usize, mean: f64| over(&self.moved[0], x) / n - mean * mean;
        let (va, vb) = (spread(x, a), spread(x + by, b));
        if va.min(vb) < CONTRAST * CONTRAST {
            return 0.0;
        }
        (over(&self.moved[by], x) / n - a * b) / (va * vb).sqrt()
    }
}

/// The left edge and the width of the marks in a strip with text of this height.
fn find(rows: &[&[u8]], height: f64) -> Option<(usize, usize)> {
    let part = |of: f64| (of * height).round() as usize;
    let width = rows.first()?.len();
    let (narrow, wide) = (part(0.4).max(4), part(1.1));
    let strip = Strip::new(rows, 3 * wide);
    let mut best = None;
    let mut score = ALIKE;
    for sign in narrow..=wide {
        // A colon takes up at most as much room as a sign.
        for pair in 2 * sign + part(0.15).max(2)..=3 * sign {
            let whole = 2 * pair + 2 * sign;
            for x in 0..(width + 1).saturating_sub(whole) {
                let like = |from: usize, by: usize| strip.likeness(x + from, by, sign);
                let mut least = like(0, sign);
                for (from, by) in [(pair, sign), (2 * pair, sign), (0, pair), (pair, pair)] {
                    if least <= score {
                        break;
                    }
                    least = least.min(like(from, by));
                }
                // A fence or a blind looks the same at other distances too.
                let edge = (2 * sign).div_ceil(5);
                if least > score
                    && (edge..=pair - edge)
                        .filter(|by| by.abs_diff(sign) > sign / 3)
                        .all(|by| like(0, by) < OTHER)
                {
                    score = least;
                    best = Some((x, whole));
                }
            }
        }
    }
    best
}

/// Add the marks to the recognized lines, in the row of their exit.
pub(super) fn add(lines: &mut Value, picture: &Picture) {
    let found: Vec<_> = tags(lines)
        .into_iter()
        .filter_map(|[right, middle, height]| {
            let [left, y] = picture.place([right, middle]);
            let height = height * picture.scale;
            // Stay clear of the rows above and below.
            let top = (y - 0.65 * height).max(0.0) as usize;
            let bottom = ((y + 0.65 * height) as usize).min(picture.height);
            let left = left.max(0.0) as usize;
            if height < 6.0 || left >= picture.width || top >= bottom {
                return None;
            }
            let rows: Vec<_> = picture
                .grey
                .chunks_exact(picture.width)
                .take(bottom)
                .skip(top)
                .map(|row| &row[left..])
                .collect();
            let (x, width) = find(&rows, height)?;
            let x = (left + x) as f64;
            let area = [x, y - height / 2.0, x + width as f64, y + height / 2.0];
            let mut line = picture.boxed("??:??:??".into(), area.map(|v| v as f32));
            line["words"] = Value::Array(vec![line.clone()]);
            Some(line)
        })
        .collect();
    if let Some(lines) = lines.as_array_mut() {
        lines.extend(found);
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse_panel;
    use super::*;
    use image::{DynamicImage, Rgb, RgbImage};
    use serde_json::json;

    fn glyph(c: char) -> [u8; 7] {
        match c {
            '0' => [14, 17, 19, 21, 25, 17, 14],
            '1' => [4, 12, 4, 4, 4, 4, 14],
            '2' => [14, 17, 1, 2, 4, 8, 31],
            '3' => [31, 2, 4, 2, 1, 17, 14],
            '4' => [2, 6, 10, 18, 31, 2, 2],
            '?' => [14, 17, 1, 2, 4, 0, 4],
            ':' => [0, 8, 8, 0, 8, 8, 0],
            _ => unreachable!(),
        }
    }

    fn write(image: &mut RgbImage, text: &str, mut left: u32, top: u32, color: [u8; 3]) {
        for c in text.chars() {
            for (row, bits) in (0..).zip(glyph(c)) {
                for column in (0..5).filter(|n| bits & (16 >> n) != 0) {
                    for i in 0..9 {
                        let x = left + 3 * column + i % 3;
                        image.put_pixel(x, top + 3 * row + i / 3, Rgb(color));
                    }
                }
            }
            left += if c == ':' { 10 } else { 18 };
        }
    }

    #[test]
    fn adds_the_marks_that_windows_leaves_out_to_their_exit() {
        const WHITE: [u8; 3] = [226, 226, 226];
        const RED: [u8; 3] = [206, 48, 42];
        let plain = |_, _| 40;
        let fence = |x, _| if x % 18 < 6 { 130 } else { 30 };
        let blind = |_, y| if y % 14 < 5 { 130 } else { 30 };
        for scene in [plain, fence, blind] as [fn(u32, u32) -> u8; 3] {
            let mut image = RgbImage::from_fn(1400, 2160, |x, y| Rgb([scene(x, y); 3]));
            let mut lines = json!([]);
            for (row, (text, color)) in (0..).zip([
                ("??:??:??", WHITE),
                ("", WHITE),
                ("00:12:34", WHITE),
                ("??:??:??", RED),
            ]) {
                let y = 260 + 30 * row;
                write(&mut image, text, 1180, y, color);
                let tag = format!("EXFIL0{} Gate {row}", row + 1);
                let line = json!({"text":tag,"x":800,"y":y,"w":200,"h":21});
                lines.as_array_mut().unwrap().push(line);
            }
            let picture = Picture::prepare(DynamicImage::ImageRgb8(image), 4096).unwrap();
            add(&mut lines, &picture);
            let rows = &parse_panel(&lines)["rows"];
            let read = |key: &str| -> Value {
                let rows = rows.as_array().unwrap();
                rows.iter().map(|row| row[key].clone()).collect()
            };
            assert_eq!(
                read("name"),
                json!(["Gate 0", "Gate 1", "Gate 2", "Gate 3"])
            );
            assert_eq!(read("status"), json!(["??:??:??", "", "", "??:??:??"]));
        }
    }

    #[test]
    fn ignores_rows_outside_the_picture_and_text_without_places() {
        let picture = Picture::prepare(DynamicImage::new_rgb8(400, 400), 4096).unwrap();
        for mut lines in [
            json!(["EXFIL01 Gate 3", "EXFIL02 Gate 0"]),
            json!([{"text":"EXFIL01","x":390,"y":390,"w":90,"h":20}]),
            json!([{"text":"EXFIL01","x":210,"y":0,"w":90,"h":1}]),
            json!([{"text":"EXFIL01","x":210,"y":0,"w":185,"h":20}]),
            Value::Null,
        ] {
            let before = lines.clone();
            add(&mut lines, &picture);
            assert_eq!(lines, before);
        }
    }
}
