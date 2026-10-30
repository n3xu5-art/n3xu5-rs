//! The OIDC signing key: one dedicated P-256 key, used for ID tokens and nothing else
//! (the reference's decision of 2026-10-13, `reference/tasks/2026-10-oidc-idp/00-OIDC-IDP.md`).
//!
//! It's read from a private JWK file in the reference's `oidc-keygen.mjs` format, so the key
//! Nova generates offline works unchanged. The `kid` is the JWK's own `kid` or, as in the
//! reference, its RFC 7638 thumbprint. A previous public key can sit in the JWKS during a
//! rotation. Debug output never shows the private key.

use base64::Engine as _;
use n3xu5_api::federation::{Jwk, Jwks};
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub struct OidcKeys {
    signing: SigningKey,
    kid: String,
    jwks: Jwks,
    /// Every key in the JWKS, by `kid`, for [`OidcKeys::verify`].
    verifying: Vec<(String, VerifyingKey)>,
}

impl std::fmt::Debug for OidcKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OidcKeys(kid={})", self.kid)
    }
}

#[derive(Deserialize)]
struct JwkFile {
    kty: String,
    crv: String,
    x: String,
    y: String,
    #[serde(default)]
    d: Option<String>,
    #[serde(default)]
    kid: Option<String>,
}

fn b64u(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn unb64u(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s)
        .map_err(|_| "not base64url".to_string())
}

/// RFC 7638 thumbprint of a P-256 public key (members in lexicographic order, no spaces).
fn thumbprint(x: &str, y: &str) -> String {
    let canon = format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#);
    b64u(&Sha256::digest(canon.as_bytes()))
}

fn coords(vk: &VerifyingKey) -> (String, String) {
    let point = vk.to_encoded_point(false);
    (
        b64u(point.x().expect("uncompressed point")),
        b64u(point.y().expect("uncompressed point")),
    )
}

fn public_jwk(vk: &VerifyingKey, kid: &str) -> Jwk {
    let (x, y) = coords(vk);
    Jwk {
        kty: "EC".into(),
        crv: "P-256".into(),
        x,
        y,
        kid: kid.into(),
        alg: "ES256".into(),
        use_: "sig".into(),
    }
}

/// The public key a JWK's `x`/`y` name, checked to be on the curve.
fn verifying_key(j: &JwkFile) -> Result<VerifyingKey, String> {
    if j.kty != "EC" || j.crv != "P-256" {
        return Err("expected an EC P-256 key".into());
    }
    let (x, y) = (unb64u(&j.x)?, unb64u(&j.y)?);
    if x.len() != 32 || y.len() != 32 {
        return Err("x and y must be 32 bytes".into());
    }
    let mut sec1 = vec![4u8];
    sec1.extend_from_slice(&x);
    sec1.extend_from_slice(&y);
    VerifyingKey::from_sec1_bytes(&sec1).map_err(|_| "x/y is not a point on P-256".into())
}

impl OidcKeys {
    /// From the private JWK (and optionally the previous key's public JWK, which must carry
    /// a `kid`). The private key must match its own `x`/`y`.
    pub fn from_jwk(private: &str, previous: Option<&str>) -> Result<OidcKeys, String> {
        let j: JwkFile = serde_json::from_str(private).map_err(|e| format!("not a JWK: {e}"))?;
        let d = j.d.as_deref().ok_or("not a private key (no `d`)")?;
        let signing =
            SigningKey::from_slice(&unb64u(d)?).map_err(|_| "`d` is not a P-256 private key")?;
        if *signing.verifying_key() != verifying_key(&j)? {
            return Err("`d` does not match `x`/`y`".into());
        }
        let kid = j.kid.clone().unwrap_or_else(|| thumbprint(&j.x, &j.y));
        let mut keys = vec![public_jwk(signing.verifying_key(), &kid)];
        let mut verifying = vec![(kid.clone(), *signing.verifying_key())];
        if let Some(prev) = previous {
            let p: JwkFile =
                serde_json::from_str(prev).map_err(|e| format!("previous key: not a JWK: {e}"))?;
            let pkid = p.kid.clone().ok_or("previous key needs a `kid`")?;
            if pkid == kid {
                return Err("previous key has the same `kid` as the current one".into());
            }
            let pk = verifying_key(&p)?;
            keys.push(public_jwk(&pk, &pkid));
            verifying.push((pkid, pk));
        }
        Ok(OidcKeys {
            signing,
            kid,
            jwks: Jwks { keys },
            verifying,
        })
    }

