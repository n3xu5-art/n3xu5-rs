//! Role addresses (docs/design/ROLE-MAILBOXES.md): `/internal/mail/rcpt` answers `{role}` for
//! the configured ones, `/internal/mail/role` keeps their text (signed, deduplicated, only for
//! a role address), and `/mcp` shows it, links defanged, only to an admin's `inbox` token.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use common::*;
use ed25519_dalek::{Signer as _, SigningKey};
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use serde_json::{Value, json};

async fn bridged() -> (AppState, SigningKey) {
    bridged_with("").await
}

async fn bridged_with(tail: &str) -> (AppState, SigningKey) {
    let (jwk, public) = n3xu5_web::admin::new_mail_bridge_key();
    let v: Value = serde_json::from_str(&jwk).unwrap();
    let seed: [u8; 32] = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(v["d"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        email_domain = "n3xu5.art"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        [mail_bridge]
        public_key = "{public}"
        role_addresses = ["abuse", "Security"]
        {tail}
        "#
    ))
    .unwrap();
    (
        AppState::build(config).await.unwrap(),
        SigningKey::from_bytes(&seed),
    )
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

async fn signed(state: &AppState, key: &SigningKey, path: &str, nonce: &str, body: &Value) -> Res {
    let body = body.to_string();
    let ts = now();
    let msg = n3xu5_auth::signed::SignedRequest {
        method: "POST",
        path,
        timestamp: ts,
        nonce,
        body: body.as_bytes(),
    }
    .message();
    let sig = base64::engine::general_purpose::STANDARD.encode(key.sign(&msg).to_bytes());
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.send(
        Request::post(path)
            .header("content-type", "application/json")
            .header("x-n3xu5-timestamp", ts.to_string())
            .header("x-n3xu5-nonce", nonce)
            .header("x-n3xu5-signature", sig),
        Body::from(body),
    )
    .await
}

fn delivery(uuid: &str, to: &str) -> Value {
    json!({
        "key": format!("role/{uuid}"),
        "to": to,
        "from": "reporter@example.org",
        "subject": "Phishing page on your network",
        "date": "Wed, 23 Dec 2026 10:00:00 +0000",
        "auth": "spf=pass dkim=pass",
        "text": "Please take down https://bad.example.org/login.html today.",
        "attachments": 2,
    })
}

async fn token(state: &AppState, handle: &str, scope: &str) -> String {
    let tok = format!("tok-{handle}-{}", scope.replace(' ', "-"));
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO oidc_tokens (token_hash, client_id, user_id, scope, expires_at)
         VALUES (?, 'claude-inbox', ?, ?, unixepoch() + 600)",
    )
    .bind(n3xu5_web::session::sha256_hex(&tok))
    .bind(uid)
    .bind(scope)
    .execute(&state.db().await)
    .await
    .unwrap();
    tok
}

async fn rpc(state: &AppState, tok: &str, method: &str, params: Value) -> Res {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.send(
        Request::post("/mcp")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {tok}")),
        Body::from(json!({"jsonrpc":"2.0","id":3,"method":method,"params":params}).to_string()),
    )
    .await
}

