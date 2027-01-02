//! Read the game's exit list from an existing screenshot file. OCR produces
//! lines and word boxes in original picture pixels. Parsing and matching also
//! accept plain text lines so the same rules can run without Windows.

#[cfg(any(windows, test))]
mod marks;
mod matching;
#[cfg(windows)]
mod native;
mod parser;
#[cfg(any(windows, test))]
mod pixels;
mod text;

pub use matching::match_panel;
#[cfg(windows)]
pub use native::read_panel;
pub use parser::{looks_like_panel, parse_panel};

#[cfg(test)]
mod tests;
