//! Operator actions on the database, for `n3x` (bootstrap before anyone can sign in): add a
//! member, register an OIDC client; and the mail bridge's key pair. Production mode has no seed, so the first admin and the
//! first-party sites' clients come from here (`docs/TEST-DEPLOY.md`).
//!
//! The same rules as the running server: handles as the reference's `doChangeHandle`, passwords
//! 12+ characters as the IdP's password page, client secrets stored only as SHA-256.

use n3xu5_core::Role;
use sqlx::SqlitePool;

use crate::session::sha256_hex;

#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    #[error("handle: 2-32 chars, alnum/_/-")]
    BadHandle,
    #[error("handle taken")]
    HandleTaken,
    #[error("password: 12+ characters")]
    ShortPassword,
    #[error("client id: 2-64 chars, a-z 0-9 -")]
    BadClientId,
    #[error("client id taken")]
    ClientTaken,
    #[error(
        "redirect {0:?}: must be an https URL (a public client may use http://127.0.0.1/… or http://[::1]/…)"
    )]
    BadRedirect(String),
    #[error("at least one --redirect is required")]
    NoRedirect,
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
}

fn valid_handle(h: &str) -> bool {
    (2..=32).contains(&h.len())
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Add a member with a password (Argon2id). Returns their id.
pub async fn add_user(
    db: &SqlitePool,
    handle: &str,
    role: Role,
    password: &str,
) -> Result<i64, AdminError> {
    let handle = handle.trim();
    if !valid_handle(handle) {
        return Err(AdminError::BadHandle);
    }
    if password.chars().count() < 12 {
        return Err(AdminError::ShortPassword);
    }
    let taken: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM users WHERE handle = ? COLLATE NOCASE")
            .bind(handle)
            .fetch_optional(db)
            .await?;
    if taken.is_some() {
        return Err(AdminError::HandleTaken);
    }
    Ok(sqlx::query_scalar(
        "INSERT INTO users (handle, pass_hash, role, js_enabled) VALUES (?, ?, ?, 1) RETURNING id",
    )
    .bind(handle)
    .bind(n3xu5_auth::password::hash(password))
    .bind(role.as_str())
    .fetch_one(db)
    .await?)
}

pub struct NewClient<'a> {
    pub id: &'a str,
    pub redirects: &'a [String],
    pub label: &'a str,
    /// No secret: PKCE always, and a loopback redirect matches any port (RFC 8252).
    pub public: bool,
    /// Our own site: no consent page.
    pub first_party: bool,
    pub require_scope: &'a str,
}

/// Register an OIDC client. A confidential client's secret is returned **once** (only its
/// SHA-256 is stored); a public client has none.
pub async fn add_oidc_client(
    db: &SqlitePool,
    c: &NewClient<'_>,
) -> Result<Option<String>, AdminError> {
    let id_ok = (2..=64).contains(&c.id.len())
        && c.id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !id_ok {
        return Err(AdminError::BadClientId);
    }
    if c.redirects.is_empty() {
        return Err(AdminError::NoRedirect);
    }
    for r in c.redirects {
        let ok = url::Url::parse(r).is_ok_and(|u| {
            let loopback = matches!(u.host_str(), Some("127.0.0.1") | Some("[::1]"));
            u.fragment().is_none()
                && (u.scheme() == "https" || (c.public && u.scheme() == "http" && loopback))
        });
        if !ok {
            return Err(AdminError::BadRedirect(r.clone()));
        }
    }
    let taken: Option<i64> = sqlx::query_scalar("SELECT 1 FROM sso_clients WHERE rp_id = ?")
        .bind(c.id)
        .fetch_optional(db)
        .await?;
    if taken.is_some() {
        return Err(AdminError::ClientTaken);
    }
    let secret = (!c.public).then(crate::idp::new_token);
    sqlx::query(
        "INSERT INTO sso_clients (rp_id, secret_hash, redirects, require_scope, label,
                                  oidc, pkce_optional, first_party, public)
         VALUES (?, ?, ?, ?, ?, 1, 0, ?, ?)",
    )
    .bind(c.id)
    .bind(secret.as_deref().map(sha256_hex).unwrap_or_default())
    .bind(serde_json::to_string(c.redirects).expect("strings"))
    .bind(c.require_scope)
    .bind(c.label)
    .bind(c.first_party)
    .bind(c.public)
    .execute(db)
    .await?;
    Ok(secret)
}

