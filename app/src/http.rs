//! One HTTPS GET through WinHTTP, for updates. The caller keeps the list of hosts it may contact;
//! this only sends the request and reads the answer. Redirects are never followed here.

use std::time::{Duration, Instant};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

pub struct Response {
    pub status: u32,
    /// Where a redirect points.
    pub location: Option<String>,
    /// The body, read only for 200.
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The request couldn't be sent or answered.
    Offline,
    /// The body was larger than the limit.
    TooBig,
    /// The body took longer than `BODY_TIME`.
    TooSlow,
}

/// The longest one answer's body may take to arrive.
const BODY_TIME: Duration = Duration::from_secs(60);

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// A WinHTTP session (Windows' proxy settings apply): one per task, reused for its requests.
pub struct Session {
    handle: Handle,
}

impl Session {
    pub fn new(agent: &str) -> Result<Session, Error> {
        let handle = Handle(unsafe {
            WinHttpOpen(&HSTRING::from(agent), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0)
        });
        if handle.0.is_null() {
            return Err(Error::Offline);
        }
        unsafe { WinHttpSetTimeouts(handle.0, 10_000, 10_000, 15_000, 15_000) }.map_err(|_| Error::Offline)?;
        Ok(Session { handle })
    }

    /// GET https://`host``path` and up to `limit` bytes of its body.
    pub fn get(&self, host: &str, path: &str, limit: u64) -> Result<Response, Error> {
        let conn = Handle(unsafe { WinHttpConnect(self.handle.0, &HSTRING::from(host), 443, 0) });
        if conn.0.is_null() {
            return Err(Error::Offline);
        }
        let req = Handle(unsafe {
            WinHttpOpenRequest(
                conn.0,
                &HSTRING::from("GET"),
                &HSTRING::from(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        });
        if req.0.is_null() {
            return Err(Error::Offline);
        }
        let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_le_bytes();
        unsafe { WinHttpSetOption(Some(req.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&never)) }
            .map_err(|_| Error::Offline)?;
        unsafe {
            WinHttpSendRequest(req.0, None, None, 0, 0, 0).and_then(|_| WinHttpReceiveResponse(req.0, std::ptr::null_mut()))
        }
        .map_err(|_| Error::Offline)?;
        let mut status = 0u32;
        let mut len = 4u32;
        unsafe {
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut _),
                &mut len,
                std::ptr::null_mut(),
            )
        }
        .map_err(|_| Error::Offline)?;
        let location = header(&req, WINHTTP_QUERY_LOCATION);
        if status != 200 {
            return Ok(Response { status, location, body: Vec::new() });
        }
        let deadline = Instant::now() + BODY_TIME;
        let mut body = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if Instant::now() > deadline {
                return Err(Error::TooSlow);
            }
            let mut read = 0u32;
            unsafe { WinHttpReadData(req.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut read) }
                .map_err(|_| Error::Offline)?;
            if read == 0 {
                return Ok(Response { status, location, body });
            }
            if body.len() as u64 + read as u64 > limit {
                return Err(Error::TooBig);
            }
            body.extend_from_slice(&buf[..read as usize]);
        }
    }
}

fn header(req: &Handle, kind: u32) -> Option<String> {
    let mut buf = [0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    unsafe {
        WinHttpQueryHeaders(req.0, kind, PCWSTR::null(), Some(buf.as_mut_ptr() as *mut _), &mut len, std::ptr::null_mut())
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize / 2]))
}
