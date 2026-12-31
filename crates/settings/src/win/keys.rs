//! One thread that owns every global shortcut. Combinations use `RegisterHotKey`. A keyboard hook is
//! installed only while a lone-modifier shortcut or a Hyper key is set, and it looks at keys without keeping them.
use crate::{
    chord::{Binding, Chord},
    system::{OnShortcut, Plan},
    tap::{Decision, HyperState, Taps},
    HYPER_KEY,
};
use niwcast_feature::Result;
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::mpsc::{self, Receiver, Sender},
    thread::JoinHandle,
    time::Duration,
};
use windows::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

const WAKE: u32 = WM_APP + 1;
/// Marks the keys sent from here, so the hook lets them through.
const OURS: usize = 0x4E57_4341;
/// A key no keyboard has. Pressing it from here turns a hook event into a real hotkey message, which is
/// what allows Niwcast to bring its window to the front.
const DOORBELL: u16 = VK_F24.0;
/// Sixteen ids from here, one for each set of modifiers that may still be down when it rings.
const DOORBELL_ID: i32 = 0xBF00;
const DOORBELL_IDS: std::ops::Range<i32> = DOORBELL_ID..DOORBELL_ID + 16;

enum Ask {
    Apply(Plan, Sender<Vec<String>>),
    Pause(bool),
    Stop,
}

