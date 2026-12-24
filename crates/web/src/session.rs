//! Session lookup, as the reference's `bearer()` + `getSession()`:
//! - the token is `Authorization: Bearer <t>`, else the session cookie (`n3xu5_session=<t>`);
//! - the DB holds only `sha256(token)` as lowercase hex;
//! - a session counts if it isn't expired, its user isn't disabled, and its stage is `full`
//!   (or `pgp` where a route explicitly allows the mid-2FA stage).

use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use n3xu5_core::{Role, SessionStage, UserId};
use sqlx::SqlitePool;

/// The signed-in user as the handlers see it. Its `Debug` names the member and the stage only:
/// the session's hash, wrapped key and public keys stay out of any log (audit 2026-12-02 §1.2).
#[derive(Clone, PartialEq, Eq)]
pub struct Session {
    pub user_id: UserId,
    pub handle: String,
    pub role: Role,
    pub stage: SessionStage,
    /// `sha256(token)` as stored: identifies this session's row (D-27's session key lives on it).
    pub token_hash: String,
    pub pgp_fpr: Option<String>,
    pub pgp_pubkey: Option<String>,
    pub js_enabled: bool,
    /// Display preference (RS-83): 0 = Sunday, 1 = Monday.
    pub week_start: i64,
    /// Display preference (RS-83): `false` = 12-hour clock.
    pub clock_24h: bool,
    /// Date display (RS-91): `auto`, `iso`, `dmy`, `mdy`, `long` or `unix`.
    pub date_format: String,
    /// IANA zone for dates (RS-91); empty means the browser's own.
    pub time_zone: String,
    /// `Intl` calendar system (RS-91), e.g. `gregory` or `hebrew`.
    pub calendar_system: String,
    /// `Intl` numbering system (RS-91), e.g. `latn` or `arab`.
    pub numerals: String,
    /// The member's choice of look (RS-101); `Theme::Default` means the site's own.
    pub theme: crate::theme::Theme,
    /// The member's text size (RS-106); `TextSize::Normal` means the stylesheet's own.
    pub text_size: crate::theme::TextSize,
    pub udk_wrapped: Option<String>,
    pub udk_created_at: Option<i64>,
    pub data_pubkey: Option<String>,
    /// This site's forum (`[[tenant]] forum`), filled in by the `App` extractor.
    pub forum: Option<String>,
    pub files_quota: Option<i64>,
    /// When this session's sign-in was proven at the IdP (unix seconds); `None` if unknown.
    pub auth_time: Option<i64>,
    /// An account nobody has finished: only [`Stage::Watch`] lets one through, and its role is
    /// always [`Role::User`].
    pub unfinished: bool,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("user_id", &self.user_id)
            .field("handle", &self.handle)
            .field("role", &self.role)
            .field("stage", &self.stage)
            .finish_non_exhaustive()
    }
}

/// Which stages a route accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Only completed logins (the default everywhere).
    Full,
    /// Also a password-accepted, PGP-challenge-outstanding session (`/auth/verify`).
    AllowPgp,
    /// Completed logins, and the sessions of accounts an invitation made that nobody has finished
    /// (`users.unfinished`, MEDIA-LINKS.md §10). `/watch` asks for this and nothing else may: every
    /// other route sees such a visitor as signed out.
    Watch,
}

pub use n3xu5_site::sha256_hex;

/// The bearer token, then the cookie, like `bearer()`. The cookie match is the reference's
/// regex, `(?:^|;\s*)<name>=([^;]+)`.
pub fn token(headers: &HeaderMap, cookie_name: &str) -> Option<String> {
    if let Some(v) = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(t) = v.strip_prefix("Bearer ")
    {
        return Some(t.to_string());
    }
    n3xu5_site::cookie(headers, cookie_name)
}

#[derive(sqlx::FromRow)]
struct Row {
    user_id: i64,
    stage: String,
    handle: String,
    role: String,
    pgp_fpr: Option<String>,
    pgp_pubkey: Option<String>,
    disabled: i64,
    js_enabled: Option<i64>,
    week_start: Option<i64>,
    clock_24h: Option<i64>,
    date_format: Option<String>,
    time_zone: Option<String>,
    calendar_system: Option<String>,
    numerals: Option<String>,
    theme: Option<String>,
    text_size: Option<String>,
    udk_wrapped: Option<String>,
    udk_created_at: Option<i64>,
    data_pubkey: Option<String>,
    files_quota: Option<i64>,
    auth_time: Option<i64>,
    unfinished: i64,
}

