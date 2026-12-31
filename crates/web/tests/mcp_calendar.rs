//! The calendar connector (docs/CONNECTOR-CALENDAR.md) through the real router: `/mcp` on the
//! co-op answers only a `calendar`-scoped token, its tools read and change the member's own
//! calendar and nobody else's, and the IdP side (a `--scope calendar --refresh` client, consent
//! text, AS metadata, refresh tokens that rotate and die with a password change) holds.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use common::*;
use n3xu5_web::admin::{AdminError, NewClient, add_oidc_client};
use n3xu5_web::state::AppState;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CB: &str = "https://claude.ai/api/mcp/auth_callback";

async fn user_id(state: &AppState, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

/// An access token for `handle` with `scope`, straight into `oidc_tokens`.
async fn token(state: &AppState, handle: &str, scope: &str) -> String {
    let tok = format!("tok-{handle}-{}", scope.replace(' ', "-"));
    sqlx::query(
        "INSERT OR IGNORE INTO sso_clients (rp_id, secret_hash, redirects, oidc)
         VALUES ('claude-calendar', '', '[]', 1)",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, scope, expires_at)
         VALUES (?, 'claude-calendar', ?, ?, unixepoch() + 600)",
    )
    .bind(n3xu5_web::session::sha256_hex(&tok))
    .bind(user_id(state, handle).await)
    .bind(scope)
    .execute(&state.db().await)
    .await
    .unwrap();
    tok
}

fn coop(state: &AppState) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c
}

