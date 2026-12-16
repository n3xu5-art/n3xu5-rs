//! RS-70 first slice: the office origin serving a pinned app behind a strict CSP and our relay,
//! the files page's editor panel, and saving over a file. A fixture stands in for the real
//! (49 MB, gitignored) WordCraft build; `scripts/fetch-office.sh` fetches that one.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_store::{Key, Namespace};
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

const OFFICE: &str = "office.n3xu5.art";
const LOADER: &str = "\nimport init from './app.js';\nawait init();\n";

/// A fresh fixture folder for each call. Tests run at the same time (one process each under
/// nextest, threads under `cargo test`), and rewriting one shared `MANIFEST.json` let a test read
/// it half written (main's CI, 2026-12-14).
fn assets() -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("office-assets-{}-{n}", std::process::id()));
    let app = dir.join("wordcraft/0.12.0");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        dir.join("MANIFEST.json"),
        r#"{"apps":{"wordcraft":{"version":"0.12.0","sha256":"x","source":"x","zip":"x"}}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("index.html"),
        format!("<!DOCTYPE html><html><head><script type=\"module\">{LOADER}</script></head><body></body></html>"),
    )
    .unwrap();
    std::fs::write(
        app.join("app.js"),
        "export default async function init() {}",
    )
    .unwrap();
    std::fs::write(app.join("app_bg.wasm"), b"\0asm\x01\0\0\0").unwrap();
    dir
}

fn config(office: &str) -> Config {
    Config::from_toml(&format!(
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
        {office}
        "#
    ))
    .unwrap()
}

async fn state() -> AppState {
    let office = format!(
        "[[tenant]]\ndomain = \"{OFFICE}\"\nkind = \"office\"\n[tenant.office]\nparent = \"{COOP}\"\nassets = \"{}\"",
        assets().display()
    );
    AppState::build(config(&office)).await.unwrap()
}

fn on(state: &AppState, host: &str, session: Option<&str>) -> Client {
    let mut c = Client::on(state);
    c.host = host.into();
    if let Some(s) = session {
        c.jar.insert("n3xu5_session".into(), s.into());
    }
    c
}

