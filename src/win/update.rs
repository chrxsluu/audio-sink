use std::ffi::c_void;
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR};

const HOST: &str = "api.github.com";
const PATH: &str = "/repos/chrxsluu/audio-sink/releases/latest";
const TIMEOUT_MS: i32 = 10_000;
const BODY_LIMIT: usize = 1 << 20;

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Handle, String> {
        if raw.is_null() { Err(last_error()) } else { Ok(Handle(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn last_error() -> String {
    format!("WinHTTP error {}", windows::core::Error::from_thread().code().0 as u32 & 0xFFFF)
}

fn check(result: windows::core::Result<()>) -> Result<(), String> {
    result.map_err(|e| format!("WinHTTP error {}", e.code().0 as u32 & 0xFFFF))
}

pub fn fetch_latest(user_agent: &str) -> Result<String, String> {
    unsafe {
        let session = Handle::new(WinHttpOpen(&HSTRING::from(user_agent), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        check(WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS))?;
        let connection = Handle::new(WinHttpConnect(session.0, &HSTRING::from(HOST), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(connection.0, &HSTRING::from("GET"), &HSTRING::from(PATH), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        let headers: Vec<u16> = "Accept: application/vnd.github+json".encode_utf16().collect();
        check(WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0))?;
        check(WinHttpReceiveResponse(request.0, std::ptr::null_mut()))?;
        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        check(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut size,
            std::ptr::null_mut(),
        ))?;
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read = 0u32;
            check(WinHttpReadData(request.0, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut read))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > BODY_LIMIT {
                return Err("body over 1 MiB".into());
            }
        }
        String::from_utf8(body).map_err(|_| "reply is not UTF-8".into())
    }
}
