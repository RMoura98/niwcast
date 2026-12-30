//! Lone modifier presses and the Hyper key, as pure state machines: the clock and the events are passed in.
//! Ported from Tinycast (AGPL-3.0): Features/HotKeys/Model/{DoubleTapDetector,ModifierKeyDetector,HyperKeyEngine}.swift
use crate::chord::{Binding, Chord, Modifier, Mods, Side, SidedKey};

/// Longest a modifier may be held and still count as a tap, in milliseconds.
pub const MAX_HOLD: u64 = 250;
/// Longest pause between the first release and the second press.
pub const MAX_GAP: u64 = 300;

pub fn sided_key(vk: u16) -> Option<SidedKey> {
    let (side, modifier) = match vk {
        0xA0 => (Side::Left, Modifier::Shift),
        0xA1 => (Side::Right, Modifier::Shift),
        0xA2 => (Side::Left, Modifier::Ctrl),
        0xA3 => (Side::Right, Modifier::Ctrl),
        0xA4 => (Side::Left, Modifier::Alt),
        0xA5 => (Side::Right, Modifier::Alt),
        _ => return None,
    };
    Some(SidedKey { side, modifier })
}

/// Recognises taps and double taps of a lone modifier. It answers on release, so the panel never
/// opens with the modifier still down.
#[derive(Default)]
pub struct Taps {
    held: Vec<u16>,
    press: Option<(SidedKey, u64)>,
    last: Option<(SidedKey, u64)>,
    /// A single tap waiting to see whether a second one follows.
    waiting: Option<(SidedKey, u64)>,
}

impl Taps {
    /// `double_bound` says whether a second tap of that key would mean something.
    pub fn key(&mut self, vk: u16, down: bool, now: u64, double_bound: impl Fn(SidedKey) -> bool) -> Option<Binding> {
        let key = sided_key(vk);
        if down {
            if self.held.contains(&vk) {
                return None; // Autorepeat.
            }
            let alone = self.held.is_empty();
            self.held.push(vk);
            match key {
                Some(key) if alone => self.press = Some((key, now)),
                _ => self.interrupt(),
            }
            return None;
        }
        self.held.retain(|k| *k != vk);
        let (key, since) = self.press.take()?;
        if Some(key) != sided_key(vk) || !self.held.is_empty() || now.saturating_sub(since) > MAX_HOLD {
            self.interrupt();
            return None;
        }
        if let Some((first, released)) = self.last.take() {
            if first.modifier == key.modifier && since.saturating_sub(released) <= MAX_GAP {
                self.waiting = None;
                let side = (first.side == key.side).then_some(key.side);
                return Some(Binding::DoubleTap(key.modifier, side));
            }
        }
        self.last = Some((key, now));
        if double_bound(key) {
            self.waiting = Some((key, now));
            return None;
        }
        Some(Binding::Tap(key))
    }

    /// A click or a key the hook never sees turns the press into something else.
    pub fn interrupt(&mut self) {
        self.press = None;
        self.last = None;
        self.waiting = None;
    }

    /// Whether a click now would matter. Tells when to watch the mouse.
    pub fn is_pending(&self) -> bool {
        self.press.is_some() || self.last.is_some()
    }

    /// When to call `expired`.
    pub fn deadline(&self) -> Option<u64> {
        self.waiting.map(|(_, at)| at + MAX_GAP + 1)
    }

