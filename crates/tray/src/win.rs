use crate::{MenuItem, Picture, Sign, TrayHandler, SIZE};
use std::{
    ffi::c_void,
    sync::{mpsc, Arc, Mutex},
};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP},
        System::{
            LibraryLoader::GetModuleHandleW,
            Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
        },
        UI::{
            Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW},
            WindowsAndMessaging::*,
        },
    },
};

const UPDATE: u32 = WM_APP + 1;
const CLICK: u32 = WM_APP + 2;


struct Shared {
    handler: Arc<dyn TrayHandler>,
    /// `None` takes the icon away.
    look: Mutex<Option<(String, Picture)>>,
    /// Only the window's thread uses these two.
    shown: Mutex<bool>,
    restarted: u32,
}

/// The icon goes when this is dropped.
pub struct Tray {
    window: isize,
    shared: Arc<Shared>,
}

impl Tray {
    /// `name` tells the icon's hidden window from others.
    pub fn start(name: &str, handler: Arc<dyn TrayHandler>) -> Result<Self, String> {
        let restarted = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let shared = Arc::new(Shared { handler, look: Mutex::default(), shown: Mutex::new(false), restarted });
        let (tell, told) = mpsc::channel();
        let (owned, title) = (shared.clone(), HSTRING::from(name));
        std::thread::spawn(move || unsafe { run(owned, title, tell) });
        let window = told.recv().ok().flatten().ok_or("Couldn't add an icon next to the clock.")?;
        Ok(Self { window, shared })
    }

    /// The text shows while the pointer rests on the icon.
    pub fn show(&self, look: Option<(&str, Picture)>) {
        *self.shared.look.lock().unwrap_or_else(|e| e.into_inner()) = look.map(|(tip, picture)| (tip.into(), picture));
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut c_void)), UPDATE, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

unsafe fn run(shared: Arc<Shared>, title: HSTRING, tell: mpsc::Sender<Option<isize>>) {
    let name = w!("NiwcastTray");
    let module = GetModuleHandleW(None).unwrap_or_default();
    // Registering again, for a second icon or after a restart of a feature, fails harmlessly: the class is still there.
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(handle), hInstance: module.into(), lpszClassName: name, ..Default::default() });
    // A hidden ordinary window: a message-only one can't come to the front, and then the menu never closes.
    let state = Arc::into_raw(shared);
    let window = CreateWindowExW(
        WS_EX_TOOLWINDOW, name, &title, WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), Some(state.cast()),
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
        // Such as a change from a dark to a light taskbar.
        WM_SETTINGCHANGE => update(window, shared),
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
    let Some((tip, picture)) = look else {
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
    let icon = make_icon(if light_taskbar() { &picture.on_light } else { &picture.on_dark });
    data.hIcon = icon.unwrap_or_default();
    *shown = Shell_NotifyIconW(if *shown { NIM_MODIFY } else { NIM_ADD }, &data).as_bool();
    // Windows keeps its own copy.
    if let Some(icon) = icon {
        let _ = DestroyIcon(icon);
    }
}

unsafe fn light_taskbar() -> bool {
    let (mut light, mut size) = (0u32, size_of::<u32>() as u32);
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let read = RegGetValueW(HKEY_CURRENT_USER, key, w!("SystemUsesLightTheme"), RRF_RT_REG_DWORD, None, Some((&raw mut light).cast()), Some(&mut size));
    read.is_ok() && light == 1
}

unsafe fn make_icon(pixels: &[u8]) -> Option<HICON> {
    let size = SIZE as i32;
    if pixels.len() != SIZE * SIZE * 4 {
        return None;
    }
    // The mask is ignored because the picture has its own transparency, but it must exist.
    let mask = vec![0u8; SIZE * SIZE / 8];
    let color = CreateBitmap(size, size, 1, 32, Some(pixels.as_ptr().cast()));
    let mono = CreateBitmap(size, size, 1, 1, Some(mask.as_ptr().cast()));
    let made = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: mono, hbmColor: color, ..Default::default() }).ok();
    let _ = DeleteObject(color.into());
    let _ = DeleteObject(mono.into());
    made
}

