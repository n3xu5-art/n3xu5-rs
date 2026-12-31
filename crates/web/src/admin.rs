//! Operator actions on the database, for `n3x` (bootstrap before anyone can sign in): add a
//! member, register or change an OIDC client; and the mail bridge's key pair. Production mode has no seed, so the first admin and the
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
    #[error("no such client")]
    UnknownClient,
    #[error("a public client always uses PKCE; it can't be made pkce_optional")]
    PublicPkceOptional,
    #[error("a public client has no secret to rotate")]
    PublicSecret,
    #[error("scope {0:?}: a client may only be given extra scopes from: calendar")]
    BadScope(String),
    #[error("nothing to change: give --pkce-optional or --rotate-secret")]
    NoChange,
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
}

fn valid_handle(h: &str) -> bool {
    (2..=32).contains(&h.len())
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// All members' handles, in sequence.
pub async fn handles(db: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT handle FROM users ORDER BY handle")
        .fetch_all(db)
        .await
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
    /// May skip PKCE (a confidential client that sends none, e.g. Gitea). Never for a public one.
    pub pkce_optional: bool,
    /// Scopes beyond OIDC's this client may ask for, space-separated (`calendar`): a
    /// connector, such as Claude's (docs/CONNECTOR-CALENDAR.md).
    pub extra_scopes: &'a str,
    /// Issue refresh tokens (30 days, single use), so a connector stays connected.
    pub refresh: bool,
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
    if c.public && c.pkce_optional {
        return Err(AdminError::PublicPkceOptional);
    }
    let extra: Vec<&str> = c.extra_scopes.split_ascii_whitespace().collect();
    if let Some(bad) = extra
        .iter()
        .find(|s| !crate::oidc::EXTRA_SCOPES.contains(s))
    {
        return Err(AdminError::BadScope((*bad).to_string()));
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
                                  oidc, pkce_optional, first_party, public, extra_scopes, refresh)
         VALUES (?, ?, ?, ?, ?, 1, ?, ?, ?, ?, ?)",
    )
    .bind(c.id)
    .bind(secret.as_deref().map(sha256_hex).unwrap_or_default())
    .bind(serde_json::to_string(c.redirects).expect("strings"))
    .bind(c.require_scope)
    .bind(c.label)
    .bind(c.pkce_optional)
    .bind(c.first_party)
    .bind(c.public)
    .bind(extra.join(" "))
    .bind(c.refresh)
    .execute(db)
    .await?;
    Ok(secret)
}

/// What `n3x oidc client set` changes on a registered client.
#[derive(Debug, Default, Clone, Copy)]
pub struct ClientChange {
    /// Set or clear `pkce_optional`.
    pub pkce_optional: Option<bool>,
    /// Replace the secret with a new one (the old one stops working at once).
    pub rotate_secret: bool,
}

