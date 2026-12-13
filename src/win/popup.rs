use std::sync::atomic::{AtomicI32, Ordering};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, GetWindowRect, HWND_TOPMOST, SW_HIDE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SetForegroundWindow, SetWindowPos, ShowWindow,
};

const GAP: i32 = 8;

static LAST_REQUEST: AtomicI32 = AtomicI32::new(0);
static HIDDEN_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut _)
}

fn work_area(p: POINT) -> RECT {
    let monitor = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    info.rcWork
}

fn size(raw: isize) -> (i32, i32) {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd(raw), &mut r) };
    (r.right - r.left, r.bottom - r.top)
}

pub fn show_at(raw: isize, anchor: Option<(i32, i32)>) {
    let anchor = anchor.unwrap_or_else(|| {
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        let area = work_area(p);
        (area.right, area.bottom)
    });
    let area = work_area(POINT { x: anchor.0, y: anchor.1 });
    let (w, h) = size(raw);
    let x = (anchor.0 - w / 2).clamp(area.left + GAP, (area.right - w - GAP).max(area.left));
    let y = if anchor.1 > (area.top + area.bottom) / 2 { anchor.1 - h - GAP } else { anchor.1 + GAP };
    let y = y.clamp(area.top + GAP, (area.bottom - h - GAP).max(area.top));
    unsafe {
        let _ = SetWindowPos(hwnd(raw), Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW);
        let _ = SetForegroundWindow(hwnd(raw));
    }
}

pub fn hide(raw: isize) {
    *HIDDEN_AT.lock().unwrap() = Some(std::time::Instant::now());
    let _ = unsafe { ShowWindow(hwnd(raw), SW_HIDE) };
}

pub fn hidden_just_now() -> bool {
    HIDDEN_AT.lock().unwrap().is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300))
}

pub fn fit(raw: isize, content: i32) -> bool {
    let (mut outer, mut client) = (RECT::default(), RECT::default());
    unsafe {
        let _ = GetWindowRect(hwnd(raw), &mut outer);
        let _ = GetClientRect(hwnd(raw), &mut client);
    }
    let Some(height) = crate::geometry::fitted_outer_height(outer.bottom - outer.top, client.bottom - client.top, content) else {
        return false;
    };
    if LAST_REQUEST.swap(height, Ordering::Relaxed) == height {
        return false;
    }
    let area = work_area(POINT { x: outer.left, y: outer.top });
    let top = if outer.bottom >= area.bottom - 2 * GAP { outer.bottom - height } else { outer.top };
    let _ = unsafe { SetWindowPos(hwnd(raw), None, outer.left, top.max(area.top), outer.right - outer.left, height, SWP_NOACTIVATE) };
    true
}
