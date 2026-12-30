//! Turns what a microphone delivers into 16 kHz mono, and into the bars on screen.
// The spectrum is ported from Tinycast: Tinycast/Features/Dictation/Service/DictationSpectrum.swift, and the
// collector from DictationCapture.swift. The resampler is new: macOS resamples for Tinycast.
use crate::wire::{MAX_SAMPLES, SAMPLE_RATE};
use std::{
    f32::consts::PI,
    ops::Range,
    time::{Duration, Instant},
};

pub const BARS: usize = 21;
const FRAME: usize = 512;

/// A low-pass filter and rate change in one, fed piece by piece.
pub struct Resampler {
    up: usize,
    down: usize,
    /// One filter per position between two input samples.
    phases: Vec<Vec<f32>>,
    history: Vec<f32>,
    /// Position of the next output, in 1/`up` input samples from the start of `history`.
    next: usize,
}

impl Resampler {
    pub fn new(rate: usize) -> Self {
        let rate = rate.clamp(4_000, 768_000);
        let gcd = |mut a: usize, mut b: usize| {
            while b != 0 {
                (a, b) = (b, a % b);
            }
            a
        };
        let g = gcd(rate, SAMPLE_RATE);
        let (up, down) = (SAMPLE_RATE / g, rate / g);
        // Cut just below the lower of the two Nyquist frequencies, in cycles per input sample.
        let cutoff = 0.46 * (SAMPLE_RATE as f32 / rate as f32).min(1.0);
        let half = (12.0 / (2.0 * cutoff)).ceil() as usize;
        let phases = (0..up)
            .map(|p| {
                let taps: Vec<f32> = (0..2 * half)
                    .map(|i| {
                        let t = i as f32 - (half - 1) as f32 - p as f32 / up as f32;
                        let x = 2.0 * cutoff * t;
                        let sinc = if x.abs() < 1e-6 { 1.0 } else { (PI * x).sin() / (PI * x) };
                        sinc * (0.5 + 0.5 * (PI * t / half as f32).clamp(-PI, PI).cos())
                    })
                    .collect();
                let sum: f32 = taps.iter().sum();
                taps.iter().map(|t| t / sum).collect()
            })
            .collect();
        Self { up, down, phases, history: vec![0.0; half - 1], next: 0 }
    }

    pub fn push(&mut self, input: &[f32], output: &mut Vec<f32>) {
        if self.up == self.down {
            return output.extend_from_slice(input);
        }
        self.history.extend_from_slice(input);
        let length = self.phases[0].len();
        loop {
            let at = self.next / self.up;
            let Some(window) = self.history.get(at..at + length) else { break };
            output.push(window.iter().zip(&self.phases[self.next % self.up]).map(|(a, b)| a * b).sum());
            self.next += self.down;
        }
        let used = (self.next / self.up).min(self.history.len());
        self.history.drain(..used);
        self.next -= used * self.up;
    }
}

/// 21 bands from 32 to 5000 Hz, so speech sits near the middle.
pub struct Spectrum {
    window: Vec<f32>,
    bands: Vec<Range<usize>>,
}

impl Spectrum {
    pub fn new() -> Self {
        let edge = |i: usize| {
            (32.0 * (5000.0f64 / 32.0).powf(i as f64 / BARS as f64) * FRAME as f64 / SAMPLE_RATE as f64) as usize
        };
        Self {
            window: (0..FRAME).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (FRAME - 1) as f32).cos()).collect(),
            bands: (0..BARS).map(|i| edge(i)..edge(i + 1).max(edge(i) + 1)).collect(),
        }
    }

    pub fn levels(&self, samples: &[f32]) -> [f32; BARS] {
        let recent = &samples[samples.len().saturating_sub(FRAME)..];
        let frame: Vec<f32> = recent.iter().zip(&self.window).map(|(s, w)| s * w).collect();
        let mut levels = [0.0; BARS];
        for (level, band) in levels.iter_mut().zip(&self.bands) {
            let energy: f32 = band.clone().map(|bin| power(&frame, bin)).sum();
            let amplitude = energy.sqrt() / FRAME as f32;
            let raw = ((amplitude.sqrt() - 0.025) * 15.0).max(0.0);
            *level = raw / (1.0 + raw * raw).sqrt();
        }
        levels
    }
}

/// The power of one frequency (Goertzel). Only about 160 of the 512 are needed, so this beats a full transform.
fn power(frame: &[f32], bin: usize) -> f32 {
    let k = 2.0 * (2.0 * PI * bin as f32 / FRAME as f32).cos();
    let (mut a, mut b) = (0.0f32, 0.0f32);
    for s in frame {
        (a, b) = (s + k * a - b, a);
    }
    (a * a + b * b - k * a * b).max(0.0)
}

/// Collects one recording in memory. It never touches the disk.
pub struct Collector {
    samples: Vec<f32>,
    resampler: Resampler,
    spectrum: Spectrum,
    shown: [f32; BARS],
    drawn_to: usize,
    last_levels: Option<Instant>,
}

#[derive(Default)]
pub struct Heard {
    /// The first samples of this recording arrived.
    pub first: bool,
    pub levels: Option<[f32; BARS]>,
    /// The recording is as long as it may get.
    pub full: bool,
}

impl Collector {
    pub fn new(rate: usize) -> Self {
        Self {
            samples: vec![],
            resampler: Resampler::new(rate),
            spectrum: Spectrum::new(),
            shown: [0.0; BARS],
            drawn_to: 0,
            last_levels: None,
        }
    }