/// Windows only draws a menu's pictures with their transparency when they are of this kind.
unsafe fn sign_bitmap(sign: Sign, color: [u8; 3]) -> Option<HBITMAP> {
    let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 64);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut to = std::ptr::null_mut();
    let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut to, None, 0).ok()?;
    let pixels = sign.draw(size as usize, color);
    // Windows made room for exactly `size` x `size` pixels of four bytes.
    std::ptr::copy_nonoverlapping(pixels.as_ptr(), to.cast::<u8>(), pixels.len());
    Some(bitmap)
}

/// Adds the items, and to `ids` what each number in the menu stands for. Submenus go with the menu they are in.
/// `signs` have to be deleted after the menu.
unsafe fn fill(menu: HMENU, items: &[MenuItem], ids: &mut Vec<String>, signs: &mut Vec<HBITMAP>) {
    // A single & would underline the next letter.
    let text = |t: &str| HSTRING::from(t.replace('&', "&&"));
    for item in items {
        let _ = match item {
            MenuItem::Line => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()),
            MenuItem::Heading(t) => AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &text(t)),
            MenuItem::Pick { id, label, checked } => {
                ids.push(id.clone());
                AppendMenuW(menu, MF_STRING | if *checked { MF_CHECKED } else { MF_UNCHECKED }, ids.len(), &text(label))
            }
            MenuItem::Signed { id, label, sign, color } => {
                ids.push(id.clone());
                let added = AppendMenuW(menu, MF_STRING, ids.len(), &text(label));
                if let Some(bitmap) = sign_bitmap(*sign, *color) {
                    let look = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_BITMAP, hbmpItem: bitmap, ..Default::default() };
                    let _ = SetMenuItemInfoW(menu, ids.len() as u32, false, &look);
                    signs.push(bitmap);
                }
                added
            }
            MenuItem::Submenu(label, inner) => {
                let Ok(sub) = CreatePopupMenu() else { continue };
                fill(sub, inner, ids, signs);
                AppendMenuW(menu, MF_STRING | MF_POPUP, sub.0 as usize, &text(label))
            }
        };
    }
}

unsafe fn menu(window: HWND, shared: &Shared) {
    let items = shared.handler.menu();
    let Ok(menu) = CreatePopupMenu() else { return };
    let (mut ids, mut signs) = (vec![], vec![]);
    fill(menu, &items, &mut ids, &mut signs);
    let mut at = POINT::default();
    let _ = GetCursorPos(&mut at);
    let _ = SetForegroundWindow(window);
    let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
    let _ = DestroyMenu(menu);
    for sign in signs {
        let _ = DeleteObject(sign.into());
    }
    if let Some(id) = usize::try_from(picked.0).ok().and_then(|n| ids.get(n.checked_sub(1)?)) {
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
        let icon = unsafe { make_icon(&[128; SIZE * SIZE * 4]) }.unwrap();
        unsafe { DestroyIcon(icon) }.unwrap();
        assert!(unsafe { make_icon(&[]) }.is_none());
    }

    #[test]
    fn numbers_in_the_menu_run_through_submenus() {
        let items = [MenuItem::pick("a", "A"), MenuItem::Submenu("More".into(), vec![MenuItem::Heading("H".into()), MenuItem::pick("b", "B")]), MenuItem::Signed { id: "c".into(), label: "C & D".into(), sign: Sign::Dot, color: [1, 2, 3] }];
        let (mut ids, mut signs) = (vec![], vec![]);
        unsafe {
            let menu = CreatePopupMenu().unwrap();
            fill(menu, &items, &mut ids, &mut signs);
            assert_eq!((GetMenuItemCount(Some(menu)), GetMenuItemID(menu, 2)), (3, 3));
            DestroyMenu(menu).unwrap();
        }
        assert_eq!((ids.join(""), signs.len()), ("abc".into(), 1));
    }

    #[test]
    #[ignore = "shows an icon next to the clock for three seconds"]
    fn it_comes_and_goes() {
        let tray = Tray::start("Niwcast test", Arc::new(Quiet)).unwrap();
        tray.show(Some(("Niwcast test", Picture::both(vec![255; SIZE * SIZE * 4]))));
        std::thread::sleep(std::time::Duration::from_secs(3));
        assert!(*tray.shared.shown.lock().unwrap());
        tray.show(None);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!*tray.shared.shown.lock().unwrap());
    }
}