pub struct Keys {
    asks: Sender<Ask>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Keys {
    pub fn start(on_shortcut: OnShortcut) -> Result<Self> {
        let (asks, inbox) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let (fires, fired) = mpsc::channel::<String>();
        std::thread::Builder::new()
            .name("niwcast-shortcuts".into())
            .spawn(move || fired.into_iter().for_each(|command| on_shortcut(&command)))
            .map_err(|e| e.to_string())?;
        let thread = std::thread::Builder::new()
            .name("niwcast-keys".into())
            .spawn(move || listen(inbox, ready, fires))
            .map_err(|e| e.to_string())?;
        let thread_id = started.recv().map_err(|_| "The shortcut listener didn't start.".to_string())?;
        Ok(Self { asks, thread_id, thread: Some(thread) })
    }

    fn ask(&self, ask: Ask) {
        if self.asks.send(ask).is_ok() {
            // SAFETY: posting to a thread id is safe even after that thread ended.
            unsafe { let _ = PostThreadMessageW(self.thread_id, WAKE, WPARAM(0), LPARAM(0)); }
        }
    }

    pub fn apply(&self, plan: Plan) -> Vec<String> {
        let (reply, answer) = mpsc::channel();
        self.ask(Ask::Apply(plan, reply));
        answer.recv_timeout(Duration::from_secs(3)).unwrap_or_default()
    }

    pub fn pause(&self, paused: bool) {
        self.ask(Ask::Pause(paused));
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        self.ask(Ask::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct State {
    plan: Plan,
    paused: bool,
    /// `RegisterHotKey` ids are indexes here.
    registered: Vec<String>,
    hook: Option<HHOOK>,
    /// Only while a click would turn a tap into something else.
    mouse: Option<HHOOK>,
    desktop: Option<HWINEVENTHOOK>,
    doorbell: bool,
    ringing: VecDeque<String>,
    taps: Taps,
    hyper: HyperState,
    timer: usize,
    fires: Sender<String>,
}

thread_local!(static STATE: RefCell<Option<State>> = const { RefCell::new(None) });

fn with_state<T>(run: impl FnOnce(&mut State) -> T) -> Option<T> {
    // `try_borrow`: SendInput can call the hook again before it returns.
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(run))
}

fn listen(inbox: Receiver<Ask>, ready: Sender<u32>, fires: Sender<String>) {
    // SAFETY: every handle used below is made and freed on this thread.
    unsafe {
        let mut msg = MSG::default();
        // Makes the message queue exist before anyone posts to it.
        let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                plan: Plan::default(),
                paused: false,
                registered: vec![],
                hook: None,
                mouse: None,
                desktop: None,
                doorbell: false,
                ringing: VecDeque::new(),
                taps: Taps::default(),
                hyper: HyperState::default(),
                timer: 0,
                fires,
            })
        });
        if ready.send(GetCurrentThreadId()).is_err() {
            return;
        }
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            match msg.message {
                WAKE => {
                    for ask in inbox.try_iter() {
                        match ask {
                            Ask::Apply(plan, reply) => {
                                let failed = with_state(|s| s.apply(plan)).unwrap_or_default();
                                let _ = reply.send(failed);
                            }
                            Ask::Pause(paused) => drop(with_state(|s| s.pause(paused))),
                            Ask::Stop => {
                                with_state(State::release);
                                STATE.with(|s| s.borrow_mut().take());
                                return;
                            }
                        }
                    }
                }
                WM_HOTKEY => drop(with_state(|s| s.hotkey(msg.wParam.0 as i32))),
                WM_TIMER => drop(with_state(|s| s.timer_fired())),
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

fn now() -> u64 {
    // SAFETY: no arguments, no failure.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

impl State {
    fn apply(&mut self, plan: Plan) -> Vec<String> {
        self.release();
        self.plan = plan;
        self.listen()
    }

    fn pause(&mut self, paused: bool) {
        if self.paused != paused {
            self.paused = paused;
            self.release();
            self.listen();
        }
    }

    /// None while paused, but the Hyper key keeps working, so it can be recorded.
    fn bindings(&self) -> &[(String, Binding)] {
        if self.paused { &[] } else { &self.plan.bindings }
    }

    fn listen(&mut self) -> Vec<String> {
        let mut failed = Vec::new();
        let bindings = self.bindings().to_vec();
        for (command, binding) in &bindings {
            if let Binding::Combo(chord) = binding {
                let id = self.registered.len() as i32 + 1;
                // SAFETY: a hotkey without a window posts to this thread.
                match unsafe { RegisterHotKey(None, id, modifiers(chord), chord.vk.into()) } {
                    Ok(()) => self.registered.push(command.clone()),
                    Err(_) => failed.push(command.clone()),
                }
            }
        }
        let lone: Vec<&String> =
            bindings.iter().filter(|(_, b)| !matches!(b, Binding::Combo(_))).map(|(c, _)| c).collect();
        if !lone.is_empty() || self.plan.hyper.is_some() {
            // SAFETY: the callbacks are `extern "system"` functions that live as long as the program.
            unsafe {
                let module = GetModuleHandleW(None).map(HINSTANCE::from).ok();
                self.hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), module, 0).ok();
                self.doorbell = { DOORBELL_IDS }
                    .all(|id| RegisterHotKey(None, id, HOT_KEY_MODIFIERS((id - DOORBELL_ID) as u32), DOORBELL.into()).is_ok());
                let desktop = SetWinEventHook(
                    EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH, None, Some(desktop_switched), 0, 0,
                    WINEVENT_OUTOFCONTEXT,
                );
                self.desktop = (!desktop.is_invalid()).then_some(desktop);
            }
            if self.hook.is_none() {
                failed.extend(lone.into_iter().cloned());
                failed.extend(self.plan.hyper.map(|_| HYPER_KEY.to_string()));
            }
        }
        failed
    }

    fn release(&mut self) {
        self.let_go();
        // SAFETY: each handle is taken out of the state, so it is freed once, on the thread that made it.
        unsafe {
            for id in 1..=self.registered.len() as i32 {
                let _ = UnregisterHotKey(None, id);
            }
            self.registered.clear();
            self.doorbell = false;
            if let Some(hook) = self.hook.take() {
                for id in DOORBELL_IDS {
                    let _ = UnregisterHotKey(None, id);
                }
                let _ = UnhookWindowsHookEx(hook);
            }
            if let Some(desktop) = self.desktop.take() {
                let _ = UnhookWinEvent(desktop);
            }
        }
    }

    /// Forgets half-finished presses, so no key stays down after a lock screen or a change of settings.
    fn let_go(&mut self) {
        self.taps.reset();
        self.ringing.clear();
        self.stop_timer();
        if let Some(hyper) = self.plan.hyper {
            send(&self.hyper.reset(hyper));
        }
        self.watch_mouse();
    }

    fn hotkey(&mut self, id: i32) {
        let command = if DOORBELL_IDS.contains(&id) {
            self.ringing.pop_front()
        } else {
            usize::try_from(id - 1).ok().and_then(|i| self.registered.get(i).cloned())
        };
        if let Some(command) = command {
            let _ = self.fires.send(command);
        }
    }

    fn ring(&mut self, matches: impl Fn(&Binding) -> bool) {
        let Some((command, _)) = self.bindings().iter().find(|(_, b)| matches(b)) else { return };
        if self.doorbell {
            self.ringing.push_back(command.clone());
            send(&[(DOORBELL, true), (DOORBELL, false)]);
        } else {
            let _ = self.fires.send(command.clone());
        }
    }

    fn ring_tap(&mut self, tap: Binding) {
        self.ring(|b| match (b, tap) {
            (Binding::DoubleTap(a, None), Binding::DoubleTap(b, _)) => *a == b,
            _ => *b == tap,
        });
    }

    fn clicked(&mut self) {
        self.taps.interrupt();
        self.hyper.interrupt();
        self.stop_timer();
        self.watch_mouse();
    }

    fn watch_mouse(&mut self) {
        let wanted = self.hook.is_some() && (self.taps.is_pending() || self.hyper.is_pending());
        // SAFETY: as for the keyboard hook. Each handle is freed once, on this thread.
        unsafe {
            if !wanted {
                if let Some(mouse) = self.mouse.take() {
                    let _ = UnhookWindowsHookEx(mouse);
                }
            } else if self.mouse.is_none() {
                let module = GetModuleHandleW(None).map(HINSTANCE::from).ok();
                self.mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0).ok();
            }
        }
    }

