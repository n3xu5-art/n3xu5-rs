//! The pass that says "a member", and not which one (`docs/design/PODCASTS.md` §8): the same for all members, good on
//! its day and the next one. n3xu5d makes it, and the meeting point examines it with the same secret.

use hmac::{Hmac, KeyInit as _, Mac as _};
use sha2::Sha256;
use subtle::ConstantTimeEq as _;

const DAY: i64 = 86_400;

fn of_day(secret: &[u8], day: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC takes a key of any length");
    mac.update(format!("n3xu5 member pass {day}").as_bytes());
    format!("{day}.{}", crate::hex(&mac.finalize().into_bytes()))
}

pub fn make(secret: &[u8], now: i64) -> String {
    of_day(secret, now.div_euclid(DAY))
}

pub fn is_good(secret: &[u8], pass: &str, now: i64) -> bool {
    let today = now.div_euclid(DAY);
    [today, today - 1]
        .iter()
        .any(|&day| of_day(secret, day).as_bytes().ct_eq(pass.as_bytes()).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_is_good_for_two_days_and_only_with_its_secret() {
        let (secret, now) = (
            b"a secret of 32 bytes, for a test".as_slice(),
            20_000 * DAY + 5,
        );
        let pass = make(secret, now);
        assert_eq!(pass, make(secret, now + 3600), "the same for all members");
        assert!(is_good(secret, &pass, now) && is_good(secret, &pass, now + DAY));
        assert!(!is_good(secret, &pass, now + 2 * DAY));
        assert!(!is_good(secret, &pass, now - DAY), "not from tomorrow");
        assert!(!is_good(b"another", &pass, now));
        let other_day = pass.replacen("20000", "20001", 1);
        for bad in ["", "20000.", "20000.00", other_day.as_str()] {
            assert!(!is_good(secret, bad, now), "{bad}");
        }
    }
}
