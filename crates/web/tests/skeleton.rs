//! RS-20: the n3xu5d skeleton through its real router (no network): tenant dispatch, the
//! reference's headers, modules, fallbacks, test-mode reset, and session lookup.

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use n3xu5_web::config::Config;
use n3xu5_web::session::{self, Stage, sha256_hex};
use n3xu5_web::state::AppState;
use tower::ServiceExt;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn config(test_mode: bool) -> Config {
    Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = {test_mode}
        seed = "{ROOT}/scenarios/seed.json"
        data_dir = "{dir}"
        {key}
        [[tenant]]
        domain = "n3xu5.art"
        kind = "coop"
        [[tenant]]
        domain = "n0v4-n3xu5.art"
        kind = "persona"
        "#,
        dir = std::env::temp_dir()
            .join(format!("n3xu5d-test-{}", std::process::id()))
            .display(),
        // only production mode needs a key file; test mode uses a random key
        key = if test_mode {
            String::new()
        } else {
            format!("secrets_key_file = \"{}\"", key_file().display())
        }
    ))
    .unwrap()
}

/// A throwaway sealing-key file for the production-mode config (64 hex chars).
fn key_file() -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("n3xu5d-test-key-{}", std::process::id()));
    std::fs::write(&p, "11".repeat(32)).unwrap();
    p
}

async fn app() -> (AppState, axum::Router) {
    let state = AppState::build(config(true)).await.unwrap();
    (state.clone(), n3xu5_web::router(state))
}

async fn get(
    app: &axum::Router,
    host: &str,
    path: &str,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let res = app
        .clone()
        .oneshot(
            Request::get(path)
                .header("host", host)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (parts, body) = res.into_parts();
    (
        parts.status,
        parts.headers,
        to_bytes(body, 1 << 24).await.unwrap().to_vec(),
    )
}

fn has_always_on(h: &axum::http::HeaderMap) {
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert_eq!(h["strict-transport-security"], "max-age=31536000");
    assert_eq!(h["x-frame-options"], "DENY");
    assert_eq!(
        h["permissions-policy"],
        "camera=(), microphone=(), geolocation=(), payment=()"
    );
}

#[tokio::test]
async fn modules_come_from_the_manifest_byte_for_byte() {
    let (_, app) = app().await;
    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{ROOT}/static/MANIFEST.json")).unwrap(),
    )
    .unwrap();
    let files = manifest["files"].as_object().unwrap();
    assert_eq!(files.len(), 12); // D-27: /login.mjs and /rewrap.mjs gone, /unlock.mjs added; /groups.mjs, /spaces.mjs (GROUPS.md); /datefmt.mjs (RS-91)
    for (path, e) in files {
        let (status, h, body) = get(&app, "n3xu5.art", path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(
            h["content-type"],
            e["content_type"].as_str().unwrap(),
            "{path}"
        );
        let want = std::fs::read(format!("{ROOT}/static/{}", e["file"].as_str().unwrap())).unwrap();
        assert_eq!(body, want, "{path}: bytes");
        has_always_on(&h);
    }
    let (status, _, _) = get(&app, "n3xu5.art", "/chat.mjs").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "chat isn't ported (D-8)");
}

