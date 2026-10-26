//! Authenticator-app codes (RFC 6238 TOTP): SHA-1, 6 digits, 30-second steps, ±1 step of clock
//! skew. These are the parameters every common app (Aegis, Google Authenticator, …) supports;
//! some apps silently fall back to SHA-1 for anything else.
//!
//! **Replay protection is ours:** [`verify`] returns the matched step, and only accepts steps
//! *after* the last one accepted for that factor (RFC 6238 §5.2).

use totp_rs::{Algorithm, Builder, Secret};

pub const DIGITS: u8 = 6;
pub const STEP_SECS: u64 = 30;
pub const SKEW_STEPS: u16 = 1;
/// 160-bit secrets, the RFC 4226 recommendation.
pub const SECRET_LEN: usize = 20;

pub fn new_secret() -> [u8; SECRET_LEN] {
    let mut s = [0u8; SECRET_LEN];
    getrandom::getrandom(&mut s).expect("OS RNG");
    s
}

/// The secret as people type it into an app (RFC 4648 base32, no padding).
pub fn base32(secret: &[u8]) -> String {
    Secret::from(secret.to_vec()).to_base32()
}

fn percent(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Decode a base32 secret as people type it (spaces ignored, any case). `None` if malformed.
pub fn secret_from_base32(s: &str) -> Option<Vec<u8>> {
    let clean: String = s
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase();
    Secret::try_from_base32(clean)
        .ok()
        .map(|sec| sec.as_bytes().to_vec())
}

/// The `otpauth://` URI apps scan from a QR code.
pub fn otpauth_uri(issuer: &str, account: &str, secret: &[u8]) -> String {
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits={DIGITS}&period={STEP_SECS}",
        percent(issuer),
        percent(account),
        base32(secret),
        percent(issuer)
    )
}

/// The step `code` matches at `now` (unix seconds), if it's valid **and** later than
/// `last_used_step`. `None` for a wrong, malformed, expired or replayed code.
pub fn verify(secret: &[u8], code: &str, now: u64, last_used_step: Option<u64>) -> Option<u64> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() != usize::from(DIGITS) || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let totp = Builder::new()
        .with_algorithm(Algorithm::SHA1)
        .with_digits(DIGITS)
        .with_skew(SKEW_STEPS)
        .with_step_duration(STEP_SECS)
        .with_secret(Secret::from(secret.to_vec()))
        .build_noncompliant();
    let step = totp.check(&code, now)?;
    match last_used_step {
        Some(last) if step <= last => None,
        _ => Some(step),
    }
}

/// The code for `now`; only for tests and for showing "this is what your app should say".
pub fn code_at(secret: &[u8], now: u64) -> String {
    Builder::new()
        .with_algorithm(Algorithm::SHA1)
        .with_digits(DIGITS)
        .with_step_duration(STEP_SECS)
        .with_secret(Secret::from(secret.to_vec()))
        .build_noncompliant()
        .generate(now)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238 Appendix B, SHA-1: secret "12345678901234567890", T=59 → 94287082 (8 digits);
    /// the 6-digit code is the last six digits.
    #[test]
    fn rfc_6238_test_vector() {
        let secret = b"12345678901234567890";
        assert_eq!(code_at(secret, 59), "287082");
        assert_eq!(code_at(secret, 1_111_111_109), "081804");
        assert_eq!(code_at(secret, 2_000_000_000), "279037");
    }

    #[test]
    fn accepts_the_skew_window_and_refuses_replays() {
        let s = new_secret();
        let now = 1_800_000_015;
        let code = code_at(&s, now);
        let step = verify(&s, &code, now, None).expect("current code");
        assert_eq!(step, now / STEP_SECS);
        assert_eq!(
            verify(&s, &code, now, Some(step)),
            None,
            "same step twice is a replay"
        );
        assert_eq!(
            verify(&s, &code, now + 30, Some(step)),
            None,
            "still a replay one step later"
        );
        let prev = code_at(&s, now - 30);
        assert!(
            verify(&s, &prev, now, None).is_some(),
            "one step behind is allowed"
        );
        let old = code_at(&s, now - 90);
        assert_eq!(
            verify(&s, &old, now, None),
            None,
            "three steps behind is not"
        );
        assert!(
            verify(&s, &format!("{} {}", &code[..3], &code[3..]), now, None).is_some(),
            "spaces ignored"
        );
        for bad in ["", "12345", "1234567", "abcdef", "12 34 5"] {
            assert_eq!(verify(&s, bad, now, None), None, "{bad:?}");
        }
    }

    #[test]
    fn otpauth_uri_is_well_formed() {
        let u = otpauth_uri("n3xu5", "carol@sso.n3xu5.art", b"12345678901234567890");
        assert_eq!(
            u,
            "otpauth://totp/n3xu5:carol%40sso.n3xu5.art?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=n3xu5&algorithm=SHA1&digits=6&period=30"
        );
    }
}
