//! Notes, snippets and a dictionary for Niwcast, and reading and inserting text in other programs. See README.md.
//!
//! Parts are ported from Tinycast (https://github.com/abue-ammar/tinycast, commit c492d6ea),
//! Copyright (C) 2026 Abue Ammar, AGPL-3.0. Each ported file names its source.

// Off Windows only the tests use some of this.
#![cfg_attr(not(windows), allow(dead_code))]

mod dates;
mod dictionary;
mod feature;
mod files;
mod keywords;
mod notes;
mod snippets;
mod template;
pub mod text;
#[cfg(windows)]
mod win;

pub use feature::create;

/// Title of the notes window, the one window of Niwcast's own where keywords work.
const NOTES_TITLE: &str = "Niwcast Notes";

use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// For comparing: no capitals, no accents.
fn fold(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase()
}
