use crate::view::TrayState;
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetMessageW, GetSystemMetrics, HICON, MF_SEPARATOR, MF_STRING, MSG, RegisterClassW, RegisterWindowMessageW,
    SM_CXSMICON, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
    WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Click(i32, i32),
    Open(i32, i32),
    Settings(i32, i32),
    Quit,
}

const WM_TRAY: u32 = WM_APP + 1;
const WM_REFRESH: u32 = WM_APP + 2;
const NIN_SELECT: u32 = 0x400;
const NIN_KEYSELECT: u32 = 0x401;

type Handler = Box<dyn Fn(TrayEvent) + Send + Sync>;

static HANDLER: OnceLock<Handler> = OnceLock::new();
static SHARED: OnceLock<Arc<Mutex<(TrayState, String)>>> = OnceLock::new();
static ICONS: OnceLock<[isize; 4]> = OnceLock::new();
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
static TRAY_HWND: OnceLock<isize> = OnceLock::new();

pub fn left_press_on_icon() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    let Some(&raw) = TRAY_HWND.get() else { return false };
    if unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } >= 0 {
        return false;
    }
    let id = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: hwnd(raw), uID: 1, ..Default::default() };
    let Ok(r) = (unsafe { Shell_NotifyIconGetRect(&id) }) else { return false };
    let mut p = windows::Win32::Foundation::POINT::default();
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) };
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

#[derive(Clone)]
pub struct TrayHandle {
    hwnd: isize,
    shared: Arc<Mutex<(TrayState, String)>>,
}

impl TrayHandle {
    pub fn set(&self, state: TrayState, tooltip: &str) {
        let mut s = self.shared.lock().unwrap();
        if s.0 == state && s.1 == tooltip {
            return;
        }
        *s = (state, tooltip.to_string());
        drop(s);
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd(self.hwnd)), WM_REFRESH, WPARAM(0), LPARAM(0))
        };
    }

    pub fn remove(&self) {
        let nid = base(hwnd(self.hwnd));
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
    }
}

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut _)
}

fn base(h: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, ..Default::default() }
}

fn index(state: TrayState) -> usize {
    match state {
        TrayState::Idle => 0,
        TrayState::Playing => 1,
        TrayState::Progress => 2,
        TrayState::Problem => 3,
    }
}

fn data(h: HWND) -> NOTIFYICONDATAW {
    let (state, tip) = SHARED.get().unwrap().lock().unwrap().clone();
    let mut nid = base(h);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = HICON(ICONS.get().unwrap()[index(state)] as *mut _);
    for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
        *dst = src;
    }
    nid
}

fn add(h: HWND) {
    let mut nid = data(h);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
    }
}

fn menu(h: HWND, x: i32, y: i32) -> Option<TrayEvent> {
    unsafe {
        let m = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(m, MF_STRING, 1, w!("Open"));
        let _ = AppendMenuW(m, MF_STRING, 2, w!("Settings"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(m, MF_STRING, 3, w!("Quit"));
        let _ = SetForegroundWindow(h);
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, None, h, None).0;
        let _ = DestroyMenu(m);
        match id {
            1 => Some(TrayEvent::Open(x, y)),
            2 => Some(TrayEvent::Settings(x, y)),
            3 => Some(TrayEvent::Quit),
            _ => None,
        }
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let x = (wparam.0 & 0xffff) as u16 as i16 as i32;
    let y = ((wparam.0 >> 16) & 0xffff) as u16 as i16 as i32;
    match msg {
        WM_TRAY => {
            let event = (lparam.0 & 0xffff) as u32;
            let fire = |e| HANDLER.get().map(|f| f(e));
            match event {
                NIN_SELECT | NIN_KEYSELECT => {
                    fire(TrayEvent::Click(x, y));
                }
                WM_CONTEXTMENU => {
                    if let Some(e) = menu(h, x, y) {
                        fire(e);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_REFRESH => {
            let nid = data(h);
            let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
            LRESULT(0)
        }
        m if Some(&m) == TASKBAR_CREATED.get() => {
            add(h);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, msg, wparam, lparam) },
    }
}

// ponytail: taskbar theme is read once at startup; rebuild the icons on WM_SETTINGCHANGE if theme switching matters.
fn light_taskbar() -> bool {
    let mut value = 0u32;
    let mut size = 4u32;
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    ok.is_ok() && value == 1
}

pub fn icon_rgba(state: TrayState, size: usize, ink: [u8; 3]) -> Vec<u8> {
    let mut px = vec![0u8; size * size * 4];
    let s = size as f32 / 16.0;
    for py in 0..size {
        for pxi in 0..size {
            let (x, y) = ((pxi as f32 + 0.5) / s, (py as f32 + 0.5) / s);
            let body = (1.5..4.5).contains(&x) && (6.0..10.0).contains(&y);
            let t = (x - 4.5) / 4.5;
            let cone = (4.5..9.0).contains(&x) && y >= 6.0 - 4.0 * t && y <= 10.0 + 4.0 * t;
            let d = ((x - 9.0).powi(2) + (y - 8.0).powi(2)).sqrt();
            let arc = x > 10.0 && ((2.6..3.8).contains(&d) || (5.0..6.2).contains(&d)) && (y - 8.0).abs() < (x - 9.0) * 1.2;
            let badge = ((x - 12.5).powi(2) + (y - 12.5).powi(2)).sqrt();
            let mut color = None;
            if body || cone || (state == TrayState::Playing && arc) {
                color = Some(ink);
            }
            match state {
                TrayState::Progress if badge < 3.4 => color = Some(if badge < 2.6 { [0xff, 0xb0, 0x00] } else { [0, 0, 0] }),
                TrayState::Problem if badge < 3.6 => {
                    let on_x = ((x - 12.5) - (y - 12.5)).abs() < 0.9 || ((x - 12.5) + (y - 12.5)).abs() < 0.9;
                    color = Some(if on_x && badge < 2.8 { [0xf5, 0x66, 0x6e] } else { [0, 0, 0] });
                }
                _ => {}
            }
            if let Some([r, g, b]) = color {
                let i = (py * size + pxi) * 4;
                px[i..i + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
    }
    px
}

// eframe stops running updates while its window is hidden, so the tray icon lives on its own Win32 thread.
pub fn spawn(on_event: impl Fn(TrayEvent) + Send + Sync + 'static) -> TrayHandle {
    let _ = HANDLER.set(Box::new(on_event));
    let shared = SHARED.get_or_init(|| Arc::new(Mutex::new((TrayState::Idle, "audio-sink".into())))).clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let size = GetSystemMetrics(SM_CXSMICON).max(16) as usize;
        let ink = if light_taskbar() { [0, 0, 0] } else { [255, 255, 255] };
        let mask = vec![0u8; size * size];
        let icons = [TrayState::Idle, TrayState::Playing, TrayState::Progress, TrayState::Problem].map(|st| {
            let bgra = icon_rgba(st, size, ink);
            CreateIcon(Some(instance.into()), size as i32, size as i32, 1, 32, mask.as_ptr(), bgra.as_ptr())
                .map(|h| h.0 as isize)
                .unwrap_or(0)
        });
        let _ = ICONS.set(icons);
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let class = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: w!("audio-sink-tray"), ..Default::default() };
        RegisterClassW(&class);
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("audio-sink-tray"), w!("audio-sink"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(instance.into()), None)
            .unwrap_or_default();
        add(h);
        let _ = TRAY_HWND.set(h.0 as isize);
        let _ = tx.send(h.0 as isize);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    TrayHandle { hwnd: rx.recv().unwrap_or(0), shared }
}