/// A new ed25519 key pair for the mail bridge (RS-41): the private key as the JWK that
/// `email-gate` imports with WebCrypto (`wrangler secret put MAIL_BRIDGE_KEY`), and the
/// public key, base64, for `[mail_bridge] public_key`.
pub fn new_mail_bridge_key() -> (String, String) {
    use base64::Engine as _;
    let mut seed = [0u8; 32];
    getrandom::getrandom(&mut seed).expect("OS RNG unavailable");
    let signing = ed25519_dalek::SigningKey::from_bytes(&seed);
    let public = signing.verifying_key().to_bytes();
    let url = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let jwk = serde_json::json!({
        "kty": "OKP",
        "crv": "Ed25519",
        "d": url.encode(seed),
        "x": url.encode(public),
    })
    .to_string();
    (
        jwk,
        base64::engine::general_purpose::STANDARD.encode(public),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_bridge_key_pair_signs_and_verifies() {
        use base64::Engine as _;
        use ed25519_dalek::Signer as _;
        let (jwk, public) = new_mail_bridge_key();
        let v: serde_json::Value = serde_json::from_str(&jwk).unwrap();
        let url = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let seed: [u8; 32] = url
            .decode(v["d"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        let signing = ed25519_dalek::SigningKey::from_bytes(&seed);
        let public: [u8; 32] = base64::engine::general_purpose::STANDARD
            .decode(public)
            .unwrap()
            .try_into()
            .unwrap();
        let verifying = ed25519_dalek::VerifyingKey::from_bytes(&public).unwrap();
        assert_eq!(url.decode(v["x"].as_str().unwrap()).unwrap(), public);
        verifying.verify_strict(b"m", &signing.sign(b"m")).unwrap();
    }

    #[tokio::test]
    async fn users_and_clients() {
        let db = n3xu5_db::open_memory().await.unwrap();
        let id = add_user(&db, "nova", Role::Admin, "a-long-enough-password")
            .await
            .unwrap();
        assert!(id > 0);
        let hash: String = sqlx::query_scalar("SELECT pass_hash FROM users WHERE id = ?")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap();
        assert!(n3xu5_auth::password::verify(
            "a-long-enough-password",
            &hash
        ));
        assert!(!hash.contains("a-long-enough-password"));
        assert!(matches!(
            add_user(&db, "NOVA", Role::User, "a-long-enough-password").await,
            Err(AdminError::HandleTaken)
        ));
        assert!(matches!(
            add_user(&db, "x", Role::User, "a-long-enough-password").await,
            Err(AdminError::BadHandle)
        ));
        assert!(matches!(
            add_user(&db, "carol", Role::User, "short").await,
            Err(AdminError::ShortPassword)
        ));

        let site = vec!["https://beta.n3xu5.art/auth/callback".to_string()];
        let public = NewClient {
            id: "n3xu5-beta",
            redirects: &site,
            label: "n3xu5",
            public: true,
            first_party: true,
            require_scope: "",
        };
        assert_eq!(
            add_oidc_client(&db, &public).await.unwrap(),
            None,
            "public: no secret"
        );
        assert!(matches!(
            add_oidc_client(&db, &public).await,
            Err(AdminError::ClientTaken)
        ));
        let conf = NewClient {
            id: "gitea",
            public: false,
            first_party: false,
            ..public
        };
        let secret = add_oidc_client(&db, &conf)
            .await
            .unwrap()
            .expect("a secret, once");
        let stored: String =
            sqlx::query_scalar("SELECT secret_hash FROM sso_clients WHERE rp_id = 'gitea'")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(stored, sha256_hex(&secret), "only the hash is kept");

        let http = vec!["http://example.org/cb".to_string()];
        let bad = NewClient {
            id: "bad",
            redirects: &http,
            ..conf
        };
        assert!(matches!(
            add_oidc_client(&db, &bad).await,
            Err(AdminError::BadRedirect(_))
        ));
        let loopback = vec!["http://127.0.0.1/callback".to_string()];
        let game = NewClient {
            id: "game",
            redirects: &loopback,
            public: true,
            ..conf
        };
        assert!(
            add_oidc_client(&db, &game).await.is_ok(),
            "loopback for a public client"
        );
        let not_public = NewClient {
            id: "game2",
            redirects: &loopback,
            public: false,
            ..conf
        };
        assert!(
            add_oidc_client(&db, &not_public).await.is_err(),
            "but not for a confidential one"
        );
    }
}
