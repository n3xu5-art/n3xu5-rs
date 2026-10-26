//! Recovery codes: shown once, stored only as hashes, each usable once.
//!
//! Each code is 16 characters from an unambiguous alphabet (no 0/O, 1/I/L), 80 bits of
//! entropy, written `xxxx-xxxx-xxxx-xxxx`. At 80 bits a plain SHA-256 is enough: guessing one
//! offline from a stolen hash is out of reach, and the codes stay valid if the instance key
//! is ever rotated (they aren't sealed with it).

use sha2::{Digest, Sha256};

/// Crockford-style base32 without I, L, O, U: 32 symbols, 5 bits each.
const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
pub const COUNT: usize = 10;
const CHARS: usize = 16;

/// A fresh set of [`COUNT`] codes, formatted for display.
pub fn generate() -> Vec<String> {
    (0..COUNT).map(|_| one()).collect()
}

fn one() -> String {
    let mut bytes = [0u8; CHARS];
    getrandom::getrandom(&mut bytes).expect("OS RNG");
    let raw: String = bytes
        .iter()
        .map(|b| char::from(ALPHABET[usize::from(b & 31)]))
        .collect();
    raw.as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).expect("ascii"))
        .collect::<Vec<_>>()
        .join("-")
}

/// Normalise what a person typed: lowercase, separators and spaces dropped, and the
/// letters people mistype for digits mapped (`o`→`0`, `i`/`l`→`1`) since those letters never occur.
pub fn normalize(input: &str) -> String {
    input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_lowercase() {
            'o' => '0',
            'i' | 'l' => '1',
            other => other,
        })
        .collect()
}

/// The stored form: lowercase hex SHA-256 of the normalised code.
pub fn hash(code: &str) -> String {
    let d = Sha256::digest(normalize(code).as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_well_formed_and_distinct() {
        let codes = generate();
        assert_eq!(codes.len(), COUNT);
        for c in &codes {
            assert_eq!(c.len(), 19, "{c}");
            assert_eq!(c.matches('-').count(), 3);
            assert!(normalize(c).bytes().all(|b| ALPHABET.contains(&b)), "{c}");
        }
        let unique: std::collections::BTreeSet<_> = codes.iter().collect();
        assert_eq!(unique.len(), COUNT);
    }

    #[test]
    fn typing_variations_hash_the_same() {
        let c = "ab0c-d1ef-g2hj-k3mn";
        let h = hash(c);
        for typed in [
            "AB0C-D1EF-G2HJ-K3MN",
            "ab0cd1efg2hjk3mn",
            " ab0c d1ef g2hj k3mn ",
            "abOc-dlef-g2hj-k3mn",
        ] {
            assert_eq!(hash(typed), h, "{typed:?}");
        }
        assert_ne!(hash("ab0c-d1ef-g2hj-k3mp"), h);
        assert_eq!(h.len(), 64);
    }
}
