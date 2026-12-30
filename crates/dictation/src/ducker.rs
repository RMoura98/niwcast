//! Turns the PC's sound down while recording and back up afterwards, also after a crash.
// Ported from Tinycast: Tinycast/Features/Dictation/Service/DictationAudioDucker.swift and
// Tinycast/Features/Dictation/Model/DictationVolumeSnapshot.swift
use niwcast_feature::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

/// The volume of the speakers, 0 to 1.
pub trait Volume {
    /// The device that plays sound now. `None` if there is none.
    fn device(&self) -> Option<String>;
    /// `None` if the device is not connected.
    fn read(&self, device: &str) -> Option<f32>;
    fn write(&self, device: &str, level: f32) -> Result;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Snapshot {
    device: String,
    original: f32,
    last_set: f32,
    previous: Option<f32>,
}

impl Snapshot {
    fn valid(&self) -> bool {
        let ok = |v: f32| (0.0..=1.0).contains(&v);
        !self.device.is_empty() && ok(self.original) && ok(self.last_set) && self.previous.is_none_or(ok)
    }
    /// Whether the volume is still what dictation set, so nobody changed it since.
    fn matches(&self, level: f32) -> bool {
        let near = |v: f32| (level - v).abs() < 0.01;
        self.valid() && (near(self.last_set) || self.previous.is_some_and(near))
    }
}

pub enum Ask {
    Lower,
    Restore,
    /// Without the fade. The sender is told when it is done.
    RestoreNow(Option<Sender<()>>),
}

struct Ducker<V> {
    volume: V,
    file: PathBuf,
    step: Duration,
    current: Option<Snapshot>,
}

/// Runs on its own thread until the sender is dropped. `volume` is made there because COM belongs to a thread.
pub fn start<V: Volume>(file: PathBuf, step: Duration, volume: impl FnOnce() -> V + Send + 'static) -> Sender<Ask> {
    let (sender, asks) = channel();
    thread::spawn(move || {
        let mut ducker = Ducker { volume: volume(), file, step, current: None };
        ducker.recover();
        let mut next = asks.recv().ok();
        while let Some(ask) = next.take() {
            next = ducker.obey(ask, &asks).or_else(|| asks.recv().ok());
        }
        if ducker.current.is_some() {
            ducker.restore_now();
        }
    });
    sender
}

impl<V: Volume> Ducker<V> {
    /// Returns an ask that interrupted the fade.
    fn obey(&mut self, ask: Ask, asks: &Receiver<Ask>) -> Option<Ask> {
        match ask {
            Ask::Lower => {
                if self.current.is_none() {
                    if !self.recover() {
                        return None;
                    }
                    let device = self.volume.device()?;
                    let original = self.volume.read(&device)?;
                    let snapshot = Snapshot { device, original, last_set: original, previous: None };
                    if !snapshot.valid() || original <= 0.0 {
                        return None;
                    }
                    self.current = Some(snapshot);
                }
                let target = self.current.as_ref()?.original * 0.1;
                self.fade(target, asks)
            }
            Ask::Restore => {
                let target = self.current.as_ref()?.original;
                let interrupted = self.fade(target, asks);
                if interrupted.is_none() {
                    self.clear();
                }
                interrupted
            }
            Ask::RestoreNow(done) => {
                self.restore_now();
                if let Some(done) = done {
                    let _ = done.send(());
                }
                None
            }
        }
    }

