use super::*;
use std::collections::hash_map::Entry;

const FORMAT_LIMIT: usize = 128;

/// Layout only once per distinct label, using its intrinsic width so that both
/// marker placement and Direct2D consume exactly the same glyph advances.
pub(super) struct Text {
    factory: IDWriteFactory,
    formats: HashMap<(u64, u16), IDWriteTextFormat>,
    layouts: HashMap<(u64, u16, String), Line>,
}

pub(super) struct Line {
    pub layout: IDWriteTextLayout,
    pub width: f64,
    pub height: f64,
}

impl Text {
    pub(super) unsafe fn new() -> Result<Self> {
        Ok(Self {
            factory: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
            formats: HashMap::new(),
            layouts: HashMap::new(),
        })
    }

    pub(super) fn layout(&mut self, label: &str, font: Font) -> Result<&Line> {
        let id = (font.size.to_bits(), font.weight);
        let key = (id.0, id.1, label.to_owned());
        if self.layouts.len() >= 512 && !self.layouts.contains_key(&key) {
            self.layouts.clear();
        }
        let line = match self.layouts.entry(key) {
            Entry::Occupied(slot) => slot.into_mut(),
            Entry::Vacant(slot) => unsafe {
                // Compact map labels can take a different fractional size on
                // every zoom frame. Existing layouts retain their own format.
                if self.formats.len() >= FORMAT_LIMIT && !self.formats.contains_key(&id) {
                    self.formats.clear();
                }
                if let Entry::Vacant(format) = self.formats.entry(id) {
                    let f = self.factory.CreateTextFormat(
                        w!("Segoe UI"),
                        None,
                        DWRITE_FONT_WEIGHT(font.weight.into()),
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        font.size as f32,
                        w!("en-us"),
                    )?;
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    format.insert(f);
                }
                let s: Vec<u16> = label.encode_utf16().collect();
                let layout =
                    self.factory
                        .CreateTextLayout(&s, &self.formats[&id], 16384., 1024.)?;
                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics)?;
                slot.insert(Line {
                    layout,
                    width: metrics.widthIncludingTrailingWhitespace as f64,
                    height: metrics.height as f64,
                })
            },
        };
        Ok(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_map_zoom_keeps_font_formats_bounded() {
        let mut text = unsafe { Text::new() }.unwrap();
        let width = text.layout("Gate", Font::new(9., 600)).unwrap().width;
        for i in 1..=FORMAT_LIMIT * 2 {
            let size = 9. + i as f64 / (FORMAT_LIMIT * 2) as f64;
            text.layout("Gate", Font::new(size, 600)).unwrap();
            assert!(text.formats.len() <= FORMAT_LIMIT);
        }
        assert_eq!(
            text.layout("Gate", Font::new(9., 600)).unwrap().width,
            width
        );
    }
}
