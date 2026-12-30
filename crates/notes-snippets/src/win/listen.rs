//! Watches typing for snippet keywords, only while there are any.
//! Follows Tinycast (AGPL-3.0): Tinycast/Features/Snippets/Service/SnippetKeywordListener.swift
//!
//! The hook thread only passes keys on, so typing never waits. The worker turns them into characters and forgets
//! each one once it can't be part of a keyword. Nothing is written or logged, and password fields and Niwcast's own
//! windows are left out.
use super::{
    screen::{self, Reader},
    OURS,
};
use crate::{
    keywords::{combine, Match, Matcher},
    text::Target,
};
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Instant,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, GetWindowThreadProcessId, PostThreadMessageW, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, EVENT_OBJECT_FOCUS, EVENT_SYSTEM_FOREGROUND, HHOOK, KBDLLHOOKSTRUCT, MSG,
    WH_KEYBOARD_LL, WINEVENT_OUTOFCONTEXT, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN, WM_TIMER,
};

#[derive(Clone, Copy)]
struct Key {
    code: u16,
    scan: u32,
    shift: bool,
    control: bool,
    alt: bool,
    windows: bool,
    capitals: bool,
}

enum Event {
    Key(Key),
    /// The caret may be somewhere else now.
    Moved,
    Focus(isize),
    Keywords(Vec<(String, String)>),
}

thread_local! {
    /// The hook gets no pointer of its own, but Windows always calls it on the thread that set it.
    static EVENTS: RefCell<Option<Sender<Event>>> = const { RefCell::new(None) };
}

fn pass_on(event: Event) {
    // Not `borrow_mut`, and no panic: this runs inside a callback from Windows.
    EVENTS.with(|e| {
        if let Ok(sender) = e.try_borrow() {
            let _ = sender.as_ref().map(|s| s.send(event));
        }
    });
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        // SAFETY: Windows passes a valid struct while `code` isn't negative.
        let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        if info.dwExtraInfo != OURS {
            let held = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0.into()) < 0;
            // The low bit says a button was pressed since this last asked, which spares a hook on every mouse move.
            let clicked = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                .into_iter()
                .fold(false, |c, k| c | (GetAsyncKeyState(k.0.into()) != 0));
            if clicked {
                pass_on(Event::Moved);
            }
            pass_on(Event::Key(Key {
                code: info.vkCode as u16,
                scan: info.scanCode,
                shift: held(VK_SHIFT),
                control: held(VK_CONTROL),
                alt: held(VK_MENU),
                windows: held(VK_LWIN) || held(VK_RWIN),
                capitals: GetKeyState(VK_CAPITAL.0.into()) & 1 != 0,
            }));
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn on_focus(_: HWINEVENTHOOK, event: u32, window: HWND, _: i32, _: i32, _: u32, _: u32) {
    pass_on(if event == EVENT_SYSTEM_FOREGROUND { Event::Moved } else { Event::Focus(window.0 as isize) });
}

/// Stops when dropped.
pub struct Listener {
    thread_id: u32,
    hook: Option<JoinHandle<()>>,
    events: Sender<Event>,
    presses: Arc<AtomicU64>,
}

/// A keyword someone just typed.
pub struct Heard {
    pub found: Match,
    pub target: Target,
    presses: Arc<AtomicU64>,
    at: u64,
}

impl Heard {
    /// False once the person has typed anything more.
    pub fn is_latest(&self) -> bool {
        self.presses.load(Ordering::SeqCst) == self.at
    }
}

impl Listener {
    /// `on_match` runs on a thread of its own.
    pub fn start(on_match: impl Fn(Heard) + Send + Sync + 'static) -> Result<Self, String> {
        let (events, inbox) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let presses = Arc::new(AtomicU64::new(0));
        let sender = events.clone();
        let hook = thread::Builder::new()
            .name("snippet-keys".into())
            .spawn(move || hook_thread(sender, ready))
            .map_err(|e| e.to_string())?;
        let thread_id = started.recv().map_err(|_| "the keyword listener stopped early")??;
        let count = presses.clone();
        thread::Builder::new()
            .name("snippet-match".into())
            .spawn(move || Worker::new(count, Arc::new(on_match)).run(inbox))
            .map_err(|e| e.to_string())?;
        Ok(Self { thread_id, hook: Some(hook), events, presses })
    }

    /// Pairs of snippet id and keyword.
    pub fn set_keywords(&self, keywords: Vec<(String, String)>) {
        let _ = self.events.send(Event::Keywords(keywords));
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Anything still waiting to be typed is no longer wanted.
        self.presses.fetch_add(1, Ordering::SeqCst);
        // SAFETY: the thread has a message queue: it set a timer before `start` returned.
        let asked = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok();
        if let Some(hook) = self.hook.take().filter(|_| asked) {
            let _ = hook.join();
        }
        // The worker ends when the last sender goes, which is `self.events`.
    }
}

fn hook_thread(sender: Sender<Event>, ready: Sender<Result<u32, String>>) {
    EVENTS.set(Some(sender));
    // SAFETY: the callbacks are plain functions, and both hooks are removed on this same thread.
    unsafe {
        let set = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0);
        let mut hook: HHOOK = match set() {
            Ok(hook) => hook,
            Err(e) => {
                let _ = ready.send(Err(e.message()));
                return;
            }
        };
        let watch = |event| SetWinEventHook(event, event, None, Some(on_focus), 0, 0, WINEVENT_OUTOFCONTEXT);
        let watches = [watch(EVENT_SYSTEM_FOREGROUND), watch(EVENT_OBJECT_FOCUS)];
        // Windows silently drops a hook that was once too slow, such as while waking up. So set it again now and then.
        SetTimer(None, 0, 60_000, None);
        let _ = ready.send(Ok(GetCurrentThreadId()));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message == WM_TIMER {
                if let Ok(new) = set() {
                    let _ = UnhookWindowsHookEx(hook);
                    hook = new;
                }
            } else {
                DispatchMessageW(&message);
            }
        }
        let _ = UnhookWindowsHookEx(hook);
        for watch in watches {
            let _ = UnhookWinEvent(watch);
        }
    }
    EVENTS.set(None);
}

