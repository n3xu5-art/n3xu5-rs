//! Passkeys (WebAuthn) as a second factor at the IdP (RS-22d), via `webauthn-rs`.
//!
//! Passkeys are the only phishing-resistant method (D-22): the browser binds each signature to
//! the real origin (`https://<idp tenant>`), so a look-alike page can't relay it. They need
//! JavaScript (the WebAuthn API has no form-only equivalent); without it the page says so and
//! the other methods stay available.
//!
//! - **Ceremony state** (the challenge, and for sign-in the allowed credentials) stays in server
//!   memory, keyed by the IdP session, for 5 minutes and one use. It never goes to the client,
//!   so `webauthn-rs`'s state-serialisation feature stays off.
//! - **Pages, not an API:** each ceremony page carries its options in a hidden field;
//!   `/idp/passkey.mjs` runs the browser ceremony and submits the result as an ordinary form.
//!   Every server response stays HTML, and recovery codes still show on the next page.
//! - **User handle:** a random UUID per member (`users.webauthn_id`), never their id or handle.
//! - **Sign-in:** user verification is required, the signature counter is checked by
//!   `webauthn-rs` and saved after each use, and wrong attempts count toward the same 5-try limit
//!   as codes.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use askama::Template;
use axum::Router;
use axum::extract::{Form, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use n3xu5_core::security::Method;
use serde::Deserialize;
use sqlx::SqlitePool;
use webauthn_rs::prelude::{
    Passkey, PasskeyAuthentication, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential, Url, Uuid, Webauthn, WebauthnBuilder,
};

use crate::error::AppError;
use crate::idp::{IdpHost, IdpSession, origin_ok, page};
use crate::ratelimit::Bucket;
use crate::state::AppState;
use crate::{ClientIp, Tenant};

const CEREMONY_TTL: Duration = Duration::from_secs(300);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/idp/passkey.mjs", get(script))
        .route(
            "/factors/passkey/new",
            get(register_page).post(register_finish),
        )
        .route("/verify/passkey", get(verify_page).post(verify_finish))
}