/// Change a registered OIDC client. With `rotate_secret`, the new secret is returned **once**
/// (only its SHA-256 is stored), as `add_oidc_client` does. A public client can't be made
/// `pkce_optional` and has no secret; an unknown id changes nothing.
pub async fn set_oidc_client(
    db: &SqlitePool,
    id: &str,
    change: &ClientChange,
) -> Result<Option<String>, AdminError> {
    if change.pkce_optional.is_none() && !change.rotate_secret {
        return Err(AdminError::NoChange);
    }
    let mut tx = db.begin().await?;
    let public: Option<bool> =
        sqlx::query_scalar("SELECT public FROM sso_clients WHERE rp_id = ? AND oidc = 1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(public) = public else {
        return Err(AdminError::UnknownClient);
    };
    if public && change.pkce_optional == Some(true) {
        return Err(AdminError::PublicPkceOptional);
    }
    if public && change.rotate_secret {
        return Err(AdminError::PublicSecret);
    }
    if let Some(optional) = change.pkce_optional {
        sqlx::query("UPDATE sso_clients SET pkce_optional = ? WHERE rp_id = ? AND oidc = 1")
            .bind(optional)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    let secret = change.rotate_secret.then(crate::idp::new_token);
    if let Some(s) = &secret {
        sqlx::query("UPDATE sso_clients SET secret_hash = ? WHERE rp_id = ? AND oidc = 1")
            .bind(sha256_hex(s))
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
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
    let jwk = serde_json::json!({
        "kty": "OKP",
        "crv": "Ed25519",
        "d": crate::util::b64u(&seed),
        "x": crate::util::b64u(&public),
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
        let seed: [u8; 32] = crate::util::unb64u(v["d"].as_str().unwrap())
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
        assert_eq!(
            crate::util::unb64u(v["x"].as_str().unwrap()).unwrap(),
            public
        );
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
            pkce_optional: false,
            extra_scopes: "",
            refresh: false,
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

    async fn with_clients() -> (SqlitePool, String) {
        let db = n3xu5_db::open_memory().await.unwrap();
        let site = vec!["https://git.example/callback".to_string()];
        let conf = NewClient {
            id: "gitea",
            redirects: &site,
            label: "Gitea",
            public: false,
            first_party: false,
            require_scope: "",
            pkce_optional: false,
            extra_scopes: "",
            refresh: false,
        };
        let secret = add_oidc_client(&db, &conf).await.unwrap().unwrap();
        let game = NewClient {
            id: "game",
            public: true,
            ..conf
        };
        add_oidc_client(&db, &game).await.unwrap();
        (db, secret)
    }

    async fn row(db: &SqlitePool, id: &str) -> (String, bool) {
        sqlx::query_as("SELECT secret_hash, pkce_optional FROM sso_clients WHERE rp_id = ?")
            .bind(id)
            .fetch_one(db)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn set_changes_pkce_and_rotates_the_secret() {
        let (db, old) = with_clients().await;
        let on = ClientChange {
            pkce_optional: Some(true),
            rotate_secret: false,
        };
        assert_eq!(set_oidc_client(&db, "gitea", &on).await.unwrap(), None);
        assert_eq!(row(&db, "gitea").await, (sha256_hex(&old), true));
        let rotate = ClientChange {
            pkce_optional: None,
            rotate_secret: true,
        };
        let new = set_oidc_client(&db, "gitea", &rotate)
            .await
            .unwrap()
            .expect("the new secret, once");
        assert_ne!(new, old);
        assert_eq!(
            row(&db, "gitea").await,
            (sha256_hex(&new), true),
            "only the hash is kept, and pkce_optional is untouched"
        );
        let off = ClientChange {
            pkce_optional: Some(false),
            rotate_secret: false,
        };
        set_oidc_client(&db, "gitea", &off).await.unwrap();
        assert_eq!(row(&db, "gitea").await, (sha256_hex(&new), false));
        set_oidc_client(&db, "game", &off)
            .await
            .expect("clearing it on a public client is harmless");
    }

    #[tokio::test]
    async fn set_refuses_an_unknown_client() {
        let (db, _) = with_clients().await;
        let rotate = ClientChange {
            pkce_optional: None,
            rotate_secret: true,
        };
        assert!(matches!(
            set_oidc_client(&db, "nobody", &rotate).await,
            Err(AdminError::UnknownClient)
        ));
    }

    #[tokio::test]
    async fn set_refuses_pkce_optional_on_a_public_client() {
        let (db, _) = with_clients().await;
        let on = ClientChange {
            pkce_optional: Some(true),
            rotate_secret: false,
        };
        assert!(matches!(
            set_oidc_client(&db, "game", &on).await,
            Err(AdminError::PublicPkceOptional)
        ));
        assert!(!row(&db, "game").await.1, "nothing changed");
    }

    #[tokio::test]
    async fn set_refuses_a_secret_for_a_public_client() {
        let (db, _) = with_clients().await;
        let rotate = ClientChange {
            pkce_optional: Some(false),
            rotate_secret: true,
        };
        assert!(matches!(
            set_oidc_client(&db, "game", &rotate).await,
            Err(AdminError::PublicSecret)
        ));
        assert_eq!(row(&db, "game").await.0, "", "still no secret");
    }

    #[tokio::test]
    async fn set_refuses_an_empty_change() {
        let (db, _) = with_clients().await;
        assert!(matches!(
            set_oidc_client(&db, "gitea", &ClientChange::default()).await,
            Err(AdminError::NoChange)
        ));
    }

    #[tokio::test]
    async fn add_takes_pkce_optional_but_not_for_a_public_client() {
        let db = n3xu5_db::open_memory().await.unwrap();
        let site = vec!["https://git.example/callback".to_string()];
        let conf = NewClient {
            id: "gitea",
            redirects: &site,
            label: "",
            public: false,
            first_party: false,
            require_scope: "",
            pkce_optional: true,
            extra_scopes: "",
            refresh: false,
        };
        add_oidc_client(&db, &conf).await.unwrap();
        assert!(row(&db, "gitea").await.1);
        let public = NewClient {
            id: "game",
            public: true,
            ..conf
        };
        assert!(matches!(
            add_oidc_client(&db, &public).await,
            Err(AdminError::PublicPkceOptional)
        ));
    }
}
