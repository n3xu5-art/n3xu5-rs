//! `/admin/spare-key`: the key kept offline that opens sealed tickets when no admin's own key does
//! (`crate::ticket_seal`). Sealing starts only once one has been made **and tried**: the admin
//! gives the file and the phrase back, their browser opens something this server just sealed to it,
//! and sends what it read. The private half and the phrase never leave the browser.

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use n3xu5_core::Role;
use n3xu5_pgp::{Cert, Format, Payload, encrypt};
use sqlx::SqlitePool;

use super::admin_members::{admin, date, nav};
use super::{App, admin_tickets};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::session::{Session, sha256_hex};
use crate::state::AppState;
use crate::ticket_seal::readers;
use crate::util::now_secs;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/spare-key", get(page).post(set))
        .route("/admin/spare-key/challenge", post(challenge))
        .route("/admin/spare-key/try", post(answer))
}

/// Whether new tickets are sealed, for `/admin`.
pub(super) async fn state_line(db: &SqlitePool) -> Result<String, AppError> {
    Ok(match readers(db).await? {
        None => "<p class=\"err\"><strong>New tickets and reports aren't sealed yet.</strong> Anyone who reads this server's disk or a backup can read them. Sealing starts once there is a spare key that has been tried: <a href=\"/admin/spare-key\">make one</a>.</p>".into(),
        Some(r) => format!(
            "<p class=\"hint\">New tickets are sealed to {} admin{} and the <a href=\"/admin/spare-key\">spare key</a>, last tried on {}.{}</p>",
            r.admins,
            if r.admins == 1 { "" } else { "s" },
            date(Some(r.tried_at)),
            if r.without == 0 {
                String::new()
            } else {
                format!(
                    " <strong>{} can't open them</strong>, having no encryption keys yet: <a href=\"/mail/keys\">your encryption</a> makes them, for tickets from then on.",
                    if r.without == 1 { "One admin".into() } else { format!("{} admins", r.without) }
                )
            }
        ),
    })
}

async fn page(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let me = match admin(&app) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let newest: Option<(Option<i64>,)> =
        sqlx::query_as("SELECT tested_at FROM ticket_spare_keys ORDER BY id DESC LIMIT 1")
            .fetch_optional(&db)
            .await?;
    let (state_of_it, make) = match newest {
        None => ("<p><strong>There is no spare key.</strong> Tickets and reports are stored as they're written until there is one.</p>".to_string(), "make a spare key"),
        Some((None,)) => ("<p class=\"err\"><strong>The newest spare key hasn't been tried.</strong> It counts once it has.</p>".to_string(), "start again with a new one"),
        Some((Some(t),)) => (format!("<p class=\"ok\">The spare key was last tried on {}.</p>", date(Some(t))), "replace it with a new one"),
    };
    let try_it = if newest.is_some() {
        format!(
            "<h2>try it</h2>
<p>Do this from the copies you'll keep, not from this page's memory. Once or twice a year is enough after the first.</p>
<div id=\"spare-try\">{}</div>",
            admin_tickets::SPARE_FORM
        )
    } else {
        String::new()
    };
    let body = format!(
        "<h1>the spare key</h1>
{nav}
<p>Support tickets and reports are sealed so that only an admin's own key opens them, in their browser. If every admin loses theirs, <strong>every sealed ticket is lost with them</strong>, reports the law has us keep included. The spare key opens them too. It's a file and twelve words, and this server never has either.</p>
{state_of_it}
<h2>{make}</h2>
<p>Keep the file and the words in two different places, off this computer: a USB stick and a piece of paper, say. Whoever has both, and this server's data, can read every sealed ticket.{keep}</p>
{button}
<noscript><p class=\"err\">Your browser makes the key, which needs JavaScript.</p></noscript>
{try_it}
<script src=\"/tickets.mjs\" type=\"module\"></script>",
        nav = nav(),
        button = if super::account::fresh(me) {
            format!(
                "<div id=\"spare-make\"><button type=\"button\" id=\"spare-go\">{make} →</button> <span id=\"spare-made\" role=\"status\"></span></div>"
            )
        } else {
            "<p>This needs a sign-in from the last ten minutes, since whoever sets it can read every ticket from then on: <a href=\"/account/login?fresh=1\">sign in again</a>, then come back here.</p>".to_string()
        },
        keep = if newest.is_some() {
            " Keep the old one as well until the tickets sealed to it are gone."
        } else {
            ""
        },
    );
    Ok(super::doc("admin", &body, StatusCode::OK, Some(me), ""))
}