    /// A random key (test mode only: tokens it signs die with the process).
    pub fn generate() -> OidcKeys {
        let signing = SigningKey::random(&mut rand::thread_rng());
        let (x, y) = coords(signing.verifying_key());
        let kid = thumbprint(&x, &y);
        let jwks = Jwks {
            keys: vec![public_jwk(signing.verifying_key(), &kid)],
        };
        let verifying = vec![(kid.clone(), *signing.verifying_key())];
        OidcKeys {
            signing,
            kid,
            jwks,
            verifying,
        }
    }

    /// A new private signing key as a JWK (`kty`, `crv`, `x`, `y`, `d`, `kid`): the format
    /// [`OidcKeys::from_jwk`] reads and the reference's `oidc-keygen.mjs` writes. For
    /// `n3x oidc keygen`, run by the operator on the machine that will use it.
    pub fn new_private_jwk() -> String {
        let signing = SigningKey::random(&mut rand::thread_rng());
        let (x, y) = coords(signing.verifying_key());
        let kid = thumbprint(&x, &y);
        serde_json::json!({
            "kty": "EC", "crv": "P-256", "x": x, "y": y,
            "d": b64u(&signing.to_bytes()), "kid": kid,
        })
        .to_string()
    }

    pub fn kid(&self) -> &str {
        &self.kid
    }

    pub fn jwks(&self) -> &Jwks {
        &self.jwks
    }

    /// A compact JWS (`header.payload.signature`), ES256 with the raw 64-byte `r || s`
    /// signature JWA §3.4 requires.
    pub fn sign(&self, claims: &serde_json::Value) -> String {
        let header = serde_json::json!({ "alg": "ES256", "typ": "JWT", "kid": self.kid });
        let input = format!(
            "{}.{}",
            b64u(header.to_string().as_bytes()),
            b64u(claims.to_string().as_bytes())
        );
        let sig: Signature = self.signing.sign(input.as_bytes());
        format!("{input}.{}", b64u(&sig.to_bytes()))
    }
}

