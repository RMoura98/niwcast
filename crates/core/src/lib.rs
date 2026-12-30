//! The logic behind Niwcast, with no window, no operating system calls and no network.
//!
//! Start with [`Engine`]. The ranking, calculator, emoji search and quicklinks are Rust ports of
//! Tinycast (github.com/abue-ammar/tinycast), AGPL-3.0; see NOTICE.md.

pub mod calc;
pub mod color;
pub mod emoji;
mod engine;
pub mod lists;
pub mod order;
pub mod quicklinks;
mod template;
pub mod text;
pub mod usage;

pub use engine::{EmojiSection, Engine, Fallback, Favorite, Hit, Item};
pub use template::{Argument, Context, DateStyle, DateWords, LocalTime};