async fn rpc(c: &mut Client, tok: Option<&str>, msg: Value) -> Res {
    let mut req = Request::post("/mcp").header("content-type", "application/json");
    if let Some(t) = tok {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    c.send(req, Body::from(msg.to_string())).await
}

/// `tools/call` `name` with `args`; returns the result (`isError`, `structuredContent`, …).
async fn call(c: &mut Client, tok: &str, name: &str, args: Value) -> Value {
    let r = rpc(
        c,
        Some(tok),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":name,"arguments":args}}),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["id"], 7);
    v["result"].clone()
}

fn titles(list: &Value) -> Vec<String> {
    list["structuredContent"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn without_a_calendar_token_mcp_points_at_the_resource_metadata() {
    let (_, state) = Client::new().await;
    let mut c = coop(&state);
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}});
    let openid_only = token(&state, "alice", "openid profile").await;
    for tok in [
        None,
        Some("nope"),
        Some("alice"),
        Some(openid_only.as_str()),
    ] {
        let r = rpc(&mut c, tok, init.clone()).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{tok:?}");
        let www = r.headers.get("www-authenticate").unwrap().to_str().unwrap();
        assert!(
            www.contains(
                "resource_metadata=\"https://n3xu5.art/.well-known/oauth-protected-resource/mcp\""
            ),
            "{www}"
        );
    }
    // A session cookie is not a token either.
    c.jar.insert("n3xu5_session".into(), "alice".into());
    let r = rpc(&mut c, None, init.clone()).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // The metadata names the IdP as the authorization server.
    let mut c = coop(&state);
    for path in [
        "/.well-known/oauth-protected-resource/mcp",
        "/.well-known/oauth-protected-resource",
    ] {
        let r = c.get(path).await;
        assert_eq!(r.status, StatusCode::OK, "{path}");
        let m: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(m["resource"], "https://n3xu5.art/mcp");
        assert_eq!(m["authorization_servers"], json!(["https://sso.n3xu5.art"]));
        assert!(
            m["scopes_supported"]
                .as_array()
                .unwrap()
                .contains(&json!("calendar"))
        );
    }
    // Only on the co-op.
    let mut idp = Client::on(&state);
    let r = idp.get("/.well-known/oauth-protected-resource/mcp").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = rpc(&mut idp, Some(&openid_only), init).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // A disabled member's token stops working.
    let tok = token(&state, "bob", "openid calendar").await;
    let mut c = coop(&state);
    let ping = json!({"jsonrpc":"2.0","id":2,"method":"ping"});
    assert_eq!(
        rpc(&mut c, Some(&tok), ping.clone()).await.status,
        StatusCode::OK
    );
    sqlx::query("UPDATE users SET disabled = 1 WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    assert_eq!(
        rpc(&mut c, Some(&tok), ping).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn the_protocol_basics() {
    let (_, state) = Client::new().await;
    let tok = token(&state, "bob", "openid calendar").await;
    let mut c = coop(&state);

    let r = rpc(
        &mut c,
        Some(&tok),
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.headers.get("cache-control").unwrap(), "no-store");
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["result"]["protocolVersion"], "2025-03-26");
    assert!(v["result"]["capabilities"]["tools"].is_object());
    let r = rpc(
        &mut c,
        Some(&tok),
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}),
    )
    .await;
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(
        v["result"]["protocolVersion"], "2025-06-18",
        "our newest instead"
    );

    // A notification is accepted with no body.
    let r = rpc(
        &mut c,
        Some(&tok),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert!(r.body.is_empty());

    let r = rpc(
        &mut c,
        Some(&tok),
        json!({"jsonrpc":"2.0","id":"x","method":"tools/list"}),
    )
    .await;
    let v: Value = serde_json::from_str(&r.body).unwrap();
    let names: Vec<&str> = v["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for n in [
        "list_events",
        "get_event",
        "free_busy",
        "list_calendars",
        "create_event",
        "update_event",
        "delete_event",
    ] {
        assert!(names.contains(&n), "{n} in {names:?}");
    }

    let r = rpc(
        &mut c,
        Some(&tok),
        json!({"jsonrpc":"2.0","id":3,"method":"resources/list"}),
    )
    .await;
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["error"]["code"], -32601);
    let r = c
        .send(
            Request::post("/mcp").header("authorization", format!("Bearer {tok}")),
            Body::from("{not json"),
        )
        .await;
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["error"]["code"], -32700);

    // No stream to open, nothing to end.
    for method in ["GET", "DELETE"] {
        let r = c
            .send(
                Request::builder()
                    .method(method)
                    .uri("/mcp")
                    .header("authorization", format!("Bearer {tok}")),
                Body::empty(),
            )
            .await;
        assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
    }
    // A browser page on another site can't drive it.
    let r = c
        .send(
            Request::post("/mcp")
                .header("authorization", format!("Bearer {tok}"))
                .header("origin", "https://evil.example"),
            Body::from(json!({"jsonrpc":"2.0","id":1,"method":"ping"}).to_string()),
        )
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn events_round_trip_on_the_members_own_calendar() {
    let (_, state) = Client::new().await;
    let tok = token(&state, "bob", "openid calendar").await;
    let mut c = coop(&state);

    let cals = call(&mut c, &tok, "list_calendars", json!({})).await;
    let bob = user_id(&state, "bob").await;
    assert_eq!(
        cals["structuredContent"]["calendars"][0]["id"],
        format!("me:{bob}")
    );

    // Times need an offset.
    let bad = call(
        &mut c,
        &tok,
        "create_event",
        json!({"title":"Dentist","start":"2026-12-15T09:00:00"}),
    )
    .await;
    assert_eq!(bad["isError"], true);

    let made = call(
        &mut c,
        &tok,
        "create_event",
        json!({"title":"Dentist","start":"2026-12-15T09:00:00-05:00","end":"2026-12-15T10:00:00-05:00","location":"Main St"}),
    )
    .await;
    assert_eq!(made["isError"], false, "{made}");
    let ev = &made["structuredContent"]["event"];
    assert_eq!(ev["start"], "2026-12-15T14:00:00Z");
    assert_eq!(ev["end"], "2026-12-15T15:00:00Z");
    assert_eq!(ev["project"], format!("me:{bob}"));
    assert_eq!(
        ev["visibility"], "private",
        "private by default, named as the tools name it"
    );
    let id = ev["id"].as_i64().unwrap();

    let week = json!({"start":"2026-12-14T00:00:00Z","end":"2026-12-21T00:00:00Z"});
    let list = call(&mut c, &tok, "list_events", week.clone()).await;
    assert_eq!(titles(&list), vec!["Dentist"]);
    assert_eq!(list["structuredContent"]["events"][0]["mine"], true);

    let fb = call(&mut c, &tok, "free_busy", week.clone()).await;
    assert_eq!(
        fb["structuredContent"]["busy"],
        json!([{"start":"2026-12-15T14:00:00Z","end":"2026-12-15T15:00:00Z"}])
    );
    assert_eq!(fb["structuredContent"]["free"].as_array().unwrap().len(), 2);

    let moved = call(
        &mut c,
        &tok,
        "update_event",
        json!({"id": id, "start":"2026-12-16T13:00:00Z","end":"2026-12-16T14:00:00Z","title":"Dentist (moved)"}),
    )
    .await;
    assert_eq!(moved["isError"], false, "{moved}");
    assert_eq!(
        moved["structuredContent"]["event"]["start"],
        "2026-12-16T13:00:00Z"
    );
    let got = call(&mut c, &tok, "get_event", json!({"id": id})).await;
    assert_eq!(got["isError"], false, "{got}");
    assert!(
        got["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Dentist (moved)")
    );
    // Every reply names visibility as the tools do: never the stored `crew` (12-16).
    assert!(
        !got["content"][0]["text"].as_str().unwrap().contains("crew"),
        "{got}"
    );
    assert_eq!(
        list["structuredContent"]["events"][0]["visibility"],
        "private"
    );
    let shown = call(
        &mut c,
        &tok,
        "update_event",
        json!({"id": id, "visibility": "public"}),
    )
    .await;
    assert_eq!(
        shown["structuredContent"]["event"]["visibility"], "public",
        "{shown}"
    );
    let hidden = call(
        &mut c,
        &tok,
        "update_event",
        json!({"id": id, "visibility": "private"}),
    )
    .await;
    assert_eq!(
        hidden["structuredContent"]["event"]["visibility"], "private",
        "{hidden}"
    );
    let nothing = call(&mut c, &tok, "update_event", json!({"id": id})).await;
    assert_eq!(nothing["isError"], true);

    // A weekly series shows once a week.
    call(
        &mut c,
        &tok,
        "create_event",
        json!({"title":"Standup","start":"2026-12-01T15:00:00Z","end":"2026-12-01T15:15:00Z","recurrence":"weekly"}),
    )
    .await;
    let month = json!({"start":"2026-12-01T00:00:00Z","end":"2026-12-31T00:00:00Z"});
    let list = call(&mut c, &tok, "list_events", month).await;
    let standups = titles(&list).iter().filter(|t| *t == "Standup").count();
    assert_eq!(standups, 5, "Dec 1, 8, 15, 22, 29");

    let gone = call(&mut c, &tok, "delete_event", json!({"id": id})).await;
    assert_eq!(gone["isError"], false, "{gone}");
    let list = call(&mut c, &tok, "list_events", week).await;
    assert!(!titles(&list).contains(&"Dentist (moved)".to_string()));

    // A year at most.
    let long = call(
        &mut c,
        &tok,
        "list_events",
        json!({"start":"2026-01-01T00:00:00Z","end":"2028-01-01T00:00:00Z"}),
    )
    .await;
    assert_eq!(long["isError"], true);
}

