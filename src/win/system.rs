use super::Emit;
use crate::engine::Input;
use std::ffi::c_void;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND,
};
use windows::core::{HSTRING, w};

const LOG_LIMIT: u64 = 1024 * 1024;

static MUTEX: AtomicIsize = AtomicIsize::new(0);

pub struct Instance {
    event: HANDLE,
}

pub fn release_instance() {
    let handle = MUTEX.swap(0, Ordering::SeqCst);
    if handle != 0 {
        let _ = unsafe { CloseHandle(HANDLE(handle as *mut c_void)) };
    }
}

pub fn spawn(exe: &Path, args: &[&str]) -> io::Result<()> {
    std::process::Command::new(exe).args(args).spawn().map(drop)
}

pub fn single_instance() -> Option<Instance> {
    let mutex = unsafe { CreateMutexW(None, true, w!("Local\\audio-sink")) }.ok()?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if let Ok(event) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\audio-sink-show")) } {
            let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
            let _ = unsafe { SetEvent(event) };
        }
        return None;
    }
    let event = unsafe { CreateEventW(None, false, false, w!("Local\\audio-sink-show")) }.ok()?;
    MUTEX.store(mutex.0 as isize, Ordering::SeqCst);
    Some(Instance { event })
}

impl Instance {
    pub fn wait_show(&self, mut f: impl FnMut() + Send + 'static) {
        let event = self.event.0 as usize;
        std::thread::spawn(move || {
            loop {
                if unsafe { WaitForSingleObject(HANDLE(event as *mut c_void), INFINITE) } != WAIT_OBJECT_0 {
                    return;
                }
                f();
            }
        });
    }
}

pub fn set_run_at_startup(enabled: bool) -> io::Result<()> {
    let mut key = HKEY::default();
    let run = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, run, None, KEY_SET_VALUE, &mut key) }.ok().map_err(io::Error::other)?;
    let result = if enabled {
        let exe = std::env::current_exe()?;
        let value: Vec<u16> = format!("\"{}\" --startup", exe.display()).encode_utf16().chain([0]).collect();
        let bytes = unsafe { std::slice::from_raw_parts(value.as_ptr().cast::<u8>(), value.len() * 2) };
        unsafe { RegSetValueExW(key, w!("audio-sink"), None, REG_SZ, Some(bytes)) }.ok()
    } else {
        let _ = unsafe { RegDeleteValueW(key, w!("audio-sink")) };
        Ok(())
    };
    let _ = unsafe { RegCloseKey(key) };
    result.map_err(io::Error::other)
}

unsafe extern "system" fn power_callback(context: *const c_void, kind: u32, _setting: *const c_void) -> u32 {
    let emit = unsafe { &*(context as *const Emit) };
    match kind {
        PBT_APMSUSPEND => emit(Input::Suspend),
        PBT_APMRESUMEAUTOMATIC => emit(Input::Resume),
        _ => {}
    }
    0
}

pub fn watch_power(emit: Emit) {
    let context = Box::into_raw(Box::new(emit));
    let params = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(power_callback),
        Context: context as *mut c_void,
    }));
    let mut handle: *mut c_void = std::ptr::null_mut();
    let _ = unsafe {
        PowerRegisterSuspendResumeNotification(
            DEVICE_NOTIFY_CALLBACK,
            HANDLE(params as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS as *mut c_void),
            &mut handle,
        )
    };
}

pub fn log(line: &str) {
    let dir = crate::settings::data_dir();
    let path = dir.join("audio-sink.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        let _ = std::fs::rename(&path, dir.join("audio-sink.log.1"));
    }
    let t = unsafe { GetLocalTime() };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {line}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        );
    }
}

pub fn open_url(target: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
}
