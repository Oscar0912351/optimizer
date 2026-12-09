//! HTTPS through WinHTTP: Windows' own TLS and proxy settings, a 10 second
//! timeout and `User-Agent: OSSI-Optimizer/{version} (Windows)` (08 §8).
//! Only Central at `ossidev.dk` is contacted, the account's picture on the
//! identity CDN Central took it from (`account/avatar.rs`, B53), and GitHub
//! for updates (`update/net.rs`, 08 §7).

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_REDIRECTS,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_FLAG_NUMBER64,
    WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
};

pub const HOST: &str = "ossidev.dk";
const TIMEOUT_MS: i32 = 10_000;
/// Central's answers are small JSON.
const JSON_LIMIT: usize = 1 << 20;

pub struct Response {
    pub status: u32,
    pub body: Vec<u8>,
    /// `Location` of a redirect, when redirects are not followed.
    pub location: Option<String>,
}

/// Closes a WinHTTP handle when dropped.
struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle came from WinHTTP and is closed once.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn opened(handle: *mut core::ffi::c_void, what: &str) -> Result<Handle, String> {
    if handle.is_null() {
        Err(format!("{what}: {}", windows::core::Error::from_thread()))
    } else {
        Ok(Handle(handle))
    }
}

struct Request<'a> {
    host: &'a str,
    method: &'a str,
    path: &'a str,
    accept: &'a str,
    bearer: Option<&'a str>,
    json: Option<&'a str>,
    /// A larger answer is an error, never cut short.
    limit: usize,
    redirects: bool,
}

/// One request to `https://ossidev.dk{path}`. The body, if any, is JSON.
pub fn request(
    method: &str,
    path: &str,
    bearer: Option<&str>,
    json: Option<&str>,
) -> Result<Response, String> {
    send(
        &Request {
            host: HOST,
            method,
            path,
            accept: "application/json",
            bearer,
            json,
            limit: JSON_LIMIT,
            redirects: true,
        },
        &mut |_, _| {},
    )
}

/// A GET to another host. Redirects are not followed, so the answer comes
/// from `host` itself.
pub fn get(host: &str, path: &str, accept: &str, limit: usize) -> Result<Response, String> {
    download(host, path, accept, limit, &mut |_, _| {})
}

/// As `get`, and `progress` hears the bytes read so far and the size the
/// server announced, if any.
pub fn download(
    host: &str,
    path: &str,
    accept: &str,
    limit: usize,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<Response, String> {
    send(
        &Request {
            host,
            method: "GET",
            path,
            accept,
            bearer: None,
            json: None,
            limit,
            redirects: false,
        },
        progress,
    )
}

/// One header as text, or `None` when the answer does not have it.
///
/// # Safety
/// `request` is an open WinHTTP request whose response has been received.
unsafe fn header_text(request: *mut core::ffi::c_void, info: u32) -> Option<String> {
    let mut buffer = [0u16; 4096];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    WinHttpQueryHeaders(
        request,
        info,
        PCWSTR::null(),
        Some(buffer.as_mut_ptr().cast()),
        &mut size,
        std::ptr::null_mut(),
    )
    .ok()?;
    let len = (size as usize / 2).min(buffer.len());
    String::from_utf16(&buffer[..len]).ok()
}

/// One numeric header, or `None` when the answer does not have it.
///
/// # Safety
/// As `header_text`.
unsafe fn header_number(request: *mut core::ffi::c_void, info: u32) -> Option<u64> {
    let mut value = 0u64;
    let mut size = std::mem::size_of::<u64>() as u32;
    WinHttpQueryHeaders(
        request,
        info | WINHTTP_QUERY_FLAG_NUMBER64,
        PCWSTR::null(),
        Some((&mut value as *mut u64).cast()),
        &mut size,
        std::ptr::null_mut(),
    )
    .ok()?;
    Some(value)
}

fn send(req: &Request<'_>, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Response, String> {
    let agent = HSTRING::from(format!(
        "OSSI-Optimizer/{} (Windows)",
        env!("CARGO_PKG_VERSION")
    ));
    // SAFETY: every string outlives the call that receives it; handles are
    // closed by `Handle` in reverse order of opening.
    unsafe {
        let session = opened(
            WinHttpOpen(
                &agent,
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ),
            "WinHttpOpen",
        )?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS)
            .map_err(|e| format!("WinHttpSetTimeouts: {e}"))?;
        let connection = opened(
            WinHttpConnect(session.0, &HSTRING::from(req.host), 443, 0),
            "WinHttpConnect",
        )?;
        let request = opened(
            WinHttpOpenRequest(
                connection.0,
                &HSTRING::from(req.method),
                &HSTRING::from(req.path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_OPEN_REQUEST_FLAGS(WINHTTP_FLAG_SECURE.0),
            ),
            "WinHttpOpenRequest",
        )?;
        if !req.redirects {
            WinHttpSetOption(
                Some(request.0.cast_const()),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&WINHTTP_DISABLE_REDIRECTS.to_ne_bytes()),
            )
            .map_err(|e| format!("WinHttpSetOption: {e}"))?;
        }
        let mut headers = format!("Accept: {}\r\n", req.accept);
        if req.json.is_some() {
            headers.push_str("Content-Type: application/json\r\n");
        }
        if let Some(token) = req.bearer {
            headers.push_str(&format!("Authorization: Bearer {token}\r\n"));
        }
        let headers: Vec<u16> = headers.encode_utf16().collect();
        let body = req.json.unwrap_or("").as_bytes();
        WinHttpSendRequest(
            request.0,
            Some(&headers),
            (!body.is_empty()).then_some(body.as_ptr().cast()),
            body.len() as u32,
            body.len() as u32,
            0,
        )
        .map_err(|e| format!("WinHttpSendRequest: {e}"))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse: {e}"))?;
        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(|e| format!("WinHttpQueryHeaders: {e}"))?;
        let location = (300..400)
            .contains(&status)
            .then(|| header_text(request.0, WINHTTP_QUERY_LOCATION))
            .flatten();
        let total = header_number(request.0, WINHTTP_QUERY_CONTENT_LENGTH);
        if total.is_some_and(|total| total > req.limit as u64) {
            return Err(format!("the answer is larger than {} bytes", req.limit));
        }
        let mut out = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read = 0u32;
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            )
            .map_err(|e| format!("WinHttpReadData: {e}"))?;
            let read = read as usize;
            if read == 0 {
                break;
            }
            if out.len() + read > req.limit {
                return Err(format!("the answer is larger than {} bytes", req.limit));
            }
            out.extend_from_slice(&chunk[..read]);
            progress(out.len() as u64, total);
        }
        Ok(Response {
            status,
            body: out,
            location,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    /// Reaches the real ossidev.dk; run by hand with `--ignored`.
    #[test]
    #[ignore = "network"]
    fn reaches_central_over_tls() {
        let response = super::request("GET", "/api/auth/jwks", None, None).unwrap();
        assert_eq!(response.status, 200);
        assert!(!response.body.is_empty());
    }
}
