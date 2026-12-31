//! Notes, snippets and a dictionary for Niwcast, and reading and inserting text in other programs. See README.md.
//!
//! Parts are ported from Tinycast (https://github.com/abue-ammar/tinycast, commit c492d6ea),
//! Copyright (C) 2026 Abue Ammar, AGPL-3.0. Each ported file names its source.

// Off Windows only the tests use some of this.
#![cfg_attr(not(windows), allow(dead_code))]

pub mod dates;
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
/// Stands in for the notes window on other systems.
#[cfg(not(windows))]
mod win {
    pub mod note_window {
        use crate::notes::Place;
        pub fn is_open() -> bool {
            false
        }
        pub fn fit(_: f64) -> Option<f64> {
            None
        }
        pub fn to_corner() -> Option<()> {
            None
        }
        pub fn place() -> Option<Place> {
            None
        }
        pub fn is_on_screen(_: &Place) -> bool {
            true
        }
    }
    pub mod folder_watch {
        use std::path::Path;
        pub struct FolderWatch;
        impl FolderWatch {
            pub fn start(_: &Path, _: impl Fn() + Send + 'static) -> Result<Self, String> {
                Ok(Self)
            }
            pub fn watches(&self, _: &Path) -> bool {
                true
            }
        }
    }
    pub mod tray {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum Picked {
            Toggle,
            Create,
            Search,
        }
        pub struct Tray;
        impl Tray {
            pub fn start(_: impl Fn(Picked) + Send + 'static) -> Result<Self, String> {
                Ok(Self)
            }
        }
    }
}

pub use feature::create;

const NOTES_TITLE: &str = "Niwcast Notes";
/// The titles of Niwcast's own windows where keywords work and snippets can go: the ones people write in, as in
/// Tinycast. The second is the AI chat's, from crates/ai.
const WRITING_WINDOWS: [&str; 2] = [NOTES_TITLE, "AI Chat"];

use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// For comparing: no capitals, no accents.
fn fold(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase()
}
