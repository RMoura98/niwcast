mod media;
mod system;
mod tray;
pub use media::{artwork, media, track};
pub use system::*;
pub use tray::Tray;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().filter(|c| *c != 0).chain([0]).collect()
}
