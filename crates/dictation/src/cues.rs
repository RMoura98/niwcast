//! Two short sounds of our own, made here instead of taken from someone's sound set.
use crate::session::Cue;
use std::f32::consts::PI;

const RATE: u32 = 44_100;

/// A WAV file: two soft notes, rising for the start and falling for the stop.
pub fn wav(cue: Cue) -> Vec<u8> {
    let notes = match cue {
        Cue::Start => [587.33, 880.0],
        Cue::Stop => [880.0, 587.33],
    };
    let length = RATE as usize / 11;
    let mut pcm: Vec<u8> = vec![];
    for hz in notes {
        for i in 0..length {
            let t = i as f32 / RATE as f32;
            let place = i as f32 / length as f32;
            let envelope = (place * 12.0).min(1.0) * (1.0 - place).powi(2);
            let wave = (2.0 * PI * hz * t).sin() + 0.2 * (4.0 * PI * hz * t).sin();
            pcm.extend(((wave * envelope * 0.16 * i16::MAX as f32) as i16).to_le_bytes());
        }
    }
    let mut out = b"RIFF".to_vec();
    out.extend((36 + pcm.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend((pcm.len() as u32).to_le_bytes());
    out.extend(pcm);
    out
}

#[cfg(test)]
#[test]
fn cues_are_short_quiet_and_end_softly() {
    for cue in [Cue::Start, Cue::Stop] {
        let (samples, rate, channels) = crate::audio::read_wav(&wav(cue)).unwrap();
        assert_eq!((rate, channels), (44_100, 1));
        assert!(samples.len() < 10_000 && samples.iter().all(|s| s.abs() < 0.25));
        assert!(samples.last().unwrap().abs() < 0.01);
    }
}
