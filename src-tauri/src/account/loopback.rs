//! The loopback listener for one sign-in (08 §3.2): `127.0.0.1` with a port
//! Windows picks, only `GET /callback` with `Host: 127.0.0.1:{port}`. The
//! browser is then sent on to Central's own page (plan 11 §2), with nothing
//! from the request but the outcome, and the listener closes.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::crypto::constant_eq;

/// Shown only by a browser that does not follow the redirect.
const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>OSSI Optimizer</title><body style=\"font:16px system-ui;margin:4rem\"><p>Signed in. You can close this tab and return to OSSI Optimizer.</p>";
const FAILED_PAGE: &str = "<!doctype html><meta charset=utf-8><title>OSSI Optimizer</title><body style=\"font:16px system-ui;margin:4rem\"><p>Sign-in did not complete. You can close this tab and try again in OSSI Optimizer.</p>";

/// Central's page for the end of a sign-in. A fixed address: only the outcome
/// is added, never anything the browser sent.
fn result_page(outcome: &str) -> String {
    format!(
        "https://{}/authorize?result={outcome}&client_id={}",
        super::http::HOST,
        super::CLIENT_ID
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wait {
    Code(String),
    /// Wrong `state`, or Central sent `error`.
    Refused,
    Cancelled,
    TimedOut,
}

pub struct Listener {
    inner: TcpListener,
    pub port: u16,
}

pub fn bind() -> std::io::Result<Listener> {
    let inner = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    inner.set_nonblocking(true)?;
    let port = inner.local_addr()?.port();
    Ok(Listener { inner, port })
}

impl Listener {
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/callback", self.port)
    }

    /// Waits for the browser until the deadline or `cancel`. Anything that is
    /// not the callback gets 404, and waiting goes on.
    pub fn wait(&self, state: &str, cancel: &AtomicBool, deadline: Instant) -> Wait {
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Wait::Cancelled;
            }
            if Instant::now() >= deadline {
                return Wait::TimedOut;
            }
            match self.inner.accept() {
                Ok((stream, _)) => {
                    if let Some(result) = self.handle(stream, state) {
                        return result;
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100))
                }
                Err(e) => {
                    log::warn!("sign-in: the listener failed: {e}");
                    return Wait::Refused;
                }
            }
        }
    }

    fn handle(&self, mut stream: TcpStream, state: &str) -> Option<Wait> {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buffer = [0u8; 8192];
        let mut len = 0;
        while len < buffer.len() {
            match stream.read(&mut buffer[len..]) {
                Ok(0) => break,
                Ok(n) => {
                    len += n;
                    if buffer[..len].windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                Err(_) => return None,
            }
        }
        let text = String::from_utf8_lossy(&buffer[..len]);
        let (status, page, outcome, result) = match parse(&text, self.port) {
            None => ("404 Not Found", "", None, None),
            Some(query) => {
                let got = value(&query, "state").unwrap_or_default();
                match (value(&query, "code"), value(&query, "error")) {
                    (Some(code), None) if constant_eq(got.as_bytes(), state.as_bytes()) => {
                        ("302 Found", DONE_PAGE, Some("ok"), Some(Wait::Code(code)))
                    }
                    _ => (
                        "302 Found",
                        FAILED_PAGE,
                        Some("failed"),
                        Some(Wait::Refused),
                    ),
                }
            }
        };
        let location = outcome
            .map(|outcome| format!("Location: {}\r\n", result_page(outcome)))
            .unwrap_or_default();
        let response = format!(
            "HTTP/1.1 {status}\r\n{location}Content-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(response.as_bytes());
        result
    }
}

/// The query of `GET /callback?…` sent to `Host: 127.0.0.1:{port}`, else None.
fn parse(request: &str, port: u16) -> Option<String> {
    let mut lines = request.split("\r\n");
    let mut parts = lines.next()?.split(' ');
    let (method, target) = (parts.next()?, parts.next()?);
    if method != "GET" {
        return None;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/callback" {
        return None;
    }
    let host = format!("127.0.0.1:{port}");
    let host_ok = lines
        .filter_map(|line| line.split_once(':'))
        .any(|(name, value)| name.eq_ignore_ascii_case("host") && value.trim() == host);
    host_ok.then(|| query.to_owned())
}

fn value(query: &str, key: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| percent_decode(v))
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(b) = value
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    fn send(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = stream.read_to_string(&mut out);
        out
    }

    fn get(target: &str, host: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: test\r\n\r\n")
    }

    #[test]
    fn only_the_callback_on_the_right_host_with_the_right_state_returns_the_code() {
        let listener = bind().unwrap();
        let port = listener.port;
        assert_eq!(
            listener.redirect_uri(),
            format!("http://127.0.0.1:{port}/callback")
        );
        let host = format!("127.0.0.1:{port}");
        let client = std::thread::spawn(move || {
            let other = send(port, &get("/favicon.ico", &host));
            let wrong_host = send(
                port,
                &get("/callback?code=x&state=s1", &format!("localhost:{port}")),
            );
            let done = send(port, &get("/callback?code=abc%30&state=s1", &host));
            (other, wrong_host, done)
        });
        let result = listener.wait(
            "s1",
            &AtomicBool::new(false),
            Instant::now() + Duration::from_secs(10),
        );
        let (other, wrong_host, done) = client.join().unwrap();
        assert_eq!(result, Wait::Code("abc0".into()));
        assert!(other.starts_with("HTTP/1.1 404"));
        assert!(wrong_host.starts_with("HTTP/1.1 404"));
        assert!(done.starts_with("HTTP/1.1 302"));
        assert!(done.contains(
            "\r\nLocation: https://ossidev.dk/authorize?result=ok&client_id=ossi-optimizer\r\n"
        ));
        assert!(!done.contains("abc"), "the code must not be sent on");
    }

    #[test]
    fn a_wrong_state_or_an_error_is_refused() {
        for target in [
            "/callback?code=abc&state=other",
            "/callback?error=access_denied&state=s1",
        ] {
            let listener = bind().unwrap();
            let port = listener.port;
            let request = get(target, &format!("127.0.0.1:{port}"));
            let client = std::thread::spawn(move || send(port, &request));
            let result = listener.wait(
                "s1",
                &AtomicBool::new(false),
                Instant::now() + Duration::from_secs(10),
            );
            assert_eq!(result, Wait::Refused);
            let answer = client.join().unwrap();
            assert!(answer.contains(
                "\r\nLocation: https://ossidev.dk/authorize?result=failed&client_id=ossi-optimizer\r\n"
            ));
            assert!(answer.contains("did not complete"));
        }
    }

    #[test]
    fn cancel_and_the_deadline_stop_waiting() {
        let listener = bind().unwrap();
        let far = Instant::now() + Duration::from_secs(10);
        assert_eq!(
            listener.wait("s", &AtomicBool::new(true), far),
            Wait::Cancelled
        );
        assert_eq!(
            listener.wait("s", &AtomicBool::new(false), Instant::now()),
            Wait::TimedOut
        );
    }

    #[test]
    fn percent_decoding_keeps_broken_escapes() {
        assert_eq!(percent_decode("a%2Fb"), "a/b");
        assert_eq!(percent_decode("a+b"), "a b");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }
}
