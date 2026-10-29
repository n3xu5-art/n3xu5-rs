//! JavaScript's number formatting, for pages and JSON that must match the reference byte for byte.
//! Rust's own formatting differs in two places that show up on real pages: `toFixed` rounds an
//! exact tie up (Rust rounds it to even), and `Number#toString` switches to exponent notation
//! outside `1e-7 < |x| < 1e21` (Rust never does).

/// `x.toFixed(digits)` for finite `x` below 1e21 (ECMA-262 §21.1.3.3): the exact decimal value
/// of the double, rounded half up.
pub fn to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return number_to_string(x);
    }
    if x < 0.0 {
        return format!("-{}", to_fixed(-x, digits));
    }
    // Every finite double has a finite decimal expansion; 1100 places holds any of them.
    let exact = format!("{x:.1100}");
    let (int_part, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut kept: Vec<u8> = int_part.bytes().chain(frac.bytes().take(digits)).collect();
    if frac.as_bytes().get(digits).is_some_and(|d| *d >= b'5') {
        // Round half up: carry through the kept digits.
        let mut i = kept.len();
        loop {
            if i == 0 {
                kept.insert(0, b'1');
                break;
            }
            i -= 1;
            if kept[i] == b'9' {
                kept[i] = b'0';
            } else {
                kept[i] += 1;
                break;
            }
        }
    }
    let split = kept.len() - digits;
    let (i, f) = kept.split_at(split);
    let i = std::str::from_utf8(i).expect("ascii digits");
    let f = std::str::from_utf8(f).expect("ascii digits");
    if digits == 0 {
        i.to_string()
    } else {
        format!("{i}.{f}")
    }
}

/// `String(x)` / `JSON.stringify(x)` for a number (ECMA-262 Number::toString): the shortest
/// round-tripping digits, in exponent form when the exponent is ≥ 21 or ≤ -7.
pub fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x < 0.0 {
        return format!("-{}", number_to_string(-x));
    }
    // Rust's `{:e}` gives the shortest round-trip digits: "1.5e-3", "5e1".
    let sci = format!("{x:e}");
    let (mantissa, exp) = sci.split_once('e').expect("{:e} has an exponent");
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let k = digits.len() as i64;
    let n = exp.parse::<i64>().expect("integer exponent") + 1;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let sign = if e < 0 { '-' } else { '+' };
        if k == 1 {
            format!("{digits}e{sign}{}", e.abs())
        } else {
            format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], e.abs())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected values are what node prints for the same expressions.
    #[test]
    fn to_fixed_matches_javascript() {
        let cases = [
            (12.5, 2, "12.50"),
            (0.125, 2, "0.13"), // exact tie: JS rounds up, Rust's {:.2} gives 0.12
            (0.375, 2, "0.38"),
            (1.005, 2, "1.00"), // 1.005 is really 1.00499999…
            (2.675, 2, "2.67"),
            (19.99, 2, "19.99"),
            (999.995, 2, "1000.00"),
            (0.0, 2, "0.00"),
            (-3.0, 2, "-3.00"),
            (0.0015, 8, "0.00150000"),
            (9.995, 0, "10"),
        ];
        for (x, d, want) in cases {
            assert_eq!(to_fixed(x, d), want, "({x}).toFixed({d})");
        }
    }

    #[test]
    fn number_to_string_matches_javascript() {
        let cases = [
            (50.0, "50"),
            (12.5, "12.5"),
            (0.0015, "0.0015"),
            (0.000001, "0.000001"),
            (0.0000001, "1e-7"),
            (0.00000123, "0.00000123"),
            (1.5e-7, "1.5e-7"),
            (1e21, "1e+21"),
            (1.23e22, "1.23e+22"),
            (123456789012345680000.0, "123456789012345680000"),
            (-2.5, "-2.5"),
            (0.1 + 0.2, "0.30000000000000004"),
        ];
        for (x, want) in cases {
            assert_eq!(number_to_string(x), want, "String({x})");
        }
    }
}
