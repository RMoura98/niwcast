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
    /// One with a small sign in a colour before it.
    Signed { id: String, label: String, sign: Sign, color: [u8; 3] },
    Submenu(String, Vec<MenuItem>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Ring,
    Dot,
    Camera,
}

impl Sign {
    /// `size` x `size` pixels of blue, green, red and alpha, top row first, with the colours already multiplied by alpha.
    pub fn draw(self, size: usize, [r, g, b]: [u8; 3]) -> Vec<u8> {
        const FINE: usize = 4;
        let inside = |x: f32, y: f32| {
            let middle = (x - 0.5).hypot(y - 0.5);
            match self {
                Self::Dot => middle <= 0.26,
                Self::Ring => (0.17..=0.26).contains(&middle),
                Self::Camera => {
                    let body = (0.08..=0.62).contains(&x) && (0.28..=0.72).contains(&y);
                    // The lens opens towards the right.
                    body || (0.68..=0.92).contains(&x) && (y - 0.5).abs() <= 0.06 + (x - 0.68) * 0.6
                }
            }
        };
        let at = |i: usize| (i as f32 + 0.5) / (size * FINE) as f32;
        let mut out = Vec::with_capacity(size * size * 4);
        for (y, x) in (0..size).flat_map(|y| (0..size).map(move |x| (y, x))) {
            let hits = (0..FINE * FINE).filter(|i| inside(at(x * FINE + i % FINE), at(y * FINE + i / FINE))).count();
            let part = |c: u8| (usize::from(c) * hits / (FINE * FINE)) as u8;
            out.extend([part(b), part(g), part(r), part(255)]);
        }
        out
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_are_drawn_in_their_colour() {
        let pixel = |sign: Sign, x: usize, y: usize| sign.draw(16, [200, 100, 50])[(y * 16 + x) * 4..][..4].to_vec();
        assert_eq!(pixel(Sign::Dot, 8, 8), [50, 100, 200, 255]);
        assert_eq!(pixel(Sign::Ring, 8, 8), [0, 0, 0, 0]);
        assert_eq!(pixel(Sign::Camera, 4, 8), [50, 100, 200, 255]);
        for sign in [Sign::Dot, Sign::Ring, Sign::Camera] {
            assert_eq!(pixel(sign, 0, 0), [0, 0, 0, 0]);
            assert_eq!(sign.draw(20, [1, 2, 3]).len(), 20 * 20 * 4);
        }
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
