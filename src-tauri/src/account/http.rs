//! HTTPS to Central through WinHTTP: Windows' own TLS and proxy settings, a
//! 10 second timeout and `User-Agent: OSSI-Optimizer/{version} (Windows)`
//! (08 §8). Only `ossidev.dk` is ever contacted.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

pub const HOST: &str = "ossidev.dk";
const TIMEOUT_MS: i32 = 10_000;

pub struct Response {
    pub status: u32,
    pub body: Vec<u8>,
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

/// One request to `https://ossidev.dk{path}`. The body, if any, is JSON.
pub fn request(
    method: &str,
    path: &str,
    bearer: Option<&str>,
    json: Option<&str>,
) -> Result<Response, String> {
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
            WinHttpConnect(session.0, &HSTRING::from(HOST), 443, 0),
            "WinHttpConnect",
        )?;
        let request = opened(
            WinHttpOpenRequest(
                connection.0,
                &HSTRING::from(method),
                &HSTRING::from(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_OPEN_REQUEST_FLAGS(WINHTTP_FLAG_SECURE.0),
            ),
            "WinHttpOpenRequest",
        )?;
        let mut headers = String::from("Accept: application/json\r\n");
        if json.is_some() {
            headers.push_str("Content-Type: application/json\r\n");
        }
        if let Some(token) = bearer {
            headers.push_str(&format!("Authorization: Bearer {token}\r\n"));
        }
        let headers: Vec<u16> = headers.encode_utf16().collect();
        let body = json.unwrap_or("").as_bytes();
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
            if read == 0 || out.len() > 1 << 20 {
                break;
            }
            out.extend_from_slice(&chunk[..read as usize]);
        }
        Ok(Response { status, body: out })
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
