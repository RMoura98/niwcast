//! Holding a single key, such as Right Ctrl, to talk.
// Ported from Tinycast: the modifier hold in Tinycast/Features/HotKeys/Service/ModifierTapMonitor.swift
use std::time::Duration;

/// Shorter presses are ordinary uses of the key.
const HOLD_AFTER: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Start,
    Finish,
    Cancel,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Up,
    /// Down since then, alone so far.
    Down(Duration),
    Holding,
    /// Used together with another key, so it means nothing until it is let go.
    Spoiled,
}

#[derive(Debug, Default)]
pub struct HoldKey(State);

impl HoldKey {
    /// Call it often. `others` is only asked while the key is down.
    pub fn update(&mut self, now: Duration, down: bool, others: impl Fn() -> bool) -> Option<Hold> {
        let (state, event) = match (&self.0, down) {
            (State::Holding, false) => (State::Up, Some(Hold::Finish)),
            (_, false) => (State::Up, None),
            (State::Spoiled, true) => return None,
            (State::Holding, true) if others() => (State::Spoiled, Some(Hold::Cancel)),
            (State::Holding, true) => return None,
            (_, true) if others() => (State::Spoiled, None),
            (State::Up, true) => (State::Down(now), None),
            (State::Down(since), true) if now.saturating_sub(*since) >= HOLD_AFTER => (State::Holding, Some(Hold::Start)),
            (State::Down(_), true) => return None,
        };
        self.0 = state;
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each step is 100 ms of (key down, another key down).
    fn play(steps: &[(bool, bool)]) -> Vec<Hold> {
        let mut key = HoldKey::default();
        let at = |i: usize| Duration::from_millis(i as u64 * 100);
        steps.iter().enumerate().filter_map(|(i, (down, other))| key.update(at(i), *down, || *other)).collect()
    }
    const ALONE: (bool, bool) = (true, false);
    const WITH: (bool, bool) = (true, true);
    const UP: (bool, bool) = (false, false);

    #[test]
    fn holding_talks_and_shortcuts_still_work() {
        assert_eq!(play(&[ALONE, ALONE, ALONE, ALONE, ALONE, UP]), [Hold::Start, Hold::Finish]);
        assert_eq!(play(&[ALONE, ALONE, UP, UP]), [], "a tap");
        assert_eq!(play(&[ALONE, WITH, WITH, ALONE, ALONE, ALONE, ALONE, UP]), [], "Ctrl+C");
        assert_eq!(play(&[ALONE, ALONE, ALONE, ALONE, WITH, ALONE, UP]), [Hold::Start, Hold::Cancel]);
        assert_eq!(play(&[WITH, ALONE, ALONE, ALONE, ALONE, UP]), [], "the other key came first");
    }
}
