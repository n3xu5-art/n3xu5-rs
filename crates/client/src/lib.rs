//! What a member's own device does with their keys (`docs/design/CLIENT-AND-TOOLS.md`): the
//! Rust twin of `static/js/udk.mjs`. No IO and no UI, so the `n3x` client, the desktop app, the
//! Android app and the browser's WebAssembly can all share it. Must build for wasm32.
//!
//! The user data key (UDK) is 32 random bytes. The server only holds it wrapped, under keys
//! stretched from what the member knows. `tests/browser_vectors.rs` holds this code to what the
//! browser made, so a key set up in either opens in the other.
//!
//! Everything a blob needs travels with it: `IV (12 bytes) || AES-256-GCM(key, plaintext)`.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hkdf::Hkdf;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization as _;

const IV_LEN: usize = 12;
/// Far above anything `udk.mjs` writes (64 MiB). The parameters come from the server, and a
/// hostile one shouldn't be able to make a device allocate without limit.
const MAX_KDF_KIB: u32 = 1024 * 1024;
const MAX_KDF_TIME: u32 = 64;
const MAX_KDF_LANES: u32 = 16;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ClientError {
    /// Kept vague on purpose: which step failed says nothing a member can use.
    #[error("that didn't open your keys")]
    NotOpened,
    #[error("the key settings can't be read")]
    BadSettings,
}

/// The Argon2id settings stored beside a wrapped key.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Kdf {
    pub alg: String,
    pub t: u32,
    pub m: u32,
    pub p: u32,
    pub salt: String,
    /// `2`: the wrapper is under the unlock half of the password split, not the stretched
    /// password itself.
    #[serde(default)]
    pub v: Option<u32>,
}

/// What the password split sends the server instead of a password.
pub const AUTH_PREFIX: &str = "n3xu5-auth-v1:";
/// The settings the split uses (`KDF_DEFAULT` in `udk.mjs`).
pub const SPLIT_KIB: u32 = 65_536;
pub const SPLIT_TIME: u32 = 3;
pub const SPLIT_LANES: u32 = 1;

/// A password's two halves (`docs/design/PASSWORD-SPLIT.md`).
pub struct Split {
    /// Goes to the server, which hashes it again.
    pub auth: String,
    /// Stays here, and wraps the UDK.
    pub unlock: [u8; 32],
}

/// Split a password. The server can't work out `unlock` from `auth`.
pub fn split_password(password: &str, salt_b64: &str) -> Result<Split, ClientError> {
    let kdf = Kdf {
        alg: "argon2id".into(),
        t: SPLIT_TIME,
        m: SPLIT_KIB,
        p: SPLIT_LANES,
        salt: salt_b64.into(),
        v: Some(2),
    };
    split_with(password, &kdf)
}

fn split_with(password: &str, kdf: &Kdf) -> Result<Split, ClientError> {
    let master = stretch(&normalize_password(password), kdf)?;
    let hk = Hkdf::<Sha256>::new(None, &master);
    let (mut auth, mut unlock) = ([0u8; 32], [0u8; 32]);
    hk.expand(b"n3xu5 auth v1", &mut auth)
        .and_then(|()| hk.expand(b"n3xu5 unlock v1", &mut unlock))
        .map_err(|_| ClientError::BadSettings)?;
    let mut text = String::from(AUTH_PREFIX);
    for b in auth {
        text.push_str(&format!("{b:02x}"));
    }
    Ok(Split { auth: text, unlock })
}

/// What `GET /api/account/keyless` returns, as far as unlocking goes.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct KeyInfo {
    pub kdf: Option<Kdf>,
    pub udk_pass_wrapped: Option<String>,
    pub recovery_kdf: Option<Kdf>,
    pub udk_recovery_wrapped: Option<String>,
    pub login_kdf: Option<Kdf>,
    pub udk_login_wrapped: Option<String>,
    /// The password has changed since `udk_login_wrapped` was made, so the old one opens it.
    #[serde(default)]
    pub login_stale: bool,
    pub data_privkey_wrapped: Option<String>,
}

/// `normPass`: a diceware phrase however it was typed.
pub fn normalize_phrase(phrase: &str) -> String {
    let folded: String = phrase.nfkc().collect();
    let mut out = String::new();
    let mut gap = false;
    for c in js_trim(&folded).to_lowercase().chars() {
        if c == '-' || is_js_space(c) {
            gap = true;
        } else {
            if gap {
                out.push('-');
            }
            gap = false;
            out.push(c);
        }
    }
    if gap {
        out.push('-');
    }
    out
}

/// A sign-in password is kept as typed: folding it would throw away what makes it strong.
pub fn normalize_password(password: &str) -> String {
    password.nfkc().collect()
}

/// JavaScript's `\s` and `trim()`, which differ from Rust's `char::is_whitespace` on U+FEFF
/// and U+0085.
fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// Stretch already-normalised text into a 32-byte key.
fn stretch(text: &str, kdf: &Kdf) -> Result<[u8; 32], ClientError> {
    let sane = kdf.alg == "argon2id"
        && (1..=MAX_KDF_TIME).contains(&kdf.t)
        && kdf.m <= MAX_KDF_KIB
        && (1..=MAX_KDF_LANES).contains(&kdf.p);
    if !sane {
        return Err(ClientError::BadSettings);
    }
    let salt = STANDARD
        .decode(&kdf.salt)
        .map_err(|_| ClientError::BadSettings)?;
    let params =
        Params::new(kdf.m, kdf.t, kdf.p, Some(32)).map_err(|_| ClientError::BadSettings)?;
    let mut out = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(text.as_bytes(), &salt, &mut out)
        .map_err(|_| ClientError::BadSettings)?;
    Ok(out)
}

