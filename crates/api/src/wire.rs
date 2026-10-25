//! Wire conventions shared by every JSON endpoint.
//!
//! Success bodies are `{"ok": true, ...}` or a bare object/array; failures are
//! `{"error": "..."}` with the HTTP status carrying the class (400/401/403/404/409/413/415/429).

use serde::{Deserialize, Serialize};

/// Every failure body: `{"error": "..."}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}

/// OAuth/OIDC failure body (RFC 6749 §5.2), used only under `/oidc/*`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthError {
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_description: Option<String>,
}

/// `{"ok": true}` and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ack {
    pub ok: bool,
}

impl Ack {
    pub const OK: Ack = Ack { ok: true };
}

/// A body that is either `{"error": ...}` or a success.
///
/// **Parity quirk:** some reference handlers return `json(await core(...))` where the core
/// reports failure as an `{error}` object, so the client gets **HTTP 200 with an error body**
/// (key rotation, page save/delete). Endpoints whose response type is `Reply<T>` have that
/// behaviour; a faithful port keeps it until the scenarios say otherwise.
///
/// `Err` is tried first, so a success type with all-optional fields can't swallow an error body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Reply<T> {
    Err(ApiError),
    Ok(T),
}

/// Request bodies that are empty, or a JSON body the handler ignores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Empty {}

/// Deserializers that accept what the reference's `body()` accepts: a form value (always a
/// string) or a JSON value, coerced the way the JS handler coerces it. Use with
/// `#[serde(default, deserialize_with = "lenient::…")]`.
///
/// These never fail on a wrong-looking value. They coerce or yield `None`, because the JS does
/// the same and validation happens in the handler with the reference's own error messages.
pub mod lenient {
    use serde::Deserializer;
    use serde::de::{self, Visitor};
    use std::fmt;

    struct Lenient;

    /// Normalised scalar seen on the wire.
    enum Scalar {
        Null,
        Bool(bool),
        Int(i64),
        Float(f64),
        Str(String),
    }

    impl<'de> Visitor<'de> for Lenient {
        type Value = Scalar;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a string, number, boolean or null")
        }
        fn visit_unit<E: de::Error>(self) -> Result<Scalar, E> {
            Ok(Scalar::Null)
        }
        fn visit_none<E: de::Error>(self) -> Result<Scalar, E> {
            Ok(Scalar::Null)
        }
        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Scalar, D::Error> {
            d.deserialize_any(Lenient)
        }
        fn visit_bool<E: de::Error>(self, v: bool) -> Result<Scalar, E> {
            Ok(Scalar::Bool(v))
        }
        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Scalar, E> {
            Ok(Scalar::Int(v))
        }
        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Scalar, E> {
            Ok(i64::try_from(v).map_or(Scalar::Float(v as f64), Scalar::Int))
        }
        fn visit_f64<E: de::Error>(self, v: f64) -> Result<Scalar, E> {
            Ok(Scalar::Float(v))
        }
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Scalar, E> {
            Ok(Scalar::Str(v.to_string()))
        }
        fn visit_string<E: de::Error>(self, v: String) -> Result<Scalar, E> {
            Ok(Scalar::Str(v))
        }
    }

    /// Integer from a number or a numeric string (ids, `ttl_days`, `parent_id`, …). Empty
    /// string, null or non-numeric → `None`. A float with no fractional part counts.
    pub fn int<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
        Ok(match d.deserialize_any(Lenient)? {
            Scalar::Int(i) => Some(i),
            Scalar::Float(f) if f.fract() == 0.0 && f.is_finite() => Some(f as i64),
            Scalar::Str(s) => s.trim().parse().ok(),
            _ => None,
        })
    }

    /// Float from a number or a numeric string, like `parseFloat` (`amount_usd`, …).
    pub fn float<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
        Ok(match d.deserialize_any(Lenient)? {
            Scalar::Int(i) => Some(i as f64),
            Scalar::Float(f) => Some(f),
            Scalar::Str(s) => s.trim().parse().ok().filter(|f: &f64| f.is_finite()),
            _ => None,
        })
    }

    /// JavaScript truthiness (`!!x`): `false`, `0`, `""` and null are false; anything else,
    /// including the string `"0"`, is true. That's the reference's `!!oidc`.
    pub fn truthy<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
        Ok(match d.deserialize_any(Lenient)? {
            Scalar::Null => false,
            Scalar::Bool(b) => b,
            Scalar::Int(i) => i != 0,
            Scalar::Float(f) => f != 0.0 && !f.is_nan(),
            Scalar::Str(s) => !s.is_empty(),
        })
    }

    /// String from a string or a number (a number is stringified); null → `None`.
    pub fn string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
        Ok(match d.deserialize_any(Lenient)? {
            Scalar::Str(s) => Some(s),
            Scalar::Int(i) => Some(i.to_string()),
            Scalar::Float(f) => Some(f.to_string()),
            Scalar::Bool(b) => Some(b.to_string()),
            Scalar::Null => None,
        })
    }

    /// A list from a JSON array of strings, or a comma-separated string (trimmed, empties
    /// dropped), like `registerSsoClient`'s `redirects`.
    pub fn list<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
        struct ListV;
        impl<'de> Visitor<'de> for ListV {
            type Value = Vec<String>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an array of strings or a comma-separated string")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Vec<String>, E> {
                Ok(v.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect())
            }
            fn visit_unit<E: de::Error>(self) -> Result<Vec<String>, E> {
                Ok(Vec::new())
            }
            fn visit_none<E: de::Error>(self) -> Result<Vec<String>, E> {
                Ok(Vec::new())
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<String>, A::Error> {
                let mut out = Vec::new();
                while let Some(s) = seq.next_element::<String>()? {
                    out.push(s);
                }
                Ok(out)
            }
        }
        d.deserialize_any(ListV)
    }
}