    /// `input` is interleaved.
    pub fn push(&mut self, input: &[f32], channels: usize) -> Heard {
        let mut heard = Heard::default();
        if input.is_empty() || self.samples.len() >= MAX_SAMPLES {
            return heard;
        }
        let was_empty = self.samples.is_empty();
        if channels <= 1 {
            self.resampler.push(input, &mut self.samples);
        } else {
            let mono: Vec<f32> = input.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
            self.resampler.push(&mono, &mut self.samples);
        }
        heard.first = was_empty && !self.samples.is_empty();
        if self.samples.len() >= MAX_SAMPLES {
            self.samples.truncate(MAX_SAMPLES);
            heard.full = true;
        }
        if self.last_levels.is_none_or(|t| t.elapsed() >= Duration::from_millis(50)) {
            self.last_levels = Some(Instant::now());
            let levels = self.spectrum.levels(&self.samples[self.drawn_to..]);
            self.drawn_to = self.samples.len();
            for (shown, level) in self.shown.iter_mut().zip(levels) {
                *shown += (level - *shown) * if level > *shown { 0.6 } else { 0.25 };
            }
            heard.levels = Some(self.shown);
        }
        heard
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    pub fn take(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.samples)
    }
}

/// Whether anything in the recording is louder than a silent room. Speech models invent words for silence.
pub fn has_sound(samples: &[f32]) -> bool {
    samples.chunks(3_200).any(|c| c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32 > 0.0006f32.powi(2))
}

/// The samples, rate and channels of a 16-bit PCM WAV file. For tests that must not use a microphone.
pub fn read_wav(bytes: &[u8]) -> Option<(Vec<f32>, usize, usize)> {
    let u16_at = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let u32_at = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut format) = (12, None);
    loop {
        let (name, size) = (bytes.get(at..at + 4)?, u32_at(at + 4)?);
        at += 8;
        if name == b"fmt " {
            format = Some((u32_at(at + 4)?, u16_at(at + 2)?)).filter(|_| u16_at(at + 14) == Some(16));
        } else if name == b"data" {
            let (rate, channels) = format?;
            let data = &bytes[at..bytes.len().min(at.checked_add(size)?)];
            let samples = data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
            return Some((samples, rate, channels.max(1)));
        }
        at = at.checked_add(size + size % 2)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, rate: usize, seconds: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as usize).map(|i| (2.0 * PI * hz * i as f32 / rate as f32).sin() * 0.5).collect()
    }
    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
    }

    #[test]
    fn resampling_keeps_speech_and_drops_what_would_alias() {
        for rate in [8_000, 16_000, 44_100, 48_000, 96_000, 192_000] {
            let run = |hz: f32| {
                let (mut r, mut out) = (Resampler::new(rate), vec![]);
                for piece in tone(hz, rate, 1.0).chunks(441) {
                    r.push(piece, &mut out);
                }
                out
            };
            let out = run(1_000.0);
            assert!((out.len() as i64 - 16_000).abs() < 60, "{rate}: {}", out.len());
            assert!((rms(&out[500..15_000]) - 0.3536).abs() < 0.01, "{rate}: {}", rms(&out[500..15_000]));
            // Still the same tone, sample for sample, whatever the delay.
            let crossings = out[500..15_000].windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!((crossings as i64 - 906).abs() <= 1, "{rate}: {crossings}");
            if rate > 24_000 {
                let alias = run(11_000.0);
                assert!(rms(&alias[500..15_000]) < 0.005, "{rate}: {}", rms(&alias[500..15_000]));
            }
        }
    }

    #[test]
    fn stereo_becomes_mono() {
        let mut c = Collector::new(16_000);
        let heard = c.push(&[0.5, 0.1, -0.5, -0.1], 2);
        assert!(heard.first && !heard.full);
        assert!((c.samples()[0] - 0.3).abs() < 1e-6 && c.samples().len() == 2);
        assert!(!c.push(&[0.0; 4], 2).first);
    }

    #[test]
    fn a_recording_stops_at_five_minutes() {
        let mut c = Collector::new(16_000);
        let minute = vec![0.0; 16_000 * 60];
        assert_eq!((0..7).filter(|_| c.push(&minute, 1).full).count(), 1);
        assert_eq!(c.take().len(), MAX_SAMPLES);
    }

    #[test]
    fn bars_follow_the_pitch_and_rest_in_silence() {
        let s = Spectrum::new();
        assert_eq!(s.levels(&[0.0; 512]), [0.0; BARS]);
        assert_eq!(s.levels(&[]), [0.0; BARS]);
        let loudest = |hz| {
            let l = s.levels(&tone(hz, 16_000, 0.05));
            assert!(l.iter().all(|v| (0.0..1.0).contains(v)));
            (0..BARS).max_by(|a, b| l[*a].total_cmp(&l[*b])).unwrap()
        };
        assert!(loudest(200.0) < loudest(800.0) && loudest(800.0) < loudest(3_000.0));
    }

    #[test]
    fn silence_is_told_from_speech() {
        assert!(!has_sound(&[0.0; 16_000]) && !has_sound(&[]));
        let mut quiet_word = vec![0.0; 16_000];
        quiet_word.extend(tone(300.0, 16_000, 0.3).iter().map(|s| s * 0.02));
        assert!(has_sound(&quiet_word));
    }

    #[test]
    fn wav_files_are_read_and_bad_ones_refused() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        wav.extend(16_000u32.to_le_bytes());
        wav.extend(32_000u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data\x04\0\0\0\0\x40\0\xc0");
        assert_eq!(read_wav(&wav), Some((vec![0.5, -0.5], 16_000, 1)));
        for end in 0..wav.len() - 4 {
            read_wav(&wav[..end]);
        }
        assert_eq!(read_wav(b"RIFFxxxxWAVE"), None);
    }
}