    fn fade(&mut self, target: f32, asks: &Receiver<Ask>) -> Option<Ask> {
        let device = self.current.as_ref()?.device.clone();
        let start = self.volume.read(&device)?;
        for step in 1..=16 {
            let mut saved = self.current.clone()?;
            let still_ours = self.volume.read(&device).is_some_and(|now| saved.matches(now));
            if !still_ours {
                self.clear(); // The person changed it. Theirs stays.
                return None;
            }
            let level = start + (target - start) * step as f32 / 16.0;
            saved.previous = Some(saved.last_set);
            saved.last_set = level;
            // Written first: a crash between the two must be able to recover either volume.
            if !self.persist(&saved) || self.volume.write(&device, level).is_err() {
                self.restore_now();
                return None;
            }
            saved.last_set = self.volume.read(&device).unwrap_or(level);
            saved.previous = None;
            self.current = Some(saved);
            if step < 16 {
                match asks.recv_timeout(self.step) {
                    Ok(ask) => return Some(ask),
                    Err(RecvTimeoutError::Disconnected) => return None,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
        }
        None
    }

    fn restore_now(&mut self) {
        if let Some(s) = self.current.take() {
            if self.volume.read(&s.device).is_some_and(|now| s.matches(now)) {
                let _ = self.volume.write(&s.device, s.original);
            }
        }
        self.recover();
    }

    /// Puts back a volume that a crash left low. False while its device is not connected.
    fn recover(&mut self) -> bool {
        let Some(saved) = fs::read(&self.file).ok().and_then(|b| serde_json::from_slice::<Snapshot>(&b).ok()) else {
            self.clear();
            return true;
        };
        if saved.valid() {
            let Some(now) = self.volume.read(&saved.device) else { return false };
            if saved.matches(now) && self.volume.write(&saved.device, saved.original).is_err() {
                return false;
            }
        }
        self.clear();
        true
    }

    fn clear(&mut self) {
        self.current = None;
        let _ = fs::remove_file(&self.file);
    }

    fn persist(&self, snapshot: &Snapshot) -> bool {
        let temporary = self.file.with_extension("tmp");
        serde_json::to_vec(snapshot).is_ok_and(|b| fs::write(&temporary, b).is_ok())
            && fs::rename(&temporary, &self.file).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct Fake(Arc<Mutex<Option<f32>>>);
    impl Volume for Fake {
        fn device(&self) -> Option<String> {
            self.read("speakers").map(|_| "speakers".into())
        }
        fn read(&self, _: &str) -> Option<f32> {
            *self.0.lock().unwrap()
        }
        fn write(&self, _: &str, level: f32) -> Result {
            *self.0.lock().unwrap() = Some(level);
            Ok(())
        }
    }
    impl Fake {
        fn new(level: Option<f32>) -> Self {
            Self(Arc::new(Mutex::new(level)))
        }
        fn is(&self, level: f32) -> bool {
            self.0.lock().unwrap().is_some_and(|v| (v - level).abs() < 0.001)
        }
    }

    fn setup(name: &str, fake: &Fake, step: u64) -> (Sender<Ask>, PathBuf) {
        let file = crate::models::tests::temp(name).join("volume.json");
        (restart(&file, fake, step), file)
    }
    fn restart(file: &std::path::Path, fake: &Fake, step: u64) -> Sender<Ask> {
        let fake = fake.clone();
        start(file.into(), Duration::from_millis(step), move || fake)
    }
    /// The fade is short in tests, so wait for its result instead of a fixed time.
    fn eventually(what: &str, check: impl Fn() -> bool) {
        let started = std::time::Instant::now();
        while !check() {
            assert!(started.elapsed() < Duration::from_secs(5), "{what}");
            thread::sleep(Duration::from_millis(2));
        }
    }
    fn restore_now(asks: &Sender<Ask>) {
        let (done, wait) = channel();
        asks.send(Ask::RestoreNow(Some(done))).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn lowers_and_restores() {
        let fake = Fake::new(Some(0.8));
        let (asks, file) = setup("duck", &fake, 1);
        asks.send(Ask::Lower).unwrap();
        eventually("lowered", || fake.is(0.08));
        asks.send(Ask::Restore).unwrap();
        eventually("restored", || fake.is(0.8) && !file.exists());
    }

    #[test]
    fn an_interrupted_fade_comes_back_to_the_original() {
        let fake = Fake::new(Some(0.5));
        let (asks, file) = setup("interrupt", &fake, 5);
        asks.send(Ask::Lower).unwrap();
        eventually("started", || !fake.is(0.5));
        asks.send(Ask::Restore).unwrap();
        asks.send(Ask::Lower).unwrap();
        restore_now(&asks);
        assert!(fake.is(0.5) && !file.exists());
    }

    #[test]
    fn a_volume_the_person_changed_stays() {
        let fake = Fake::new(Some(0.8));
        let (asks, file) = setup("changed", &fake, 1);
        asks.send(Ask::Lower).unwrap();
        eventually("lowered", || fake.is(0.08));
        fake.write("speakers", 0.6).unwrap();
        restore_now(&asks);
        assert!(fake.is(0.6) && !file.exists());
    }

    #[test]
    fn a_crash_is_repaired_at_the_next_start() {
        let fake = Fake::new(Some(0.2));
        let (asks, file) = setup("crash", &fake, 1);
        restore_now(&asks);
        let saved = Snapshot { device: "speakers".into(), original: 0.9, last_set: 0.15, previous: Some(0.2) };
        fs::write(&file, serde_json::to_vec(&saved).unwrap()).unwrap();
        restore_now(&restart(&file, &fake, 1));
        assert!(fake.is(0.9) && !file.exists());

        // Disconnected speakers keep their record until they are back.
        let away = Fake::new(None);
        fs::write(&file, serde_json::to_vec(&saved).unwrap()).unwrap();
        restore_now(&restart(&file, &away, 1));
        assert!(file.exists());

        fs::write(&file, b"{ damaged").unwrap();
        restore_now(&restart(&file, &fake, 1));
        assert!(fake.is(0.9) && !file.exists());
    }

    #[test]
    fn quitting_restores() {
        let fake = Fake::new(Some(0.7));
        let (asks, _) = setup("quit", &fake, 1);
        asks.send(Ask::Lower).unwrap();
        eventually("lowered", || fake.is(0.07));
        drop(asks);
        eventually("restored", || fake.is(0.7));
    }
}
