mod media;
mod system;
pub use media::{artwork, media, open_player, player_icon, track};
pub use system::*;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().filter(|c| *c != 0).chain([0]).collect()
}
