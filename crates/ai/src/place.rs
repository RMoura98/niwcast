//! Where the quick action windows go, in physical pixels. Off Windows there is no answer, and the app centres them.
//! Ported from Tinycast (AGPL-3.0): Features/QuickActions/UI/QuickActionPanelController.swift

/// Left, top, right and bottom.
type Area = (i32, i32, i32, i32);

/// Beside the pointer, so the window never opens under the hand that asked for it, and with room to grow downwards.
#[cfg_attr(not(windows), allow(dead_code))]
fn beside(pointer: (i32, i32), area: Area, scale: f64, (width, height): (f64, f64)) -> (i32, i32) {
    let px = |v: f64| (v * scale).round() as i32;
    let fit = |at: i32, size: f64, from: i32, to: i32| at.min(to - px(size + 8.0)).max(from + px(8.0));
    (fit(pointer.0 + px(12.0), width, area.0, area.2), fit(pointer.1 + px(12.0), height, area.1, area.3))
}

/// In the middle above the taskbar, where the app's short messages show too.
#[cfg_attr(not(windows), allow(dead_code))]
fn below(area: Area, scale: f64, (width, height): (f64, f64)) -> (i32, i32) {
    let px = |v: f64| (v * scale).round() as i32;
    ((area.0 + area.2 - px(width)) / 2, area.3 - px(height + 24.0))
}

pub fn by_pointer(width: f64, height: f64) -> Option<(i32, i32)> {
    screen().map(|(pointer, area, scale)| beside(pointer, area, scale, (width, height)))
}

pub fn at_the_bottom(width: f64, height: f64) -> Option<(i32, i32)> {
    screen().map(|(_, area, scale)| below(area, scale, (width, height)))
}

/// The pointer, and the free part and scale of the screen it is on.
#[cfg(windows)]
fn screen() -> Option<((i32, i32), Area, f64)> {
    use windows::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::GetCursorPos,
        },
    };
    let mut at = POINT::default();
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut x, mut y) = (96, 96);
    // SAFETY: every pointer is to a local that outlives its call, and the size is filled in.
    unsafe {
        GetCursorPos(&mut at).ok()?;
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    let r = info.rcWork;
    Some(((at.x, at.y), (r.left, r.top, r.right, r.bottom), f64::from(x) / 96.0))
}
#[cfg(not(windows))]
fn screen() -> Option<((i32, i32), Area, f64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_on_the_screen() {
        let area = (0, 0, 1920, 1040);
        assert_eq!(beside((100, 100), area, 1.0, (520.0, 430.0)), (112, 112));
        assert_eq!(beside((1900, 1000), area, 1.0, (520.0, 430.0)), (1392, 602));
        // A scaled screen to the left, and one too small for the window.
        assert_eq!(beside((-100, 10), (-2560, 0, 0, 1400), 1.5, (520.0, 430.0)), (-792, 28));
        assert_eq!(beside((50, 50), (0, 0, 400, 300), 1.0, (520.0, 430.0)), (8, 8));
        assert_eq!(below(area, 1.0, (300.0, 56.0)), (810, 960));
    }
}
