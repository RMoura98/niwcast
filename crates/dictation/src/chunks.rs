//! Where to cut long or live audio: near the quietest moment, so words stay whole.
// Ported from Tinycast: Sources/DictationCore/DictationAudioChunks.swift
#![allow(dead_code)] // The helper shares this file and only needs `ranges`.
use std::ops::Range;

/// Less than this is not worth transcribing on its own while recording.
pub const MIN_LIVE: usize = 32_000;
/// Without a pause, live text comes at least this often.
pub const MAX_LIVE: usize = 8 * 16_000;
/// Audio heard again with each live piece, so a word at the cut is rarely lost.
pub const LIVE_OVERLAP: usize = 32_000;
const WINDOW: usize = 3_200;
const SEARCH: usize = 48_000;
const STEP: usize = 160;

fn energy(samples: &[f32], at: usize) -> f32 {
    samples[at..at + WINDOW].iter().map(|s| s * s).sum()
}

/// The middle of the quietest window in `from..to`, the latest one if several tie.
fn quietest(samples: &[f32], from: usize, to: usize) -> usize {
    let (mut best, mut cut) = (f32::INFINITY, to);
    for at in (from..=to - WINDOW).step_by(STEP) {
        let e = energy(samples, at);
        if e <= best {
            (best, cut) = (e, at + WINDOW / 2);
        }
    }
    cut
}

pub fn live_overlap_start(samples: &[f32], start: usize) -> usize {
    let start = start.min(samples.len());
    if start <= LIVE_OVERLAP {
        return 0;
    }
    let mut cut = start - LIVE_OVERLAP;
    let mut best = energy(samples, cut);
    for at in (start.saturating_sub(SEARCH)..=start - WINDOW).step_by(STEP) {
        let e = energy(samples, at);
        if e < best {
            (best, cut) = (e, at + WINDOW / 2);
        }
    }
    cut
}

pub fn live_cut(samples: &[f32], start: usize) -> usize {
    let end = samples.len();
    if end.saturating_sub(start) < MIN_LIVE {
        return start;
    }
    quietest(samples, start.max(end.saturating_sub(SEARCH)), end)
}

pub fn ends_in_pause(samples: &[f32], start: usize) -> bool {
    let end = samples.len();
    if end.saturating_sub(start) < MIN_LIVE {
        return false;
    }
    let windows = |from: usize| (from..=end - WINDOW).step_by(1_600).map(|at| energy(samples, at));
    let peak = windows(start).fold(0.0, f32::max);
    let tail: Vec<f32> = windows(start.max(end - 8_000)).collect();
    peak > 0.0 && tail.iter().sum::<f32>() / tail.len() as f32 <= peak * 0.05
}

/// Splits audio into pieces of at most `maximum`, which must not be zero.
pub fn ranges(samples: &[f32], maximum: usize) -> Vec<Range<usize>> {
    let maximum = maximum.max(WINDOW * 2);
    let (mut out, mut start) = (vec![], 0);
    while start < samples.len() {
        let mut end = (start + maximum).min(samples.len());
        if end < samples.len() {
            end = quietest(samples, start.max(end.saturating_sub(SEARCH)), end);
        }
        out.push(start..end);
        start = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speech(seconds: f32, quiet: &[Range<usize>]) -> Vec<f32> {
        (0..(seconds * 16_000.0) as usize)
            .map(|i| if quiet.iter().any(|q| q.contains(&i)) { 0.0 } else { (i as f32 * 0.2).sin() * 0.3 })
            .collect()
    }

    #[test]
    fn long_audio_splits_in_the_gap_and_covers_everything() {
        let gap = 420_000..430_000;
        let audio = speech(60.0, &[gap.clone()]);
        let parts = ranges(&audio, 28 * 16_000);
        assert!(gap.contains(&parts[0].end), "{parts:?}");
        assert!(parts.windows(2).all(|p| p[0].end == p[1].start) && parts.last().unwrap().end == audio.len());
        assert!(parts.iter().all(|p| !p.is_empty() && p.len() <= 28 * 16_000));
        assert!(ranges(&[], 1000).is_empty());
        assert_eq!(ranges(&audio[..100], 16_000), [0..100]);
    }

    #[test]
    fn live_pieces_wait_for_a_pause() {
        let talking = speech(4.0, &[]);
        assert!(!ends_in_pause(&talking, 0));
        assert!(!ends_in_pause(&[0.0; 64_000], 0), "silence is not a pause in speech");
        let paused = speech(4.0, &[54_000..64_000]);
        assert!(ends_in_pause(&paused, 0));
        assert!(live_cut(&paused, 0) >= 54_000);
        assert_eq!(live_cut(&paused, 50_000), 50_000, "too short to send");
    }

    #[test]
    fn overlap_starts_in_a_gap() {
        let audio = speech(10.0, &[100_000..105_000]);
        assert!((100_000..105_000).contains(&live_overlap_start(&audio, 130_000)));
        assert_eq!(live_overlap_start(&audio, 20_000), 0);
    }
}
