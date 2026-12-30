//! What Niwcast and its dictation helper say to each other over the helper's stdin and stdout:
//! a length, then JSON. The audio follows its request as raw little-endian `f32`.
// Ported from Tinycast: Sources/DictationCore/DictationWire.swift
#![allow(dead_code)] // Niwcast and the helper share this file, and each uses its own half.
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    path::PathBuf,
};

pub const SAMPLE_RATE: usize = 16_000;
pub const MAX_SAMPLES: usize = SAMPLE_RATE * 60 * 5;
const MAX_MESSAGE: usize = 256_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Engine {
    Parakeet,
    Qwen,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub engine: Engine,
    pub directory: PathBuf,
    pub samples: usize,
    /// An English language name. Only Qwen takes one.
    pub language: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// The model is loaded, so send the audio.
    Ready,
    Result,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub id: u64,
    pub status: Status,
    pub text: String,
}

pub fn write<T: Serialize>(out: &mut impl Write, message: &T) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    if body.len() > MAX_MESSAGE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    out.write_all(&(body.len() as u32).to_le_bytes())?;
    out.write_all(&body)?;
    out.flush()
}

/// `None` when the other side closed the pipe between messages.
pub fn read<T: DeserializeOwned>(input: &mut impl Read) -> io::Result<Option<T>> {
    let mut length = [0u8; 4];
    let mut have = 0;
    while have < 4 {
        match input.read(&mut length[have..]) {
            Ok(0) if have == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => have += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_MESSAGE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body)?))
}

pub fn write_samples(out: &mut impl Write, samples: &[f32]) -> io::Result<()> {
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    out.write_all(&bytes)?;
    out.flush()
}

pub fn read_samples(input: &mut impl Read, count: usize) -> io::Result<Vec<f32>> {
    if count > MAX_SAMPLES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; count * 4];
    input.read_exact(&mut bytes)?;
    Ok(bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_and_audio_survive_the_pipe() {
        let request =
            Request { id: 7, engine: Engine::Qwen, directory: "C:\\é".into(), samples: 3, language: Some("French".into()) };
        let mut pipe = Vec::new();
        write(&mut pipe, &request).unwrap();
        write_samples(&mut pipe, &[0.5, -1.0, 0.0]).unwrap();
        let mut input = pipe.as_slice();
        assert_eq!(read::<Request>(&mut input).unwrap(), Some(request));
        assert_eq!(read_samples(&mut input, 3).unwrap(), [0.5, -1.0, 0.0]);
        assert_eq!(read::<Request>(&mut input).unwrap(), None);
    }

    #[test]
    fn oversized_and_cut_off_messages_are_refused() {
        assert!(read::<Request>(&mut u32::MAX.to_le_bytes().as_slice()).is_err());
        assert!(read::<Request>(&mut [1u8, 0].as_slice()).is_err());
        assert!(read_samples(&mut [].as_slice(), MAX_SAMPLES + 1).is_err());
    }
}
