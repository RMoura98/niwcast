//! Sizes and places the notes window. Written for Niwcast; the rules are Tinycast's (AGPL-3.0):
//! Tinycast/Features/Notes/Model/NoteWindowPlacement.swift
use crate::{notes::Place, NOTES_TITLE};
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetClientRect, GetWindowRect, IsIconic, IsWindowVisible, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER,
};

const LEAST: f64 = 180.0;
const MOST: f64 = 860.0;
const CORNER: f64 = 16.0;

fn find() -> Option<HWND> {
    let title = HSTRING::from(NOTES_TITLE);
    let mut last = None;
    // SAFETY: `title` outlives the calls. A window that closes meanwhile ends the search.
    unsafe {
        while let Ok(window) = FindWindowExW(None, last, None, &title) {
            if super::screen::process_of(window) == GetCurrentProcessId() && IsWindowVisible(window).as_bool() {
                return Some(window);
            }
            last = Some(window);
        }
    }
    None
}

pub fn is_open() -> bool {
    find().is_some()
}

struct Now {
    window: HWND,
    outer: RECT,
    client: RECT,
    /// The screen without the taskbar.
    work: RECT,
    scale: f64,
}

fn now() -> Option<Now> {
    let window = find()?;
    let (mut outer, mut client) = (RECT::default(), RECT::default());
    let mut monitor = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: every pointer is to a local of the right type.
    unsafe {
        if IsIconic(window).as_bool() {
            return None;
        }
        GetWindowRect(window, &mut outer).ok()?;
        GetClientRect(window, &mut client).ok()?;
        GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut monitor).ok().ok()?;
        let scale = f64::from(GetDpiForWindow(window).max(96)) / 96.0;
        Some(Now { window, outer, client, work: monitor.rcWork, scale })
    }
}

fn set(n: &Now, x: i32, y: i32, height: i32) -> Option<()> {
    // SAFETY: a stale window only makes the call fail.
    unsafe { SetWindowPos(n.window, None, x, y, n.outer.right - n.outer.left, height, SWP_NOZORDER | SWP_NOACTIVATE) }.ok()
}

/// Makes the page `height` CSS pixels high, within limits. The top stays until the bottom would leave the screen.
/// Returns the height it got.
pub fn fit(height: f64) -> Option<f64> {
    let n = now()?;
    let frame = (n.outer.bottom - n.outer.top) - n.client.bottom;
    let wanted = (height.clamp(LEAST, MOST) * n.scale).ceil() as i32 + frame;
    let height = wanted.min(n.work.bottom - n.work.top);
    let y = n.outer.top.min(n.work.bottom - height).max(n.work.top);
    if height != n.outer.bottom - n.outer.top || y != n.outer.top {
        set(&n, n.outer.left, y, height)?;
    }
    Some(f64::from(height - frame) / n.scale)
}

pub fn to_corner() -> Option<()> {
    let n = now()?;
    let gap = (CORNER * n.scale) as i32;
    let x = (n.work.right - (n.outer.right - n.outer.left) - gap).max(n.work.left);
    set(&n, x, n.work.top + gap, n.outer.bottom - n.outer.top)
}

pub fn place() -> Option<Place> {
    let n = now()?;
    let size = |pixels: i32| f64::from(pixels) / n.scale;
    Some(Place { x: n.outer.left, y: n.outer.top, width: size(n.client.right), height: size(n.client.bottom) })
}

/// Whether the top of a window there could be grabbed, on the screens there are now.
pub fn is_on_screen(place: &Place) -> bool {
    let point = POINT { x: place.x + 60, y: place.y + 15 };
    // SAFETY: takes the point by value.
    !unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONULL) }.is_invalid()
}
