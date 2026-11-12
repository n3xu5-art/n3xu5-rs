//! `/chat`: in-site chat is dropped (D-8, answered 2026-10-30): Matrix and IRC cover it. The
//! hub's chat tile and the nav (both kept for parity) still lead here, so this page says so
//! and links to those networks, with the reference's own `chatNetworksPanel` (its IRC and
//! Matrix cards). The addresses come from `[env]` as the reference's `[vars]` did:
//! `CHAT_IRC_HOST`, `CHAT_IRC_TLS_PORT` (default 6697), `CHAT_IRC_CHANNEL` (default `#n3xu5`),
//! `CHAT_MATRIX_HOMESERVER`, `CHAT_MATRIX_CLIENT_URL`, `CHAT_MATRIX_ROOM`. Unset, a card says
//! "not set up yet" (and tells admins where to set it). Every value is checked and escaped.

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use n3xu5_api::federation::{Homeserver, MatrixClient};
use n3xu5_core::Role;

use super::{App, esc};
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/chat", any(page))
        .route("/chat/", any(page))
        .route("/chat/{*rest}", any(page))
        .route("/.well-known/matrix/client", get(matrix_discovery))
}

/// Matrix client discovery, as the reference serves it: public, CORS `*`, and 404 until
/// `CHAT_MATRIX_HOMESERVER` holds a valid host. Federation is off, so there is no `/server` file.
fn matrix_client(hs: &str) -> Option<MatrixClient> {
    host_ok(hs).then(|| MatrixClient {
        homeserver: Homeserver {
            base_url: format!("https://{hs}"),
        },
    })
}

async fn matrix_discovery(State(state): State<AppState>) -> Response {
    let hs = state
        .0
        .env
        .get("CHAT_MATRIX_HOMESERVER")
        .map_or("", String::as_str);
    match matrix_client(hs).and_then(|m| serde_json::to_string(&m).ok()) {
        Some(json) => (
            [
                (CONTENT_TYPE, "application/json"),
                (ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            ],
            json,
        )
            .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            [(CONTENT_TYPE, "text/plain; charset=utf-8")],
            "not found",
        )
            .into_response(),
    }
}

