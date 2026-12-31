//! Off Windows there is no microphone, volume or keyboard to reach.
use crate::{
    ducker::Volume,
    recorder::Ready,
    session::{Cue, OnMic},
};
use niwcast_feature::Result;
use std::{
    sync::mpsc::{Receiver, Sender},
    time::Duration,
};

pub fn record(_: &str, _: OnMic, ready: &Sender<Result<Ready>>, _: &Receiver<()>) {
    let _ = ready.send(Err("Recording works on Windows only.".into()));
}
pub fn microphones() -> Vec<(String, String)> {
    vec![]
}
pub fn is_blocked() -> bool {
    false
}
pub fn play(_: Cue) {}
pub fn panel_position(_: isize, _: f64, _: f64) -> Option<(i32, i32)> {
    None
}

pub struct Speakers;
impl Speakers {
    pub fn new() -> Self {
        Self
    }
}
impl Volume for Speakers {
    fn device(&self) -> Option<String> {
        None
    }
    fn read(&self, _: &str) -> Option<f32> {
        None
    }
    fn write(&self, _: &str, _: f32) -> Result {
        Err("Unsupported.".into())
    }
}

pub fn held_keys() -> Vec<u16> {
    vec![]
}
pub fn is_down(_: u16) -> bool {
    false
}
pub fn hold_key(_: &str) -> Option<u16> {
    None
}
pub fn others_down(_: u16) -> bool {
    false
}

pub struct Keys;
impl Keys {
    pub fn take(_enter: bool, _pressed: impl Fn(bool) + Send + 'static) -> Self {
        Self
    }
}
pub const POLL: Duration = Duration::from_millis(20);