/// An admin's JSON POST from this site.
fn asked<'a>(app: &'a App, headers: &HeaderMap) -> Result<&'a Session, Box<Response>> {
    let me = super::json_session(app, headers)?;
    if me.role != Role::Admin || !origin_ok(headers) {
        use axum::response::IntoResponse as _;
        return Err(Box::new(
            AppError::new(StatusCode::FORBIDDEN, "admin only").into_response(),
        ));
    }
    Ok(me)
}

fn word(body: &Bytes, name: &str) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v[name].as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn ok() -> Response {
    crate::util::json(StatusCode::OK, "{\"ok\":true}".into())
}

/// A new spare key's public half. It counts once it's tried.
async fn set(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let me = match asked(&app, &headers) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    // Whoever sets this reads every ticket from then on, so a session left open isn't enough.
    if !super::account::fresh(me) {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "sign in again first: a spare key can only be set just after signing in",
        ));
    }
    let key = word(&body, "pubkey");
    if key.len() > 20_000
        || !Cert::from_armored(&key).is_ok_and(|c| c.can_encrypt(now_secs() as i64))
    {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "pubkey: an armored PGP public key that can encrypt",
        ));
    }
    let db = state.db().await;
    admin_tickets::record(&db, me, "make a spare key for tickets").await?;
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM ticket_spare_keys WHERE tested_at IS NULL")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO ticket_spare_keys (pubkey) VALUES (?)")
        .bind(&key)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(ok())
}

const NEWEST: &str = "SELECT id, pubkey FROM ticket_spare_keys ORDER BY id DESC LIMIT 1";

/// Something only the newest spare key opens.
async fn challenge(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if let Err(r) = asked(&app, &headers) {
        return Ok(*r);
    }
    let db = state.db().await;
    let Some((id, key)): Option<(i64, String)> = sqlx::query_as(NEWEST).fetch_optional(&db).await?
    else {
        return Err(AppError::new(
            StatusCode::NOT_FOUND,
            "make a spare key first",
        ));
    };
    let secret = crate::idp::new_token();
    let sealed = Cert::from_armored(&key)
        .and_then(|c| {
            encrypt(
                &[&c],
                Payload::Text(&secret),
                Format::Armored,
                now_secs() as i64,
            )
        })
        .map_err(|_| AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "sealing failed"))?;
    sqlx::query("UPDATE ticket_spare_keys SET challenge = ? WHERE id = ?")
        .bind(sha256_hex(&secret))
        .bind(id)
        .execute(&db)
        .await?;
    let sealed = String::from_utf8(sealed).expect("armor is ASCII");
    Ok(crate::util::json(
        StatusCode::OK,
        serde_json::json!({ "challenge": sealed }).to_string(),
    ))
}

/// What the spare key read. Right once, and it counts as tried; from the first time on, new
/// tickets are sealed.
async fn answer(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let me = match asked(&app, &headers) {
        Ok(s) => s,
        Err(r) => return Ok(*r),
    };
    let db = state.db().await;
    let right = sqlx::query(
        "UPDATE ticket_spare_keys SET tested_at = unixepoch(), challenge = NULL
          WHERE challenge = ? AND id = (SELECT MAX(id) FROM ticket_spare_keys)",
    )
    .bind(sha256_hex(&word(&body, "answer")))
    .execute(&db)
    .await?
    .rows_affected();
    if right == 0 {
        return Err(AppError::new(
            StatusCode::BAD_REQUEST,
            "that isn't what the spare key reads",
        ));
    }
    admin_tickets::record(&db, me, "try the spare key for tickets").await?;
    Ok(ok())
}