fn tool_names(r: &Res) -> Vec<String> {
    let v: Value = serde_json::from_str(&r.body).unwrap();
    v["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn a_role_address_is_the_co_ops_not_a_member_s() {
    let (state, key) = bridged().await;
    let rcpt = "/internal/mail/rcpt";
    let r = signed(
        &state,
        &key,
        rcpt,
        "nonce-role-aaaaaaaaaaaa",
        &json!({"address": "ABUSE@n3xu5.art"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v, json!({"role": "abuse@n3xu5.art"}));
    let r = signed(
        &state,
        &key,
        rcpt,
        "nonce-role-bbbbbbbbbbbb",
        &json!({"address": "security@n3xu5.art"}),
    )
    .await;
    assert_eq!(r.status, 200, "configured in another case");
    for (n, a) in [
        ("nonce-role-cccccccccccc", "webmaster@n3xu5.art"),
        ("nonce-role-dddddddddddd", "abuse@example.org"),
    ] {
        assert_eq!(
            signed(&state, &key, rcpt, n, &json!({"address": a}))
                .await
                .status,
            404,
            "{a}"
        );
    }
}

#[tokio::test]
async fn role_mail_is_kept_once_and_only_for_a_role_address() {
    let (state, key) = bridged().await;
    let path = "/internal/mail/role";
    let uuid = "0b9b7c2e-4f5a-4d3e-9a1b-2c3d4e5f6a7b";
    let r = signed(
        &state,
        &key,
        path,
        "nonce-keep-aaaaaaaaaaaa",
        &delivery(uuid, "abuse@n3xu5.art"),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body, "{\"ok\":true}");
    let again = signed(
        &state,
        &key,
        path,
        "nonce-keep-bbbbbbbbbbbb",
        &delivery(uuid, "abuse@n3xu5.art"),
    )
    .await;
    assert_eq!(again.body, "{\"ok\":true,\"duplicate\":true}");
    let other = "1b9b7c2e-4f5a-4d3e-9a1b-2c3d4e5f6a7b";
    let r = signed(
        &state,
        &key,
        path,
        "nonce-keep-cccccccccccc",
        &delivery(other, "bob@n3xu5.art"),
    )
    .await;
    assert_eq!(
        r.status, 404,
        "a member's address never lands here in plaintext"
    );
    let mut bad = delivery(other, "abuse@n3xu5.art");
    bad["key"] = json!("bob/whatever");
    let r = signed(&state, &key, path, "nonce-keep-dddddddddddd", &bad).await;
    assert_eq!(r.status, 400);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM role_mail")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(n, 1);

    // Unsigned: refused like every bridge request.
    let mut c = Client::on(&state);
    c.host = COOP.into();
    let r = c
        .send(
            Request::post(path).header("content-type", "application/json"),
            Body::from(delivery(other, "abuse@n3xu5.art").to_string()),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn only_an_admin_s_inbox_token_reads_role_mail_and_links_come_defanged() {
    let (state, key) = bridged().await;
    let uuid = "2b9b7c2e-4f5a-4d3e-9a1b-2c3d4e5f6a7b";
    let r = signed(
        &state,
        &key,
        "/internal/mail/role",
        "nonce-mcp-aaaaaaaaaaaa",
        &delivery(uuid, "abuse@n3xu5.art"),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);

    // A member who isn't an admin gets nothing from the scope: the usual 401.
    let carol = token(&state, "carol", "openid inbox").await;
    assert_eq!(
        rpc(&state, &carol, "tools/list", json!({})).await.status,
        401
    );

    // A calendar token sees no inbox tools, and can't call one.
    let cal = token(&state, "root", "openid calendar").await;
    let names = tool_names(&rpc(&state, &cal, "tools/list", json!({})).await);
    assert!(names.contains(&"list_events".to_string()));
    assert!(!names.iter().any(|n| n.ends_with("role_mail")));
    let r = rpc(
        &state,
        &cal,
        "tools/call",
        json!({"name": "list_role_mail", "arguments": {}}),
    )
    .await;
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["result"]["isError"], true);

    // The admin's inbox token: only the inbox tools.
    let root = token(&state, "root", "openid inbox").await;
    let names = tool_names(&rpc(&state, &root, "tools/list", json!({})).await);
    assert_eq!(names, ["list_role_mail", "get_role_mail"]);
    let r = rpc(
        &state,
        &root,
        "tools/call",
        json!({"name": "list_role_mail", "arguments": {"address": "abuse@n3xu5.art"}}),
    )
    .await;
    let v: Value = serde_json::from_str(&r.body).unwrap();
    let m = &v["result"]["structuredContent"]["messages"][0];
    assert_eq!(m["subject"], "Phishing page on your network");
    assert_eq!(m["attachments_dropped"], 2);
    assert!(
        m["preview"]
            .as_str()
            .unwrap()
            .contains("hxxps://bad[.]example[.]org/login[.]html")
    );
    let id = m["id"].as_i64().unwrap();
    let r = rpc(
        &state,
        &root,
        "tools/call",
        json!({"name": "get_role_mail", "arguments": {"id": id}}),
    )
    .await;
    let v: Value = serde_json::from_str(&r.body).unwrap();
    let text = v["result"]["structuredContent"]["text"].as_str().unwrap();
    assert!(!text.contains("https://"), "{text}");
    assert_eq!(
        v["result"]["structuredContent"]["sender_checks"],
        "spf=pass dkim=pass"
    );
}

async fn call(state: &AppState, tok: &str, tool: &str, args: Value) -> Value {
    let r = rpc(
        state,
        tok,
        "tools/call",
        json!({"name": tool, "arguments": args}),
    )
    .await;
    serde_json::from_str::<Value>(&r.body).unwrap()["result"].clone()
}

async fn keys(state: &AppState) -> Vec<String> {
    sqlx::query_scalar("SELECT msg_key FROM role_mail ORDER BY id")
        .fetch_all(&state.db().await)
        .await
        .unwrap()
}

/// 30 days at most, and 7 from the first time it's opened. A list doesn't open anything.
#[tokio::test]
async fn role_mail_goes_and_sooner_once_opened() {
    let (state, _) = bridged().await;
    let db = state.db().await;
    sqlx::raw_sql(
        "INSERT INTO role_mail (id, msg_key, address, sender, subject, received_at, body, opened_at) VALUES
           (1, 'old',         'abuse@n3xu5.art', 's', 's', unixepoch() - 31 * 86400, 'b', NULL),
           (2, 'unread',      'abuse@n3xu5.art', 's', 's', unixepoch() - 29 * 86400, 'b', NULL),
           (3, 'read-before', 'abuse@n3xu5.art', 's', 's', unixepoch() - 20 * 86400, 'b', unixepoch() - 8 * 86400),
           (4, 'just-read',   'abuse@n3xu5.art', 's', 's', unixepoch() - 20 * 86400, 'b', NULL)",
    )
    .execute(&db)
    .await
    .unwrap();
    let root = token(&state, "root", "openid inbox").await;
    call(&state, &root, "list_role_mail", json!({})).await;
    let opened = "SELECT opened_at FROM role_mail WHERE id = 4";
    let none: Option<i64> = sqlx::query_scalar(opened).fetch_one(&db).await.unwrap();
    assert_eq!(none, None);
    call(&state, &root, "get_role_mail", json!({"id": 4})).await;
    // Opening it again doesn't keep it longer.
    sqlx::raw_sql("UPDATE role_mail SET opened_at = opened_at - 500 WHERE id = 4")
        .execute(&db)
        .await
        .unwrap();
    let first: i64 = sqlx::query_scalar(opened).fetch_one(&db).await.unwrap();
    call(&state, &root, "get_role_mail", json!({"id": 4})).await;
    let still: i64 = sqlx::query_scalar(opened).fetch_one(&db).await.unwrap();
    assert_eq!(first, still);

    let keep = n3xu5_web::limits::Retention::default();
    assert_eq!(n3xu5_web::role_mail::purge(&db, &keep).await.unwrap(), 2);
    assert_eq!(keys(&state).await, ["unread", "just-read"]);
    assert_eq!(n3xu5_web::role_mail::purge(&db, &keep).await.unwrap(), 0);
}

/// Each reading is in the admins' log, once a day for the same thing, and only a real reader's.
#[tokio::test]
async fn reading_role_mail_is_written_down() {
    let (state, key) = bridged().await;
    let uuid = "3b9b7c2e-4f5a-4d3e-9a1b-2c3d4e5f6a7b";
    let mail = delivery(uuid, "abuse@n3xu5.art");
    signed(
        &state,
        &key,
        "/internal/mail/role",
        "nonce-log-aaaaaaaaaaaa",
        &mail,
    )
    .await;
    let cal = token(&state, "root", "openid calendar").await;
    let root = token(&state, "root", "openid inbox").await;
    call(&state, &cal, "get_role_mail", json!({"id": 1})).await;
    for _ in 0..3 {
        call(&state, &root, "list_role_mail", json!({})).await;
        call(&state, &root, "get_role_mail", json!({"id": 1})).await;
    }
    let log: Vec<(String, String)> = sqlx::query_as("SELECT admin, did FROM admin_log")
        .fetch_all(&state.db().await)
        .await
        .unwrap();
    let said = |did: &str| ("root".to_string(), format!("{did} through a connector"));
    assert_eq!(log, [said("listed role mail"), said("opened role mail 1")]);
}

/// Anyone on the internet can write to abuse@, so what is kept of it has a ceiling.
#[tokio::test]
async fn strangers_cannot_fill_the_disk() {
    let (state, key) = bridged_with("[limits.mail]\nrole_mail_total_bytes = 100000").await;
    let path = "/internal/mail/role";
    let mut mail = delivery("4b9b7c2e-4f5a-4d3e-9a1b-2c3d4e5f6a7b", "abuse@n3xu5.art");
    mail["text"] = json!("é".repeat(200_000));
    let r = signed(&state, &key, path, "nonce-full-aaaaaaaaaaa", &mail).await;
    assert_eq!(r.status, 200, "{}", r.body);
    let kept: String = sqlx::query_scalar("SELECT body FROM role_mail")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert!(kept.len() < 66_000 && kept.ends_with("[cut: the message was longer than 64 KiB]"));
    mail["key"] = json!("role/5b9b7c2e-4f5a-4d3e-9a1b-2c3d4e5f6a7b");
    let r = signed(&state, &key, path, "nonce-full-bbbbbbbbbbb", &mail).await;
    assert_eq!(r.status, 200, "{}", r.body);
    mail["key"] = json!("role/6b9b7c2e-4f5a-4d3e-9a1b-2c3d4e5f6a7b");
    let r = signed(&state, &key, path, "nonce-full-ccccccccccc", &mail).await;
    assert_eq!(r.status, StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(keys(&state).await.len(), 2);
}