    pub fn expired(&mut self, now: u64) -> Option<Binding> {
        // A second press in progress may still complete the double tap.
        if self.press.is_some() || now < self.deadline()? {
            return None;
        }
        self.last = None;
        self.waiting.take().map(|(key, _)| Binding::Tap(key))
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickPress {
    Nothing,
    Escape,
    Original,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hyper {
    /// Caps Lock, Right Ctrl, Right Shift or Menu.
    pub vk: u16,
    pub mods: Mods,
    pub quick_press: QuickPress,
}

/// What to do with a key event while a Hyper key is set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Pass,
    Swallow,
    /// Swallow it and run what this chord is bound to.
    Fire(Chord),
    /// Swallow it and send these instead: virtual key and whether it goes down.
    Send(Vec<(u16, bool)>),
}

#[derive(Default)]
pub struct HyperState {
    held: bool,
    used: bool,
    sent_mods: bool,
    /// Keys whose press was swallowed, so their release must be too.
    swallowed: Vec<u16>,
}

fn mod_keys(mods: Mods) -> Vec<u16> {
    [(mods.ctrl, 0xA2), (mods.alt, 0xA4), (mods.shift, 0xA0), (mods.win, 0x5B)]
        .into_iter()
        .filter_map(|(on, vk)| on.then_some(vk))
        .collect()
}

impl HyperState {
    /// Held with nothing else pressed yet, so letting go would count as a quick press.
    pub fn is_pending(&self) -> bool {
        self.held && !self.used
    }

    /// A click while the key is held.
    pub fn interrupt(&mut self) {
        self.used |= self.held;
    }

    pub fn key(&mut self, hyper: Hyper, vk: u16, down: bool, is_bound: impl Fn(Chord) -> bool, shift: bool) -> Decision {
        if vk == hyper.vk {
            if down {
                if !self.held {
                    *self = Self { held: true, swallowed: std::mem::take(&mut self.swallowed), ..Self::default() };
                }
                return Decision::Swallow;
            }
            if !std::mem::take(&mut self.held) {
                return Decision::Swallow;
            }
            if self.sent_mods {
                self.sent_mods = false;
                return Decision::Send(mod_keys(hyper.mods).into_iter().rev().map(|k| (k, false)).collect());
            }
            if self.used {
                return Decision::Swallow;
            }
            return match hyper.quick_press {
                QuickPress::Nothing => Decision::Swallow,
                QuickPress::Escape => Decision::Send(vec![(0x1B, true), (0x1B, false)]),
                QuickPress::Original => Decision::Send(vec![(hyper.vk, true), (hyper.vk, false)]),
            };
        }
        if !down {
            let known = self.swallowed.len();
            self.swallowed.retain(|k| *k != vk);
            return if self.swallowed.len() < known { Decision::Swallow } else { Decision::Pass };
        }
        if !self.held {
            return Decision::Pass;
        }
        self.used = true;
        if sided_key(vk).is_some() || matches!(vk, 0x5B | 0x5C) {
            return Decision::Pass;
        }
        let chord = Chord { mods: Mods { shift: hyper.mods.shift || shift, ..hyper.mods }, vk };
        if is_bound(chord) {
            if self.swallowed.contains(&vk) {
                return Decision::Swallow; // Autorepeat.
            }
            self.swallowed.push(vk);
            return Decision::Fire(chord);
        }
        // Everything else reaches the other apps as the whole chord.
        let mut keys = Vec::new();
        if !self.sent_mods {
            self.sent_mods = true;
            keys.extend(mod_keys(hyper.mods).into_iter().map(|k| (k, true)));
        }
        keys.push((vk, true));
        Decision::Send(keys)
    }

    /// The desktop switched (lock screen, UAC), so a release may have gone unseen.
    /// Returns the keys to let go of.
    pub fn reset(&mut self, hyper: Hyper) -> Vec<(u16, bool)> {
        let sent = self.sent_mods;
        *self = Self::default();
        if sent { mod_keys(hyper.mods).into_iter().rev().map(|k| (k, false)).collect() } else { vec![] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const LCTRL: u16 = 0xA2;
    const RCTRL: u16 = 0xA3;

    fn run(events: &[(u16, bool, u64)], double: bool) -> (Taps, Vec<Binding>) {
        let mut taps = Taps::default();
        let out = events.iter().filter_map(|&(vk, down, t)| taps.key(vk, down, t, |_| double)).collect();
        (taps, out)
    }

    #[test]
    fn double_tap() {
        let events = [(LCTRL, true, 0), (LCTRL, false, 80), (LCTRL, true, 200), (LCTRL, false, 280)];
        let double = Binding::DoubleTap(Modifier::Ctrl, Some(Side::Left));
        assert_eq!(run(&events, true).1, [double]);
        // Different sides still make a double tap, but only for a binding without a side.
        let events = [(LCTRL, true, 0), (LCTRL, false, 80), (RCTRL, true, 200), (RCTRL, false, 280)];
        assert_eq!(run(&events, true).1, [Binding::DoubleTap(Modifier::Ctrl, None)]);
    }

    #[test]
    fn chords_holds_and_slow_taps_are_not_taps() {
        assert!(run(&[(LCTRL, true, 0), (0x43, true, 20), (0x43, false, 40), (LCTRL, false, 60)], false).1.is_empty());
        assert!(run(&[(LCTRL, true, 0), (LCTRL, true, 100), (LCTRL, false, 400)], false).1.is_empty());
        let slow = [(LCTRL, true, 0), (LCTRL, false, 50), (LCTRL, true, 900), (LCTRL, false, 950)];
        assert!(run(&slow, true).1.is_empty());
        // Letting go of a chord in pieces is not a fresh press.
        let both = [(LCTRL, true, 0), (0xA0, true, 10), (0xA0, false, 20), (LCTRL, false, 30)];
        assert!(run(&both, false).1.is_empty());
        // Typing between two taps.
        let typed = [(LCTRL, true, 0), (LCTRL, false, 50), (0x41, true, 80), (0x41, false, 100), (LCTRL, true, 150), (LCTRL, false, 200)];
        assert!(run(&typed, true).1.is_empty());
    }

    #[test]
    fn clicks_are_not_taps() {
        let mut taps = Taps::default();
        for at in [0, 200] {
            assert_eq!(taps.key(LCTRL, true, at, |_| true), None);
            assert!(taps.is_pending());
            taps.interrupt();
            assert!(!taps.is_pending());
            assert_eq!(taps.key(LCTRL, false, at + 80, |_| true), None);
        }
        // Clicking between two taps.
        taps.key(LCTRL, true, 1000, |_| true);
        taps.key(LCTRL, false, 1050, |_| true);
        taps.interrupt();
        assert_eq!(taps.deadline(), None);
        taps.key(LCTRL, true, 1150, |_| true);
        assert_eq!(taps.key(LCTRL, false, 1200, |_| true), None);

        let mut s = HyperState::default();
        s.key(CAPS, 0x14, true, |_| false, false);
        assert!(s.is_pending());
        s.interrupt();
        assert_eq!(s.key(CAPS, 0x14, false, |_| false, false), Decision::Swallow);
        s.interrupt();
        s.key(CAPS, 0x14, true, |_| false, false);
        assert!(s.is_pending());
    }

    #[test]
    fn single_waits_only_when_a_double_is_bound() {
        let tap = Binding::Tap(SidedKey { side: Side::Left, modifier: Modifier::Ctrl });
        let events = [(LCTRL, true, 0), (LCTRL, false, 80)];
        assert_eq!(run(&events, false).1, [tap]);
        let (mut taps, now) = run(&events, true);
        assert!(now.is_empty());
        assert_eq!(taps.expired(300), None);
        assert_eq!(taps.expired(taps.deadline().unwrap()), Some(tap));
        assert_eq!(taps.expired(9999), None);
    }

    const CAPS: Hyper = Hyper { vk: 0x14, mods: Mods::HYPER, quick_press: QuickPress::Escape };

    #[test]
    fn hyper_fires_bound_keys_and_sends_the_rest() {
        let mut s = HyperState::default();
        let bound = |c: Chord| c.vk == 0x4B && c.mods == Mods::HYPER;
        let mut key = |vk, down| s.key(CAPS, vk, down, bound, false);
        assert_eq!(key(0x4B, true), Decision::Pass);
        assert_eq!(key(0x4B, false), Decision::Pass);
        assert_eq!(key(0x14, true), Decision::Swallow);
        assert_eq!(key(0x4B, true), Decision::Fire(Chord { mods: Mods::HYPER, vk: 0x4B }));
        assert_eq!(key(0x4B, true), Decision::Swallow);
        // Hyper let go first: the bound key's release still never reaches another app.
        assert_eq!(key(0x14, false), Decision::Swallow);
        assert_eq!(key(0x4B, false), Decision::Swallow);

        assert_eq!(key(0x14, true), Decision::Swallow);
        let Decision::Send(sent) = key(0x41, true) else { panic!() };
        assert_eq!(sent, [(0xA2, true), (0xA4, true), (0xA0, true), (0x5B, true), (0x41, true)]);
        assert_eq!(key(0x41, true), Decision::Send(vec![(0x41, true)]));
        assert_eq!(key(0x41, false), Decision::Pass);
        let Decision::Send(released) = key(0x14, false) else { panic!() };
        assert_eq!(released.iter().filter(|(_, down)| !down).count(), 4);
    }

    #[test]
    fn hyper_quick_press() {
        for (quick, wanted) in [
            (QuickPress::Nothing, Decision::Swallow),
            (QuickPress::Escape, Decision::Send(vec![(0x1B, true), (0x1B, false)])),
            (QuickPress::Original, Decision::Send(vec![(0x14, true), (0x14, false)])),
        ] {
            let hyper = Hyper { quick_press: quick, ..CAPS };
            let mut s = HyperState::default();
            s.key(hyper, 0x14, true, |_| false, false);
            s.key(hyper, 0x14, true, |_| false, false);
            assert_eq!(s.key(hyper, 0x14, false, |_| false, false), wanted);
        }
    }

    #[test]
    fn hyper_reset_lets_go() {
        let mut s = HyperState::default();
        s.key(CAPS, 0x14, true, |_| false, false);
        s.key(CAPS, 0x41, true, |_| false, false);
        assert_eq!(s.reset(CAPS).len(), 4);
        assert_eq!(s.key(CAPS, 0x41, true, |_| false, false), Decision::Pass);
    }
}