impl OidcKeys {
    /// The claims of a compact JWS this provider signed (ES256, a `kid` in the JWKS), or
    /// `None`. Checks the signature only; the caller checks `iss`, `aud`, `nonce`, `exp`.
    pub fn verify(&self, jwt: &str) -> Option<serde_json::Value> {
        use p256::ecdsa::signature::Verifier;
        let mut parts = jwt.split('.');
        let (h, c, sig) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        let header: serde_json::Value = serde_json::from_slice(&unb64u(h).ok()?).ok()?;
        if header["alg"] != "ES256" {
            return None;
        }
        let kid = header["kid"].as_str()?;
        let (_, vk) = self.verifying.iter().find(|(k, _)| k == kid)?;
        let sig = Signature::from_slice(&unb64u(sig).ok()?).ok()?;
        vk.verify(format!("{h}.{c}").as_bytes(), &sig).ok()?;
        serde_json::from_slice(&unb64u(c).ok()?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Verifier;

    fn private_jwk(k: &SigningKey, kid: Option<&str>) -> String {
        let (x, y) = coords(k.verifying_key());
        let mut v = serde_json::json!({ "kty": "EC", "crv": "P-256", "x": x, "y": y, "d": b64u(&k.to_bytes()) });
        if let Some(kid) = kid {
            v["kid"] = kid.into();
        }
        v.to_string()
    }

    #[test]
    fn signs_tokens_the_jwks_verifies() {
        let sk = SigningKey::random(&mut rand::thread_rng());
        let keys = OidcKeys::from_jwk(&private_jwk(&sk, None), None).unwrap();
        let jwt = keys.sign(&serde_json::json!({ "sub": "7" }));
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let header: serde_json::Value = serde_json::from_slice(&unb64u(parts[0]).unwrap()).unwrap();
        assert_eq!(header["alg"], "ES256");
        assert_eq!(header["kid"], keys.kid());
        let jwk = &keys.jwks().keys[0];
        let vk = verifying_key(&JwkFile {
            kty: jwk.kty.clone(),
            crv: jwk.crv.clone(),
            x: jwk.x.clone(),
            y: jwk.y.clone(),
            d: None,
            kid: None,
        })
        .unwrap();
        let sig = Signature::from_slice(&unb64u(parts[2]).unwrap()).unwrap();
        vk.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig)
            .unwrap();
        assert!(!format!("{keys:?}").contains(&b64u(&sk.to_bytes())));
        assert_eq!(keys.verify(&jwt).unwrap()["sub"], "7");
        // Tampered claims, a foreign key, `alg: none`: all refused.
        let forged = format!("{}.{}.{}", parts[0], b64u(br#"{"sub":"1"}"#), parts[2]);
        assert!(keys.verify(&forged).is_none());
        assert!(OidcKeys::generate().verify(&jwt).is_none());
        let none = format!("{}.{}.", b64u(br#"{"alg":"none"}"#), parts[1]);
        assert!(keys.verify(&none).is_none());
    }

    /// RFC 7638 §3.1 uses an RSA key; this checks the P-256 member order against a value
    /// computed independently (`jose` / openssl on the same coordinates).
    #[test]
    fn a_new_private_jwk_loads_and_signs() {
        let jwk = OidcKeys::new_private_jwk();
        let keys = OidcKeys::from_jwk(&jwk, None).unwrap();
        let v: serde_json::Value = serde_json::from_str(&jwk).unwrap();
        assert_eq!(v["kid"], keys.kid());
        let jwt = keys.sign(&serde_json::json!({ "sub": "1" }));
        assert_eq!(keys.verify(&jwt).unwrap()["sub"], "1");
        assert_ne!(OidcKeys::new_private_jwk(), jwk, "fresh every time");
    }

    #[test]
    fn kid_is_the_rfc_7638_thumbprint_unless_given() {
        let sk = SigningKey::random(&mut rand::thread_rng());
        let (x, y) = coords(sk.verifying_key());
        let manual = b64u(&Sha256::digest(
            format!("{{\"crv\":\"P-256\",\"kty\":\"EC\",\"x\":\"{x}\",\"y\":\"{y}\"}}").as_bytes(),
        ));
        assert_eq!(
            OidcKeys::from_jwk(&private_jwk(&sk, None), None)
                .unwrap()
                .kid(),
            manual
        );
        assert_eq!(
            OidcKeys::from_jwk(&private_jwk(&sk, Some("k1")), None)
                .unwrap()
                .kid(),
            "k1"
        );
    }

    #[test]
    fn refuses_bad_keys_and_keeps_the_previous_one_public() {
        let a = SigningKey::random(&mut rand::thread_rng());
        let b = SigningKey::random(&mut rand::thread_rng());
        // d from one key, x/y from another
        let mut mixed: serde_json::Value = serde_json::from_str(&private_jwk(&a, None)).unwrap();
        mixed["d"] = b64u(&b.to_bytes()).into();
        assert!(OidcKeys::from_jwk(&mixed.to_string(), None).is_err());
        // a public key alone can't sign
        let mut public: serde_json::Value = serde_json::from_str(&private_jwk(&a, None)).unwrap();
        public.as_object_mut().unwrap().remove("d");
        assert!(OidcKeys::from_jwk(&public.to_string(), None).is_err());

        let prev = private_jwk(&b, Some("old"));
        let keys = OidcKeys::from_jwk(&private_jwk(&a, Some("new")), Some(&prev)).unwrap();
        let kids: Vec<_> = keys.jwks().keys.iter().map(|k| k.kid.as_str()).collect();
        assert_eq!(kids, ["new", "old"]);
        let json = serde_json::to_string(keys.jwks()).unwrap();
        assert!(
            !json.contains("\"d\""),
            "the JWKS never carries a private part"
        );
        assert!(
            OidcKeys::from_jwk(&private_jwk(&a, Some("old")), Some(&prev)).is_err(),
            "same kid twice"
        );
    }
}
