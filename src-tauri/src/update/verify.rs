//! What makes an update genuine: SHA-256 of the installer and an ed25519
//! signature over the build id and that hash, made with the private key on
//! Oscar's machine (`scripts/generate-update-key.mjs`). The key is never on
//! GitHub, so whoever controls the release can still not sign a file.

use ed25519_dalek::{Signature, VerifyingKey};

use super::{ReleaseManifest, UpdateError};
use crate::account::crypto;

/// The public half of the update key (hex), embedded at compile time. If the
/// private key is lost, installed copies can never update again.
pub const UPDATE_PUBLIC_KEY_HEX: &str =
    "f4af1ec8e7a200212e7724b802bbdf0448107a8e735b5a0ce204b4c4fae1a456";

/// The signed message. Binding the build id to the hash stops an old,
/// genuinely signed installer being served as a newer build (rollback).
/// `scripts/build-release.mjs` signs exactly this.
pub fn signed_message(build_id: i64, sha256: &str) -> Vec<u8> {
    format!("ossi-optimizer-update-v1\n{build_id}\n{sha256}\n").into_bytes()
}

fn hex32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn verify_with(key_hex: &str, message: &[u8], signature_b64: &str) -> bool {
    let Some(key) = hex32(key_hex).and_then(|bytes| VerifyingKey::from_bytes(&bytes).ok()) else {
        log::error!("update: the embedded update key is not an ed25519 key");
        return false;
    };
    let Some(signature) = crypto::base64_decode(signature_b64.trim())
        .and_then(|bytes| Signature::from_slice(&bytes).ok())
    else {
        return false;
    };
    key.verify_strict(message, &signature).is_ok()
}

pub fn sha256_hex(bytes: &[u8]) -> Result<String, UpdateError> {
    let digest = crypto::sha256(bytes).map_err(|message| UpdateError::Local { message })?;
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Both must hold: the hash (transport) and the signature (genuine).
pub fn verify_installer(bytes: &[u8], manifest: &ReleaseManifest) -> Result<(), UpdateError> {
    let digest = sha256_hex(bytes)?;
    if !digest.eq_ignore_ascii_case(manifest.sha256.trim()) {
        log::warn!(
            "update: SHA-256 mismatch for build {}: expected {}, got {digest}",
            manifest.build_id,
            manifest.sha256
        );
        return Err(UpdateError::Integrity);
    }
    let message = signed_message(manifest.build_id, &digest);
    if !verify_with(UPDATE_PUBLIC_KEY_HEX, &message, &manifest.signature) {
        log::warn!(
            "update: the signature of build {} does not verify",
            manifest.build_id
        );
        return Err(UpdateError::NotGenuine);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made with node:crypto and a throwaway key over the same message
    // `signed_message` builds, as `scripts/build-release.mjs` signs it. If
    // Node and Rust ever disagree on the format, this fails before a release.
    const VECTOR_PUB: &str = "7f44e9a375ee597caeeb056127257ae616d5909c34cc44ee9ab58778174405c3";
    const VECTOR_SIG: &str =
        "TapR7IvHeKtvt3fqqTJS5zFAO4ivWAPd2CNDtxctvxWeh5UXaCCbFAHiteHpKLWlSfGQWqCEZZwr/6AiGcVBAw==";

    fn vector_message() -> Vec<u8> {
        signed_message(1_732_483_200, &"a".repeat(64))
    }

    #[test]
    fn a_node_signature_verifies_in_rust() {
        assert!(verify_with(VECTOR_PUB, &vector_message(), VECTOR_SIG));
    }

    #[test]
    fn a_changed_message_or_another_key_fails() {
        let mut message = vector_message();
        message[0] ^= 0xff;
        assert!(!verify_with(VECTOR_PUB, &message, VECTOR_SIG));
        assert!(!verify_with(
            UPDATE_PUBLIC_KEY_HEX,
            &vector_message(),
            VECTOR_SIG
        ));
    }

    #[test]
    fn a_broken_signature_fails() {
        for bad in ["", "not base64!!!", "aGVsbG8="] {
            assert!(!verify_with(VECTOR_PUB, &vector_message(), bad), "{bad}");
        }
    }

    #[test]
    fn the_embedded_key_is_a_key() {
        assert!(hex32(UPDATE_PUBLIC_KEY_HEX)
            .and_then(|bytes| VerifyingKey::from_bytes(&bytes).ok())
            .is_some());
        assert!(hex32("abcd").is_none());
        assert!(hex32(&"zz".repeat(32)).is_none());
    }

    // Signed with the real private key over harmless bytes. It cannot be
    // misused: the signature binds to the hash of exactly these bytes.
    const REAL_BYTES: &[u8] = b"ossi-optimizer fake installer bytes for test";
    const REAL_SHA256: &str = "2f5cdc31fe02bce0c33ebdc75dc040108d0b8aa86a1d26cc74c2cd28c64393fe";
    const REAL_BUILD: i64 = 9_999_999_999;
    const REAL_SIG: &str =
        "3eJF+DBXWO5XeQ34h6mtfv/5gTX6AlG/wksXku1AEWs7KakmMZAA38ykFViDidealTup4apFgF8fJ/1KLQWxBw==";

    fn real_manifest() -> ReleaseManifest {
        ReleaseManifest {
            version: "0.1.0".into(),
            build_id: REAL_BUILD,
            url: "https://github.com/Oscar0912351/optimizer/releases/download/x/setup.exe".into(),
            sha256: REAL_SHA256.into(),
            signature: REAL_SIG.into(),
            size: REAL_BYTES.len() as u64,
            releases: Vec::new(),
        }
    }

    #[test]
    fn a_genuine_installer_passes() {
        assert!(verify_installer(REAL_BYTES, &real_manifest()).is_ok());
    }

    #[test]
    fn changed_bytes_fail_on_the_hash() {
        let mut bytes = REAL_BYTES.to_vec();
        bytes[0] ^= 0xff;
        assert!(matches!(
            verify_installer(&bytes, &real_manifest()),
            Err(UpdateError::Integrity)
        ));
    }

    #[test]
    fn a_rolled_back_build_id_fails() {
        let mut manifest = real_manifest();
        manifest.build_id += 1;
        assert!(matches!(
            verify_installer(REAL_BYTES, &manifest),
            Err(UpdateError::NotGenuine)
        ));
    }

    #[test]
    fn an_unsigned_manifest_fails() {
        let mut manifest = real_manifest();
        manifest.signature.clear();
        assert!(matches!(
            verify_installer(REAL_BYTES, &manifest),
            Err(UpdateError::NotGenuine)
        ));
    }
}