/// The browser half of both ceremonies, compiled into the binary (not `static/`, which mirrors
/// the reference's modules).
async fn script() -> Response {
    (
        [(CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../assets/passkey.mjs"),
    )
        .into_response()
}

pub enum Ceremony {
    Register(Box<PasskeyRegistration>),
    Authenticate(Box<PasskeyAuthentication>),
}

/// In-flight ceremonies by IdP session. One of each kind per session; taken on use.
#[derive(Default)]
pub struct Ceremonies(Mutex<BTreeMap<(String, bool), (Instant, Ceremony)>>);

impl Ceremonies {
    fn put(&self, session: &str, c: Ceremony) {
        let register = matches!(c, Ceremony::Register(_));
        let mut m = self.0.lock().unwrap_or_else(|p| p.into_inner());
        m.retain(|_, (at, _)| at.elapsed() < CEREMONY_TTL);
        m.insert((session.to_string(), register), (Instant::now(), c));
    }

    fn take(&self, session: &str, register: bool) -> Option<Ceremony> {
        let mut m = self.0.lock().unwrap_or_else(|p| p.into_inner());
        m.remove(&(session.to_string(), register))
            .filter(|(at, _)| at.elapsed() < CEREMONY_TTL)
            .map(|(_, c)| c)
    }
}

/// The relying party is the IdP tenant itself: rp id = its domain, origin = `https://` it.
fn webauthn(t: &Tenant) -> Result<Webauthn, AppError> {
    let domain = t.domain.as_str();
    let origin = Url::parse(&format!("https://{domain}"))
        .map_err(|e| AppError::Internal(format!("rp origin: {e}")))?;
    WebauthnBuilder::new(domain, &origin)
        .and_then(|b| b.rp_name("n3xu5").build())
        .map_err(|e| AppError::Internal(format!("webauthn: {e}")))
}

#[derive(sqlx::FromRow)]
struct PasskeyRow {
    id: i64,
    public_key: Option<String>,
}

/// The member's confirmed passkeys, with their factor ids.
async fn passkeys(db: &SqlitePool, user_id: i64) -> Result<Vec<(i64, Passkey)>, AppError> {
    let rows: Vec<PasskeyRow> = sqlx::query_as(
        "SELECT id, public_key FROM user_factors
          WHERE user_id = ? AND method = 'passkey' AND confirmed = 1",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;
    rows.into_iter()
        .map(|r| {
            let pk = r
                .public_key
                .as_deref()
                .and_then(|j| serde_json::from_str(j).ok())
                .ok_or_else(|| AppError::Internal(format!("passkey factor {} unreadable", r.id)))?;
            Ok((r.id, pk))
        })
        .collect()
}

/// The member's WebAuthn user handle, made on first use.
async fn user_handle(db: &SqlitePool, user_id: i64) -> Result<Uuid, AppError> {
    let existing: Option<String> = sqlx::query_scalar("SELECT webauthn_id FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await?;
    if let Some(u) = existing.as_deref().and_then(|s| Uuid::parse_str(s).ok()) {
        return Ok(u);
    }
    let u = Uuid::new_v4();
    sqlx::query("UPDATE users SET webauthn_id = ? WHERE id = ? AND webauthn_id IS NULL")
        .bind(u.to_string())
        .bind(user_id)
        .execute(db)
        .await?;
    // If another request won the race, use its value.
    let stored: String = sqlx::query_scalar("SELECT webauthn_id FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_one(db)
        .await?;
    Uuid::parse_str(&stored).map_err(|_| AppError::Internal("webauthn_id unreadable".into()))
}

#[derive(Template)]
#[template(path = "idp/passkey.html")]
struct PasskeyPage<'a> {
    host: &'a str,
    register: bool,
    action: &'a str,
    options: String,
    step_up_for: Option<&'a str>,
    error: Option<&'a str>,
}

// ── registration ─────────────────────────────────────────────────────────────────────────

async fn start_register(
    state: &AppState,
    t: &Tenant,
    db: &SqlitePool,
    s: &IdpSession,
    error: Option<&str>,
) -> Response {
    let result: Result<String, AppError> = async {
        let wa = webauthn(t)?;
        let existing = passkeys(db, s.user_id).await?;
        let exclude = existing.iter().map(|(_, p)| p.cred_id().clone()).collect();
        let (options, reg) = wa
            .start_passkey_registration(
                user_handle(db, s.user_id).await?,
                &s.handle,
                &s.handle,
                Some(exclude),
            )
            .map_err(|e| AppError::Internal(format!("webauthn start: {e}")))?;
        state
            .0
            .ceremonies
            .put(&s.token_hash, Ceremony::Register(Box::new(reg)));
        serde_json::to_string(&options).map_err(|e| AppError::Internal(e.to_string()))
    }
    .await;
    match result {
        Ok(options) => page(
            StatusCode::OK,
            PasskeyPage {
                host: t.domain.as_str(),
                register: true,
                action: "/factors/passkey/new",
                options,
                step_up_for: s.step_up_for.as_deref(),
                error,
            }
            .render(),
        ),
        Err(e) => e.into_response(),
    }
}

async fn register_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let db = state.db().await;
    let s = match crate::idp::require(&db, &headers, &["full", "enroll"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !s.permits(Method::Passkey) {
        return crate::idp::redirect("/");
    }
    start_register(&state, &t, &db, &s, None).await
}

#[derive(Deserialize)]
struct CredentialForm {
    #[serde(default)]
    credential: String,
    #[serde(default)]
    label: String,
}

async fn register_finish(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<CredentialForm>,
) -> Response {
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match crate::idp::require(&db, &headers, &["full", "enroll"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return start_register(&state, &t, &db, &s, Some("slow down")).await;
    }
    let Some(Ceremony::Register(reg)) = state.0.ceremonies.take(&s.token_hash, true) else {
        return start_register(&state, &t, &db, &s, Some("That took too long. Try again.")).await;
    };
    let passkey = match (
        webauthn(&t),
        serde_json::from_str::<RegisterPublicKeyCredential>(&f.credential),
    ) {
        (Ok(wa), Ok(cred)) => wa.finish_passkey_registration(&cred, &reg).ok(),
        (Err(e), _) => return e.into_response(),
        (_, Err(_)) => None,
    };
    let Some(passkey) = passkey else {
        return start_register(
            &state,
            &t,
            &db,
            &s,
            Some("That passkey couldn't be added. Try again."),
        )
        .await;
    };
    let label: String = f.label.trim().chars().take(40).collect();
    let json = match serde_json::to_string(&passkey) {
        Ok(j) => j,
        Err(e) => return AppError::Internal(e.to_string()).into_response(),
    };
    if let Err(e) = sqlx::query(
        "INSERT INTO user_factors (user_id, method, label, public_key, confirmed)
         VALUES (?, 'passkey', ?, ?, 1)",
    )
    .bind(s.user_id)
    .bind(&label)
    .bind(json)
    .execute(&db)
    .await
    {
        return AppError::from(e).into_response();
    }
    crate::idp::enrolled(&state, &db, t.domain.as_str(), &s, "passkey").await
}

// ── sign-in ──────────────────────────────────────────────────────────────────────────────

async fn start_verify(
    state: &AppState,
    t: &Tenant,
    db: &SqlitePool,
    s: &IdpSession,
    error: Option<&str>,
) -> Response {
    let result: Result<Option<String>, AppError> = async {
        let keys: Vec<Passkey> = passkeys(db, s.user_id)
            .await?
            .into_iter()
            .map(|(_, p)| p)
            .collect();
        if keys.is_empty() {
            return Ok(None);
        }
        let (options, auth) = webauthn(t)?
            .start_passkey_authentication(&keys)
            .map_err(|e| AppError::Internal(format!("webauthn start: {e}")))?;
        state
            .0
            .ceremonies
            .put(&s.token_hash, Ceremony::Authenticate(Box::new(auth)));
        serde_json::to_string(&options)
            .map(Some)
            .map_err(|e| AppError::Internal(e.to_string()))
    }
    .await;
    match result {
        Ok(Some(options)) => page(
            StatusCode::OK,
            PasskeyPage {
                host: t.domain.as_str(),
                register: false,
                action: "/verify/passkey",
                options,
                step_up_for: s.step_up_for.as_deref(),
                error,
            }
            .render(),
        ),
        Ok(None) => crate::idp::redirect("/verify"),
        Err(e) => e.into_response(),
    }
}

async fn verify_page(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let db = state.db().await;
    let s = match crate::idp::require(&db, &headers, &["second_factor"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !s.permits(Method::Passkey) {
        return crate::idp::redirect("/verify");
    }
    start_verify(&state, &t, &db, &s, None).await
}

async fn verify_finish(
    IdpHost(t): IdpHost,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    headers: HeaderMap,
    Form(f): Form<CredentialForm>,
) -> Response {
    if !origin_ok(&headers) {
        return AppError::new(StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    let db = state.db().await;
    let s = match crate::idp::require(&db, &headers, &["second_factor"]).await {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if !s.permits(Method::Passkey) {
        return crate::idp::redirect("/verify");
    }
    if !state.limiters().await.allow(Bucket::Auth, &ip) {
        return start_verify(&state, &t, &db, &s, Some("slow down")).await;
    }
    let Some(Ceremony::Authenticate(auth)) = state.0.ceremonies.take(&s.token_hash, false) else {
        return start_verify(&state, &t, &db, &s, Some("That took too long. Try again.")).await;
    };
    let result = match (
        webauthn(&t),
        serde_json::from_str::<PublicKeyCredential>(&f.credential),
    ) {
        (Ok(wa), Ok(cred)) => wa.finish_passkey_authentication(&cred, &auth).ok(),
        (Err(e), _) => return e.into_response(),
        (_, Err(_)) => None,
    };
    let Some(result) = result else {
        return crate::idp::wrong_factor(
            &state,
            &db,
            t.domain.as_str(),
            &s,
            "That passkey didn't work. Try again, or use another way.",
        )
        .await;
    };
    // Save the new signature counter (and backup state) on the credential that was used.
    let saved: Result<(), AppError> = async {
        for (id, mut pk) in passkeys(&db, s.user_id).await? {
            if pk.update_credential(&result) == Some(true) {
                sqlx::query("UPDATE user_factors SET public_key = ? WHERE id = ?")
                    .bind(
                        serde_json::to_string(&pk)
                            .map_err(|e| AppError::Internal(e.to_string()))?,
                    )
                    .bind(id)
                    .execute(&db)
                    .await?;
            }
        }
        Ok(())
    }
    .await;
    if let Err(e) = saved {
        return e.into_response();
    }
    crate::idp::complete_response(&state, &db, &s, "passkey").await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registration() -> Ceremony {
        let origin = Url::parse("https://sso.example").unwrap();
        let wa = WebauthnBuilder::new("sso.example", &origin)
            .unwrap()
            .build()
            .unwrap();
        let (_, reg) = wa
            .start_passkey_registration(Uuid::new_v4(), "a", "a", None)
            .unwrap();
        Ceremony::Register(Box::new(reg))
    }

    #[test]
    fn ceremonies_are_single_use_per_session_and_expire() {
        let c = Ceremonies::default();
        c.put("s1", registration());
        assert!(c.take("s2", true).is_none(), "another session's");
        assert!(c.take("s1", false).is_none(), "the other kind");
        assert!(c.take("s1", true).is_some());
        assert!(c.take("s1", true).is_none(), "single use");

        c.put("s1", registration());
        let old = Instant::now()
            .checked_sub(CEREMONY_TTL + Duration::from_secs(1))
            .unwrap();
        c.0.lock()
            .unwrap()
            .values_mut()
            .for_each(|(at, _)| *at = old);
        assert!(c.take("s1", true).is_none(), "expired");
    }
}
