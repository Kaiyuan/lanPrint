//! End-to-end encryption for the cloud relay.
//!
//! The bridge only relays opaque frames. Both lanPrint instances derive the
//! same 256-bit key from the host access code and a host-specific salt, then
//! seal every relayed request and response with ChaCha20-Poly1305. The bridge
//! can still route and count frames but cannot read print jobs, scans, access
//! codes or session tokens.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::RngCore;
use unicode_normalization::UnicodeNormalization;

/// Length of the derived encryption key.
pub const KEY_LEN: usize = 32;
/// Length of the public KDF salt stored by the host.
pub const SALT_LEN: usize = 16;
/// Length of the random nonce prepended to every sealed message.
pub const NONCE_LEN: usize = 12;

/// Argon2id parameters used when deriving the relay key. They only run when the
/// host access code is set or a client adds a device, so the cost is paid once.
pub const KDF_MEMORY_KIB: u32 = 19_456;
pub const KDF_ITERATIONS: u32 = 2;
pub const KDF_PARALLELISM: u32 = 1;

/// Domain separation tags. Version suffixes allow a future protocol change
/// without reusing nonces under the same key.
const REQUEST_META: &[u8] = b"lanprint/e2e/request/meta/v1";
const REQUEST_CHUNK: &[u8] = b"lanprint/e2e/request/chunk/v1";
const RESPONSE_META: &[u8] = b"lanprint/e2e/response/meta/v1";
const RESPONSE_CHUNK: &[u8] = b"lanprint/e2e/response/chunk/v1";

#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("invalid encryption key")]
    InvalidKey,
    #[error("invalid encryption salt")]
    InvalidSalt,
    #[error("key derivation failed: {0}")]
    Derive(String),
    #[error("message is too short")]
    Truncated,
    #[error("message authentication failed")]
    Decrypt,
    #[error("message could not be encrypted")]
    Encrypt,
}

/// Generate a fresh public KDF salt.
pub fn random_salt() -> [u8; SALT_LEN] {
    let mut salt = [0u8; SALT_LEN];
    rand::thread_rng().fill_bytes(&mut salt);
    salt
}

/// Derive the relay key from the host access code. Both peers normalise the
/// code the same way the password verifier does (NFC, no stray newlines).
pub fn derive_key(password: &str, salt: &[u8]) -> Result<[u8; KEY_LEN], CryptoError> {
    if salt.len() < 8 {
        return Err(CryptoError::InvalidSalt);
    }
    let normalized: String = password.nfc().collect();
    let normalized = normalized.trim();
    let params = Params::new(
        KDF_MEMORY_KIB,
        KDF_ITERATIONS,
        KDF_PARALLELISM,
        Some(KEY_LEN),
    )
    .map_err(|e| CryptoError::Derive(format!("argon2 params: {e}")))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; KEY_LEN];
    argon
        .hash_password_into(normalized.as_bytes(), salt, &mut key)
        .map_err(|e| CryptoError::Derive(format!("argon2: {e}")))?;
    Ok(key)
}

/// Seal `plaintext` with `key`, binding it to `aad`. Returns
/// `nonce || ciphertext || tag`.
pub fn seal(key: &[u8], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if key.len() != KEY_LEN {
        return Err(CryptoError::InvalidKey);
    }
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let mut nonce = [0u8; NONCE_LEN];
    rand::thread_rng().fill_bytes(&mut nonce);
    let sealed = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Encrypt)?;
    let mut out = Vec::with_capacity(NONCE_LEN + sealed.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Open a message produced by [`seal`]. The associated data must be identical
/// on both sides or authentication fails.
pub fn open(key: &[u8], aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if key.len() != KEY_LEN {
        return Err(CryptoError::InvalidKey);
    }
    if sealed.len() <= NONCE_LEN {
        return Err(CryptoError::Truncated);
    }
    let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| CryptoError::Decrypt)
}

fn with_suffix(tag: &[u8], suffix: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(tag.len() + 1 + suffix.len());
    out.extend_from_slice(tag);
    out.push(b'/');
    out.extend_from_slice(suffix);
    out
}

pub fn request_meta_aad(id: u64) -> Vec<u8> {
    with_suffix(REQUEST_META, id.to_string().as_bytes())
}

pub fn request_chunk_aad(id: u64, seq: u32, last: bool) -> Vec<u8> {
    with_suffix(
        REQUEST_CHUNK,
        format!("{id}/{seq}/{}", u8::from(last)).as_bytes(),
    )
}

pub fn response_meta_aad(id: u64) -> Vec<u8> {
    with_suffix(RESPONSE_META, id.to_string().as_bytes())
}

pub fn response_chunk_aad(id: u64, seq: u32, last: bool) -> Vec<u8> {
    with_suffix(
        RESPONSE_CHUNK,
        format!("{id}/{seq}/{}", u8::from(last)).as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_derivation_is_stable() {
        let salt = random_salt();
        let a = derive_key("correct horse", &salt).unwrap();
        let b = derive_key("correct horse", &salt).unwrap();
        assert_eq!(a, b);

        let c = derive_key("correct horses", &salt).unwrap();
        assert_ne!(a, c);

        let other = random_salt();
        assert_ne!(a, derive_key("correct horse", &other).unwrap());
    }

    #[test]
    fn key_derivation_normalises_unicode() {
        let salt = random_salt();
        let nfc = derive_key("Café", &salt).unwrap();
        let nfd = derive_key("Cafe\u{301}", &salt).unwrap();
        assert_eq!(nfc, nfd);
        let trailing = derive_key("Café\r\n", &salt).unwrap();
        assert_eq!(nfc, trailing);
    }

    #[test]
    fn seal_roundtrip() {
        let key = derive_key("secret", &random_salt()).unwrap();
        let aad = request_chunk_aad(42, 3, true);
        let sealed = seal(&key, &aad, b"hello world").unwrap();
        assert_eq!(open(&key, &aad, &sealed).unwrap(), b"hello world");
    }

    #[test]
    fn tampering_fails() {
        let key = derive_key("secret", &random_salt()).unwrap();
        let aad = response_meta_aad(7);
        let mut sealed = seal(&key, &aad, b"payload").unwrap();
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        assert!(open(&key, &aad, &sealed).is_err());
    }

    #[test]
    fn wrong_aad_fails() {
        let key = derive_key("secret", &random_salt()).unwrap();
        let sealed = seal(&key, &request_meta_aad(1), b"payload").unwrap();
        assert!(open(&key, &request_meta_aad(2), &sealed).is_err());
    }

    #[test]
    fn wrong_key_fails() {
        let salt = random_salt();
        let sealed = seal(
            &derive_key("one", &salt).unwrap(),
            &response_chunk_aad(1, 0, true),
            b"payload",
        )
        .unwrap();
        assert!(open(
            &derive_key("two", &salt).unwrap(),
            &response_chunk_aad(1, 0, true),
            &sealed
        )
        .is_err());
    }
}