/// `decryptBlob`.
pub fn open_blob(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, ClientError> {
    open_as(key, b"", blob)
}

/// Open what [`seal_as`] sealed as the same thing.
pub fn open_as(key: &[u8; 32], what: &[u8], blob: &[u8]) -> Result<Vec<u8>, ClientError> {
    if blob.len() < IV_LEN {
        return Err(ClientError::NotOpened);
    }
    let (iv, body) = blob.split_at(IV_LEN);
    let iv: [u8; IV_LEN] = iv.try_into().map_err(|_| ClientError::NotOpened)?;
    Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key))
        .decrypt(
            &Nonce::from(iv),
            Payload {
                msg: body,
                aad: what,
            },
        )
        .map_err(|_| ClientError::NotOpened)
}

/// `encryptBlob`.
pub fn seal_blob(key: &[u8; 32], plain: &[u8]) -> Result<Vec<u8>, ClientError> {
    seal_as(key, b"", plain)
}

/// The same seal, with what the thing is in it (AES-GCM's additional data), so that it doesn't open
/// as anything else under the same key.
pub fn seal_as(key: &[u8; 32], what: &[u8], plain: &[u8]) -> Result<Vec<u8>, ClientError> {
    let mut iv = [0u8; IV_LEN];
    getrandom::getrandom(&mut iv).expect("the OS random number generator is required");
    let body = Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key))
        .encrypt(
            &Nonce::from(iv),
            Payload {
                msg: plain,
                aad: what,
            },
        )
        .map_err(|_| ClientError::NotOpened)?;
    let mut out = iv.to_vec();
    out.extend_from_slice(&body);
    Ok(out)
}

fn unwrap_udk(text: &str, kdf: &Kdf, wrapped: &str) -> Result<[u8; 32], ClientError> {
    let blob = STANDARD
        .decode(wrapped)
        .map_err(|_| ClientError::BadSettings)?;
    open_blob(&stretch(text, kdf)?, &blob)?
        .try_into()
        .map_err(|_| ClientError::NotOpened)
}

/// `unlockWithAnything`: whatever a new device was given, in the browser's order. A twelve-word
/// phrase tries the recovery wrapper first, then the password, then a chosen passphrase.
pub fn unlock(typed: &str, info: &KeyInfo) -> Result<[u8; 32], ClientError> {
    let phrase = normalize_phrase(typed);
    let mut tries: Vec<(String, &Kdf, &String)> = Vec::new();
    if let (Some(k), Some(w)) = (&info.recovery_kdf, &info.udk_recovery_wrapped)
        && phrase.split('-').count() == 12
    {
        tries.push((phrase.clone(), k, w));
    }
    let recovery_first = tries.len();
    if let (Some(k), Some(w)) = (&info.login_kdf, &info.udk_login_wrapped)
        && k.v != Some(2)
    {
        tries.push((normalize_password(typed), k, w));
    }
    if let (Some(k), Some(w)) = (&info.kdf, &info.udk_pass_wrapped) {
        tries.push((phrase, k, w));
    }
    let mut last = ClientError::NotOpened;
    for (text, kdf, wrapped) in tries.drain(..recovery_first) {
        match unwrap_udk(&text, kdf, wrapped) {
            Ok(udk) => return Ok(udk),
            Err(e) => last = e,
        }
    }
    if let (Some(k), Some(w)) = (&info.login_kdf, &info.udk_login_wrapped)
        && k.v == Some(2)
    {
        match unwrap_split(typed, k, w) {
            Ok(udk) => return Ok(udk),
            Err(e) => last = e,
        }
    }
    for (text, kdf, wrapped) in tries {
        match unwrap_udk(&text, kdf, wrapped) {
            Ok(udk) => return Ok(udk),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn unwrap_split(password: &str, kdf: &Kdf, wrapped: &str) -> Result<[u8; 32], ClientError> {
    let blob = STANDARD
        .decode(wrapped)
        .map_err(|_| ClientError::BadSettings)?;
    open_blob(&split_with(password, kdf)?.unlock, &blob)?
        .try_into()
        .map_err(|_| ClientError::NotOpened)
}

/// The armored data private key, which mail is decrypted with.
pub fn data_private_key(udk: &[u8; 32], info: &KeyInfo) -> Result<String, ClientError> {
    let wrapped = info
        .data_privkey_wrapped
        .as_ref()
        .ok_or(ClientError::BadSettings)?;
    let blob = STANDARD
        .decode(wrapped)
        .map_err(|_| ClientError::BadSettings)?;
    String::from_utf8(open_blob(udk, &blob)?).map_err(|_| ClientError::NotOpened)
}

/// `verifier`: proof of holding the UDK, which the server asks for before its wrappers change.
pub fn verifier(udk: &[u8; 32]) -> String {
    let mut h = Sha256::new();
    h.update(b"n3xu5 udk verifier v1");
    h.update(udk);
    STANDARD.encode(h.finalize())
}
