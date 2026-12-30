//! Up to four cards on twelve tracks.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Widgets/Model/WidgetLayout.swift
use serde::{Deserialize, Serialize};

pub const KINDS: &[&str] =
    &["weather", "flightTracker", "agenda", "worldClocks", "notes", "aiUsage", "chatSessions", "nowPlaying", "network", "memory", "cpu"];
pub const LIMIT: usize = 4;
pub const CLOCK_LIMIT: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub span: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout(pub Vec<Card>);

impl Layout {
    /// Anything invalid in the settings file becomes the nearest valid layout.
    pub fn new(cards: Vec<Card>) -> Self {
        let mut out = Self::default();
        let widths_fit = cards.iter().all(|c| [3, 4, 6, 8, 9, 12].contains(&c.span))
            && cards.iter().map(|c| u32::from(c.span)).sum::<u32>() == 12;
        for card in cards {
            if KINDS.contains(&card.id.as_str()) && out.at(&card.id).is_none() && out.0.len() < LIMIT {
                out.0.push(card);
            }
        }
        if !widths_fit || out.0.iter().map(|c| u32::from(c.span)).sum::<u32>() != 12 {
            out.equalize();
        }
        out
    }

    pub fn at(&self, id: &str) -> Option<usize> {
        self.0.iter().position(|c| c.id == id)
    }

    fn equalize(&mut self) {
        let n = self.0.len().max(1) as u8;
        self.0.iter_mut().for_each(|c| c.span = 12 / n);
    }

    pub fn add(&mut self, id: &str) -> Result<(), String> {
        if !KINDS.contains(&id) {
            return Err("There is no widget by that name.".into());
        }
        if self.at(id).is_some() {
            return Ok(());
        }
        if self.0.len() >= LIMIT {
            return Err("There is room for four widgets. Remove one first.".into());
        }
        self.0.push(Card { id: id.into(), span: 12 });
        self.equalize();
        Ok(())
    }

    pub fn remove(&mut self, id: &str) {
        if let Some(i) = self.at(id) {
            self.0.remove(i);
            self.equalize();
        }
    }

    pub fn shift(&mut self, id: &str, by: i64) {
        let Some(i) = self.at(id) else { return };
        let to = i as i64 + by.signum();
        if (0..self.0.len() as i64).contains(&to) {
            self.0.swap(i, to as usize);
        }
    }

    /// The new card takes the old one's place and width.
    pub fn replace(&mut self, id: &str, with: &str) -> Result<(), String> {
        if !KINDS.contains(&with) {
            return Err("There is no widget by that name.".into());
        }
        let i = self.at(id).ok_or("That widget is no longer here.")?;
        if self.at(with).is_none() {
            self.0[i].id = with.into();
        }
        Ok(())
    }

    pub fn sizes(&self) -> &'static [u8] {
        match self.0.len() {
            2 => &[3, 4, 6, 8, 9],
            3 => &[3, 4, 6],
            _ => &[],
        }
    }

    /// Makes a card one of `sizes` wide, taking the space from the other cards.
    pub fn resize(&mut self, id: &str, span: u8) {
        let Some(i) = self.at(id).filter(|_| self.sizes().contains(&span)) else { return };
        if self.0[i].span == span {
            return;
        }
        if self.0.len() == 2 {
            self.0[i].span = span;
            self.0[1 - i].span = 12 - span;
        } else if span == 4 {
            self.equalize();
        } else {
            let wide = if span == 6 { i } else { (i + 1) % 3 };
            self.0.iter_mut().enumerate().for_each(|(j, c)| c.span = if j == wide { 6 } else { 3 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(l: &Layout) -> Vec<u8> {
        l.0.iter().map(|c| c.span).collect()
    }

    #[test]
    fn adding_resizing_and_removing_always_fills_the_row() {
        let mut l = Layout::default();
        for id in ["weather", "agenda", "cpu"] {
            l.add(id).unwrap();
        }
        assert_eq!(spans(&l), [4, 4, 4]);
        l.resize("agenda", 6);
        assert_eq!(spans(&l), [3, 6, 3]);
        l.resize("agenda", 8);
        assert_eq!(spans(&l), [3, 6, 3]);
        l.resize("agenda", 4);
        assert_eq!(spans(&l), [4, 4, 4]);
        l.resize("weather", 3);
        assert_eq!(spans(&l), [3, 6, 3]);
        l.shift("cpu", -1);
        l.shift("weather", -1);
        assert_eq!(l.0.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["weather", "cpu", "agenda"]);
        l.remove("weather");
        assert_eq!(spans(&l), [6, 6]);
        l.resize("cpu", 8);
        assert_eq!(spans(&l), [8, 4]);
        l.replace("agenda", "nowPlaying").unwrap();
        assert_eq!((spans(&l), l.at("nowPlaying"), l.at("agenda")), (vec![8, 4], Some(1), None));
        // One that is already placed isn't shown twice.
        l.replace("nowPlaying", "cpu").unwrap();
        assert_eq!(l.at("nowPlaying"), Some(1));
        assert!(l.replace("agenda", "notes").is_err() && l.replace("cpu", "nope").is_err());
        l.add("memory").unwrap();
        l.add("network").unwrap();
        assert_eq!(spans(&l), [3, 3, 3, 3]);
        assert!(l.add("weather").is_err());
        assert!(l.add("nope").is_err());
    }

    #[test]
    fn a_damaged_layout_is_repaired() {
        let card = |id: &str, span| Card { id: id.into(), span };
        let l = Layout::new(vec![card("cpu", 6), card("cpu", 6), card("what", 0), card("memory", 200)]);
        assert_eq!(l.0, [card("cpu", 6), card("memory", 6)]);
        assert_eq!(Layout::new(vec![card("cpu", 9), card("memory", 3)]).0[0].span, 9);
    }
}
