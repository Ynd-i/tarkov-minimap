//! Preprocess the top right of a saved screenshot for Windows OCR.
use image::{DynamicImage, GenericImageView, ImageReader};
use serde_json::{json, Value};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

pub(super) struct Picture {
    pub width: usize,
    pub height: usize,
    pub grey: Vec<u8>,
    left: u32,
    pub scale: f64,
}

impl Picture {
    pub fn read(path: &Path, max_dimension: u32) -> Result<Self, String> {
        let cannot_open = |e| format!("cannot open the picture: {e}");
        let file = File::open(path).map_err(cannot_open)?;
        let metadata = file.metadata().map_err(cannot_open)?;
        if !metadata.is_file() {
            return Err("cannot open the picture: not a file".into());
        }
        if metadata.len() > 256 * 1024 * 1024 {
            return Err("file too large".into());
        }
        let mut reader = ImageReader::new(BufReader::new(file))
            .with_guessed_format()
            .map_err(cannot_open)?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(32768);
        limits.max_image_height = Some(32768);
        reader.limits(limits);
        let image = reader
            .decode()
            .map_err(|e| format!("not a picture Windows can read: {e}"))?;
        Self::prepare(image, max_dimension)
    }

    pub fn prepare(image: DynamicImage, max_dimension: u32) -> Result<Self, String> {
        let left = image.width() / 2;
        let w = image.width() - left;
        let h = (0.62 * f64::from(image.height())).ceil() as u32;
        if w < 8 || h < 8 || max_dimension == 0 {
            return Err("the part to read is too small".into());
        }
        // Aim for the text size in a 3600-pixel-high screenshot, rounded
        // to the nearest half step and capped by the Windows recognizer.
        let auto = (3600.0 / f64::from(image.height()) * 2.0).round_ties_even() / 2.0;
        let scale = auto
            .clamp(1.0, 4.0)
            .min(f64::from(max_dimension) / f64::from(w.max(h)));
        let width = (f64::from(w) * scale).round_ties_even().max(1.0) as usize;
        let height = (f64::from(h) * scale).round_ties_even().max(1.0) as usize;

        // The brightest channel keeps red exits as legible as white ones.
        let grey: Vec<u8> = image
            .view(left, 0, w, h)
            .pixels()
            .map(|(_, _, rgba)| rgba[0].max(rgba[1]).max(rgba[2]))
            .collect();
        drop(image);
        let grey = if scale == 1.0 {
            grey
        } else {
            resize(&grey, w as usize, h as usize, width, height)
        };
        Ok(Self {
            width,
            height,
            grey,
            left,
            scale,
        })
    }

    /// Convert a point of the original picture to the enlarged crop.
    pub fn place(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [(x - f64::from(self.left)) * self.scale, y * self.scale]
    }

    /// Convert a word or line from the enlarged crop to original picture pixels.
    pub fn boxed(&self, text: String, [x, y, right, bottom]: [f32; 4]) -> Value {
        let round = |value: f64| value.round_ties_even() as i64;
        json!({
            "text": text,
            "x": round(f64::from(self.left) + f64::from(x) / self.scale),
            "y": round(f64::from(y) / self.scale),
            "w": round((f64::from(right) - f64::from(x)) / self.scale),
            "h": round((f64::from(bottom) - f64::from(y)) / self.scale)
        })
    }
}

// Fixed-point Catmull-Rom interpolation. Preserve the helper's rounding
// through both passes so fine strokes and high-contrast edges stay intact.
struct Tap {
    index: [usize; 4],
    weight: [i32; 4],
}

