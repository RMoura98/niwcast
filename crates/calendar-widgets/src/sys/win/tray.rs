//! The calendar's own icon next to the Windows clock.
use crate::sys::{icon, MenuItem, TrayHandler};
use std::{
    ffi::c_void,
    sync::{mpsc, Arc, Mutex},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{CreateBitmap, DeleteObject},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW},
            WindowsAndMessaging::*,
        },
    },
};

const UPDATE: u32 = WM_APP + 1;
const CLICK: u32 = WM_APP + 2;

#[derive(Default, Clone)]
struct Look {
    /// `None` takes the icon away.
    tip: Option<String>,
    minutes: Option<u32>,
}

struct Shared {
    handler: Arc<dyn TrayHandler>,
    look: Mutex<Look>,
    /// Only the window's thread uses these two.
    shown: Mutex<bool>,
    restarted: u32,
}

pub struct Tray {
    window: isize,
    shared: Arc<Shared>,
}

impl Tray {
    pub fn start(handler: Arc<dyn TrayHandler>) -> Result<Self, String> {
        let restarted = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let shared = Arc::new(Shared { handler, look: Mutex::default(), shown: Mutex::new(false), restarted });
        let (tell, told) = mpsc::channel();
        let owned = shared.clone();
        std::thread::spawn(move || unsafe { run(owned, tell) });
        let window = told.recv().ok().flatten().ok_or("Couldn't add the calendar icon next to the clock.")?;
        Ok(Self { window, shared })
    }

    /// `minutes` puts that number on the icon.
    pub fn show(&self, tip: Option<&str>, minutes: Option<u32>) {
        *self.shared.look.lock().unwrap_or_else(|e| e.into_inner()) = Look { tip: tip.map(Into::into), minutes };
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut c_void)), UPDATE, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

unsafe fn run(shared: Arc<Shared>, tell: mpsc::Sender<Option<isize>>) {
    let name = w!("NiwcastCalendarTray");
    let module = GetModuleHandleW(None).unwrap_or_default();
    // Registering again after a restart of the feature fails harmlessly: the class is still there.
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(handle), hInstance: module.into(), lpszClassName: name, ..Default::default() });
    // A hidden ordinary window: a message-only one can't come to the front, and then the menu never closes.
    let state = Arc::into_raw(shared);
    let window = CreateWindowExW(
        WS_EX_TOOLWINDOW, name, w!("Niwcast calendar"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), Some(state.cast()),
    );
    let Ok(window) = window else {
        drop(Arc::from_raw(state));
        let _ = tell.send(None);
        return;
    };
    let _ = tell.send(Some(window.0 as isize));
    let mut message = MSG::default();
    while GetMessageW(&mut message, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    drop(Arc::from_raw(state));
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(l.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize);
        return DefWindowProcW(window, message, w, l);
    }
    let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Shared;
    let Some(shared) = state.as_ref() else { return DefWindowProcW(window, message, w, l) };
    match message {
        UPDATE => update(window, shared),
        CLICK if [WM_LBUTTONUP, WM_RBUTTONUP].contains(&(l.0 as u32)) => menu(window, shared),
        WM_CLOSE => {
            let _ = DestroyWindow(window);
        }
        WM_DESTROY => {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data(window));
            PostQuitMessage(0);
        }
        // Explorer restarted and forgot every icon.
        m if m == shared.restarted && m != 0 => {
            *shared.shown.lock().unwrap_or_else(|e| e.into_inner()) = false;
            update(window, shared);
        }
        _ => return DefWindowProcW(window, message, w, l),
    }
    LRESULT(0)
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() }
}

unsafe fn update(window: HWND, shared: &Shared) {
    let look = shared.look.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut shown = shared.shown.lock().unwrap_or_else(|e| e.into_inner());
    let mut data = data(window);
    let Some(tip) = look.tip else {
        if std::mem::take(&mut *shown) {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
        return;
    };
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = CLICK;
    // The last unit stays zero.
    let room = data.szTip.len() - 1;
    for (to, from) in data.szTip[..room].iter_mut().zip(tip.encode_utf16()) {
        *to = from;
    }
    let picture = make_icon(look.minutes);
    data.hIcon = picture.unwrap_or_default();
    *shown = Shell_NotifyIconW(if *shown { NIM_MODIFY } else { NIM_ADD }, &data).as_bool();
    // Windows keeps its own copy.
    if let Some(icon) = picture {
        let _ = DestroyIcon(icon);
    }
}

unsafe fn make_icon(minutes: Option<u32>) -> Option<HICON> {
    let size = icon::SIZE as i32;
    let pixels = icon::draw(minutes);
    // The mask is ignored because the picture has its own transparency, but it must exist.
    let mask = vec![0u8; icon::SIZE * icon::SIZE / 8];
    let color = CreateBitmap(size, size, 1, 32, Some(pixels.as_ptr().cast()));
    let mono = CreateBitmap(size, size, 1, 1, Some(mask.as_ptr().cast()));
    let made = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: mono, hbmColor: color, ..Default::default() }).ok();
    let _ = DeleteObject(color.into());
    let _ = DeleteObject(mono.into());
    made
}

unsafe fn menu(window: HWND, shared: &Shared) {
    let items = shared.handler.menu();
    let Ok(menu) = CreatePopupMenu() else { return };
    for (i, item) in items.iter().enumerate() {
        // A single & would underline the next letter.
        let text = |t: &str| super::wide(&t.replace('&', "&&"));
        let _ = match item {
            MenuItem::Line => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()),
            MenuItem::Heading(t) => AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(text(t).as_ptr())),
            MenuItem::Pick { label, checked, .. } => {
                let tick = if *checked { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(menu, MF_STRING | tick, i + 1, PCWSTR(text(label).as_ptr()))
            }
        };
    }
    let mut at = POINT::default();
    let _ = GetCursorPos(&mut at);
    let _ = SetForegroundWindow(window);
    let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
    let _ = DestroyMenu(menu);
    if let Some(MenuItem::Pick { id, .. }) = usize::try_from(picked.0).ok().and_then(|n| items.get(n.checked_sub(1)?)) {
        // Off this thread, since it may open a program or wait for the panel.
        let (handler, id) = (shared.handler.clone(), id.clone());
        std::thread::spawn(move || handler.pick(&id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Quiet;
    impl TrayHandler for Quiet {
        fn menu(&self) -> Vec<MenuItem> {
            vec![]
        }
        fn pick(&self, _id: &str) {}
    }

    #[test]
    fn the_icon_can_be_drawn() {
        let icon = unsafe { make_icon(Some(12)) }.unwrap();
        unsafe { DestroyIcon(icon) }.unwrap();
    }

    #[test]
    #[ignore = "shows an icon next to the clock for three seconds"]
    fn it_comes_and_goes() {
        let tray = Tray::start(Arc::new(Quiet)).unwrap();
        tray.show(Some("Niwcast test"), Some(12));
        std::thread::sleep(std::time::Duration::from_secs(3));
        assert!(*tray.shared.shown.lock().unwrap());
        tray.show(None, None);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!*tray.shared.shown.lock().unwrap());
    }
}
