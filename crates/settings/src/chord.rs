//! What a shortcut can be, how it is written, and which ones are refused.
//! Ported from Tinycast (AGPL-3.0): Features/HotKeys/Model/{HotKeyBinding,HotKeySpelling,ModifierKey}.swift
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

impl Mods {
    pub const HYPER: Mods = Mods { ctrl: true, alt: true, shift: true, win: true };
    pub fn hyper(with_shift: bool) -> Self {
        Mods { shift: with_shift, ..Self::HYPER }
    }
}

/// A key combination. `vk` is a Windows virtual key code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub mods: Mods,
    pub vk: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Modifier {
    Ctrl,
    Alt,
    Shift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SidedKey {
    pub side: Side,
    pub modifier: Modifier,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Binding {
    Combo(Chord),
    /// Pressed and released on its own.
    Tap(SidedKey),
    /// Twice in a row. Without a side, either key counts.
    DoubleTap(Modifier, Option<Side>),
}

impl Modifier {
    fn name(self) -> &'static str {
        match self {
            Modifier::Ctrl => "Ctrl",
            Modifier::Alt => "Alt",
            Modifier::Shift => "Shift",
        }
    }
    fn parse(text: &str) -> Option<Self> {
        match text {
            "ctrl" | "control" => Some(Modifier::Ctrl),
            "alt" => Some(Modifier::Alt),
            "shift" => Some(Modifier::Shift),
            _ => None,
        }
    }
}

impl Side {
    fn name(self) -> &'static str {
        match self {
            Side::Left => "Left",
            Side::Right => "Right",
        }
    }
}

const NAMED: &[(u16, &str)] = &[
    (0x08, "Backspace"),
    (0x09, "Tab"),
    (0x0D, "Enter"),
    (0x13, "Pause"),
    (0x1B, "Esc"),
    (0x20, "Space"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (0x2C, "PrintScreen"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x6A, "NumMultiply"),
    (0x6B, "NumAdd"),
    (0x6D, "NumSubtract"),
    (0x6E, "NumDecimal"),
    (0x6F, "NumDivide"),
    (0x91, "ScrollLock"),
    (0xAD, "VolumeMute"),
    (0xAE, "VolumeDown"),
    (0xAF, "VolumeUp"),
    (0xB0, "MediaNext"),
    (0xB1, "MediaPrevious"),
    (0xB2, "MediaStop"),
    (0xB3, "MediaPlayPause"),
    // The character is the US one; the key is the same on every layout.
    (0xBA, ";"),
    (0xBB, "="),
    (0xBC, ","),
    (0xBD, "-"),
    (0xBE, "."),
    (0xBF, "/"),
    (0xC0, "`"),
    (0xDB, "["),
    (0xDC, "\\"),
    (0xDD, "]"),
    (0xDE, "'"),
    (0xE2, "<"),
];

pub fn key_name(vk: u16) -> String {
    if let Some((_, name)) = NAMED.iter().find(|(code, _)| *code == vk) {
        return name.to_string();
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => format!("Key{vk}"),
    }
}

fn key_code(name: &str) -> Option<u16> {
    let upper = name.to_uppercase();
    if let Some((code, _)) = NAMED.iter().find(|(_, known)| known.to_uppercase() == upper) {
        return Some(*code);
    }
    match upper.as_str() {
        "ESCAPE" => return Some(0x1B),
        "RETURN" => return Some(0x0D),
        "PLUS" => return Some(0xBB),
        _ => {}
    }
    let bytes = upper.as_bytes();
    if let [b] = bytes {
        return b.is_ascii_alphanumeric().then_some(u16::from(*b));
    }
    let number = |prefix: &str| {
        let digits = upper.strip_prefix(prefix)?;
        digits.bytes().all(|b| b.is_ascii_digit()).then(|| digits.parse::<u16>().ok())?
    };
    if let Some(n) = number("F").filter(|n| (1..=24).contains(n)) {
        return Some(0x6F + n);
    }
    if let Some(n) = number("NUM").filter(|n| *n <= 9) {
        return Some(0x60 + n);
    }
    number("KEY").filter(|n| (1..=254).contains(n))
}

/// Keys that are modifiers or locks, so they can't end a combination.
fn is_modifier(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0x90 | 0xA0..=0xA5)
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (on, name) in
            [(self.mods.win, "Win"), (self.mods.ctrl, "Ctrl"), (self.mods.alt, "Alt"), (self.mods.shift, "Shift")]
        {
            if on {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&key_name(self.vk))
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Binding::Combo(chord) => chord.fmt(f),
            Binding::Tap(key) => write!(f, "{} {}", key.side.name(), key.modifier.name()),
            Binding::DoubleTap(m, None) => write!(f, "Double-tap {}", m.name()),
            Binding::DoubleTap(m, Some(side)) => write!(f, "Double-tap {} {}", side.name(), m.name()),
        }
    }
}