fn taps(n: usize, output: usize) -> Vec<Tap> {
    let step = n as f64 / output as f64;
    (0..output)
        .map(|i| {
            let s = (i as f64 + 0.5) * step - 0.5;
            let base = s.floor() as i32;
            let t = s - f64::from(base);
            let index =
                std::array::from_fn(|k| (base - 1 + k as i32).clamp(0, n as i32 - 1) as usize);
            let mut weight = [
                ((-t + 2.0) * t - 1.0) * t / 2.0,
                ((3.0 * t - 5.0) * t * t + 2.0) / 2.0,
                ((-3.0 * t + 4.0) * t + 1.0) * t / 2.0,
                (t - 1.0) * t * t / 2.0,
            ]
            .map(|v| (v * 1024.0).round_ties_even() as i32);
            weight[1] += 1024 - weight.iter().sum::<i32>();
            Tap { index, weight }
        })
        .collect()
}

fn resize(src: &[u8], w: usize, h: usize, width: usize, height: usize) -> Vec<u8> {
    let horizontal = taps(w, width);
    let mut mid = Vec::with_capacity(width * h);
    for row in src.chunks_exact(w) {
        for tap in &horizontal {
            let [a, b, c, d] = tap.index;
            let [wa, wb, wc, wd] = tap.weight;
            let v = i32::from(row[a]) * wa
                + i32::from(row[b]) * wb
                + i32::from(row[c]) * wc
                + i32::from(row[d]) * wd;
            mid.push((v >> 6) as i16);
        }
    }
    let mut dst = Vec::with_capacity(width * height);
    for tap in taps(h, height) {
        let [a, b, c, d] = tap.index.map(|y| y * width);
        let [wa, wb, wc, wd] = tap.weight;
        for x in 0..width {
            let v = i32::from(mid[a + x]) * wa
                + i32::from(mid[b + x]) * wb
                + i32::from(mid[c + x]) * wc
                + i32::from(mid[d + x]) * wd;
            dst.push(((v + (1 << 13)) >> 14).clamp(0, 255) as u8);
        }
    }
    dst
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn preserves_contrast_and_rounding_during_two_pass_resizing() {
        let scaled = resize(&[0, 196, 255, 255, 48, 3], 3, 2, 5, 4);
        assert_eq!(
            scaled,
            [
                0, 63, 206, 255, 255, 44, 93, 166, 195, 206, 211, 157, 78, 57, 53, 255, 187, 38, 0,
                0
            ]
        );
        assert_eq!(resize(&[206; 36], 6, 6, 3, 3), [206; 9]);
    }

    #[test]
    fn crops_the_saved_png_and_keeps_red_rows_bright() {
        let path = std::env::temp_dir().join(format!(
            "exit-panel-{}-{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(Picture::read(&path, 4096).is_err());
        std::fs::write(&path, b"not a picture").unwrap();
        assert!(Picture::read(&path, 4096).is_err());
        let mut image = RgbaImage::from_pixel(31, 25, Rgba([255u8, 255, 255, 255]));
        for y in 0..16 {
            for x in 15..31 {
                image.put_pixel(x, y, Rgba([206, 48, 42, 255]));
            }
        }
        image.save(&path).unwrap();
        let pic = Picture::read(&path, 4096).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            (pic.width, pic.height, pic.left, pic.scale),
            (64, 64, 15, 4.0)
        );
        assert!(pic.grey.iter().all(|&v| v == 206));
        assert_eq!(
            pic.boxed("A".into(), [2.0, 2.0, 12.0, 28.0]),
            json!({"text":"A","x":16,"y":0,"w":2,"h":6})
        );
    }

    #[test]
    fn caps_the_scale_and_rejects_tiny_crops() {
        let image = DynamicImage::new_rgb8(40, 20);
        let capped = Picture::prepare(image.clone(), 10).unwrap();
        assert_eq!((capped.width, capped.height, capped.scale), (10, 6, 0.5));
        let same = Picture::prepare(image, 20).unwrap();
        assert_eq!((same.width, same.height, same.scale), (20, 13, 1.0));
        assert!(Picture::prepare(DynamicImage::new_rgb8(14, 14), 4096).is_err());
    }
}
