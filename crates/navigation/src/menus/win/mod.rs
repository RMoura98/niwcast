//! Reading and pressing the menus of another program's window.
mod app;
mod classic;
mod modern;

use crate::{
    desk::Desk,
    menus::{
    menu::{self, Item, Node},
    system::{Front, System, Trouble},
    },
    win,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    UI::Input::KeyboardAndMouse::IsWindowEnabled,
    UI::WindowsAndMessaging::{
        GetAncestor, GetForegroundWindow, GetLastActivePopup, IsHungAppWindow, IsWindow, IsWindowVisible,
        SetForegroundWindow, GA_ROOT, GA_ROOTOWNER,
    },
};

/// For all of one reading. A huge menu is cut short rather than waited for.
const READING: Duration = Duration::from_millis(1000);
/// UI Automation can't be interrupted, so its thread is left behind after this.
const PATIENCE: Duration = Duration::from_millis(1600);

pub struct Windows(pub Arc<win::Windows>);

pub(crate) fn hwnd(window: isize) -> HWND {
    HWND(window as *mut _)
}

/// The windows whose menu bar could be meant: the one in front, then the main window it belongs to.
fn candidates(window: isize) -> Vec<HWND> {
    // SAFETY: these take any handle and return null for a stale one.
    let (root, owner) = unsafe { (GetAncestor(hwnd(window), GA_ROOT), GetAncestor(hwnd(window), GA_ROOTOWNER)) };
    let mut all = vec![root];
    if owner != root {
        all.push(owner);
    }
    all.retain(|w| !w.is_invalid());
    all
}

fn check(window: isize) -> Result<Vec<HWND>, Trouble> {
    let all = candidates(window);
    let Some(&first) = all.first() else { return Err(Trouble::Closed) };
    // SAFETY: no pointers involved.
    if unsafe { IsHungAppWindow(first) }.as_bool() {
        return Err(Trouble::NotResponding);
    }
    if app::is_out_of_reach(win::process(first)) {
        return Err(Trouble::Elevated);
    }
    Ok(all)
}

fn enabled(window: HWND) -> bool {
    // SAFETY: no pointers involved.
    unsafe { IsWindowEnabled(window) }.as_bool()
}

impl System for Windows {
    fn front(&self, window: isize) -> Option<Front> {
        app::front(&self.0, *candidates(window).first()?)
    }

    fn read(&self, window: isize) -> Result<Vec<Node>, Trouble> {
        let all = check(window)?;
        let deadline = Instant::now() + READING;
        let mut busy = false;
        for &it in &all {
            let nodes = classic::read(it, deadline);
            if menu::collect(&nodes).is_empty() {
                continue;
            }
            // A window waiting behind its own dialog must not be sent commands.
            if enabled(it) {
                return Ok(nodes);
            }
            busy = true;
        }
        if busy || !enabled(all[0]) {
            return Err(Trouble::Busy);
        }
        let ask: Vec<isize> = all.iter().filter(|w| enabled(**w)).map(|w| w.0 as isize).collect();
        modern::on_own_thread(PATIENCE, move |ui| {
            ask.iter().map(|w| ui.read(hwnd(*w))).find(|n| !menu::collect(n).is_empty()).ok_or(Trouble::NoMenu)
        })
    }

    fn press(&self, window: isize, item: &Item) -> Result<(), Trouble> {
        let all = check(window)?;
        bring_forward(all[0])?;
        let deadline = Instant::now() + READING;
        for &it in &all {
            if let Some(found) = classic::find(it, item, deadline) {
                return if enabled(it) { classic::press(&found) } else { Err(Trouble::Busy) };
            }
        }
        let (item, ask) = (item.clone(), all.iter().filter(|w| enabled(**w)).map(|w| w.0 as isize).collect::<Vec<_>>());
        // Whoever comes first decides: the press, or giving up on it. So nothing is pressed after saying that it failed.
        let decided = Arc::new(AtomicBool::new(false));
        let mine = decided.clone();
        let done = modern::on_own_thread(PATIENCE, move |ui| {
            let may_press = || !mine.swap(true, Ordering::SeqCst);
            let tries = ask.iter().map(|w| ui.press(hwnd(*w), &item, may_press));
            tries.into_iter().find(|r| *r != Err(Trouble::Changed)).unwrap_or(Err(Trouble::Changed))
        });
        match done {
            // An app that opened a dialog may not answer until it is closed. The press was sent.
            Err(Trouble::NotResponding) if decided.swap(true, Ordering::SeqCst) => Ok(()),
            other => other,
        }
    }

    fn icon(&self, key: &str) -> Option<Vec<u8>> {
        if key.is_empty() { None } else { self.0.icon(key) }
    }
}

fn bring_forward(window: HWND) -> Result<(), Trouble> {
    // SAFETY: a stale handle only makes these fail.
    unsafe {
        if !IsWindow(Some(window)).as_bool() || !IsWindowVisible(window).as_bool() {
            return Err(Trouble::Closed);
        }
        // A dialog the app opened meanwhile takes the focus instead of the window.
        let wanted = GetLastActivePopup(window);
        let in_front = |w: HWND| w == window || w == wanted;
        if !in_front(GetForegroundWindow()) {
            let _ = SetForegroundWindow(window);
        }
        for _ in 0..30 {
            if in_front(GetForegroundWindow()) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    Err(Trouble::NotInFront)
}

/// Runs `work` on a thread of its own and gives up on it after `patience`.
fn with_patience<T: Send + 'static>(patience: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(work());
    });
    receive.recv_timeout(patience).ok()
}

#[cfg(test)]
mod tests;