struct Worker {
    matcher: Matcher,
    reader: Reader,
    /// An accent waiting for its letter.
    accent: Option<char>,
    /// The first half of a character outside the basic plane, such as an emoji.
    half: Option<u16>,
    /// The field with the keyboard is a password or Niwcast's own. Holds until the caret moves.
    off: bool,
    focus: isize,
    presses: Arc<AtomicU64>,
    on_match: Arc<dyn Fn(Heard) + Send + Sync>,
}

enum Typing {
    Nothing,
    Accent(char),
    Text(String),
}

impl Worker {
    fn new(presses: Arc<AtomicU64>, on_match: Arc<dyn Fn(Heard) + Send + Sync>) -> Self {
        let matcher = Matcher::default();
        Self { matcher, reader: Reader::new(), accent: None, half: None, off: false, focus: 0, presses, on_match }
    }

    fn run(mut self, inbox: Receiver<Event>) {
        while let Ok(event) = inbox.recv() {
            match event {
                Event::Keywords(keywords) => {
                    self.moved();
                    self.matcher.set(keywords);
                }
                Event::Moved => self.moved(),
                // The same control says it has the focus again and again, for example while a list opens beside it.
                Event::Focus(window) if window == self.focus => {}
                Event::Focus(window) => {
                    self.focus = window;
                    self.moved();
                }
                Event::Key(key) => self.key(key),
            }
        }
    }

    fn moved(&mut self) {
        self.matcher.clear();
        (self.accent, self.half, self.off) = (None, None, false);
    }

    fn key(&mut self, key: Key) {
        let code = VIRTUAL_KEY(key.code);
        if matches!(
            code,
            VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU
                | VK_LWIN | VK_RWIN | VK_CAPITAL | VK_NUMLOCK | VK_SCROLL
        ) {
            return;
        }
        self.presses.fetch_add(1, Ordering::SeqCst);
        // Ctrl and Alt together are AltGr, which types characters such as @.
        if key.windows || key.control != key.alt {
            return self.moved();
        }
        let now = Instant::now();
        self.matcher.expire(now);
        if code == VK_BACK {
            self.accent = None;
            return self.matcher.backspace(now);
        }
        match self.character(key) {
            Typing::Nothing => self.moved(),
            Typing::Accent(accent) => {
                // Two in a row type both.
                if let Some(first) = self.accent.replace(accent) {
                    self.accent = None;
                    self.typed(&format!("{first}{accent}"), now);
                }
            }
            Typing::Text(text) => {
                let text = match (self.accent.take(), text.chars().next()) {
                    (Some(accent), Some(next)) => combine(accent, next),
                    _ => text,
                };
                self.typed(&text, now);
            }
        }
    }

    fn typed(&mut self, text: &str, now: Instant) {
        // Asking about the field takes a moment, so only at the start of something new.
        if self.matcher.is_empty() && !self.off && self.matcher.has_keywords() {
            self.off = screen::describe(screen::front_window()).is_none() || self.reader.is_password();
        }
        if self.off {
            return;
        }
        let Some(found) = self.matcher.typed(text, now) else { return };
        let Some(target) = screen::describe(screen::front_window()) else { return };
        let heard = Heard { found, target, at: self.presses.load(Ordering::SeqCst), presses: self.presses.clone() };
        let on_match = self.on_match.clone();
        let _ = thread::Builder::new().name("snippet-expand".into()).spawn(move || on_match(heard));
    }

    fn character(&mut self, key: Key) -> Typing {
        let code = VIRTUAL_KEY(key.code);
        if code == VK_PACKET {
            // Typed by another program, such as the touch keyboard: the scan code is the character.
            let unit = key.scan as u16;
            let units = match self.half.take() {
                Some(high) => vec![high, unit],
                None if (0xD800..0xDC00).contains(&unit) => {
                    self.half = Some(unit);
                    return Typing::Text(String::new());
                }
                None => vec![unit],
            };
            return String::from_utf16(&units).ok().filter(|t| !t.chars().any(char::is_control)).map_or(Typing::Nothing, Typing::Text);
        }
        if matches!(code, VK_RETURN | VK_ESCAPE | VK_TAB | VK_PROCESSKEY) {
            return Typing::Nothing;
        }
        let mut state = [0u8; 256];
        for (key, held) in [(VK_SHIFT, key.shift), (VK_CONTROL, key.control), (VK_MENU, key.alt)] {
            state[key.0 as usize] = if held { 0x80 } else { 0 };
        }
        state[VK_CAPITAL.0 as usize] = key.capitals.into();
        let mut buffer = [0u16; 8];
        // SAFETY: the arrays have the sizes Windows expects. Flag 4 leaves the person's own accent keys alone.
        let len = unsafe {
            let layout = GetKeyboardLayout(GetWindowThreadProcessId(screen::front_window(), None));
            ToUnicodeEx(key.code.into(), key.scan, &state, &mut buffer, 4, Some(layout))
        };
        let text = String::from_utf16_lossy(&buffer[..len.unsigned_abs().min(8) as usize]);
        match text.chars().next() {
            Some(accent) if len < 0 => Typing::Accent(accent),
            Some(c) if len > 0 && !c.is_control() => Typing::Text(text),
            _ => Typing::Nothing,
        }
    }
}