impl Binding {
    /// Key caps for the UI, with `Hyper` standing in for the whole Hyper chord while a Hyper key is set.
    pub fn caps(&self, hyper: Option<Mods>) -> Vec<String> {
        match self {
            Binding::Combo(chord) => match hyper {
                Some(h) if covers(chord.mods, h) => {
                    let mut caps = vec!["Hyper".to_string()];
                    if chord.mods.shift && !h.shift {
                        caps.push("Shift".into());
                    }
                    caps.push(key_name(chord.vk));
                    caps
                }
                _ => split_caps(&chord.to_string()),
            },
            Binding::Tap(_) => vec![self.to_string()],
            Binding::DoubleTap(m, side) => {
                let name = side.map_or(m.name().to_string(), |s| format!("{} {}", s.name(), m.name()));
                vec![name.clone(), name]
            }
        }
    }

    /// Reads a shortcut and refuses any that would take over typing or a key Windows keeps.
    /// `hyper` is what the word `Hyper` means.
    pub fn parse(text: &str, hyper: Mods) -> Result<Self, String> {
        let spelled = text.trim().to_lowercase();
        let bad = || format!("\"{}\" is not a shortcut.", text.trim());
        if let Some(rest) = spelled.strip_prefix("double-tap ") {
            let words: Vec<&str> = rest.split_whitespace().collect();
            return match words[..] {
                [m] => Modifier::parse(m).map(|m| Binding::DoubleTap(m, None)).ok_or_else(bad),
                [s, m] => sided(s, m).map(|k| Binding::DoubleTap(k.modifier, Some(k.side))).ok_or_else(bad),
                _ => Err(bad()),
            };
        }
        if let Some((side, modifier)) = spelled.split_once(' ') {
            if let Some(key) = sided(side, modifier) {
                return if key.modifier == Modifier::Alt {
                    Err("Alt on its own opens menus in Windows. Choose another shortcut.".into())
                } else {
                    Ok(Binding::Tap(key))
                };
            }
        }
        let mut mods = Mods::default();
        let mut parts: Vec<&str> = spelled.split('+').map(str::trim).collect();
        let key = parts.pop().unwrap_or_default();
        for part in parts {
            match part {
                "ctrl" | "control" => mods.ctrl = true,
                "alt" => mods.alt = true,
                "shift" => mods.shift = true,
                "win" | "super" | "cmd" => mods.win = true,
                "hyper" => {
                    mods = Mods { ctrl: true, alt: true, win: true, shift: mods.shift || hyper.shift };
                }
                _ => return Err(bad()),
            }
        }
        let chord = Chord { mods, vk: key_code(key).ok_or_else(bad)? };
        chord.check()?;
        Ok(Binding::Combo(chord))
    }

    /// Whether two shortcuts would answer the same press.
    pub fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (Binding::DoubleTap(a, x), Binding::DoubleTap(b, y)) => a == b && (x == y || x.is_none() || y.is_none()),
            _ => self == other,
        }
    }
}

fn covers(mods: Mods, hyper: Mods) -> bool {
    mods.ctrl && mods.alt && mods.win && (mods.shift || !hyper.shift)
}

fn sided(side: &str, modifier: &str) -> Option<SidedKey> {
    let side = match side {
        "left" => Side::Left,
        "right" => Side::Right,
        _ => return None,
    };
    Some(SidedKey { side, modifier: Modifier::parse(modifier)? })
}

fn split_caps(text: &str) -> Vec<String> {
    text.split('+').map(String::from).collect()
}

