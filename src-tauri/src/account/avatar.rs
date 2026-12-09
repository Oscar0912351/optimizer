//! The account's picture (B53). Central gives the address of the picture the
//! account got from Google, GitHub or Discord. Rust fetches it from that CDN
//! only, checks that it is a raster picture and hands the UI a `data:` URL,
//! so the webview itself still reaches nothing (08 §8).

use super::crypto;
use crate::http;

/// The identity CDNs Central's own relay trusts (`src/oauth/OAuthRelay.jsx`).
const HOSTS: [&str; 4] = [
    "lh3.googleusercontent.com",
    "avatars.githubusercontent.com",
    "cdn.discordapp.com",
    "media.discordapp.net",
];

/// Far above a profile picture; a larger answer is refused.
const LIMIT: usize = 512 * 1024;

/// The host and path of an address the app may fetch. Anything with a
/// scheme other than https, a port, a user name or another host is refused.
fn target(url: &str) -> Option<(&'static str, String)> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    let host = HOSTS.iter().find(|h| h.eq_ignore_ascii_case(host))?;
    let tail = tail.split_once('#').map_or(tail, |(before, _)| before);
    if !tail.is_ascii() || tail.bytes().any(|b| b <= b' ' || b == b'\\' || b == 0x7f) {
        return None;
    }
    let path = if tail.starts_with('/') {
        tail.to_owned()
    } else {
        format!("/{tail}")
    };
    Some((host, path))
}

/// What the bytes are, read from the bytes, never from what the server says.
fn mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP".as_slice()) {
        Some("image/webp")
    } else {
        None
    }
}

/// The picture as a `data:` URL for `<img src>`. The error never holds the
/// address, which carries the account's id at the provider.
pub fn fetch(url: &str) -> Result<String, String> {
    let (host, path) = target(url).ok_or("the picture is not on a known identity CDN")?;
    let response = http::get(
        host,
        &path,
        "image/png, image/jpeg, image/webp, image/gif",
        LIMIT,
    )?;
    if response.status != 200 {
        return Err(format!("{host} answered {}", response.status));
    }
    let mime = mime(&response.body).ok_or("the answer is not a PNG, JPEG, GIF or WebP")?;
    Ok(format!(
        "data:{mime};base64,{}",
        crypto::base64(&response.body)
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    /// Reaches the real GitHub CDN; run by hand with `--ignored`.
    #[test]
    #[ignore = "network"]
    fn fetches_a_real_picture_as_a_data_url() {
        let url = fetch("https://avatars.githubusercontent.com/u/221414216?v=4").unwrap();
        assert!(
            url.starts_with("data:image/"),
            "{}",
            &url[..40.min(url.len())]
        );
        assert!(url.len() > 1000);
    }

    #[test]
    fn only_the_identity_cdns_over_https() {
        assert_eq!(
            target("https://lh3.googleusercontent.com/a/ACg8oc=s96-c"),
            Some(("lh3.googleusercontent.com", "/a/ACg8oc=s96-c".into()))
        );
        assert_eq!(
            target("https://avatars.githubusercontent.com/u/123?v=4"),
            Some(("avatars.githubusercontent.com", "/u/123?v=4".into()))
        );
        assert_eq!(
            target("https://cdn.discordapp.com/avatars/1/abc.png#x"),
            Some(("cdn.discordapp.com", "/avatars/1/abc.png".into()))
        );
        assert_eq!(
            target("https://media.discordapp.net?size=64"),
            Some(("media.discordapp.net", "/?size=64".into()))
        );
        for refused in [
            "http://lh3.googleusercontent.com/a/x",
            "https://lh3.googleusercontent.com.evil.example/a/x",
            "https://evil.example/lh3.googleusercontent.com",
            "https://user@lh3.googleusercontent.com/a/x",
            "https://lh3.googleusercontent.com:8443/a/x",
            "https://lh3.googleusercontent.com/a/x y",
            "https://lh3.googleusercontent.com/a/\r\nHost: evil",
            "https://lh3.googleusercontent.com/a/æ",
            "data:image/png;base64,AAAA",
            "",
        ] {
            assert_eq!(target(refused), None, "{refused}");
        }
    }

    #[test]
    fn the_picture_is_known_by_its_first_bytes() {
        assert_eq!(mime(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(mime(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(mime(b"GIF89a..."), Some("image/gif"));
        assert_eq!(mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(mime(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(mime(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"), None);
        assert_eq!(mime(b"<!doctype html>"), None);
        assert_eq!(mime(b""), None);
    }
}