#[tokio::test]
async fn hosts_resolve_tenants_and_unknown_hosts_are_refused() {
    let (_, app) = app().await;
    for host in ["n3xu5.art", "N3XU5.ART", "n3xu5.art:8080", "n0v4-n3xu5.art"] {
        let (status, _, _) = get(&app, host, "/md.mjs").await;
        assert_eq!(status, StatusCode::OK, "{host}");
    }
    for host in [
        "evil.example",
        "n3xu5.art.evil.example",
        "",
        "n3xu5.art:http",
    ] {
        let (status, h, body) = get(&app, host, "/md.mjs").await;
        assert_eq!(status, StatusCode::MISDIRECTED_REQUEST, "{host:?}");
        has_always_on(&h);
        assert_eq!(body, br#"{"error":"unknown host"}"#);
    }
}

#[tokio::test]
async fn unknown_paths_are_the_reference_json_404() {
    let (_, app) = app().await;
    let (status, h, body) = get(&app, "n3xu5.art", "/api/no-such-endpoint").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(h["content-type"], "application/json");
    assert_eq!(body, br#"{"error":"not found"}"#);
    has_always_on(&h);
}

#[tokio::test]
async fn reset_exists_only_in_test_mode() {
    let (_, app) = app().await;
    let res = app
        .clone()
        .oneshot(Request::post("/__test/reset").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let prod_config = config(false);
    let data_dir = prod_config.data_dir.clone();
    let prod = n3xu5_web::router(AppState::build(prod_config).await.unwrap());
    let res = prod
        .oneshot(
            Request::post("/__test/reset")
                .header("host", "n3xu5.art")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::NOT_FOUND,
        "no reset endpoint outside test mode"
    );
    std::fs::remove_dir_all(&data_dir).unwrap(); // the file DB + objects this test created
    let _ = std::fs::remove_file(key_file()); // the throwaway sealing key
}

fn cookie(token: &str) -> axum::http::HeaderMap {
    let mut h = axum::http::HeaderMap::new();
    h.insert(
        "cookie",
        format!("other=1; n3xu5_session={token}; x=y")
            .parse()
            .unwrap(),
    );
    h
}

#[tokio::test]
async fn sessions_follow_get_session() {
    let (state, _) = app().await;
    let db = state.db().await;

    // seeded: alice (crew), bob (user), root (admin) have sessions; carol has a password only
    let s = session::lookup(&db, &cookie("alice"), "n3xu5_session", Stage::Full)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((s.handle.as_str(), s.role.as_str()), ("alice", "crew"));

    let mut bearer = axum::http::HeaderMap::new();
    bearer.insert("authorization", "Bearer root".parse().unwrap());
    bearer.insert("cookie", "n3xu5_session=bob".parse().unwrap());
    let s = session::lookup(&db, &bearer, "n3xu5_session", Stage::Full)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        s.handle, "root",
        "Authorization beats the cookie, as in bearer()"
    );

    for none in ["nope", ""] {
        assert!(
            session::lookup(&db, &cookie(none), "n3xu5_session", Stage::Full)
                .await
                .unwrap()
                .is_none()
        );
    }
    assert!(
        session::lookup(
            &db,
            &axum::http::HeaderMap::new(),
            "n3xu5_session",
            Stage::Full
        )
        .await
        .unwrap()
        .is_none()
    );

    // expired
    sqlx::query("UPDATE sessions SET expires_at = 1 WHERE token_hash = ?")
        .bind(sha256_hex("bob"))
        .execute(&db)
        .await
        .unwrap();
    assert!(
        session::lookup(&db, &cookie("bob"), "n3xu5_session", Stage::Full)
            .await
            .unwrap()
            .is_none()
    );

    // disabled user
    sqlx::query("UPDATE users SET disabled = 1 WHERE handle = 'root'")
        .execute(&db)
        .await
        .unwrap();
    assert!(
        session::lookup(&db, &cookie("root"), "n3xu5_session", Stage::Full)
            .await
            .unwrap()
            .is_none()
    );

    // pgp stage: refused by default, allowed where the route says so
    sqlx::query("UPDATE sessions SET stage = 'pgp' WHERE token_hash = ?")
        .bind(sha256_hex("alice"))
        .execute(&db)
        .await
        .unwrap();
    assert!(
        session::lookup(&db, &cookie("alice"), "n3xu5_session", Stage::Full)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        session::lookup(&db, &cookie("alice"), "n3xu5_session", Stage::AllowPgp)
            .await
            .unwrap()
            .is_some()
    );

    // reset restores the seed
    state.reset().await.unwrap();
    let db = state.db().await;
    assert!(
        session::lookup(&db, &cookie("bob"), "n3xu5_session", Stage::Full)
            .await
            .unwrap()
            .is_some()
    );
}

#[test]
fn only_the_db_hash_of_a_token_is_stored() {
    assert_eq!(
        sha256_hex("alice"),
        "2bd806c97f0e00af1a1fc3328fa763a9269723c8db8fac4f93af71db186d6e90"
    );
}