#[tokio::test]
async fn the_office_origin_serves_only_the_pinned_app_and_our_relay() {
    let state = state().await;
    let mut o = on(&state, OFFICE, Some("bob"));

    let page = o.get("/wordcraft/0.12.0/").await;
    assert_eq!(page.status, StatusCode::OK);
    let csp = page.headers["content-security-policy"]
        .to_str()
        .unwrap()
        .to_string();
    use base64::Engine as _;
    use sha2::Digest as _;
    let hash =
        base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(LOADER.as_bytes()));
    for part in [
        "default-src 'none'",
        "'wasm-unsafe-eval'",
        "connect-src 'self'",
        "form-action 'none'",
        "frame-ancestors 'self' https://n3xu5.art",
    ] {
        assert!(csp.contains(part), "{part}: {csp}");
    }
    assert!(
        csp.contains(&format!("'sha256-{hash}'")),
        "the inline loader, by hash: {csp}"
    );
    assert!(
        !csp.contains("script-src 'self' 'unsafe-inline'"),
        "no inline scripts beyond the hashed loader"
    );
    assert_eq!(page.headers["cache-control"], "no-cache");
    assert!(!page.headers.contains_key("set-cookie"), "no cookies here");

    let wasm = o.get("/wordcraft/0.12.0/app_bg.wasm").await;
    assert_eq!(wasm.headers["content-type"], "application/wasm");
    assert_eq!(
        wasm.headers["cache-control"],
        "public, max-age=31536000, immutable"
    );

    let relay = o.get("/relay.html").await;
    assert!(
        relay
            .body
            .contains("<meta name=\"n3xu5-parent\" content=\"https://n3xu5.art\">")
    );
    let rcsp = relay.headers["content-security-policy"].to_str().unwrap();
    assert!(
        rcsp.contains("frame-ancestors https://n3xu5.art") && rcsp.contains("frame-src 'self'"),
        "{rcsp}"
    );
    assert!(o.get("/relay.js").await.body.contains("n3xu5-parent"));

    for path in [
        "/wordcraft/0.11.0/",
        "/gridcraft/0.13.0/",
        "/wordcraft/0.12.0/../../MANIFEST.json",
        "/wordcraft/0.12.0/%2e%2e/x",
        "/api/files",
        "/files",
        "/",
    ] {
        assert_eq!(o.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn the_files_page_offers_the_editor_with_js_on() {
    let state = state().await;
    let mut bob = on(&state, COOP, Some("bob"));
    let page = bob.get("/files").await;
    assert!(!page.body.contains("id=\"office\""), "JS off: no editor");

    sqlx::query("UPDATE users SET js_enabled = 1 WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let page = bob.get("/files").await;
    assert!(page.body.contains(
        "<div class=\"panel\" id=\"office\" data-office=\"https://office.n3xu5.art\" data-apps=\"wordcraft/0.12.0\" data-author=\"bob\"></div>"
    ), "{}", page.body);
    assert!(
        page.body
            .contains("<script src=\"/office.mjs\" type=\"module\"></script>")
    );
    let csp = page.headers["content-security-policy"].to_str().unwrap();
    assert!(
        csp.ends_with("; frame-src https://office.n3xu5.art"),
        "{csp}"
    );
    let module = bob.get("/office.mjs").await;
    assert_eq!(
        module.headers["content-type"],
        "text/javascript; charset=utf-8"
    );
    assert!(module.body.contains("from '/udk.mjs'"));
    assert!(
        module.body.contains("export async function openLocally"),
        "Open in desktop app (D-24, CONNECTORS.md §2)"
    );
    assert!(
        module.body.contains("export const desktopFirst"),
        "the per-device desktop-apps preference orders the opens (CONNECTORS.md §2)"
    );
    assert!(
        module.body.contains("const CONTRACTS = ['1'];"),
        "only a known craft-web-host contract opens with Drive (CONNECTORS.md §1.3)"
    );
}

#[tokio::test]
async fn saving_over_a_file_replaces_it_for_its_owner_only() {
    let state = state().await;
    let mut bob = on(&state, COOP, Some("bob"));
    let name = "AAAAAAAAAAAAAAAAAAAAAAAA";
    let r = bob
        .send(
            Request::post(format!("/api/files?name={name}")).header("origin", "https://n3xu5.art"),
            Body::from(vec![1u8; 40]),
        )
        .await;
    assert_eq!(r.body, r#"{"ok":true,"id":1}"#);
    let old_key: String = sqlx::query_scalar("SELECT r2_key FROM user_files WHERE id = 1")
        .fetch_one(&state.db().await)
        .await
        .unwrap();

    let r = bob
        .send(
            Request::post("/api/files?name=BBBBBBBBBBBBBBBBBBBBBBBB&replace=1")
                .header("origin", "https://n3xu5.art"),
            Body::from(vec![2u8; 64]),
        )
        .await;
    // The reply also carries the new version, for a conditional save next time (DRIVE-ADAPTER.md §5).
    assert!(
        r.body
            .starts_with(r#"{"ok":true,"id":1,"replaced":true,"version":""#),
        "{}",
        r.body
    );
    let (size, name_ct, new_key): (i64, String, String) =
        sqlx::query_as("SELECT size, name_ct, r2_key FROM user_files WHERE id = 1")
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!((size, name_ct.as_str()), (64, "BBBBBBBBBBBBBBBBBBBBBBBB"));
    let store = state.store().await;
    assert!(
        store
            .get(Namespace::Files, &Key::parse(&old_key).unwrap())
            .await
            .unwrap()
            .is_none(),
        "the old object is gone"
    );
    assert_eq!(
        &store
            .get(Namespace::Files, &Key::parse(&new_key).unwrap())
            .await
            .unwrap()
            .unwrap()[..],
        &[2u8; 64][..]
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM user_files")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(count, 1, "replaced, not added");

    let mut alice = on(&state, COOP, Some("alice"));
    let r = alice
        .send(
            Request::post(format!("/api/files?name={name}&replace=1"))
                .header("origin", "https://n3xu5.art"),
            Body::from(vec![3u8; 40]),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "someone else's file");
}

#[tokio::test]
async fn an_office_host_needs_a_coop_parent() {
    let dir = assets();
    for bad in [
        format!("[[tenant]]\ndomain = \"{OFFICE}\"\nkind = \"office\""),
        format!(
            "[[tenant]]\ndomain = \"{OFFICE}\"\nkind = \"office\"\n[tenant.office]\nparent = \"{HOST}\"\nassets = \"{}\"",
            dir.display()
        ),
    ] {
        assert!(AppState::build(config(&bad)).await.is_err(), "{bad}");
    }
}

/// A fixture with MailCraft (and WordCraft beside it), in a folder of its own.
fn mail_assets() -> std::path::PathBuf {
    let dir = assets();
    let app = dir.join("mailcraft/0.15.0");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        dir.join("MANIFEST.json"),
        r#"{"apps":{"wordcraft":{"version":"0.12.0","sha256":"x","source":"x","zip":"x"},"mailcraft":{"version":"0.15.0","sha256":"x","source":"https://github.com/UCSLabs/mailcraft/releases/tag/v0.15.0","zip":"x"}}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("index.html"),
        format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><script type=\"module\">{LOADER}</script></head><body></body></html>"),
    )
    .unwrap();
    dir
}

async fn mail_state() -> AppState {
    let office = format!(
        "[[tenant]]\ndomain = \"{OFFICE}\"\nkind = \"office\"\n[tenant.office]\nparent = \"{COOP}\"\nassets = \"{}\"",
        mail_assets().display()
    );
    AppState::build(config(&office)).await.unwrap()
}

/// D-51: MailCraft is pinned like a Craft app and listed on `/apps` under its own heading, with
/// its own makers named, and not as an app that opens from Drive (it has no bridge yet). Its card
/// opens the co-op page around it, which brings the member's mail (JMAP.md §4).
#[tokio::test]
async fn apps_lists_mailcraft_under_mail_with_its_own_credit() {
    let state = mail_state().await;
    let page = on(&state, COOP, Some("bob")).get("/apps").await;
    assert_eq!(page.status, StatusCode::OK);
    let body = page.body;
    assert!(body.contains("mail and calendar"), "{body}");
    assert!(body.contains("href=\"/apps/mailcraft\""), "{body}");
    assert!(
        body.contains(&format!("href=\"https://{OFFICE}/wordcraft/0.12.0/\"")),
        "the other apps still open on the office host: {body}"
    );
    assert!(body.contains("github.com/UCSLabs/mailcraft"), "{body}");
    let card = &body[body.find("id=\"mailcraft\"").unwrap()..];
    let card = &card[..card.find("</a>").unwrap()];
    assert!(!card.contains("opens from drive"), "{card}");
}

/// JMAP.md §4 and §6: MailCraft's own page gets our host script first and a meta naming the
/// co-op's session from config; its CSP may connect to the co-op's `/jmap/` and nowhere else.
/// No other app gets either.
#[tokio::test]
async fn mailcrafts_page_gets_the_host_script_and_may_connect_only_to_jmap() {
    let state = mail_state().await;
    let mut o = on(&state, OFFICE, None);

    let page = o.get("/mailcraft/0.15.0/").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body.starts_with(
            "<!DOCTYPE html><html><head>\n<meta name=\"n3xu5-jmap\" content=\"https://n3xu5.art/jmap/session\">\n<script src=\"/host/mailcraft.js\"></script><meta charset=\"utf-8\">"
        ),
        "{}",
        page.body
    );
    let csp = page.headers["content-security-policy"].to_str().unwrap();
    assert!(
        csp.contains("connect-src 'self' https://n3xu5.art/jmap/;"),
        "{csp}"
    );
    use base64::Engine as _;
    use sha2::Digest as _;
    let hash =
        base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(LOADER.as_bytes()));
    assert!(csp.contains(&format!("'sha256-{hash}'")), "{csp}");
    // A query string doesn't change what the page is.
    let framed = o.get("/mailcraft/0.15.0/index.html?host=parent").await;
    assert_eq!(framed.body, page.body);

    let js = o.get("/host/mailcraft.js").await;
    assert_eq!(js.status, StatusCode::OK);
    assert_eq!(js.headers["content-type"], "text/javascript; charset=utf-8");
    assert_eq!(js.headers["content-security-policy"], "default-src 'none'");
    for part in [
        "window.mailcraftJmap",
        "meta[name=\"n3xu5-jmap\"]",
        "'mailcraft:n3xu5-token-request'",
        "if (window.parent === window) return;",
    ] {
        assert!(js.body.contains(part), "{part}");
    }

    let word = o.get("/wordcraft/0.12.0/").await;
    assert!(!word.body.contains("n3xu5-jmap"), "{}", word.body);
    let wcsp = word.headers["content-security-policy"].to_str().unwrap();
    assert!(wcsp.contains("connect-src 'self';"), "{wcsp}");
    for path in [
        "/host/wordcraft.js",
        "/host/x.js",
        "/host/",
        "/host/mailcraft",
    ] {
        assert_eq!(o.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }

    // An office host without MailCraft serves no host script for it.
    let plain = state_without_mailcraft().await;
    assert_eq!(
        on(&plain, OFFICE, None)
            .get("/host/mailcraft.js")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    // The relay hands an account fragment on to the app's frame, and nothing else.
    let relay = o.get("/relay.js").await.body;
    assert!(
        relay.contains("/^#account=[^&#\\s]{3,320}$/.test(location.hash)"),
        "{relay}"
    );
}

async fn state_without_mailcraft() -> AppState {
    state().await
}

/// JMAP.md §4: the co-op page frames MailCraft through the relay with the member's address in the
/// fragment, may frame only the office host, and brings the script that answers token requests.
#[tokio::test]
async fn the_mailcraft_page_frames_the_relay_with_the_members_address() {
    let state = mail_state().await;

    let anon = on(&state, COOP, None).get("/apps/mailcraft").await;
    assert!(!anon.body.contains("relay.html"), "signed out: no frame");

    let mut bob = on(&state, COOP, Some("bob"));
    let page = bob.get("/apps/mailcraft").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        !page.body.contains("relay.html"),
        "JS off: nothing to frame"
    );
    assert!(
        page.body
            .contains(&format!("href=\"https://{OFFICE}/mailcraft/0.15.0/\"")),
        "JS off: MailCraft on its own: {}",
        page.body
    );

    sqlx::query("UPDATE users SET js_enabled = 1 WHERE handle = 'bob'")
        .execute(&state.db().await)
        .await
        .unwrap();
    let page = bob.get("/apps/mailcraft").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body.contains(&format!(
            "data-office=\"https://{OFFICE}\" src=\"https://{OFFICE}/relay.html?app=mailcraft&v=0.15.0#account=bob@{COOP}\""
        )),
        "{}",
        page.body
    );
    assert!(
        page.body
            .contains("<script src=\"/apps/mailcraft.mjs\" type=\"module\"></script>")
    );
    let csp = page.headers["content-security-policy"].to_str().unwrap();
    assert!(
        csp.ends_with(&format!("; frame-src https://{OFFICE}")),
        "{csp}"
    );

    let module = bob.get("/apps/mailcraft.mjs").await;
    assert_eq!(
        module.headers["content-type"],
        "text/javascript; charset=utf-8"
    );
    for part in [
        "e.origin !== officeOrigin || e.source !== frame.contentWindow",
        "fetch('/api/jmap/token', { method: 'POST'",
        "type: 'mailcraft:n3xu5-token', id: d.id",
    ] {
        assert!(module.body.contains(part), "{part}");
    }

    // A site whose office host has no MailCraft has no such page.
    let plain = state_without_mailcraft().await;
    let r = on(&plain, COOP, Some("bob")).get("/apps/mailcraft").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}
