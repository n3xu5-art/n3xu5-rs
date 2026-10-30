//! RS-27: what `scenarios/pages/files.toml` can't send. The reference's own browser client
//! uploads raw ciphertext with no Content-Type, which the reference refused (`415 json only`);
//! here it's accepted from this site's Origin. Also the quota, the stored bytes round trip, and
//! deletion removing the object.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_store::Namespace;
use n3xu5_web::state::AppState;

const NAME: &str = "AAAAAAAAAAAAAAAAAAAAAAAA";

fn member(state: &AppState, handle: &str) -> Client {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    c
}

async fn upload(
    c: &mut Client,
    content_type: Option<&str>,
    origin: Option<&str>,
    bytes: &[u8],
) -> Res {
    let mut req = Request::post(format!("/api/files?name={NAME}"));
    if let Some(ct) = content_type {
        req = req.header("content-type", ct);
    }
    if let Some(o) = origin {
        req = req.header("origin", o);
    }
    c.send(req, Body::from(bytes.to_vec())).await
}

#[tokio::test]
async fn the_browser_clients_raw_upload_works_from_this_site_only() {
    let (_, state) = Client::new().await;
    let mut bob = member(&state, "bob");
    let ct: Vec<u8> = (0u8..64).collect();

    for (content_type, origin) in [
        (None, Some("https://n3xu5.art")),
        (Some("application/octet-stream"), Some("https://n3xu5.art")),
        (None, None),
    ] {
        let r = upload(&mut bob, content_type, origin, &ct).await;
        assert_eq!(
            r.status,
            StatusCode::OK,
            "{content_type:?} {origin:?}: {}",
            r.body
        );
    }
    for (content_type, origin) in [
        (None, Some("https://evil.example")),
        (
            Some("application/octet-stream"),
            Some("https://evil.example"),
        ),
        (Some("text/plain"), Some("https://n3xu5.art")),
        (
            Some("application/x-www-form-urlencoded"),
            Some("https://n3xu5.art"),
        ),
    ] {
        let r = upload(&mut bob, content_type, origin, &ct).await;
        assert_eq!(
            r.status,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "{content_type:?} {origin:?}"
        );
    }

    // The stored bytes come back exactly, to their owner only.
    let r = bob.get("/api/files/dl?id=1").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body.as_bytes(), &ct[..]);
    let r = member(&state, "alice").get("/api/files/dl?id=1").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Deleting removes the object from the store, not just the row.
    let key: String = sqlx::query_scalar("SELECT r2_key FROM user_files WHERE id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let k = n3xu5_store::Key::parse(&key).unwrap();
    assert!(
        state
            .store()
            .await
            .get(Namespace::Files, &k)
            .await
            .unwrap()
            .is_some()
    );
    let r = bob.post("/files/del", &[("id", "1")]).await;
    assert!(r.body.contains("deleted."), "{}", r.body);
    assert!(
        state
            .store()
            .await
            .get(Namespace::Files, &k)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn the_quota_and_the_js_page() {
    let (_, state) = Client::new().await;
    sqlx::query("UPDATE users SET files_quota = 100, js_enabled = 1 WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let mut bob = member(&state, "bob");
    assert_eq!(
        upload(&mut bob, None, None, &[7; 60]).await.status,
        StatusCode::OK
    );
    let r = upload(&mut bob, None, None, &[7; 60]).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(r.body.contains("quota exceeded"));
    let r = upload(&mut bob, None, None, &[7; 15]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "under 16 bytes");

    let page = bob.get("/files").await;
    assert!(
        page.body
            .contains("<script src=\"/files.mjs\" type=\"module\"></script>")
    );
    assert!(page.body.contains("1 KB of 1 KB used"), "{}", page.body);
}

#[tokio::test]
async fn the_default_quota_comes_from_config() {
    let config = n3xu5_web::config::Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        [files]
        default_quota = 50
        "#
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    let mut bob = member(&state, "bob");
    let r = upload(&mut bob, None, None, &[7; 60]).await;
    assert_eq!(
        r.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "over the configured default"
    );
    assert_eq!(
        upload(&mut bob, None, None, &[7; 40]).await.status,
        StatusCode::OK
    );
}
