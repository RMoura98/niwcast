//! Windows shows Snap Layouts over the part of a window that says it is the maximise button. The web page covers the
//! whole window and can't say so, so a small child window lies on top of the page's button. Windows Terminal does the same.
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("NIWCAST_SNAP_BUTTON");

/// What the button keeps while it exists. Only its own thread reads it.
struct Button {
    hover: Box<dyn Fn(bool)>,
    over: bool,
    pressed: bool,
}

pub fn add(window: isize, hover: Box<dyn Fn(bool)>) {
    let button = Box::into_raw(Box::new(Button { hover, over: false, pressed: false }));
    // SAFETY: the class lives as long as the program. The button window owns `button` and frees it in WM_NCDESTROY.
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default().into();
        // The second time this fails, because the class is there already.
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: module,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        });
        let style = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS;
        let made = CreateWindowExW(
            Default::default(), CLASS, PCWSTR::null(), style, 0, 0, 0, 0,
            Some(HWND(window as _)), None, Some(module), None,
        );
        match made {
            Ok(made) => drop(SetWindowLongPtrW(made, GWLP_USERDATA, button as isize)),
            // The page's own button still works, only without Snap Layouts.
            Err(_) => drop(Box::from_raw(button)),
        }
    }
}

pub fn place(window: isize, right: i32, width: i32, height: i32) {
    let parent = HWND(window as _);
    let mut area = RECT::default();
    // SAFETY: plain calls; a window that is gone makes them fail.
    unsafe {
        let Ok(button) = FindWindowExW(Some(parent), None, CLASS, None) else { return };
        if GetClientRect(parent, &mut area).is_ok() {
            // Not waiting for the window's thread, since this may run on another one.
            let how = SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
            let _ = SetWindowPos(button, Some(HWND_TOP), area.right - right, 0, width, height, how);
        }
    }
}

unsafe extern "system" fn proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: GWLP_USERDATA is null or the box from `add`, and Windows calls this only on the window's thread.
    unsafe {
        let data = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Button;
        // `hover` is called last, after the fields are written, as it may lead back here.
        let hover = |over: bool| {
            if !data.is_null() && (*data).over != over {
                (*data).over = over;
                (*data).pressed &= over;
                ((*data).hover)(over);
            }
        };
        match message {
            WM_NCHITTEST => return LRESULT(HTMAXBUTTON as isize),
            WM_ERASEBKGND => return LRESULT(1),
            WM_NCMOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: window,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
                hover(true);
                return LRESULT(0);
            }
            WM_NCMOUSELEAVE | WM_MOUSELEAVE => hover(false),
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
                if !data.is_null() {
                    (*data).pressed = true;
                }
                return LRESULT(0);
            }
            WM_NCLBUTTONUP => {
                if !data.is_null() && std::mem::take(&mut (*data).pressed) {
                    if let Ok(parent) = GetParent(window) {
                        let command = if IsZoomed(parent).as_bool() { SC_RESTORE } else { SC_MAXIMIZE };
                        let _ = PostMessageW(Some(parent), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0));
                    }
                }
                return LRESULT(0);
            }
            WM_NCDESTROY if !data.is_null() => {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                drop(Box::from_raw(data));
            }
            _ => {}
        }
        DefWindowProcW(window, message, w, l)
    }
}
