//! What has the keyboard: which window, which kind of field, and what is selected in it.
use super::Com;
use crate::{text::Target, WRITING_WINDOWS};
use unicode_normalization::UnicodeNormalization;
use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextRange, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character, UIA_TextPatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId,
    ES_PASSWORD, GUITHREADINFO, GWL_STYLE,
};

pub fn front_window() -> HWND {
    // SAFETY: no arguments.
    unsafe { GetForegroundWindow() }
}

pub fn process_of(window: HWND) -> u32 {
    let mut id = 0;
    // SAFETY: a stale handle leaves `id` at 0.
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    id
}

pub fn describe(window: HWND) -> Option<Target> {
    let process_id = process_of(window);
    // SAFETY: no arguments.
    if process_id == 0 || process_id == unsafe { GetCurrentProcessId() } && !WRITING_WINDOWS.contains(&title(window).as_str()) {
        return None;
    }
    Some(Target { window: window.0 as isize, process_id, program: program(process_id) })
}

fn title(window: HWND) -> String {
    let mut buffer = [0u16; 64];
    // SAFETY: the buffer's length is passed along.
    let len = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: only made from handles this file opened.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn open(process_id: u32) -> Option<Handle> {
    // SAFETY: closed by Handle.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }.ok().map(Handle)
}

fn program(process_id: u32) -> Option<String> {
    let process = open(process_id)?;
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: `len` holds the buffer's size.
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len) }.ok()?;
    String::from_utf16_lossy(&buffer[..len as usize]).rsplit('\\').next().map(str::to_owned)
}

/// None when Windows doesn't say, which is itself a sign of a more privileged program.
fn elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    let mut info = TOKEN_ELEVATION::default();
    let mut size = 0;
    // SAFETY: `info` is as large as stated, and the token is closed.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let token = Handle(token);
        let room = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        GetTokenInformation(token.0, TokenElevation, Some((&raw mut info).cast()), room, &mut size).ok()?;
    }
    Some(info.TokenIsElevated != 0)
}

/// Windows drops keys sent to a program with more rights, without an error. So this asks first.
pub fn is_out_of_reach(process_id: u32) -> bool {
    // SAFETY: a pseudo handle that needs no closing.
    if elevated(unsafe { GetCurrentProcess() }) == Some(true) {
        return false;
    }
    open(process_id).is_none_or(|p| elevated(p.0).unwrap_or(true))
}

/// The control with the keyboard in the window in front.
pub fn focused_control() -> Option<HWND> {
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: the size field is set.
    unsafe { GetGUIThreadInfo(0, &mut info) }.ok()?;
    Some(info.hwndFocus).filter(|h| !h.is_invalid())
}

fn is_password_box(control: HWND) -> bool {
    let mut class = [0u16; 64];
    // SAFETY: the buffer's length is passed along.
    let (len, style) = unsafe { (GetClassNameW(control, &mut class), GetWindowLongW(control, GWL_STYLE)) };
    let class = String::from_utf16_lossy(&class[..len.max(0) as usize]).to_lowercase();
    // Covers `Edit`, `RichEdit20W` and `WindowsForms10.EDIT.app…`.
    class.contains("edit") && style & ES_PASSWORD != 0
}

/// UI Automation: how Windows lets screen readers, and Niwcast, ask about other programs' fields.
pub struct Reader {
    automation: Option<IUIAutomation>,
    _com: Option<Com>,
}

pub struct Selection {
    pub text: String,
    /// The program answers from its own controls, so "nothing selected" can be believed.
    pub reliable: bool,
}

pub enum BeforeCaret {
    Matches,
    Differs { reliable: bool },
    Unknown,
}

impl Reader {
    /// Stays on the thread that made it.
    pub fn new() -> Self {
        let com = Com::start();
        // SAFETY: COM is running on this thread. The object is dropped before it stops: fields drop in order.
        let automation: Option<IUIAutomation> =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok();
        if let Some(a) = automation.as_ref().and_then(|a| a.cast::<IUIAutomation2>().ok()) {
            // A program that hangs must not hang Niwcast.
            // SAFETY: plain setters.
            unsafe {
                let _ = a.SetConnectionTimeout(500);
                let _ = a.SetTransactionTimeout(500);
            }
        }
        Self { automation, _com: com }
    }

    fn focused(&self) -> Option<IUIAutomationElement> {
        // SAFETY: a COM call on a live object.
        unsafe { self.automation.as_ref()?.GetFocusedElement() }.ok()
    }

    pub fn is_password(&self) -> bool {
        if focused_control().is_some_and(is_password_box) {
            return true;
        }
        // SAFETY: as above.
        self.focused().and_then(|e| unsafe { e.CurrentIsPassword() }.ok()).is_some_and(|p| p.as_bool())
    }

    fn selected(&self) -> Option<(IUIAutomationTextRange, bool)> {
        let element = self.focused()?;
        // SAFETY: COM calls on live objects.
        unsafe {
            let framework = element.CurrentFrameworkId().map(|f| f.to_string()).unwrap_or_default();
            let pattern: IUIAutomationTextPattern = element.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
            let ranges = pattern.GetSelection().ok()?;
            let range = (ranges.Length().ok()? > 0).then(|| ranges.GetElement(0).ok()).flatten()?;
            Some((range, matches!(framework.as_str(), "Win32" | "WinForm" | "WPF" | "XAML")))
        }
    }

    pub fn selection(&self) -> Option<Selection> {
        let (range, reliable) = self.selected()?;
        // SAFETY: as above.
        let text = unsafe { range.GetText(-1) }.ok()?.to_string();
        Some(Selection { text, reliable })
    }

    /// The text before and after the caret or selection.
    pub fn around_caret(&self, most: i32) -> Option<(String, String)> {
        let (range, _) = self.selected()?;
        let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
        // SAFETY: as above. Only copies are moved.
        unsafe {
            let (before, after) = (range.Clone().ok()?, range.Clone().ok()?);
            before.MoveEndpointByRange(end, &range, start).ok()?;
            before.MoveEndpointByUnit(start, TextUnit_Character, -most).ok()?;
            after.MoveEndpointByRange(start, &range, end).ok()?;
            after.MoveEndpointByUnit(end, TextUnit_Character, most).ok()?;
            Some((before.GetText(-1).ok()?.to_string(), after.GetText(-1).ok()?.to_string()))
        }
    }

    /// Whether the text just before the caret is the keyword.
    pub fn before_caret(&self, keyword: &str, length: usize) -> BeforeCaret {
        let Some((range, reliable)) = self.selected() else { return BeforeCaret::Unknown };
        // SAFETY: as above. The range is Niwcast's own copy: moving it doesn't move the caret.
        let text = unsafe {
            if range.GetText(1).is_ok_and(|t| !t.is_empty()) {
                return BeforeCaret::Differs { reliable };
            }
            let moved = range.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -(length as i32));
            if moved.is_err() {
                return BeforeCaret::Unknown;
            }
            range.GetText(-1).map(|t| t.to_string()).unwrap_or_default()
        };
        let text: String = text.to_lowercase().nfc().collect();
        if text == keyword { BeforeCaret::Matches } else { BeforeCaret::Differs { reliable } }
    }
}
