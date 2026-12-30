//! The parts only Windows has. All of this is new: Tinycast uses macOS frameworks here.
mod keys;
mod mic;
mod sound;

pub use keys::{held_keys, hold_key, is_down, others_down, Keys, POLL};
pub use mic::{is_blocked, microphones, record};
pub use sound::{play, Speakers};

use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY},
    UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
};

/// Where a panel of this size goes: centred, a tenth of the way up the screen `window` is on.
/// The size is in logical pixels, the answer in physical ones.
pub fn panel_position(window: isize, width: f64, height: f64) -> Option<(i32, i32)> {
    // SAFETY: a stale window handle is allowed here and gives the main screen. The rest are out parameters.
    unsafe {
        let monitor = MonitorFromWindow(HWND(window as *mut _), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let (mut dpi, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let scale = dpi as f64 / 96.0;
        let area = info.rcWork;
        let x = (area.left + area.right) as f64 / 2.0 - width * scale / 2.0;
        let y = area.bottom as f64 - (area.bottom - area.top) as f64 * 0.1 - height * scale / 2.0;
        Some((x.round() as i32, y.round() as i32))
    }
}
