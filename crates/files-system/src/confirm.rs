//! The one place where anything destructive waits for a yes.
//! The question is asked by the `confirm` view. The job stays here: the page only sends back its number.

use crate::commands::CustomCommand;
use crate::ops::{Installed, OpenWindow};
use crate::system::Action;
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub enum Job {
    System(Action),
    CloseWindows(Vec<OpenWindow>),
    Run { id: String, values: Vec<String> },
    DeleteCommand(String),
    /// `known` were left out because the library has them, `unusable` because they can't run here.
    Import { commands: Vec<CustomCommand>, known: usize, unusable: usize },
    Uninstall(Installed),
    RemoveLeftovers(Vec<String>),
    /// Nothing to decide: a message with an OK button.
    Dismiss,
    /// A message with a way to fix it: a page of Windows Settings.
    OpenSettings(&'static str),
    /// The same, for a custom command that needs a change.
    EditCommand(String),
}

pub struct Question {
    pub title: String,
    pub message: String,
    /// Shown in a box of its own: a script, or a list with one item per line.
    pub detail: String,
    pub confirm: String,
    pub danger: bool,
    pub job: Job,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    token: u64,
    title: String,
    message: String,
    detail: String,
    confirm: String,
    danger: bool,
    /// Whether there is anything to say no to.
    cancel: bool,
}

/// The Enter that picked the command must not also answer the question, even when it is held down.
const SETTLE: Duration = Duration::from_millis(400);
/// An old question is no longer what the person is looking at.
const EXPIRES: Duration = Duration::from_secs(120);

#[derive(Default)]
pub struct Confirm(Mutex<(u64, Option<(Question, Instant)>)>);

impl Confirm {
    /// Replaces any question still open.
    pub fn set(&self, question: Question) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        slot.0 += 1;
        slot.1 = Some((question, Instant::now()));
    }

    pub fn current(&self) -> Option<Shown> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let token = slot.0;
        let (q, asked) = slot.1.as_mut()?;
        if asked.elapsed() > EXPIRES {
            return None;
        }
        // It counts from when the person can see it.
        *asked = Instant::now();
        Some(Shown {
            token,
            title: q.title.clone(),
            message: q.message.clone(),
            detail: q.detail.clone(),
            confirm: q.confirm.clone(),
            danger: q.danger,
            cancel: !matches!(q.job, Job::Dismiss),
        })
    }

    /// The job, once. `None` when the answer was no.
    pub fn take(&self, token: u64, yes: bool) -> Result<Option<Job>, String> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.0 != token || slot.1.is_none() {
            return Err("That question is no longer open.".into());
        }
        if !yes {
            slot.1 = None;
            return Ok(None);
        }
        let age = slot.1.as_ref().map_or(EXPIRES, |s| s.1.elapsed());
        let harmless = matches!(slot.1, Some((Question { job: Job::Dismiss, .. }, _)));
        if age < SETTLE && !harmless {
            return Err("Press Enter again to confirm.".into());
        }
        match slot.1.take() {
            Some((q, _)) if age < EXPIRES => Ok(Some(q.job)),
            _ => Err("That question is no longer open.".into()),
        }
    }
}
