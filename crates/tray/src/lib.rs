//! A feature's own icon next to the Windows clock, with a menu that is built each time it opens.
//! Elsewhere it does nothing, so that the features build and test there.

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::Tray;

/// Icons are this many pixels wide and high.
pub const SIZE: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub enum MenuItem {
    Line,
    /// Grey text.
    Heading(String),
    Pick { id: String, label: String, checked: bool },
    Submenu(String, Vec<MenuItem>),
}

impl MenuItem {
    pub fn pick(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::Pick { id: id.into(), label: label.into(), checked: false }
    }
}

/// `menu` is called on the icon's own thread, so it must be quick. `pick` has a thread to itself.
pub trait TrayHandler: Send + Sync {
    fn menu(&self) -> Vec<MenuItem>;
    fn pick(&self, id: &str);
}

/// `SIZE` x `SIZE` pixels of blue, green, red and alpha, top row first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub on_dark: Vec<u8>,
    pub on_light: Vec<u8>,
}

impl Picture {
    /// One that shows well on a dark and on a light taskbar.
    pub fn both(pixels: Vec<u8>) -> Self {
        Self { on_light: pixels.clone(), on_dark: pixels }
    }
}

#[cfg(not(windows))]
pub struct Tray;
#[cfg(not(windows))]
impl Tray {
    pub fn start(_name: &str, _handler: std::sync::Arc<dyn TrayHandler>) -> Result<Self, String> {
        Ok(Self)
    }
    pub fn show(&self, _look: Option<(&str, Picture)>) {}
}
