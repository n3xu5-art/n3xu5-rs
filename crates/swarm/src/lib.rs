//! What the programs of the swarm add-on share (`docs/design/SWARM.md`): what the owner permits ([`gate`]), where the
//! node keeps its things ([`folder`]), the pass that says "a member" ([`pass`]), and what the devices say to each other
//! ([`wire`]).

pub mod folder;
pub mod gate;
pub mod pass;
#[cfg(feature = "quic")]
pub mod quic;
pub mod wire;

/// The SHA-256 of some bytes, as lowercase hex.
pub fn hash(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex(&sha2::Sha256::digest(bytes))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Only lowercase, so that a name has one form.
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let good = |b| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    if text.len() != 2 * N || !text.bytes().all(good) {
        return None;
    }
    let mut bytes = [0; N];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(bytes)
}
