use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, HWND_TOPMOST, SPI_GETCLIENTAREAANIMATION, SW_HIDE, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow, SetWindowPos, ShowWindow,
    SystemParametersInfoW,
};
use windows::core::BOOL;

const GAP: i32 = 8;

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
    let _ = unsafe { ShowWindow(hwnd(raw), SW_HIDE) };
}

pub fn fit(raw: isize, height: i32) {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd(raw), &mut r) };
    if r.bottom - r.top == height {
        return;
    }
    let area = work_area(POINT { x: r.left, y: r.top });
    let top = if r.bottom >= area.bottom - 2 * GAP { r.bottom - height } else { r.top };
    let _ = unsafe { SetWindowPos(hwnd(raw), None, r.left, top.max(area.top), r.right - r.left, height, SWP_NOACTIVATE) };
}

pub fn animations_enabled() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut BOOL as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    on.as_bool()
}