impl Chord {
    fn check(&self) -> Result<(), String> {
        let Mods { ctrl, alt, shift, win } = self.mods;
        if is_modifier(self.vk) {
            return Err("Add another key to that shortcut.".into());
        }
        let function = matches!(self.vk, 0x70..=0x87 | 0xAD..=0xB3 | 0x13 | 0x91);
        if !(ctrl || alt || win || function) {
            return Err("Add Ctrl, Alt or Win, so the shortcut doesn't get in the way of typing.".into());
        }
        let owner = match (ctrl, alt, shift, win, self.vk) {
            (false, false, false, true, 0x4C) => Some("locks the PC"),
            (true, true, false, false, 0x2E) => Some("opens the Windows security screen"),
            (true, false, true, false, 0x1B) => Some("opens Task Manager"),
            (_, true, _, _, 0x09) => Some("switches windows"),
            (false, true, false, false, 0x73) => Some("closes windows"),
            (true, false, false, false, 0x41 | 0x43 | 0x53 | 0x56 | 0x58 | 0x59 | 0x5A) => {
                Some("is used for editing in every app")
            }
            _ => None,
        };
        owner.map_or(Ok(()), |what| Err(format!("{self} {what}. Choose another shortcut.")))
    }

    /// AltGr is Ctrl+Alt, so on many layouts this shortcut also types a character.
    pub fn may_type_with_altgr(&self) -> bool {
        let m = self.mods;
        m.ctrl && m.alt && !m.win && (matches!(self.vk, 0x30..=0x39 | 0x41..=0x5A) || self.vk >= 0xBA)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Binding, String> {
        Binding::parse(text, Mods::HYPER)
    }

    #[test]
    fn round_trips() {
        for text in [
            "Alt+Shift+Space", "Win+Ctrl+Alt+Shift+K", "Ctrl+Alt+;", "F13", "Ctrl+Num5", "Ctrl+Key255", "Ctrl+=",
            "Right Ctrl", "Left Shift", "Double-tap Shift", "Double-tap Right Alt", "Alt+1", "Ctrl+Alt+Left",
        ] {
            if text.ends_with("255") {
                assert!(parse(text).is_err());
                continue;
            }
            assert_eq!(parse(text).unwrap().to_string(), text);
        }
        assert_eq!(parse(" control + alt+left ").unwrap().to_string(), "Ctrl+Alt+Left");
        assert_eq!(parse("hyper+k").unwrap().to_string(), "Win+Ctrl+Alt+Shift+K");
    }

    #[test]
    fn refuses_what_would_get_in_the_way() {
        for text in [
            "", "A", "Shift+A", "Ctrl", "Ctrl+", "Ctrl+Shift", "Ctrl+C", "Win+L", "Alt+Tab", "Ctrl+Alt+Delete",
            "Left Alt", "Double-tap Win", "Ctrl+Nope", "+", "é", "Ctrl+é", "F25", "double-tap ", "Ctrl+F+",
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn overlap_of_sides() {
        let any = parse("Double-tap Ctrl").unwrap();
        let left = parse("Double-tap Left Ctrl").unwrap();
        let right = parse("Double-tap Right Ctrl").unwrap();
        assert!(any.overlaps(&left) && right.overlaps(&any) && !left.overlaps(&right));
    }

    #[test]
    fn caps_use_hyper() {
        let chord = parse("Hyper+K").unwrap();
        assert_eq!(chord.caps(Some(Mods::HYPER)), ["Hyper", "K"]);
        assert_eq!(chord.caps(Some(Mods::hyper(false))), ["Hyper", "Shift", "K"]);
        assert_eq!(chord.caps(None), ["Win", "Ctrl", "Alt", "Shift", "K"]);
        assert_eq!(parse("Double-tap Ctrl").unwrap().caps(None), ["Ctrl", "Ctrl"]);
    }

    #[test]
    fn altgr() {
        let combo = |t| match parse(t).unwrap() { Binding::Combo(c) => c.may_type_with_altgr(), _ => false };
        assert!(combo("Ctrl+Alt+E") && combo("Ctrl+Alt+Shift+2"));
        assert!(!combo("Ctrl+Alt+Left") && !combo("Hyper+E") && !combo("Ctrl+Shift+E"));
    }
}
