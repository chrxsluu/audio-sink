use crate::speaker_class::{ClassValues, helper_args};
use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, REG_DWORD, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, w};

const KEY: PCWSTR = w!("SYSTEM\\CurrentControlSet\\Services\\BTHPORT\\Parameters");
const MAJOR: PCWSTR = w!("COD Major");
const MINOR: PCWSTR = w!("COD Type");

fn get(name: PCWSTR) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    let found = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, KEY, name, RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut size))
    };
    found.is_ok().then_some(value)
}

fn put(name: PCWSTR, value: Option<u32>) -> bool {
    match value {
        Some(v) => unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, KEY, name, REG_DWORD.0, Some(&v as *const u32 as *const _), 4) }.is_ok(),
        None => {
            let deleted = unsafe { RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, KEY, name) };
            deleted.is_ok() || deleted == ERROR_FILE_NOT_FOUND
        }
    }
}

pub fn read() -> ClassValues {
    ClassValues { major: get(MAJOR), minor: get(MINOR) }
}

pub fn write(target: ClassValues) -> bool {
    put(MAJOR, target.major) & put(MINOR, target.minor)
}

pub fn request(target: ClassValues) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let (file, params) = (HSTRING::from(exe.as_os_str()), HSTRING::from(helper_args(target).join(" ")));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    if unsafe { ShellExecuteExW(&mut info) }.is_err() || info.hProcess.is_invalid() {
        return false;
    }
    let mut code = 1u32;
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
    }
    code == 0
}
