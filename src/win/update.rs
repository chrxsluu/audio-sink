use crate::update::{Release, download_url, trusted, verify};
use std::ffi::c_void;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR};

const HOST: &str = "api.github.com";
const PATH: &str = "/repos/chrxsluu/audio-sink/releases/latest";
const TIMEOUT_MS: i32 = 10_000;
const BODY_LIMIT: usize = 1 << 20;
const DOWNLOAD_LIMIT: usize = 64 << 20;
const MAX_REDIRECTS: usize = 3;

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

struct Response {
    request: Handle,
    _connection: Handle,
}

fn open_session(user_agent: &str) -> Result<Handle, String> {
    unsafe {
        let session = Handle::new(WinHttpOpen(&HSTRING::from(user_agent), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        check(WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS))?;
        Ok(session)
    }
}

fn get(session: &Handle, host: &str, path: &str, headers: Option<&str>, follow_redirects: bool) -> Result<Response, String> {
    unsafe {
        let connection = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(connection.0, &HSTRING::from("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        if !follow_redirects {
            let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
            check(WinHttpSetOption(Some(request.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&policy)))?;
        }
        let headers: Option<Vec<u16>> = headers.map(|h| h.encode_utf16().collect());
        check(WinHttpSendRequest(request.0, headers.as_deref(), None, 0, 0, 0))?;
        check(WinHttpReceiveResponse(request.0, std::ptr::null_mut()))?;
        Ok(Response { request, _connection: connection })
    }
}

fn status(request: &Handle) -> Result<u32, String> {
    let mut status = 0u32;
    let mut size = size_of::<u32>() as u32;
    unsafe {
        check(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut size,
            std::ptr::null_mut(),
        ))?;
    }
    Ok(status)
}

fn location(request: &Handle) -> Result<String, String> {
    let mut buffer = vec![0u16; 4096];
    let mut size = (buffer.len() * 2) as u32;
    unsafe {
        check(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_LOCATION,
            PCWSTR::null(),
            Some(buffer.as_mut_ptr() as *mut c_void),
            &mut size,
            std::ptr::null_mut(),
        ))?;
    }
    String::from_utf16(&buffer[..size as usize / 2]).map_err(|_| "redirect is not UTF-16".into())
}

fn read_body(request: &Handle, limit: usize, mut on_chunk: impl FnMut(usize)) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let mut read = 0u32;
        unsafe { check(WinHttpReadData(request.0, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut read))? };
        if read == 0 {
            return Ok(body);
        }
        body.extend_from_slice(&chunk[..read as usize]);
        if body.len() > limit {
            return Err(format!("body over {} MiB", limit >> 20));
        }
        on_chunk(body.len());
    }
}

pub fn fetch_latest(user_agent: &str) -> Result<String, String> {
    let session = open_session(user_agent)?;
    let response = get(&session, HOST, PATH, Some("Accept: application/vnd.github+json"), true)?;
    let code = status(&response.request)?;
    if code != 200 {
        return Err(format!("HTTP {code}"));
    }
    let body = read_body(&response.request, BODY_LIMIT, |_| {})?;
    String::from_utf8(body).map_err(|_| "reply is not UTF-8".into())
}

pub fn sha256(bytes: &[u8]) -> Result<[u8; 32], String> {
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut out) }.ok().map_err(|e| format!("sha256 failed: {e}"))?;
    Ok(out)
}

pub fn download(release: &Release, user_agent: &str, mut progress: impl FnMut(u8)) -> Result<Vec<u8>, String> {
    let session = open_session(user_agent)?;
    let mut url = download_url(&release.version);
    let mut redirects = 0;
    let body = loop {
        let (host, path) = trusted(&url).ok_or_else(|| format!("untrusted URL {url}"))?;
        let response = get(&session, host, path, None, false)?;
        match status(&response.request)? {
            301 | 302 | 303 | 307 | 308 => {
                if redirects == MAX_REDIRECTS {
                    return Err("too many redirects".into());
                }
                redirects += 1;
                url = location(&response.request)?;
            }
            200 => {
                let mut last = None;
                break read_body(&response.request, DOWNLOAD_LIMIT, |read| {
                    let percent = (read as u64 * 100 / release.size.max(1)).min(100) as u8;
                    if last != Some(percent) {
                        last = Some(percent);
                        progress(percent);
                    }
                })?;
            }
            other => return Err(format!("HTTP {other}")),
        }
    };
    verify(release, body.len() as u64, &sha256(&body)?)?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_the_known_vector() {
        let expected: [u8; 32] = [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
            0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
        ];
        assert_eq!(sha256(b"abc"), Ok(expected));
    }
}
