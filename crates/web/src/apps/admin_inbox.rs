//! `/admin/inbox`: mail to the reserved names, for the people who hold that inbox (`docs/design/ROLE-MAILBOXES.md`).
//! It only reads. Nobody signs in as `support`, and nothing here sends a letter.

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;

use super::admin_members::{admin, nav};
use super::admin_tickets::record;
use super::support::minute;
use super::{App, esc};
use crate::error::AppError;
use crate::role_mail::{self, Reader, defang};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/inbox", get(list))
        .route("/admin/inbox/{id}", get(one))
}

async fn list(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let me = try_r!(admin(&app));
    let db = state.db().await;
    let holders = role_mail::holders(&db).await?;
    let mine: Vec<&str> = holders
        .iter()
        .filter(|(_, h, _)| *h == me.handle)
        .map(|(g, _, _)| g.as_str())
        .collect();
    let reader = Reader {
        user: me.user_id.0,
        connector: false,
    };
    let rows: String = role_mail::list(&db, reader, None, None, 100)
        .await?
        .iter()
        .map(|m| {
            format!(
                "<tr><td><a href=\"/admin/inbox/{}\">{}</a></td><td>{}</td><td>{}</td><td>{} UTC</td></tr>\n",
                m.id,
                esc(if m.subject.trim().is_empty() { "(no subject)" } else { &m.subject }),
                esc(&m.address),
                esc(&m.sender),
                minute(m.received_at)
            )
        })
        .collect();
    let mail = if mine.is_empty() {
        "<p>You do not hold an inbox, so you see no mail here.</p>".to_string()
    } else if rows.is_empty() {
        "<p>No mail.</p>".to_string()
    } else {
        format!(
            "<table class=\"stack\"><tr><th>subject</th><th>to</th><th>from</th><th>arrived</th></tr>\n{rows}</table>"
        )
    };
    let who: String = role_mail::GROUPS
        .iter()
        .map(|g| {
            let names: Vec<String> = holders
                .iter()
                .filter(|(of, _, _)| of == g)
                .map(|(_, h, connector)| {
                    format!(
                        "{}{}",
                        esc(h),
                        if *connector {
                            ", and Claude for them"
                        } else {
                            ""
                        }
                    )
                })
                .collect();
            format!(
                "<li><strong>{g}</strong>: {}</li>\n",
                if names.is_empty() {
                    "nobody".into()
                } else {
                    names.join("; ")
                }
            )
        })
        .collect();
    let days = &state.0.config.limits.retention;
    Ok(super::doc(
        "inbox",
        &format!(
            "<h1>inbox</h1>\n{}
<p class=\"hint\">Mail to names such as abuse@ and support@. It is not encrypted. Each letter goes after {} days, or {} days after somebody opens it.</p>
{mail}
<h2>who holds an inbox</h2>
<ul>
{who}</ul>
<p class=\"hint\">Only a person with access to the server can change this. Each change is in <a href=\"/admin/log\">what admins did</a>.</p>",
            nav(),
            days.role_mail_days,
            days.role_mail_opened_days
        ),
        StatusCode::OK,
        app.session.as_ref(),
        "",
    ))
}

async fn one(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, AppError> {
    let me = try_r!(admin(&app));
    let db = state.db().await;
    let reader = Reader {
        user: me.user_id.0,
        connector: false,
    };
    let Some(m) = role_mail::open(&db, reader, id).await? else {
        return Err(AppError::not_found());
    };
    // If this cannot be written, nobody reads the letter.
    record(&db, me, &format!("opened role mail {id}")).await?;
    let checks = if m.auth.is_empty() { "none" } else { &m.auth };
    Ok(super::doc(
        "inbox",
        &format!(
            "<h1>{}</h1>
<p class=\"hint\"><a href=\"/admin/inbox\">← inbox</a></p>
<p>To: {}<br>From: {}<br>Arrived: {} UTC<br>Checks of the sender: {}<br>Attachments that we did not keep: {}</p>
<pre style=\"white-space:pre-wrap;overflow-wrap:anywhere\">{}</pre>
<p class=\"hint\">Anybody can write any name in \"From\". You cannot press the links here, because a report can name a bad page.</p>",
            esc(if m.subject.trim().is_empty() { "(no subject)" } else { &m.subject }),
            esc(&m.address),
            esc(&m.sender),
            minute(m.received_at),
            esc(checks),
            m.attachments,
            esc(&defang(&m.body))
        ),
        StatusCode::OK,
        app.session.as_ref(),
        "",
    ))
}
