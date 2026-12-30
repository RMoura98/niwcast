//! CPU, memory and network readings from two samples of the system's counters.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Widgets/Model/WidgetMetrics.swift
use serde::Serialize;
use std::{collections::HashMap, time::Duration};

#[derive(Clone, Copy, Debug, Default)]
pub struct CpuTicks {
    pub user: u64,
    pub system: u64,
    pub idle: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Counters {
    pub cpu: Option<CpuTicks>,
    pub memory: Option<Memory>,
    /// Bytes received and sent, by network adapter.
    pub links: Option<HashMap<u32, (u64, u64)>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Cpu {
    pub user: f64,
    pub system: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Rates {
    pub down: f64,
    pub up: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Sample {
    pub cpu: Option<Cpu>,
    pub memory: Option<Memory>,
    pub rates: Option<Rates>,
    /// The first reading after a gap: the graph starts a new line here.
    pub starts: bool,
}

pub fn sample(now: &Counters, before: Option<(&Counters, Duration)>) -> Sample {
    let memory = now.memory;
    match before {
        Some((old, gap)) if !gap.is_zero() && gap < Duration::from_secs(3) => Sample {
            cpu: now.cpu.zip(old.cpu).and_then(|(n, o)| cpu(n, o)),
            rates: rates(now, old, gap.as_secs_f64()),
            memory,
            starts: false,
        },
        _ => Sample { memory, starts: true, ..Sample::default() },
    }
}

fn cpu(now: CpuTicks, old: CpuTicks) -> Option<Cpu> {
    let user = now.user.checked_sub(old.user)? as f64;
    let system = now.system.checked_sub(old.system)? as f64;
    let total = user + system + now.idle.checked_sub(old.idle)? as f64;
    (total > 0.0).then(|| Cpu { user: user / total, system: system / total })
}

fn rates(now: &Counters, old: &Counters, seconds: f64) -> Option<Rates> {
    let (now, old) = (now.links.as_ref()?, old.links.as_ref()?);
    let mut sum = None;
    for (id, (down, up)) in now {
        // An adapter that just appeared, or whose counters restarted, waits for the next reading.
        let Some((d, u)) = old.get(id).and_then(|(d, u)| Some((down.checked_sub(*d)?, up.checked_sub(*u)?))) else {
            continue;
        };
        let (a, b) = sum.unwrap_or((0.0, 0.0));
        sum = Some((a + d as f64, b + u as f64));
    }
    sum.map(|(d, u)| Rates { down: d / seconds, up: u / seconds })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(user: u64, idle: u64, links: &[(u32, u64, u64)]) -> Counters {
        Counters {
            cpu: Some(CpuTicks { user, system: user, idle }),
            memory: Some(Memory { used: 1, total: 2 }),
            links: Some(links.iter().map(|(i, d, u)| (*i, (*d, *u))).collect()),
        }
    }

    #[test]
    fn two_samples_make_a_reading() {
        let (a, b) = (at(100, 100, &[(1, 1000, 0), (2, 9, 9)]), at(125, 150, &[(1, 3000, 500), (2, 5, 5), (3, 7, 7)]));
        let s = sample(&b, Some((&a, Duration::from_secs(2))));
        assert_eq!(s.cpu, Some(Cpu { user: 0.25, system: 0.25 }));
        assert_eq!(s.rates, Some(Rates { down: 1000.0, up: 250.0 }));
        assert!(!s.starts);
    }

    #[test]
    fn a_long_gap_starts_again() {
        let a = at(100, 100, &[]);
        let s = sample(&a, Some((&a, Duration::from_secs(5))));
        assert!(s.starts && s.cpu.is_none() && s.rates.is_none() && s.memory.is_some());
        assert_eq!(sample(&a, Some((&a, Duration::from_secs(1)))).cpu, None);
    }
}
