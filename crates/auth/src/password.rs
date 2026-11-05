//! Password hashing and verification.
//!
//! The reference (`reference/workers/auth/src/index.js:24–55`) stores PBKDF2-HMAC-SHA256
//! hashes as `pbkdf2$<iters>$<base64 salt>$<base64 hash>`. New hashes are Argon2id PHC
//! strings. [`verify`] accepts both so an imported D1 database keeps working, and
//! [`needs_rehash`] tells a caller when a legacy hash should be replaced on next login.
//!
//! Two deliberate deviations from the reference, both in [`verify`]:
//!
//! - The reference *rebuilds* the whole hash string and compares it, so a stored value that
//!   isn't a valid hash (the seed's placeholder `x`, bad base64, `iters` of `0` or `NaN`)
//!   makes it throw and the route answer HTTP 500. Rust returns `false` instead; a bad stored
//!   value is a failed login, not a server error.
//! - The reference will happily run any iteration count it can parse. Rust refuses `iters`
//!   above [`MAX_PBKDF2_ITERS`] (and `0`), returning `false`. Stored hashes are server-written,
//!   so an enormous count only means a tampered DB, and running it would be a denial-of-service
//!   lever.

use argon2::{Algorithm, Argon2, Params, PasswordHash, PasswordHasher, PasswordVerifier, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;
use subtle::ConstantTimeEq;

/// Iteration count for new PBKDF2 hashes, as in the reference's `PBKDF2_ITERS`.
pub const PBKDF2_ITERS: u32 = 100_000;

/// Refuse to verify PBKDF2 hashes above this iteration count (see the module docs).
pub const MAX_PBKDF2_ITERS: u32 = 2_000_000;

const SALT_LEN: usize = 16;
const ARGON2_M_COST: u32 = 19_456;
const ARGON2_T_COST: u32 = 2;
const ARGON2_P_COST: u32 = 1;
const ARGON2_OUTPUT_LEN: usize = 32;

/// Hash a new password with Argon2id (m=19456 KiB, t=2, p=1, 32-byte output, random 16-byte salt).
///
/// The result is a PHC string beginning `$argon2id$v=19$m=19456,t=2,p=1$`.
#[must_use]
pub fn hash(password: &str) -> String {
    let mut salt = [0u8; SALT_LEN];
    getrandom::getrandom(&mut salt).expect("the OS RNG is required to hash passwords");

    let params = Params::new(
        ARGON2_M_COST,
        ARGON2_T_COST,
        ARGON2_P_COST,
        Some(ARGON2_OUTPUT_LEN),
    )
    .expect("the Argon2 parameters above are valid");
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    argon2
        .hash_password_with_salt(password.as_bytes(), &salt)
        .expect("Argon2id hashing with a 16-byte salt cannot fail")
        .to_string()
}

/// Verify a password against a stored hash.
///
/// Never panics: any malformed `stored` value, any unsupported format and any out-of-range
/// PBKDF2 iteration count is simply `false`.
#[must_use]
pub fn verify(password: &str, stored: &str) -> bool {
    if stored.starts_with("pbkdf2$") {
        verify_pbkdf2(password, stored)
    } else if stored.starts_with("$argon2id$") {
        verify_argon2(password, stored)
    } else {
        false
    }
}

/// Whether a stored hash should be replaced on the next successful login.
///
/// True for every legacy `pbkdf2$…` hash, for an Argon2id hash whose memory/iterations/
/// parallelism are below the current parameters, and for anything unparsable.
#[must_use]
pub fn needs_rehash(stored: &str) -> bool {
    if stored.starts_with("pbkdf2$") {
        return true;
    }

    let Ok(parsed) = PasswordHash::new(stored) else {
        return true;
    };
    if parsed.algorithm.as_str() != "argon2id" {
        return true;
    }

    let param = |name: &str| {
        parsed
            .params
            .get_str(name)
            .and_then(|v| v.parse::<u32>().ok())
    };
    match (param("m"), param("t"), param("p")) {
        (Some(m), Some(t), Some(p)) => m < ARGON2_M_COST || t < ARGON2_T_COST || p < ARGON2_P_COST,
        _ => true,
    }
}

fn verify_argon2(password: &str, stored: &str) -> bool {
    Argon2::default()
        .verify_password(password.as_bytes(), stored)
        .is_ok()
}

/// Mirrors the reference: split into `$` fields, take the first four, rebuild what
/// `hashPassword` would produce with the stored salt and iteration count, and compare the
/// complete strings in constant time.
fn verify_pbkdf2(password: &str, stored: &str) -> bool {
    let fields: Vec<&str> = stored.split('$').collect();
    if fields.len() < 4 {
        return false;
    }
    let (prefix, iters, salt_b64, hash_b64) = (fields[0], fields[1], fields[2], fields[3]);

    // The candidate is always built with the `pbkdf2` prefix, so any other prefix cannot match.
    if prefix != "pbkdf2" || hash_b64.is_empty() {
        return false;
    }

    let Some(iters) = js_parse_int(iters) else {
        return false;
    };
    if iters == 0 || iters > i64::from(MAX_PBKDF2_ITERS) {
        return false;
    }
    let Ok(iters) = u32::try_from(iters) else {
        return false;
    };

    let Ok(salt) = STANDARD.decode(salt_b64) else {
        return false;
    };

    let mut derived = [0u8; 32];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), &salt, iters, &mut derived);

    let candidate = format!(
        "pbkdf2${iters}${}${}",
        STANDARD.encode(&salt),
        STANDARD.encode(derived)
    );
    constant_time_eq(candidate.as_bytes(), stored.as_bytes())
}

/// `parseInt` for the leading decimal digits, which is what the reference feeds to
/// `hashPassword`: optional surrounding space, optional sign, then digits until the first
/// non-digit. Returns `None` where JS would get `NaN` or where the value overflows `i64`.
fn js_parse_int(s: &str) -> Option<i64> {
    let t = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, rest) = match t.strip_prefix('+') {
        Some(rest) => (false, rest),
        None => match t.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, t),
        },
    };

    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }

    let value: i64 = digits.parse().ok()?;
    Some(if negative { -value } else { value })
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every byte counts, however long: no truncation, no error value that could ever match
    /// (the failure behind CVE-2026-123158 in OpenSSH on musl, 2026-11-05).
    #[test]
    fn very_long_passwords_work_and_nothing_is_cut_off() {
        for len in [72, 257, 1024, 1_000_000] {
            let long = "x".repeat(len);
            let stored = hash(&long);
            assert!(verify(&long, &stored), "{len}");
            assert!(!verify(&format!("{long}y"), &stored), "{len}");
            assert!(!verify(&long[..len - 1], &stored), "{len}");
        }
    }

    #[test]
    fn any_characters_work() {
        let odd = "pässwörd 🔐 \"quotes\" <tags> \\ 日本語\t";
        assert!(verify(odd, &hash(odd)));
    }

    #[test]
    fn js_parse_int_matches_parseint_prefixes() {
        assert_eq!(js_parse_int("100000"), Some(100_000));
        assert_eq!(js_parse_int("0100000"), Some(100_000));
        assert_eq!(js_parse_int("100000abc"), Some(100_000));
        assert_eq!(js_parse_int("+100000"), Some(100_000));
        assert_eq!(js_parse_int("  100000"), Some(100_000));
        assert_eq!(js_parse_int("-100000"), Some(-100_000));
        assert_eq!(js_parse_int(""), None);
        assert_eq!(js_parse_int("abc"), None);
        assert_eq!(js_parse_int("+"), None);
    }
}