/// `getSession`: `None` when there's no token, it's unknown or expired, the user is
/// disabled, or the stage isn't accepted.
pub async fn lookup(
    db: &SqlitePool,
    headers: &HeaderMap,
    cookie_name: &str,
    stage: Stage,
) -> sqlx::Result<Option<Session>> {
    let Some(token) = token(headers, cookie_name) else {
        return Ok(None);
    };
    let token_hash = sha256_hex(&token);
    let row: Option<Row> = sqlx::query_as(
        "SELECT s.user_id, s.stage, u.handle, u.role, u.pgp_fpr, u.pgp_pubkey, u.disabled, u.js_enabled,
                u.week_start, u.clock_24h, u.date_format, u.time_zone, u.calendar_system, u.numerals,
                u.theme, u.text_size, u.udk_wrapped, u.udk_created_at, u.data_pubkey, u.files_quota, s.auth_time,
                u.unfinished
           FROM sessions s JOIN users u ON u.id = s.user_id
          WHERE s.token_hash = ? AND s.expires_at > unixepoch()",
    )
    .bind(&token_hash)
    .fetch_optional(db)
    .await?;
    let Some(r) = row else { return Ok(None) };
    Ok(build(r, token_hash, stage))
}

/// The member `user_id` as a full-stage [`Session`] with no session row behind it, for a
/// request that proved who it is another way: an OAuth access token checked by its caller
/// (`crate::mcp`). `token_hash` is empty, so nothing keyed on the session row matches it.
/// `None` for a disabled or unknown member.
pub async fn for_user(db: &SqlitePool, user_id: UserId) -> sqlx::Result<Option<Session>> {
    member(db, user_id, Stage::Full).await
}

/// [`for_user`] at `stage`.
pub async fn member(
    db: &SqlitePool,
    user_id: UserId,
    stage: Stage,
) -> sqlx::Result<Option<Session>> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT u.id AS user_id, 'full' AS stage, u.handle, u.role, u.pgp_fpr, u.pgp_pubkey,
                u.disabled, u.js_enabled, u.week_start, u.clock_24h, u.date_format, u.time_zone,
                u.calendar_system, u.numerals, u.theme, u.text_size, u.udk_wrapped,
                u.udk_created_at, u.data_pubkey, u.files_quota, NULL AS auth_time,
                u.unfinished
           FROM users u WHERE u.id = ?",
    )
    .bind(user_id.0)
    .fetch_optional(db)
    .await?;
    Ok(row.and_then(|r| build(r, String::new(), stage)))
}

fn build(r: Row, token_hash: String, stage: Stage) -> Option<Session> {
    if r.disabled != 0 {
        return None;
    }
    let Ok(session_stage) = r.stage.parse::<SessionStage>() else {
        return None;
    };
    if stage != Stage::AllowPgp && session_stage != SessionStage::Full {
        return None;
    }
    let unfinished = r.unfinished != 0;
    if unfinished && stage != Stage::Watch {
        return None;
    }
    let Ok(role) = r.role.parse::<Role>() else {
        return None;
    };
    // Whoever invited it can open it, so whatever its row says it is nobody's crew.
    let role = if unfinished { Role::User } else { role };
    Some(Session {
        forum: None,
        user_id: UserId(r.user_id),
        handle: r.handle,
        role,
        stage: session_stage,
        token_hash,
        pgp_fpr: r.pgp_fpr,
        pgp_pubkey: r.pgp_pubkey,
        js_enabled: r.js_enabled.unwrap_or(0) != 0,
        week_start: r.week_start.unwrap_or(0),
        clock_24h: r.clock_24h.unwrap_or(1) != 0,
        date_format: r.date_format.unwrap_or_else(|| "auto".into()),
        time_zone: r.time_zone.unwrap_or_default(),
        calendar_system: r.calendar_system.unwrap_or_else(|| "gregory".into()),
        numerals: r.numerals.unwrap_or_else(|| "latn".into()),
        theme: crate::theme::Theme::parse(r.theme.as_deref().unwrap_or("")),
        text_size: crate::theme::TextSize::parse(r.text_size.as_deref().unwrap_or("")),
        udk_wrapped: r.udk_wrapped,
        udk_created_at: r.udk_created_at,
        data_pubkey: r.data_pubkey,
        files_quota: r.files_quota,
        auth_time: r.auth_time,
        unfinished,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_names_the_member_and_nothing_secret() {
        let s = Session {
            user_id: UserId(7),
            handle: "alice".into(),
            role: Role::User,
            stage: SessionStage::Full,
            token_hash: "hash-of-the-token".into(),
            pgp_fpr: None,
            pgp_pubkey: Some("public-key-armour".into()),
            js_enabled: true,
            week_start: 1,
            clock_24h: true,
            date_format: "auto".into(),
            time_zone: String::new(),
            calendar_system: "gregory".into(),
            numerals: "latn".into(),
            theme: crate::theme::Theme::Default,
            text_size: crate::theme::TextSize::Normal,
            udk_wrapped: Some("wrapped-data-key".into()),
            udk_created_at: None,
            data_pubkey: Some("data-public-key".into()),
            forum: None,
            files_quota: None,
            auth_time: None,
            unfinished: false,
        };
        let d = format!("{s:?}");
        assert!(d.contains("alice") && d.contains("Full"), "{d}");
        for secret in [
            "hash-of-the-token",
            "wrapped-data-key",
            "data-public-key",
            "public-key-armour",
        ] {
            assert!(!d.contains(secret), "{d}");
        }
    }
}