    /// Returns whether to swallow the key.
    fn key(&mut self, vk: u16, down: bool) -> bool {
        let swallow = self.take_key(vk, down);
        self.watch_mouse();
        swallow
    }

    fn take_key(&mut self, vk: u16, down: bool) -> bool {
        if let Some(hyper) = self.plan.hyper {
            let bindings = if self.paused { &[][..] } else { &self.plan.bindings[..] };
            let bound = |c: Chord| bindings.iter().any(|(_, b)| *b == Binding::Combo(c));
            // SAFETY: reads the key's state only.
            let shift = unsafe { GetAsyncKeyState(VK_SHIFT.0.into()) } < 0;
            match self.hyper.key(hyper, vk, down, bound, shift) {
                Decision::Pass => {}
                Decision::Swallow => return true,
                Decision::Fire(chord) => {
                    self.ring(|b| *b == Binding::Combo(chord));
                    return true;
                }
                Decision::Send(keys) => {
                    send(&keys);
                    return true;
                }
            }
        }
        let bindings = if self.paused { &[][..] } else { &self.plan.bindings[..] };
        let double = |key: crate::chord::SidedKey| {
            bindings.iter().any(|(_, b)| matches!(b, Binding::DoubleTap(m, side) if *m == key.modifier && side.is_none_or(|s| s == key.side)))
        };
        let tap = self.taps.key(vk, down, now(), double);
        if let Some(tap) = tap {
            self.ring_tap(tap);
        }
        self.stop_timer();
        if let Some(at) = self.taps.deadline() {
            // SAFETY: a timer without a window posts to this thread.
            self.timer = unsafe { SetTimer(None, 0, at.saturating_sub(now()).max(10) as u32, None) };
        }
        false
    }

    fn stop_timer(&mut self) {
        if self.timer != 0 {
            // SAFETY: the timer was made on this thread.
            unsafe { let _ = KillTimer(None, self.timer); }
            self.timer = 0;
        }
    }

    fn timer_fired(&mut self) {
        self.stop_timer();
        if let Some(tap) = self.taps.expired(now()) {
            self.ring_tap(tap);
        } else if let Some(at) = self.taps.deadline() {
            // SAFETY: as above.
            self.timer = unsafe { SetTimer(None, 0, at.saturating_sub(now()).max(10) as u32, None) };
        }
        self.watch_mouse();
    }
}

fn modifiers(chord: &Chord) -> HOT_KEY_MODIFIERS {
    let m = chord.mods;
    [(m.ctrl, MOD_CONTROL), (m.alt, MOD_ALT), (m.shift, MOD_SHIFT), (m.win, MOD_WIN)]
        .into_iter()
        .filter(|(on, _)| *on)
        .fold(MOD_NOREPEAT, |all, (_, flag)| all | flag)
}

fn send(keys: &[(u16, bool)]) {
    if keys.is_empty() {
        return;
    }
    let extended = |vk: u16| matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B..=0x5D | 0x6F | 0x90 | 0xA3 | 0xA5);
    let inputs: Vec<INPUT> = keys
        .iter()
        .map(|&(vk, down)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    // SAFETY: a lookup in the current layout.
                    wScan: unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC) } as u16,
                    dwFlags: if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP }
                        | if extended(vk) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) },
                    time: 0,
                    dwExtraInfo: OURS,
                },
            },
        })
        .collect();
    // SAFETY: the slice and the size of one element are right.
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: Windows passes a KBDLLHOOKSTRUCT with HC_ACTION.
        let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        // AltGr arrives with a made-up Left Ctrl, marked by this scan code.
        let made_up = key.vkCode == u32::from(VK_LCONTROL.0) && key.scanCode & 0x200 != 0;
        if key.dwExtraInfo != OURS && !made_up {
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if with_state(|s| s.key(key.vkCode as u16, down)) == Some(true) {
                return LRESULT(1);
            }
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && matches!(wparam.0 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN) {
        with_state(State::clicked);
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn desktop_switched(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    with_state(State::let_go);
}