fn host_ok(v: &str) -> bool {
    (1..=253).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// The reference's `chatNetworksPanel`.
fn networks<'a>(env: impl Fn(&str) -> &'a str, admin: bool) -> String {
    let irc = Some(env("CHAT_IRC_HOST")).filter(|h| host_ok(h));
    let port = Some(env("CHAT_IRC_TLS_PORT"))
        .filter(|p| (2..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or("6697");
    let chan = Some(env("CHAT_IRC_CHANNEL"))
        .filter(|c| {
            c.strip_prefix('#').is_some_and(|n| {
                (1..=50).contains(&n.len())
                    && n.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
            })
        })
        .unwrap_or("#n3xu5");
    let hs = Some(env("CHAT_MATRIX_HOMESERVER")).filter(|h| host_ok(h));
    let client = Some(env("CHAT_MATRIX_CLIENT_URL")).filter(|u| {
        u.starts_with("https://")
            && u.len() > 8
            && !u
                .bytes()
                .any(|b| b.is_ascii_whitespace() || b"\"<>".contains(&b))
    });
    let room = Some(env("CHAT_MATRIX_ROOM")).filter(|r| {
        r.starts_with(['#', '!'])
            && r[1..].split_once(':').is_some_and(|(local, server)| {
                !local.is_empty()
                    && !local.bytes().any(|b| b.is_ascii_whitespace())
                    && host_ok(server)
            })
    });
    let unset = |names: &str| {
        format!(
            "<p class=\"hint\">not set up yet.{}</p>",
            if admin {
                format!(" Set {names} in n3xu5d's config (<code>[env]</code>) and restart it.")
            } else {
                " Ask an admin.".into()
            }
        )
    };
    let irc_card = match irc {
        Some(h) => format!(
            "<p>server <code>{h}</code>, TLS port <code>{p}</code>, channel <code>{c}</code></p>
<p><a class=\"cta\" href=\"ircs://{h}:{p}/{cn}\">open in your IRC client →</a></p>
<p class=\"hint\">Use TLS. IRC chat is <strong>not</strong> end-to-end encrypted and is not tied to your n3xu5 account.</p>",
            h = esc(h),
            p = esc(port),
            c = esc(chan),
            cn = esc(&chan[1..]),
        ),
        None => unset("<code>CHAT_IRC_HOST</code>"),
    };
    let mx_card = match hs {
        Some(h) => format!(
            "<p>homeserver <code>{}</code>{}</p>
<p>{}{}</p>
<p class=\"hint\">Matrix rooms can be end-to-end encrypted — turn that on per room. Your account here is separate from your n3xu5 login.</p>",
            esc(h),
            room.map(|r| format!(", room <code>{}</code>", esc(r))).unwrap_or_default(),
            client
                .map(|c| format!("<a class=\"cta\" href=\"{}\" rel=\"noopener noreferrer\">open web client →</a> ", esc(c)))
                .unwrap_or_default(),
            room.map(|r| format!(
                "<a class=\"cta\" href=\"https://matrix.to/#/{}\" rel=\"noopener noreferrer\">open via matrix.to →</a>",
                esc(&super::encode_uri_component(r))
            ))
            .unwrap_or_default(),
        ),
        None => unset("<code>CHAT_MATRIX_HOMESERVER</code>"),
    };
    format!(
        "<h2>other ways to talk</h2><div class=\"chat-cards\"><div class=\"panel\"><h2>IRC</h2>{irc_card}</div><div class=\"panel\"><h2>Matrix</h2>{mx_card}</div></div>"
    )
}

async fn page(app: App, State(state): State<AppState>) -> Response {
    let Some(sess) = app.session.as_ref() else {
        return super::sign_in(&app.site, "/chat");
    };
    let body = format!(
        "<h1>chat</h1>
<p class=\"hint\">n3xu5 doesn't run its own chat any more: talk on IRC or Matrix instead. Matrix rooms are end-to-end encrypted by default. IRC is encrypted between you and the server only, and the server keeps no history: messages reach whoever is in the channel at the time. <a href=\"/mail\">Mail</a> and the <a href=\"/board\">board</a> are encrypted here too.</p>
{}
<p class=\"hint\"><a href=\"/hub\">← home</a></p>",
        networks(
            |k| state.0.env.get(k).map_or("", String::as_str),
            sess.role == Role::Admin
        )
    );
    super::doc("chat", &body, StatusCode::OK, Some(sess), "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_discovery_from_config_checked() {
        let m = matrix_client("matrix.example.org").unwrap();
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"m.homeserver":{"base_url":"https://matrix.example.org"}}"#
        );
        assert!(matrix_client("").is_none());
        assert!(matrix_client("x\"><script>").is_none());
    }

    #[test]
    fn cards_from_config_checked_and_escaped() {
        let none = networks(|_| "", false);
        assert_eq!(none.matches("not set up yet. Ask an admin.").count(), 2);
        assert!(
            networks(|_| "", true).contains("Set <code>CHAT_IRC_HOST</code> in n3xu5d's config")
        );

        let env = |k: &str| match k {
            "CHAT_IRC_HOST" => "irc.n3xu5.art",
            "CHAT_IRC_CHANNEL" => "#crew",
            "CHAT_MATRIX_HOMESERVER" => "matrix.n3xu5.art",
            "CHAT_MATRIX_CLIENT_URL" => "https://element.n3xu5.art",
            "CHAT_MATRIX_ROOM" => "#general:n3xu5.art",
            _ => "",
        };
        let set = networks(env, false);
        assert!(
            set.contains("href=\"ircs://irc.n3xu5.art:6697/crew\""),
            "{set}"
        );
        assert!(set.contains("href=\"https://element.n3xu5.art\""));
        assert!(set.contains("href=\"https://matrix.to/#/%23general%3An3xu5.art\""));

        let hostile = |k: &str| match k {
            "CHAT_IRC_HOST" => "evil\"><script>",
            "CHAT_MATRIX_HOMESERVER" => "m.example",
            "CHAT_MATRIX_CLIENT_URL" => "javascript:alert(1)",
            "CHAT_MATRIX_ROOM" => "#x:bad host",
            _ => "",
        };
        let h = networks(hostile, false);
        assert!(!h.contains("<script>") && !h.contains("javascript:"), "{h}");
        assert!(!h.contains("matrix.to"), "a malformed room is dropped");
    }
}
