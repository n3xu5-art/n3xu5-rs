//! Small helpers shared across the web crate (RS-103): one home for each repeated shape.

use axum::http::header::{CONTENT_TYPE, LOCATION};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::error::AppError;

/// Base64url without padding, as JWTs, PKCE challenges and tokens use it.
pub fn b64u(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Base64url without padding, decoded.
pub fn unb64u(s: &str) -> Result<Vec<u8>, base64::DecodeError> {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s)
}

/// Whether a request body declares a form content type (urlencoded or multipart).
pub fn is_form(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            ct.contains("application/x-www-form-urlencoded") || ct.contains("multipart/form-data")
        })
}

/// A JSON reply from a body that's already serialised.
pub fn json(status: StatusCode, body: String) -> Response {
    (status, [(CONTENT_TYPE, "application/json")], body).into_response()
}

/// A `303 See Other` to `location`, or a 500 if it isn't a header value.
pub fn see_other(location: &str) -> Response {
    match HeaderValue::from_str(location) {
        Ok(l) => (StatusCode::SEE_OTHER, [(LOCATION, l)]).into_response(),
        Err(_) => AppError::Internal("unencodable location".into()).into_response(),
    }
}

/// Seconds since the Unix epoch, `0` if the clock is before it.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Every query-string pair, decoded, in order.
pub fn query_pairs(uri: &axum::http::Uri) -> Vec<(String, String)> {
    url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
        .into_owned()
        .collect()
}

/// Every form-body pair, decoded, in order.
pub fn form_pairs(body: &[u8]) -> Vec<(String, String)> {
    url::form_urlencoded::parse(body).into_owned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64u_matches_the_known_strings() {
        assert_eq!(b64u(b""), "");
        assert_eq!(b64u(&[0xff]), "_w");
        assert_eq!(b64u(&[0xff, 0xfe]), "__4");
        assert_eq!(b64u(&[0xff, 0xfe, 0xfd]), "__79");
    }

    #[test]
    fn is_form_accepts_the_form_content_types() {
        let form = |ct: &str| {
            let mut h = HeaderMap::new();
            h.insert(CONTENT_TYPE, HeaderValue::from_str(ct).unwrap());
            h
        };
        assert!(is_form(&form("application/x-www-form-urlencoded")));
        assert!(is_form(&form(
            "application/x-www-form-urlencoded; charset=UTF-8"
        )));
        assert!(is_form(&form("multipart/form-data; boundary=abc")));
        assert!(!is_form(&form("application/json")));
    }

    #[test]
    fn see_other_is_a_303_with_a_location() {
        let res = see_other("/settings?saved=1");
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(res.headers()[LOCATION], "/settings?saved=1");
        assert_eq!(
            see_other("/a\nb").status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[test]
    fn query_and_form_pairs_decode_in_order() {
        let uri: axum::http::Uri = "/x?a=1&b=two+words&a=2".parse().unwrap();
        assert_eq!(
            query_pairs(&uri),
            vec![
                ("a".to_string(), "1".to_string()),
                ("b".to_string(), "two words".to_string()),
                ("a".to_string(), "2".to_string()),
            ]
        );
        assert!(query_pairs(&"/x".parse().unwrap()).is_empty());
        assert_eq!(
            form_pairs(b"a=1&b=two+words&a=2"),
            vec![
                ("a".to_string(), "1".to_string()),
                ("b".to_string(), "two words".to_string()),
                ("a".to_string(), "2".to_string()),
            ]
        );
    }
}

/// A count with thousands separated by commas: `20000` reads "20,000".
pub fn thousands(n: impl std::fmt::Display) -> String {
    let digits = n.to_string();
    let (sign, digits) = digits
        .strip_prefix('-')
        .map_or(("", digits.as_str()), |d| ("-", d));
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{sign}{out}")
}

#[cfg(test)]
mod thousands_tests {
    #[test]
    fn groups_by_three() {
        assert_eq!(super::thousands(20_000), "20,000");
        assert_eq!(super::thousands(120), "120");
        assert_eq!(super::thousands(1_000_000), "1,000,000");
        assert_eq!(super::thousands(-4_500), "-4,500");
    }
}

/// A byte count in binary units, as the limits are written: "256 KiB", "100 MiB", "1 GiB".
/// Whole units where they divide evenly, else one decimal.
pub fn binary_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["bytes", "KiB", "MiB", "GiB"];
    let mut unit = 0;
    let mut whole = bytes;
    while unit < 3 && whole >= 1024 && whole.is_multiple_of(1024) {
        whole /= 1024;
        unit += 1;
    }
    if unit == 0 && bytes >= 1024 {
        let mut v = bytes as f64;
        let mut u = 0;
        while u < 3 && v >= 1024.0 {
            v /= 1024.0;
            u += 1;
        }
        return format!("{v:.1} {}", UNITS[u]);
    }
    format!("{whole} {}", UNITS[unit])
}

#[cfg(test)]
mod binary_size_tests {
    #[test]
    fn whole_units_where_they_divide() {
        assert_eq!(super::binary_size(256 * 1024), "256 KiB");
        assert_eq!(super::binary_size(100 * 1024 * 1024), "100 MiB");
        assert_eq!(super::binary_size(1 << 30), "1 GiB");
        assert_eq!(super::binary_size(500), "500 bytes");
        assert_eq!(super::binary_size(1536), "1.5 KiB");
    }
}