#[tokio::test]
async fn a_token_never_reaches_another_members_private_events() {
    let (_, state) = Client::new().await;
    let bob = token(&state, "bob", "openid calendar").await;
    let carol = token(&state, "carol", "openid calendar").await;
    let mut c = coop(&state);
    let made = call(
        &mut c,
        &carol,
        "create_event",
        json!({"title":"Carol private","start":"2026-12-15T14:00:00Z","end":"2026-12-15T15:00:00Z"}),
    )
    .await;
    let id = made["structuredContent"]["event"]["id"].as_i64().unwrap();
    let carol_id = user_id(&state, "carol").await;

    let week = json!({"start":"2026-12-14T00:00:00Z","end":"2026-12-21T00:00:00Z"});
    let list = call(&mut c, &bob, "list_events", week.clone()).await;
    assert!(!titles(&list).contains(&"Carol private".to_string()));
    let fb = call(&mut c, &bob, "free_busy", week).await;
    assert_eq!(fb["structuredContent"]["busy"], json!([]));
    for (name, args) in [
        ("get_event", json!({"id": id})),
        ("update_event", json!({"id": id, "title": "pwned"})),
        ("delete_event", json!({"id": id})),
        (
            "create_event",
            json!({"title":"x","start":"2026-12-15T14:00:00Z","calendar": format!("me:{carol_id}")}),
        ),
    ] {
        let r = call(&mut c, &bob, name, args).await;
        assert_eq!(r["isError"], true, "{name}: {r}");
    }
    let title: String = sqlx::query_scalar("SELECT title FROM events WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(title, "Carol private");
}

// ── the IdP side ─────────────────────────────────────────────────────────────────────────

fn b64u(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

async fn register(state: &AppState) -> String {
    add_oidc_client(
        &state.db().await,
        &NewClient {
            id: "claude-calendar",
            redirects: &[CB.to_string()],
            label: "Claude",
            public: false,
            first_party: false,
            require_scope: "connector:claude",
            pkce_optional: false,
            extra_scopes: "calendar",
            refresh: true,
        },
    )
    .await
    .unwrap()
    .expect("a confidential client's secret")
}

async fn token_req(c: &mut Client, secret: &str, fields: &[(&str, &str)]) -> (StatusCode, Value) {
    let mut body: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!("{k}={}", enc(v)))
        .collect();
    body.push("client_id=claude-calendar".into());
    body.push(format!("client_secret={}", enc(secret)));
    let r = c
        .send(
            Request::post("/oidc/token")
                .header("content-type", "application/x-www-form-urlencoded"),
            Body::from(body.join("&")),
        )
        .await;
    (r.status, serde_json::from_str(&r.body).unwrap())
}

fn pkce() -> (String, String) {
    let mut v = [0u8; 32];
    getrandom::getrandom(&mut v).unwrap();
    let verifier = b64u(&v);
    let challenge = b64u(&Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// The signed-in member presses "continue" on the consent page: the code Claude gets.
async fn accept(c: &mut Client, challenge: &str) -> String {
    let accept = c
        .post(
            "/oidc/authorize",
            &[
                ("step", "consent"),
                ("response_type", "code"),
                ("client_id", "claude-calendar"),
                ("redirect_uri", CB),
                ("scope", "openid calendar"),
                ("state", "s"),
                ("code_challenge", challenge),
                ("code_challenge_method", "S256"),
            ],
        )
        .await;
    let loc = accept.next().expect("continue to Claude");
    url::Url::parse(&loc)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "code")
        .unwrap()
        .1
        .into_owned()
}

async fn redeem(c: &mut Client, secret: &str, code: &str, verifier: &str) -> (StatusCode, Value) {
    let fields = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", CB),
        ("code_verifier", verifier),
    ];
    token_req(c, secret, &fields).await
}

async fn grant(state: &AppState, handle: &str) {
    sqlx::query(
        "INSERT INTO grants (user_id, scope) SELECT id, 'connector:claude' FROM users WHERE handle = ?",
    )
    .bind(handle)
    .execute(&state.db().await)
    .await
    .unwrap();
}

/// Claude, connected for carol: an access token, a refresh token, and a code it has not redeemed.
struct Connected {
    secret: String,
    access: String,
    refresh: String,
    code: String,
    verifier: String,
}

async fn connect(c: &mut Client, state: &AppState) -> Connected {
    let secret = register(state).await;
    grant(state, "carol").await;
    c.login("carol", "correct-horse-battery").await;
    let (verifier, challenge) = pkce();
    let first = accept(c, &challenge).await;
    let (s, tok) = redeem(c, &secret, &first, &verifier).await;
    assert_eq!(s, StatusCode::OK, "{tok}");
    let code = accept(c, &challenge).await;
    let text = |k: &str| tok[k].as_str().unwrap().to_string();
    Connected {
        access: text("access_token"),
        refresh: text("refresh_token"),
        secret,
        code,
        verifier,
    }
}

/// The access token at `/mcp` and at userinfo.
async fn answers(state: &AppState, access: &str) -> [StatusCode; 2] {
    let ping = json!({"jsonrpc":"2.0","id":1,"method":"ping"});
    let mcp = rpc(&mut coop(state), Some(access), ping).await.status;
    let ask = Request::get("/oidc/userinfo").header("authorization", format!("Bearer {access}"));
    let who = Client::on(state).send(ask, Body::empty()).await.status;
    [mcp, who]
}

/// Nothing that Claude holds works, and trying it gives it nothing new.
async fn assert_stopped(state: &AppState, k: &Connected, why: &str) {
    let refused = [StatusCode::UNAUTHORIZED; 2];
    assert_eq!(answers(state, &k.access).await, refused, "{why}");
    let mut c = Client::on(state);
    let fields = [
        ("grant_type", "refresh_token"),
        ("refresh_token", k.refresh.as_str()),
    ];
    for (s, e) in [
        token_req(&mut c, &k.secret, &fields).await,
        redeem(&mut c, &k.secret, &k.code, &k.verifier).await,
    ] {
        // A client that is gone can't even say who it is.
        let expected = if why == "the client is gone" {
            (StatusCode::UNAUTHORIZED, "invalid_client")
        } else {
            (StatusCode::BAD_REQUEST, "invalid_grant")
        };
        assert_eq!((s, e["error"].as_str().unwrap()), expected, "{why}: {e}");
    }
}

#[tokio::test]
async fn claude_signs_in_gets_a_refresh_token_and_loses_it_with_the_password() {
    let (mut c, state) = Client::new().await;
    let secret = register(&state).await;
    c.login("carol", "correct-horse-battery").await;

    let (verifier, challenge) = pkce();
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("response_type", "code")
        .append_pair("client_id", "claude-calendar")
        .append_pair("redirect_uri", CB)
        .append_pair("scope", "calendar")
        .append_pair("state", "s")
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    let url = format!("/oidc/authorize?{}", q.finish());

    // Only members holding the connector grant (or admins).
    let r = c.get(&url).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    grant(&state, "carol").await;
    let consent = c.get(&url).await;
    assert_eq!(consent.status, StatusCode::OK);
    assert!(
        consent
            .body
            .contains("read, add, change and delete events on your calendar"),
        "{}",
        consent.body
    );
    let code = accept(&mut c, &challenge).await;
    let (s, tok) = redeem(&mut c, &secret, &code, &verifier).await;
    assert_eq!(s, StatusCode::OK, "{tok}");
    let access = tok["access_token"].as_str().unwrap().to_string();
    let refresh = tok["refresh_token"].as_str().unwrap().to_string();

    // The token works on /mcp.
    let mut co = coop(&state);
    let r = rpc(
        &mut co,
        Some(&access),
        json!({"jsonrpc":"2.0","id":1,"method":"ping"}),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // Refreshing rotates: a new pair, and the old refresh token is spent.
    let (s, next) = token_req(
        &mut c,
        &secret,
        &[("grant_type", "refresh_token"), ("refresh_token", &refresh)],
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{next}");
    let refresh2 = next["refresh_token"].as_str().unwrap().to_string();
    assert_ne!(refresh2, refresh);
    let r = rpc(
        &mut co,
        Some(next["access_token"].as_str().unwrap()),
        json!({"jsonrpc":"2.0","id":1,"method":"ping"}),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let (s, e) = token_req(
        &mut c,
        &secret,
        &[("grant_type", "refresh_token"), ("refresh_token", &refresh)],
    )
    .await;
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_grant"))
    );
    let (s, _) = token_req(
        &mut c,
        "wrong-secret",
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh2),
        ],
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // Changing the password disconnects it.
    let ok = c
        .post(
            "/password",
            &[
                ("current", "correct-horse-battery"),
                ("next", "a-new-long-password"),
                ("confirm", "a-new-long-password"),
            ],
        )
        .await;
    assert!(ok.body.contains("Password changed"), "{}", ok.body);
    let (s, _) = token_req(
        &mut c,
        &secret,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh2),
        ],
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn taking_the_permission_away_stops_claude_at_once() {
    for (why, sql) in [
        (
            "the grant is gone",
            "DELETE FROM grants WHERE scope = 'connector:claude'",
        ),
        (
            "the client is gone",
            "DELETE FROM sso_clients WHERE rp_id = 'claude-calendar'",
        ),
        (
            "the member is disabled",
            "UPDATE users SET disabled = 1 WHERE handle = 'carol'",
        ),
    ] {
        let (mut c, state) = Client::new().await;
        let k = connect(&mut c, &state).await;
        assert_eq!(answers(&state, &k.access).await, [StatusCode::OK; 2]);
        sqlx::query(sql).execute(&state.db().await).await.unwrap();
        assert_stopped(&state, &k, why).await;
    }
}

#[tokio::test]
async fn a_member_who_is_an_admin_no_longer_loses_claude_too() {
    let (mut c, state) = Client::new().await;
    let db = state.db().await;
    let k = connect(&mut c, &state).await;
    for sql in [
        "UPDATE users SET role = 'admin' WHERE handle = 'carol'",
        "DELETE FROM grants WHERE scope = 'connector:claude'",
    ] {
        sqlx::query(sql).execute(&db).await.unwrap();
        assert_eq!(answers(&state, &k.access).await, [StatusCode::OK; 2]);
    }
    sqlx::query("UPDATE users SET role = 'user' WHERE handle = 'carol'")
        .execute(&db)
        .await
        .unwrap();
    assert_stopped(&state, &k, "no longer an admin").await;
}

#[tokio::test]
async fn crew_hold_every_crew_grant_and_no_other() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let alices = token(&state, "alice", "openid calendar").await;
    let role: String = sqlx::query_scalar("SELECT role FROM users WHERE handle = 'alice'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(role, "crew");
    for (needs, status) in [
        ("crew:git", StatusCode::OK),
        ("connector:claude", StatusCode::UNAUTHORIZED),
        ("crewgit", StatusCode::UNAUTHORIZED),
    ] {
        sqlx::query("UPDATE sso_clients SET require_scope = ? WHERE rp_id = 'claude-calendar'")
            .bind(needs)
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(answers(&state, &alices).await, [status; 2], "{needs}");
    }
}

#[tokio::test]
async fn a_new_password_stops_claude_at_once() {
    let (mut c, state) = Client::new().await;
    let k = connect(&mut c, &state).await;
    let r = c
        .post(
            "/password",
            &[
                ("current", "correct-horse-battery"),
                ("next", "a-new-long-password"),
                ("confirm", "a-new-long-password"),
            ],
        )
        .await;
    assert!(r.body.contains("Password changed"), "{}", r.body);
    assert_stopped(&state, &k, "a new password").await;
}

#[tokio::test]
async fn sign_out_everywhere_stops_claude_at_once_and_only_for_that_member() {
    let (mut c, state) = Client::new().await;
    let k = connect(&mut c, &state).await;
    let bobs = token(&state, "bob", "openid calendar").await;
    grant(&state, "bob").await;
    let carol = user_id(&state, "carol").await.to_string();
    let mut root = coop(&state);
    root.jar.insert("n3xu5_session".into(), "root".into());
    root.post(
        "/admin/members/act",
        &[("id", &carol), ("action", "signout")],
    )
    .await;
    assert_stopped(&state, &k, "signed out everywhere").await;
    assert_eq!(answers(&state, &bobs).await, [StatusCode::OK; 2]);
}

#[tokio::test]
async fn only_calendar_clients_get_the_scope_or_refresh_tokens() {
    let (_, state) = Client::new().await;
    let db = state.db().await;
    let err = add_oidc_client(
        &db,
        &NewClient {
            id: "too-much",
            redirects: &[CB.to_string()],
            label: "x",
            public: false,
            first_party: false,
            require_scope: "",
            pkce_optional: false,
            extra_scopes: "calendar admin",
            refresh: false,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AdminError::BadScope(_)), "{err}");

    // An ordinary client asking for `calendar` doesn't get it.
    let mut c = Client::on(&state);
    c.login("carol", "correct-horse-battery").await;
    let r = c
        .get(&format!(
            "/oidc/authorize?response_type=code&client_id=zines&redirect_uri={}&scope={}&state=s&code_challenge=abcdefghijklmnopqrstuvwxyzabcdefghijklmnopq&code_challenge_method=S256",
            enc("https://zines.example/callback"),
            enc("openid calendar"),
        ))
        .await;
    // Unknown scopes are dropped, as OIDC has it: the consent page offers no calendar.
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("Forsyth Zines"), "{}", r.body);
    assert!(!r.body.contains("events on your calendar"));

    // And it can't redeem a refresh token.
    let (s, e) = {
        let r = c
            .send(
                Request::post("/oidc/token")
                    .header("content-type", "application/x-www-form-urlencoded"),
                Body::from(
                    "grant_type=refresh_token&refresh_token=x&client_id=zines&client_secret=zines-client-secret-0123456789",
                ),
            )
            .await;
        (r.status, serde_json::from_str::<Value>(&r.body).unwrap())
    };
    assert_eq!(
        (s, e["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("unsupported_grant_type"))
    );

    // The AS metadata says what a connector needs.
    let m: Value = serde_json::from_str(
        &Client::on(&state)
            .get("/.well-known/oauth-authorization-server")
            .await
            .body,
    )
    .unwrap();
    assert_eq!(m["issuer"], "https://sso.n3xu5.art");
    assert_eq!(m["code_challenge_methods_supported"], json!(["S256"]));
    assert!(
        m["grant_types_supported"]
            .as_array()
            .unwrap()
            .contains(&json!("refresh_token"))
    );
    assert!(
        m["scopes_supported"]
            .as_array()
            .unwrap()
            .contains(&json!("calendar"))
    );
}

/// Claude is told what it can't see, so it doesn't call a member free who isn't.
#[tokio::test]
async fn a_sealed_calendar_says_so() {
    let (_, state) = Client::new().await;
    let tok = token(&state, "bob", "calendar").await;
    let mut c = coop(&state);
    let day = json!({ "start": "2030-06-04T00:00:00Z", "end": "2030-06-05T00:00:00Z" });
    for sealed in [false, true] {
        if sealed {
            sqlx::query("INSERT INTO sealed_calendars (user_id) VALUES (?)")
                .bind(user_id(&state, "bob").await)
                .execute(&state.db().await)
                .await
                .unwrap();
        }
        for tool in ["list_events", "free_busy"] {
            let v = call(&mut c, &tok, tool, day.clone()).await;
            let note = &v["structuredContent"]["not_included"];
            assert_eq!(note.is_string(), sealed, "{tool}: {v}");
        }
    }
    let event = json!({ "title": "den-tist", "start": "2030-06-04T14:30:00Z" });
    let v = call(&mut c, &tok, "create_event", event).await;
    assert!(
        v["isError"] == true && v.to_string().contains("/cal/sealed"),
        "{v}"
    );
}
