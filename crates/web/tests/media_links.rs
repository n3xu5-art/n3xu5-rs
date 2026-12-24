//! Members' own Jellyfin servers at `media.<handle>.<co-op>` (MEDIA-LINKS.md), through the real
//! router and a stand-in Jellyfin on loopback that answers as 12.4 does. The same flow is run by
//! hand against a real Jellyfin and browser before a deploy (MEDIA-LINKS.md §9).

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::{Body, BodyDataStream};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, Request, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{Json, Router};
use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::media::tunnel;
use n3xu5_web::state::AppState;
use serde_json::{Value, json};

const LINK: &str = "media.bob.n3xu5.art";
const FILM: &str = "/Videos/afedc91627277b3df1e3ea24eb50d804/stream?static=true";
const HOME_IP: &str = "198.51.100.7";
const AWAY_IP: &str = "203.0.113.9";

// ── a stand-in Jellyfin ──────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Jf {
    n: u32,
    /// id → (name, administrator, policy as last set)
    users: HashMap<String, (String, bool, Value)>,
    /// token → user id; an API key has none.
    tokens: HashMap<String, Option<String>>,
    keys: Vec<(String, String)>,
    /// secret → (code, approved for)
    codes: HashMap<String, (String, Option<String>)>,
    /// Headers of the last request that reached it for a film.
    last: HeaderMap,
    /// Every path that reached it.
    seen: Vec<String>,
    /// Refuse to change what an account may do.
    stuck: bool,
}

type Shared = Arc<Mutex<Jf>>;

impl Jf {
    fn hex(&mut self) -> String {
        self.n += 1;
        format!("{:032x}", 0xabc0_0000_u32 + self.n)
    }
    fn user(&mut self, name: &str, admin: bool) -> String {
        let id = self.hex();
        self.users
            .insert(id.clone(), (name.into(), admin, json!({})));
        id
    }
    fn json(&self, id: &str) -> Value {
        let (name, admin, _) = &self.users[id];
        json!({ "Id": id, "Name": name, "Policy": { "IsAdministrator": admin, "EnableAllFolders": true } })
    }
    /// The session or key a request carries, as Jellyfin 12.4 reads it.
    fn who(&self, h: &HeaderMap, q: &HashMap<String, String>) -> Option<Option<String>> {
        let from_header = h
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split("Token=\"").nth(1))
            .and_then(|v| v.split('"').next());
        let t = from_header.or(q.get("ApiKey").map(String::as_str))?;
        self.tokens.get(t).cloned()
    }
    fn admin(&self, h: &HeaderMap, q: &HashMap<String, String>) -> bool {
        match self.who(h, q) {
            Some(None) => true,
            Some(Some(id)) => self.users.get(&id).is_some_and(|u| u.1),
            None => false,
        }
    }
}

type Q = Query<HashMap<String, String>>;
const NO: StatusCode = StatusCode::UNAUTHORIZED;

async fn initiate(State(s): State<Shared>) -> Json<Value> {
    let mut j = s.lock().unwrap();
    let secret = j.hex();
    let code = format!("{:06}", 100_000 + j.n);
    j.codes.insert(secret.clone(), (code.clone(), None));
    Json(
        json!({ "Authenticated": false, "Secret": secret, "Code": code,
                 "DeviceName": "Living <room> TV", "AppName": "Jellyfin Roku" }),
    )
}

async fn connect(State(s): State<Shared>, Query(q): Q) -> Response {
    let j = s.lock().unwrap();
    match j.codes.get(&q["secret"]) {
        Some((c, who)) => {
            Json(json!({ "Authenticated": who.is_some(), "Secret": q["secret"], "Code": c }))
                .into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn authorize(State(s): State<Shared>, h: HeaderMap, Query(q): Q) -> Response {
    let mut j = s.lock().unwrap();
    if !j.admin(&h, &q) {
        return NO.into_response();
    }
    let user = q["userId"].clone();
    match j.codes.values_mut().find(|(c, _)| *c == q["code"]) {
        Some(c) => {
            c.1 = Some(user);
            Json(true).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn by_code(State(s): State<Shared>, Json(b): Json<Value>) -> Response {
    let mut j = s.lock().unwrap();
    let secret = b["Secret"].as_str().unwrap().to_string();
    let Some((_, Some(user))) = j.codes.remove(&secret) else {
        return NO.into_response();
    };
    let t = j.hex();
    j.tokens.insert(t.clone(), Some(user.clone()));
    Json(json!({ "AccessToken": t, "User": j.json(&user), "ServerId": "f".repeat(32) }))
        .into_response()
}

async fn anything(
    State(s): State<Shared>,
    method: Method,
    uri: Uri,
    h: HeaderMap,
    Query(q): Q,
    body: Body,
) -> Response {
    let mut j = s.lock().unwrap();
    j.seen.push(format!("{method} {}", uri.path()));
    let path = uri.path().to_string();
    let known = j.who(&h, &q).is_some();
    drop(body);
    match path.as_str() {
        // Jellyfin really does serve a file to anyone who knows its id.
        p if p.starts_with("/Videos/") => {
            j.last = h.clone();
            (
                StatusCode::PARTIAL_CONTENT,
                [
                    ("set-cookie", "sso=stolen; Domain=n3xu5.art"),
                    ("clear-site-data", "\"cookies\""),
                    ("service-worker-allowed", "/"),
                    ("content-range", "bytes 0-9/100"),
                    ("connection", "x-secret-hop"),
                    ("x-secret-hop", "1"),
                ],
                "0123456789",
            )
                .into_response()
        }
        "/web/index.html" => "web app".into_response(),
        // A film with no end.
        "/Audio/long/stream" => Body::from_stream(futures_util::stream::unfold((), |()| async {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            Some((Ok::<_, std::io::Error>("more"), ()))
        }))
        .into_response(),
        _ if known => Json(json!({ "path": path, "method": method.as_str() })).into_response(),
        _ => NO.into_response(),
    }
}

/// Start one with an administrator, `boss`; give back its state and address.
async fn jellyfin() -> (Shared, String, String) {
    let s: Shared = Arc::default();
    let boss = s.lock().unwrap().user("boss", true);
    let app = Router::new()
        .route("/System/Info/Public", get(|| async {
            Json(json!({ "Id": "f".repeat(32), "ServerName": "attic", "Version": "12.4.0" }))
        }))
        .route("/Branding/Configuration", get(|| async { Json(json!({ "LoginDisclaimer": "Be kind." })) }))
        .route("/slow", get(|| async {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
            "at last"
        }))
        .route("/QuickConnect/Initiate", post(initiate))
        .route("/QuickConnect/Connect", get(connect))
        .route("/QuickConnect/Authorize", post(authorize))
        .route("/Users/AuthenticateWithQuickConnect", post(by_code))
        .route("/Users/Me", get(|State(s): State<Shared>, h: HeaderMap, Query(q): Q| async move {
            // Jellyfin renames a viewer's device to whatever comes with their session.
            assert!(!h["authorization"].to_str().unwrap().contains("Device="));
            let j = s.lock().unwrap();
            match j.who(&h, &q) {
                Some(Some(id)) if j.users.contains_key(&id) => Json(j.json(&id)).into_response(),
                Some(None) => StatusCode::BAD_REQUEST.into_response(),
                _ => NO.into_response(),
            }
        }))
        .route("/Users", get(|State(s): State<Shared>, h: HeaderMap, Query(q): Q| async move {
            let j = s.lock().unwrap();
            if !j.admin(&h, &q) { return NO.into_response(); }
            Json(j.users.keys().map(|id| j.json(id)).collect::<Vec<_>>()).into_response()
        }))
        .route("/Users/New", post(|State(s): State<Shared>, h: HeaderMap, Query(q): Q, Json(b): Json<Value>| async move {
            let mut j = s.lock().unwrap();
            if !j.admin(&h, &q) { return NO.into_response(); }
            assert!(b["Password"].as_str().unwrap().len() >= 32, "a password nobody could guess");
            let id = j.user(b["Name"].as_str().unwrap(), false);
            Json(j.json(&id)).into_response()
        }))
        .route("/Users/{id}/Policy", post(|State(s): State<Shared>, Path(id): Path<String>, h: HeaderMap, Query(q): Q, Json(b): Json<Value>| async move {
            let mut j = s.lock().unwrap();
            if !j.admin(&h, &q) { return NO; }
            if j.stuck { return StatusCode::INTERNAL_SERVER_ERROR; }
            j.users.get_mut(&id).unwrap().2 = b;
            StatusCode::NO_CONTENT
        }))
        .route("/Users/{id}", delete(|State(s): State<Shared>, Path(id): Path<String>, h: HeaderMap, Query(q): Q| async move {
            let mut j = s.lock().unwrap();
            if !j.admin(&h, &q) { return NO; }
            j.users.remove(&id);
            StatusCode::NO_CONTENT
        }))
        .route("/Auth/Keys", get(|State(s): State<Shared>, h: HeaderMap, Query(q): Q| async move {
            let j = s.lock().unwrap();
            if !j.admin(&h, &q) { return NO.into_response(); }
            Json(json!({ "Items": j.keys.iter().map(|(a, k)| json!({ "AppName": a, "AccessToken": k })).collect::<Vec<_>>() })).into_response()
        }).post(|State(s): State<Shared>, h: HeaderMap, Query(q): Q| async move {
            let mut j = s.lock().unwrap();
            if !j.admin(&h, &q) { return NO; }
            let k = j.hex();
            j.tokens.insert(k.clone(), None);
            j.keys.push((q["app"].clone(), k));
            StatusCode::NO_CONTENT
        }))
        .route("/Auth/Keys/{key}", delete(|State(s): State<Shared>, Path(key): Path<String>| async move {
            let mut j = s.lock().unwrap();
            j.keys.retain(|(_, k)| *k != key);
            j.tokens.remove(&key);
            StatusCode::NO_CONTENT
        }))
        .route("/Sessions/Logout", post(|State(s): State<Shared>, h: HeaderMap, Query(q): Q| async move {
            let mut j = s.lock().unwrap();
            let gone: Vec<String> = j.tokens.keys().filter(|t| h["authorization"].to_str().unwrap().contains(t.as_str())).cloned().collect();
            let _ = q;
            for t in gone { j.tokens.remove(&t); }
            StatusCode::NO_CONTENT
        }))
        .fallback(any(anything))
        .with_state(s.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (s, at, boss)
}

// ── a n3xu5 with links on ────────────────────────────────────────────────────────────────

async fn instance(extra: &str) -> AppState {
    let seed = relaxed_seed_with(1000, None);
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        trust_forwarded = true
        seed = "{seed}"
        {extra}
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        email_domain = "n3xu5.art"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        user_pages = true
        "#,
        seed = seed.display()
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    let _ = std::fs::remove_file(seed);
    state
}

const ON: &str = "[media]\nnetworks = [\"127.0.0.0/8\"]";

/// Bob's Jellyfin, connected and on: (n3xu5, the Jellyfin).
async fn connected(extra: &str) -> (AppState, Shared) {
    let state = instance(&format!("{ON}\n{extra}")).await;
    let (jf, at, boss) = jellyfin().await;
    let r = member(&state, "root")
        .post(
            "/watch/operator",
            &[("do", "add"), ("handle", "bob"), ("at", &at)],
        )
        .await;
    assert!(r.body.contains("They connect their Jellyfin"), "{}", r.body);
    let mut bob = member(&state, "bob");
    let r = bob.post("/watch/server", &[("do", "connect")]).await;
    let code = cap(&r.body, r"<h1>(\d{3} \d{3})</h1>").replace(' ', "");
    approve_as(&jf, &code, &boss);
    let r = bob.post("/watch/server", &[("do", "connected")]).await;
    assert!(r.body.contains("Connected."), "{}", r.body);
    (state, jf)
}

/// Approve a code inside the Jellyfin, as someone at home would.
fn approve_as(jf: &Shared, code: &str, user: &str) {
    let mut j = jf.lock().unwrap();
    j.codes.values_mut().find(|(c, _)| c == code).unwrap().1 = Some(user.into());
}

/// A request to the link's host from `ip`.
async fn at_link(
    state: &AppState,
    ip: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Res {
    let mut c = Client::on(state);
    c.host = LINK.into();
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("x-forwarded-for", ip);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    c.send(
        req,
        body.map_or_else(Body::empty, |b| Body::from(b.to_string())),
    )
    .await
}

fn auth(token: &str) -> String {
    format!(r#"MediaBrowser Client="Jellyfin Roku", Device="TV", Token="{token}""#)
}

/// What an app does with a code: ask for one, have `handle` approve it, collect a session.
async fn session_by_code(state: &AppState, handle: &str) -> String {
    let asked = at_link(state, HOME_IP, "POST", "/QuickConnect/Initiate", &[], None).await;
    let v: Value = serde_json::from_str(&asked.body).unwrap();
    let code = v["Code"].as_str().unwrap();
    let r = member(state, handle)
        .post(&format!("/watch/code/bob/{code}"), &[])
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = at_link(
        state,
        HOME_IP,
        "POST",
        "/Users/AuthenticateWithQuickConnect",
        &[],
        Some(json!({ "Secret": v["Secret"] })),
    )
    .await;
    let v: Value = serde_json::from_str(&r.body).unwrap();
    v["AccessToken"].as_str().unwrap().to_string()
}

async fn add(state: &AppState, handle: &str) {
    let r = member(state, "bob")
        .post(
            "/watch/people",
            &[("do", "add"), ("handle", handle), ("as", "")],
        )
        .await;
    assert!(r.body.contains("can watch now"), "{}", r.body);
}

// ── tests ────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn off_unless_the_operator_turns_it_on() {
    let state = instance("").await;
    let r = member(&state, "bob").get("/watch").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = at_link(&state, HOME_IP, "GET", "/web/index.html", &[], None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_owner_connects_with_a_code_and_n3xu5_keeps_a_sealed_key() {
    let (state, jf) = connected("").await;
    let db = state.db().await;
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT api_key_sealed FROM media_links")
        .fetch_one(&db)
        .await
        .unwrap();
    let (key, sessions) = {
        let j = jf.lock().unwrap();
        assert_eq!(j.keys.len(), 1);
        assert!(j.keys[0].0.starts_with("n3xu5-"));
        (
            j.keys[0].1.clone(),
            j.tokens.values().filter(|u| u.is_some()).count(),
        )
    };
    assert_eq!(sessions, 0, "the administrator's session was ended");
    assert!(
        !sealed.windows(key.len()).any(|w| w == key.as_bytes()),
        "the key isn't stored readable"
    );
    let page = member(&state, "bob").get("/watch").await;
    assert!(!page.body.contains(&key), "nor shown");
    // Taking it back deletes it in the Jellyfin and turns the address off.
    member(&state, "bob")
        .post("/watch/server", &[("do", "disconnect")])
        .await;
    assert!(jf.lock().unwrap().keys.is_empty());
    let r = at_link(&state, HOME_IP, "GET", "/web/index.html", &[], None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_an_administrator_of_the_jellyfin_can_connect_it() {
    let state = instance(ON).await;
    let (jf, at, _) = jellyfin().await;
    let kid = jf.lock().unwrap().user("kid", false);
    member(&state, "root")
        .post(
            "/watch/operator",
            &[("do", "add"), ("handle", "bob"), ("at", &at)],
        )
        .await;
    let mut bob = member(&state, "bob");
    let r = bob.post("/watch/server", &[("do", "connect")]).await;
    let code = cap(&r.body, r"<h1>(\d{3} \d{3})</h1>").replace(' ', "");
    approve_as(&jf, &code, &kid);
    let r = bob.post("/watch/server", &[("do", "connected")]).await;
    assert!(r.body.contains("isn't an administrator"), "{}", r.body);
    assert!(jf.lock().unwrap().keys.is_empty());
}

#[tokio::test]
async fn only_an_operator_gives_addresses_and_only_on_the_private_network() {
    let state = instance(ON).await;
    let r = member(&state, "bob")
        .post(
            "/watch/operator",
            &[("do", "add"), ("handle", "bob"), ("at", "127.0.0.1:1")],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    for bad in ["10.0.0.1:8096", "n3xu5d:8080", "169.254.169.254"] {
        let r = member(&state, "root")
            .post(
                "/watch/operator",
                &[("do", "add"), ("handle", "bob"), ("at", bad)],
            )
            .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_links")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

/// Moving an address must not send the old machine's key to the new one.
#[tokio::test]
async fn a_key_never_follows_an_address_to_another_machine() {
    let (state, _) = connected("").await;
    let (other, at, _) = jellyfin().await;
    member(&state, "root")
        .post(
            "/watch/operator",
            &[("do", "add"), ("handle", "bob"), ("at", &at)],
        )
        .await;
    let sealed: Option<Vec<u8>> = sqlx::query_scalar("SELECT api_key_sealed FROM media_links")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert!(sealed.is_none());
    member(&state, "bob").get("/watch").await;
    assert!(other.lock().unwrap().seen.is_empty());
}

#[tokio::test]
async fn strangers_get_the_way_in_and_nothing_else() {
    let (state, jf) = connected("").await;
    for (method, path, want) in [
        ("GET", "/web/index.html", 200),
        ("GET", "/System/Info/Public", 200),
        ("POST", "/QuickConnect/Initiate", 200),
        ("GET", "/Items", 401),
        ("GET", FILM, 401),
        ("GET", "/Items/x/Images/Primary", 401),
        ("GET", "/socket", 401),
        ("POST", "/QuickConnect/Authorize?code=100001&userId=x", 401),
        ("POST", "/Users/AuthenticateByName", 403),
        ("POST", "/users/%61uthenticatebyname/", 403),
        ("POST", "/emby/Users/AuthenticateByName", 403),
        ("GET", "/Startup/Configuration", 403),
        ("POST", "/Users/ForgotPassword", 403),
        ("GET", "/web/%2e%2e/Items", 400),
        ("GET", "/web//Items", 400),
    ] {
        let r = at_link(&state, AWAY_IP, method, path, &[], None).await;
        assert_eq!(r.status.as_u16(), want, "{method} {path}");
    }
    let r = at_link(&state, AWAY_IP, "GET", "/Users/Public", &[], None).await;
    assert_eq!(r.body, "[]");
    assert_eq!(
        jf.lock().unwrap().seen,
        ["GET /web/index.html"],
        "nothing refused reached the Jellyfin"
    );
}

#[tokio::test]
async fn a_friend_signs_an_app_in_by_its_code() {
    let (state, jf) = connected("").await;
    add(&state, "alice").await;
    {
        let j = jf.lock().unwrap();
        let (_, admin, policy) = j.users.values().find(|u| u.0 == "alice").unwrap();
        assert!(!admin);
        assert_eq!(policy["IsHidden"], true);
        assert_eq!(policy["LoginAttemptsBeforeLockout"], 10);
        assert_eq!(
            policy["EnableAllFolders"], true,
            "the rest of the policy is kept"
        );
    }
    let t = session_by_code(&state, "alice").await;
    for (h, path) in [
        (vec![("authorization", auth(&t))], "/Items".to_string()),
        (vec![], format!("/Items?ApiKey={t}")),
    ] {
        let h: Vec<(&str, &str)> = h.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let r = at_link(&state, AWAY_IP, "GET", &path, &h, None).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    }
    // Some apps hand the player an address with no session. That works from where they are, and
    // from nowhere else.
    let r = at_link(&state, AWAY_IP, "GET", FILM, &[], None).await;
    assert_eq!(
        (r.status, r.body.as_str()),
        (StatusCode::PARTIAL_CONTENT, "0123456789")
    );
    let r = at_link(&state, "192.0.2.44", "GET", FILM, &[], None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = at_link(&state, AWAY_IP, "GET", "/Items", &[], None).await;
    assert_eq!(
        r.status,
        StatusCode::UNAUTHORIZED,
        "only files, never the library"
    );
}

#[tokio::test]
async fn cookies_and_forged_addresses_stop_at_n3xu5() {
    let (state, jf) = connected("").await;
    let t = session_by_code(&state, "bob").await;
    let r = at_link(
        &state,
        HOME_IP,
        "GET",
        FILM,
        &[
            ("authorization", &auth(&t)),
            ("cookie", "n3xu5_session=bob"),
            ("forwarded", "for=1.2.3.4"),
            ("x-real-ip", "1.2.3.4"),
            ("range", "bytes=0-9"),
        ],
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::PARTIAL_CONTENT);
    for theirs in ["set-cookie", "clear-site-data", "service-worker-allowed"] {
        assert!(r.headers.get(theirs).is_none(), "{theirs}");
    }
    assert!(r.headers.get("x-secret-hop").is_none());
    assert_eq!(r.headers["content-range"], "bytes 0-9/100");
    let j = jf.lock().unwrap();
    for gone in ["cookie", "forwarded", "x-real-ip"] {
        assert!(j.last.get(gone).is_none(), "{gone}");
    }
    assert_eq!(j.last["x-forwarded-for"], HOME_IP);
    assert_eq!(j.last["host"], LINK);
    assert_eq!(j.last["range"], "bytes=0-9");
}

#[tokio::test]
async fn a_jellyfin_session_off_the_list_gets_nothing_unless_the_owner_says() {
    let (state, jf) = connected("").await;
    let (stranger, key) = {
        let mut j = jf.lock().unwrap();
        let u = j.user("cousin", false);
        let t = j.hex();
        j.tokens.insert(t.clone(), Some(u));
        (t, j.keys[0].1.clone())
    };
    let items = |t: String| {
        let state = state.clone();
        async move {
            at_link(
                &state,
                HOME_IP,
                "GET",
                "/Items",
                &[("authorization", &auth(&t))],
                None,
            )
            .await
            .status
        }
    };
    assert_eq!(items(stranger.clone()).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        items(key.clone()).await,
        StatusCode::UNAUTHORIZED,
        "nor an API key"
    );
    member(&state, "bob")
        .post("/watch/server", &[("do", "passwords")])
        .await;
    assert_eq!(items(stranger).await, StatusCode::OK);
    assert_eq!(
        items(key).await,
        StatusCode::UNAUTHORIZED,
        "still not an API key"
    );
}

#[tokio::test]
async fn removing_someone_shuts_them_out_at_once() {
    let (state, jf) = connected("").await;
    add(&state, "alice").await;
    let t = session_by_code(&state, "alice").await;
    let h = auth(&t);
    let items = || async {
        at_link(
            &state,
            HOME_IP,
            "GET",
            "/Items",
            &[("authorization", &h)],
            None,
        )
        .await
    };
    assert_eq!(items().await.status, StatusCode::OK);
    let mut bob = member(&state, "bob");
    let page = bob.get("/watch").await;
    let alice = cap(&page.body, r#"name="user" value="(\d+)""#);
    bob.post("/watch/people", &[("do", "remove"), ("user", &alice)])
        .await;
    assert_eq!(items().await.status, StatusCode::UNAUTHORIZED);
    let r = at_link(&state, HOME_IP, "GET", FILM, &[], None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "nor from her sofa");
    assert!(!jf.lock().unwrap().users.values().any(|u| u.0 == "alice"));
    let r = member(&state, "alice").get("/watch/code/bob/123456").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // The owner can't be removed, and nobody else can remove anyone.
    let r = member(&state, "alice")
        .post("/watch/people", &[("do", "remove"), ("user", &alice)])
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

/// The browser's way in: `/watch/in` gives a grant that works once, for the tab that asked.
#[tokio::test]
async fn a_browser_signs_in_with_a_grant_only_its_own_tab_can_use() {
    let (state, _) = connected("").await;
    add(&state, "alice").await;
    let ask = || async {
        let r = at_link(&state, HOME_IP, "POST", "/QuickConnect/Initiate", &[], None).await;
        let v: Value = serde_json::from_str(&r.body).unwrap();
        (
            v["Code"].as_str().unwrap().to_string(),
            v["Secret"].as_str().unwrap().to_string(),
        )
    };
    let finish = |grant: String, secret: String| {
        let state = state.clone();
        async move {
            at_link(
                &state,
                HOME_IP,
                "POST",
                "/n3xu5/finish",
                &[("origin", &format!("https://{LINK}"))],
                Some(json!({ "grant": grant, "secret": secret })),
            )
            .await
            .status
        }
    };
    let grant_for = |code: String| {
        let state = state.clone();
        async move {
            let r = member(&state, "alice")
                .get(&format!("/watch/in/bob/{code}"))
                .await;
            assert_eq!(r.status, StatusCode::SEE_OTHER);
            let to = r.location.unwrap();
            let start = format!("https://{LINK}/n3xu5/finish#");
            to.strip_prefix(&start)
                .unwrap_or_else(|| panic!("{to}"))
                .to_string()
        }
    };
    let (code, secret) = ask().await;
    // Someone else's code, sent to alice as a link: her grant doesn't fit her own tab's secret.
    let (_, hers) = ask().await;
    let g = grant_for(code.clone()).await;
    assert_eq!(finish(g.clone(), hers).await, StatusCode::GONE);
    assert_eq!(
        finish(g, secret.clone()).await,
        StatusCode::GONE,
        "and is spent"
    );
    let still = at_link(
        &state,
        HOME_IP,
        "GET",
        &format!("/QuickConnect/Connect?secret={secret}"),
        &[],
        None,
    )
    .await;
    assert!(
        still.body.contains("\"Authenticated\":false"),
        "{}",
        still.body
    );
    // Her own.
    let g = grant_for(code).await;
    assert_eq!(finish(g, secret.clone()).await, StatusCode::NO_CONTENT);
    let r = at_link(
        &state,
        HOME_IP,
        "POST",
        "/Users/AuthenticateWithQuickConnect",
        &[],
        Some(json!({ "Secret": secret })),
    )
    .await;
    assert!(r.body.contains("\"alice\""), "{}", r.body);
    // From another site's page: refused before anything is spent.
    let r = at_link(
        &state,
        HOME_IP,
        "POST",
        "/n3xu5/finish",
        &[("origin", "https://evil.example")],
        Some(json!({ "grant": "x", "secret": "y" })),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn members_not_on_a_link_cant_tell_it_exists() {
    let (state, _) = connected("").await;
    let mut alice = member(&state, "alice");
    for path in ["/watch/in/bob/123456", "/watch/code/bob/123456"] {
        let real = alice.get(path).await;
        let none = alice.get(&path.replace("bob", "nobody")).await;
        assert_eq!(real.status, StatusCode::NOT_FOUND);
        assert_eq!(real.body, none.body);
    }
    let page = alice.get("/watch").await;
    assert!(!page.body.contains("media.bob"));
}

#[tokio::test]
async fn approving_a_code_says_what_asked_and_needs_a_click_here() {
    let (state, _) = connected("").await;
    let r = at_link(&state, AWAY_IP, "POST", "/QuickConnect/Initiate", &[], None).await;
    let v: Value = serde_json::from_str(&r.body).unwrap();
    let path = format!("/watch/code/bob/{}", v["Code"].as_str().unwrap());
    let mut bob = member(&state, "bob");
    let page = bob
        .send(
            Request::get(&path).header("x-forwarded-for", HOME_IP),
            Body::empty(),
        )
        .await;
    assert!(
        page.body.contains("Jellyfin Roku on Living <room> TV"),
        "{}",
        page.body
    );
    assert!(page.body.contains("a different network than yours"));
    let page = bob
        .send(
            Request::get(&path).header("x-forwarded-for", AWAY_IP),
            Body::empty(),
        )
        .await;
    assert!(page.body.contains("the same network as you"));
    let cross = bob
        .send(
            Request::post(&path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", "https://media.eve.n3xu5.art"),
            Body::empty(),
        )
        .await;
    assert_eq!(cross.status, StatusCode::FORBIDDEN);
    let r = bob.post(&path, &[]).await;
    assert!(r.body.contains("It's in"));
}

#[tokio::test]
async fn an_invitation_lets_one_person_in() {
    let (state, jf) = connected("").await;
    // Someone already has alice's name in the Jellyfin, and stays who they are.
    jf.lock().unwrap().user("Alice", false);
    let r = member(&state, "bob")
        .post("/watch/people", &[("do", "invite"), ("note", "Alice <3")])
        .await;
    let path = cap(&r.body, r"https://n3xu5\.art(/watch/join/[A-Za-z0-9_-]+)");
    let mut guest = Client::on(&state);
    guest.host = COOP.into();
    let page = guest.get(&path).await;
    assert!(
        page.body.contains("bob is sharing their Jellyfin with you"),
        "{}",
        page.body
    );
    assert!(page.body.contains("https://sso.n3xu5.art/join"));
    let r = member(&state, "alice").post(&path, &[]).await;
    assert!(r.body.contains("You're on bob's Jellyfin"), "{}", r.body);
    assert!(
        jf.lock()
            .unwrap()
            .users
            .values()
            .any(|u| u.0 == "alice.n3xu5")
    );
    let r = member(&state, "root").post(&path, &[]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "used");
    let page = member(&state, "alice").get("/watch").await;
    assert!(page.body.contains("https://media.bob.n3xu5.art/"));
}

#[tokio::test]
async fn an_invitation_survives_a_jellyfin_that_is_off() {
    let (state, _) = connected("").await;
    let r = member(&state, "bob")
        .post("/watch/people", &[("do", "invite"), ("note", "")])
        .await;
    let path = cap(&r.body, r"https://n3xu5\.art(/watch/join/[A-Za-z0-9_-]+)");
    let db = state.db().await;
    let at = |to: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query("UPDATE media_links SET upstream = COALESCE(NULLIF(?, ''), upstream)")
                .bind(to)
                .execute(&db)
                .await
                .unwrap()
        }
    };
    let real: String = sqlx::query_scalar("SELECT upstream FROM media_links")
        .fetch_one(&db)
        .await
        .unwrap();
    at("http://127.0.0.1:1").await;
    let r = member(&state, "alice").post(&path, &[]).await;
    assert_eq!(r.status, StatusCode::BAD_GATEWAY);
    assert!(r.body.contains("isn't answering"));
    let r = at_link(&state, HOME_IP, "GET", "/web/index.html", &[], None).await;
    assert_eq!(r.status, StatusCode::BAD_GATEWAY);
    sqlx::query("UPDATE media_links SET upstream = ?")
        .bind(real)
        .execute(&db)
        .await
        .unwrap();
    let r = member(&state, "alice").post(&path, &[]).await;
    assert!(r.body.contains("You're on bob's Jellyfin"), "{}", r.body);
}

#[tokio::test]
async fn owner_operator_and_holds_each_turn_it_off() {
    let (state, _) = connected("").await;
    let status = || async {
        let web = at_link(&state, HOME_IP, "GET", "/web/index.html", &[], None).await;
        let mut caddy = Client::on(&state);
        caddy.host = "127.0.0.1".into();
        let ask = caddy.get(&format!("/tls/ask?domain={LINK}")).await;
        (web.status.as_u16(), ask.status.as_u16())
    };
    assert_eq!(status().await, (200, 200));
    let mut bob = member(&state, "bob");
    bob.post("/watch/server", &[("do", "pause")]).await;
    assert_eq!(status().await, (404, 404));
    bob.post("/watch/server", &[("do", "resume")]).await;
    assert_eq!(status().await, (200, 200));
    let db = state.db().await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM media_links")
        .fetch_one(&db)
        .await
        .unwrap();
    let mut root = member(&state, "root");
    root.post(
        "/watch/operator",
        &[("do", "stop"), ("link", &id.to_string())],
    )
    .await;
    assert_eq!(status().await, (404, 404));
    bob.post("/watch/server", &[("do", "resume")]).await;
    assert_eq!(
        status().await,
        (404, 404),
        "the owner can't undo the operator"
    );
    root.post(
        "/watch/operator",
        &[("do", "start"), ("link", &id.to_string())],
    )
    .await;
    assert_eq!(status().await, (200, 200));
    // An account that is closed takes its link with it.
    sqlx::query("UPDATE users SET disabled = 1 WHERE handle = 'bob'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(status().await, (404, 404));
}

#[tokio::test]
async fn traffic_is_counted_and_an_operators_cap_slows_it() {
    let (state, _) = connected("[limits.media]\nmbit_per_link = 1").await;
    let t = session_by_code(&state, "bob").await;
    let started = std::time::Instant::now();
    for _ in 0..3 {
        at_link(
            &state,
            HOME_IP,
            "GET",
            FILM,
            &[("authorization", &auth(&t))],
            None,
        )
        .await;
    }
    assert!(started.elapsed().as_secs() < 5, "a little is never held up");
    member(&state, "bob").get("/watch").await;
    let sent: i64 = sqlx::query_scalar("SELECT bytes FROM media_usage")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert!(sent >= 30, "{sent}");
}

#[tokio::test]
async fn the_sign_in_screen_offers_n3xu5_to_browsers_only() {
    let (state, _) = connected("").await;
    let path = "/Branding/Configuration";
    let web = at_link(
        &state,
        HOME_IP,
        "GET",
        path,
        &[("user-agent", "Mozilla/5.0")],
        None,
    )
    .await;
    assert!(web.body.contains("/n3xu5/start") && web.body.contains("Be kind."));
    let tv = at_link(
        &state,
        HOME_IP,
        "GET",
        path,
        &[("user-agent", "Roku/DVP")],
        None,
    )
    .await;
    assert!(!tv.body.contains("/n3xu5/start"));
    // The web app sends this before it has a session.
    let early = at_link(
        &state,
        HOME_IP,
        "GET",
        path,
        &[(
            "authorization",
            r#"MediaBrowser Client="x", Token="undefined""#,
        )],
        None,
    )
    .await;
    assert_eq!(early.status, StatusCode::OK);
    let page = at_link(&state, HOME_IP, "GET", "/n3xu5/start", &[], None).await;
    let csp = page.headers["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("default-src 'none'"));
    assert!(page.body.contains("data-watch=\"https://n3xu5.art/watch\""));
}

// ── what the review of 12-24 found ───────────────────────────────────────────────────────

/// A session of an account in the Jellyfin that is on nobody's list.
fn outsider(jf: &Shared, name: &str) -> (String, String) {
    let mut j = jf.lock().unwrap();
    let u = j.user(name, false);
    let t = j.hex();
    j.tokens.insert(t.clone(), Some(u.clone()));
    (u, t)
}

#[tokio::test]
async fn no_event_socket_without_a_session_on_the_link() {
    let (state, jf) = connected("").await;
    let (_, t) = outsider(&jf, "cousin");
    let ws = [
        ("connection", "Upgrade"),
        ("upgrade", "websocket"),
        ("sec-websocket-version", "13"),
        ("sec-websocket-key", "AAAAAAAAAAAAAAAAAAAAAA=="),
    ];
    for path in [
        "/System/Ping".to_string(),
        format!("/System/Ping?ApiKey={t}"),
        format!("/web/index.html?ApiKey={t}"),
        format!("/socket?ApiKey={t}"),
    ] {
        jf.lock().unwrap().seen.clear();
        let r = at_link(&state, HOME_IP, "GET", &path, &ws, None).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{path}");
        assert!(jf.lock().unwrap().seen.is_empty(), "{path}");
    }
}

/// Start something with no end for `t`, and see it running.
async fn watching(state: &AppState, t: &str) -> BodyDataStream {
    use tower::ServiceExt as _;
    let req = Request::builder()
        .uri(format!("/Audio/long/stream?ApiKey={t}"))
        .header("host", LINK)
        .header("x-forwarded-for", HOME_IP)
        .body(Body::empty())
        .unwrap();
    let r = n3xu5_web::router(state.clone()).oneshot(req).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let mut b = r.into_body().into_data_stream();
    assert!(still(&mut b).await);
    b
}

/// Whether ten more pieces come.
async fn still(b: &mut BodyDataStream) -> bool {
    use futures_util::StreamExt as _;
    for _ in 0..10 {
        let f = tokio::time::timeout(std::time::Duration::from_secs(5), b.next());
        if !matches!(f.await.unwrap(), Some(Ok(_))) {
            return false;
        }
    }
    true
}

#[tokio::test]
async fn what_is_playing_stops_when_its_viewer_loses_access() {
    let (state, _) = connected("").await;
    add(&state, "alice").await;
    let (a, b) = (
        session_by_code(&state, "alice").await,
        session_by_code(&state, "bob").await,
    );
    let (mut hers, mut his) = (watching(&state, &a).await, watching(&state, &b).await);
    let mut bob = member(&state, "bob");
    let page = bob.get("/watch").await;
    let alice = cap(&page.body, r#"name="user" value="(\d+)""#);
    bob.post("/watch/people", &[("do", "remove"), ("user", &alice)])
        .await;
    assert!(!still(&mut hers).await, "hers ends");
    assert!(still(&mut his).await, "nobody else's does");
    bob.post("/watch/server", &[("do", "pause")]).await;
    assert!(!still(&mut his).await, "and his when it's off");
}

#[tokio::test]
async fn a_closed_account_stops_what_it_was_watching() {
    let (state, _) = connected("").await;
    add(&state, "alice").await;
    let a = session_by_code(&state, "alice").await;
    // Even where Jellyfin's own accounts may sign in, hers is a closed member's.
    member(&state, "bob")
        .post("/watch/server", &[("do", "passwords")])
        .await;
    let mut hers = watching(&state, &a).await;
    let db = state.db().await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'alice'")
        .fetch_one(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET disabled = 1 WHERE id = ?")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    let media = state.0.media.as_ref().unwrap();
    media.cut_member(&db, id).await.unwrap();
    assert!(!still(&mut hers).await);
    let r = at_link(
        &state,
        HOME_IP,
        "GET",
        "/Items",
        &[("authorization", &auth(&a))],
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_deleted_account_takes_its_key_and_accounts_out_of_jellyfins() {
    let (state, jf) = connected("").await;
    add(&state, "alice").await;
    let db = state.db().await;
    for (handle, users, keys) in [("alice", 1, 1), ("bob", 1, 0)] {
        let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
            .bind(handle)
            .fetch_one(&db)
            .await
            .unwrap();
        let leaving = n3xu5_web::media::Leaving::of(&state, &db, id)
            .await
            .unwrap();
        leaving.go(&state, state.0.media.as_ref().unwrap()).await;
        let j = jf.lock().unwrap();
        assert_eq!((j.users.len(), j.keys.len()), (users, keys), "{handle}");
    }
}

#[tokio::test]
async fn removing_says_when_jellyfins_own_password_still_works() {
    let (state, jf) = connected("").await;
    let (alices, _) = outsider(&jf, "alice at home");
    let mut bob = member(&state, "bob");
    let r = bob
        .post(
            "/watch/people",
            &[("do", "add"), ("handle", "alice"), ("as", &alices)],
        )
        .await;
    assert!(r.body.contains("can watch now"), "{}", r.body);
    bob.post("/watch/server", &[("do", "passwords")]).await;
    let page = bob.get("/watch").await;
    let alice = cap(&page.body, r#"name="user" value="(\d+)""#);
    let r = bob
        .post("/watch/people", &[("do", "remove"), ("user", &alice)])
        .await;
    assert!(r.body.contains("not shut out"), "{}", r.body);
    assert!(jf.lock().unwrap().users.contains_key(&alices));
}

#[tokio::test]
async fn made_up_sessions_run_out_before_the_jellyfin_hears_of_them_all() {
    let (state, _) = connected("").await;
    let mut refused = 0;
    for n in 0..2000 {
        let r = at_link(
            &state,
            AWAY_IP,
            "GET",
            &format!("/Items?ApiKey={n:032x}"),
            &[],
            None,
        )
        .await;
        refused += u32::from(r.status == StatusCode::TOO_MANY_REQUESTS);
    }
    assert!(refused > 0);
}

#[tokio::test]
async fn an_account_made_halfway_is_taken_back() {
    let (state, jf) = connected("").await;
    jf.lock().unwrap().stuck = true;
    let r = member(&state, "bob")
        .post(
            "/watch/people",
            &[("do", "add"), ("handle", "alice"), ("as", "")],
        )
        .await;
    assert!(!r.body.contains("can watch now"), "{}", r.body);
    assert_eq!(jf.lock().unwrap().users.len(), 1, "only the administrator");
    jf.lock().unwrap().stuck = false;
    add(&state, "alice").await;
}

#[tokio::test]
async fn nobody_restarts_the_jellyfin_from_outside() {
    let (state, jf) = connected("").await;
    let t = session_by_code(&state, "bob").await;
    let r = at_link(
        &state,
        HOME_IP,
        "POST",
        "/System/Restart",
        &[("authorization", &auth(&t))],
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert!(
        !jf.lock()
            .unwrap()
            .seen
            .iter()
            .any(|p| p.contains("Restart"))
    );
}

#[tokio::test]
async fn a_handle_no_host_name_can_hold_gets_no_address() {
    let (state, _) = connected("").await;
    let db = state.db().await;
    sqlx::query("UPDATE users SET handle = 'al_ice' WHERE handle = 'alice'")
        .execute(&db)
        .await
        .unwrap();
    let r = member(&state, "root")
        .post(
            "/watch/operator",
            &[("do", "add"), ("handle", "al_ice"), ("at", "127.0.0.1:9")],
        )
        .await;
    assert!(r.body.contains("part of a web address"), "{}", r.body);
}

/// Someone losing access refuses what was on its way to them, and nothing of anyone else's.
#[tokio::test]
async fn an_answer_on_its_way_is_checked_again() {
    let (state, _) = connected("").await;
    add(&state, "alice").await;
    let (a, b) = (
        session_by_code(&state, "alice").await,
        session_by_code(&state, "bob").await,
    );
    let mut bob = member(&state, "bob");
    let page = bob.get("/watch").await;
    let alice = cap(&page.body, r#"name="user" value="(\d+)""#);
    let (ha, hb) = (auth(&a), auth(&b));
    let (ha, hb) = ([("authorization", &*ha)], [("authorization", &*hb)]);
    let (hers, his, _) = tokio::join!(
        at_link(&state, AWAY_IP, "GET", "/slow", &ha, None),
        at_link(&state, HOME_IP, "GET", "/slow", &hb, None),
        async {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            bob.post("/watch/people", &[("do", "remove"), ("user", &alice)])
                .await
        },
    );
    assert_eq!(hers.status, StatusCode::UNAUTHORIZED);
    assert_eq!((his.status, &*his.body), (StatusCode::OK, "at last"));
}

#[tokio::test]
async fn a_service_worker_comes_only_from_jellyfins_own_pages() {
    let (state, _) = connected("").await;
    let h = [("service-worker", "script")];
    let r = at_link(&state, HOME_IP, "GET", "/robots.txt", &h, None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = at_link(&state, HOME_IP, "GET", "/web/index.html", &h, None).await;
    assert_eq!(r.status, StatusCode::OK);
}

// ── a computer that calls in (`n3xu5-link`) ──────────────────────────────────────────────

/// n3xu5 on a real port, for the program to call: its address.
async fn listening(state: &AppState) -> String {
    let app = n3xu5_web::router(state.clone()).layer(axum::middleware::map_request(
        |mut r: Request<Body>| async {
            r.headers_mut().insert("host", COOP.parse().unwrap());
            r
        },
    ));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    at
}

/// Bob makes a key for his computer's program.
async fn new_key(state: &AppState) -> String {
    let r = member(state, "bob")
        .post("/watch/server", &[("do", "key")])
        .await;
    cap(&r.body, r"/([0-9a-f]{64})</code>")
}

async fn until(what: &str, mut is: impl AsyncFnMut() -> bool) {
    for _ in 0..200 {
        if is().await {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("never: {what}");
}

fn run(at: &str, key: &str, jellyfin: &str) -> tokio::task::JoinHandle<()> {
    let key = format!("http://{at}/{key}").parse().unwrap();
    let jellyfin = jellyfin.to_string();
    tokio::spawn(async move { n3xu5_link::run(key, &jellyfin).await.unwrap() })
}

async fn upstream(state: &AppState) -> String {
    sqlx::query_scalar("SELECT upstream FROM media_links")
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_member_sets_up_their_own_with_nobodys_help() {
    let state = instance("[media]\nmembers = true").await;
    let (jf, at, boss) = jellyfin().await;
    let mut bob = member(&state, "bob");
    assert!(bob.get("/watch").await.body.contains("Set it up"));
    let r = bob.post("/watch/server", &[("do", "start")]).await;
    assert!(r.body.contains("isn't connected to n3xu5"), "{}", r.body);
    assert!(!r.body.contains("Connect it"), "nothing to connect yet");
    let n3xu5 = listening(&state).await;
    let program = run(&n3xu5, &new_key(&state).await, &at);
    until("the computer is there", async || {
        let r = member(&state, "bob").get("/watch").await;
        r.body.contains("Your computer is connected")
    })
    .await;
    let r = bob.post("/watch/server", &[("do", "connect")]).await;
    let code = cap(&r.body, r"<h1>(\d{3} \d{3})</h1>").replace(' ', "");
    approve_as(&jf, &code, &boss);
    let r = bob.post("/watch/server", &[("do", "connected")]).await;
    assert!(r.body.contains("Connected."), "{}", r.body);

    // Everything works as it does at an address, many at a time.
    add(&state, "alice").await;
    let t = session_by_code(&state, "alice").await;
    let all: Vec<_> = (0..60)
        .map(|_| {
            let (state, h) = (state.clone(), auth(&t));
            tokio::spawn(async move {
                let h = [("authorization", &*h)];
                at_link(&state, HOME_IP, "GET", "/slow", &h, None).await
            })
        })
        .collect();
    for r in all {
        let r = r.await.unwrap();
        assert_eq!((r.status, &*r.body), (StatusCode::OK, "at last"));
    }
    let mut hers = watching(&state, &t).await;

    // A new key: the old program is out, what it carried has ended, and the new one works.
    let key = new_key(&state).await;
    assert!(!still(&mut hers).await);
    assert!(
        !state
            .0
            .media
            .as_ref()
            .unwrap()
            .computers
            .there(&upstream(&state).await)
    );
    program.abort();
    let _program = run(&n3xu5, &key, &at);
    let h = auth(&t);
    until("it answers again", async || {
        let h = [("authorization", &*h)];
        at_link(&state, HOME_IP, "GET", "/Items", &h, None)
            .await
            .status
            == StatusCode::OK
    })
    .await;
}

#[tokio::test]
async fn setting_up_alone_is_the_operators_to_allow() {
    let state = instance(ON).await;
    let mut bob = member(&state, "bob");
    assert!(!bob.get("/watch").await.body.contains("Set it up"));
    let r = bob.post("/watch/server", &[("do", "start")]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // An operator can still give one member a link that calls in.
    member(&state, "root")
        .post(
            "/watch/operator",
            &[("do", "add"), ("handle", "bob"), ("at", "")],
        )
        .await;
    assert_eq!(new_key(&state).await.len(), 64);
}

#[tokio::test]
async fn only_a_live_key_calls_in() {
    let state = instance("[media]\nmembers = true").await;
    let mut bob = member(&state, "bob");
    bob.post("/watch/server", &[("do", "start")]).await;
    let (old, key) = (new_key(&state).await, new_key(&state).await);
    let call = |key: String, upgrade: &'static str| {
        let state = state.clone();
        async move {
            let mut c = Client::on(&state);
            c.host = COOP.into();
            let mut req = Request::builder()
                .uri("/watch/link")
                .header("connection", "Upgrade")
                .header("authorization", format!("Bearer {key}"));
            if !upgrade.is_empty() {
                req = req.header("upgrade", upgrade);
            }
            c.send(req, Body::empty()).await.status.as_u16()
        }
    };
    assert_eq!(call(key.clone(), "").await, 426);
    assert_eq!(call(key.clone(), "websocket").await, 426);
    assert_eq!(call(old, tunnel::PROTOCOL).await, 401);
    assert_eq!(call("0".repeat(64), tunnel::PROTOCOL).await, 401);
    assert_eq!(call(String::new(), tunnel::PROTOCOL).await, 401);
    assert_eq!(call(key.clone(), tunnel::PROTOCOL).await, 101);
    let db = state.db().await;
    let stored: String = sqlx::query_scalar("SELECT link_key FROM media_links")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_ne!(stored, key, "only its hash is kept");
    sqlx::query("UPDATE media_links SET stopped = 1")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(call(key.clone(), tunnel::PROTOCOL).await, 403);
    sqlx::query("UPDATE users SET disabled = 1 WHERE handle = 'bob'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(call(key, tunnel::PROTOCOL).await, 401);
}

#[tokio::test]
async fn a_computer_whose_jellyfin_is_off_says_so() {
    let state = instance("[media]\nmembers = true").await;
    member(&state, "bob")
        .post("/watch/server", &[("do", "start")])
        .await;
    let n3xu5 = listening(&state).await;
    let _program = run(&n3xu5, &new_key(&state).await, "127.0.0.1:1");
    until("the computer is there", async || {
        let r = member(&state, "bob").get("/watch").await;
        r.body.contains("Your computer is connected")
    })
    .await;
    let started = std::time::Instant::now();
    let r = member(&state, "bob")
        .post("/watch/server", &[("do", "connect")])
        .await;
    assert!(r.body.contains("isn't answering"), "{}", r.body);
    assert!(
        started.elapsed().as_secs() < 5,
        "said at once, not tried over"
    );
}

#[tokio::test]
async fn a_new_key_or_an_operators_no_sends_the_computer_away() {
    let state = instance("[media]\nmembers = true").await;
    let (_, at, _) = jellyfin().await;
    let mut bob = member(&state, "bob");
    bob.post("/watch/server", &[("do", "start")]).await;
    let n3xu5 = listening(&state).await;
    let _program = run(&n3xu5, &new_key(&state).await, &at);
    let there = async || {
        let up = upstream(&state).await;
        state.0.media.as_ref().unwrap().computers.there(&up)
    };
    until("it is there", there).await;
    let db = state.db().await;
    let id: i64 = sqlx::query_scalar("SELECT user_id FROM media_links")
        .fetch_one(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET disabled = 1 WHERE id = ?")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    let media = state.0.media.as_ref().unwrap();
    media.cut_member(&db, id).await.unwrap();
    assert!(!there().await);
}

/// A computer that takes requests and never answers holds only so many.
#[tokio::test]
async fn a_link_has_only_so_many_requests_open() {
    let (state, _) = connected("[limits.media]\nrequests_per_link = 2").await;
    let t = session_by_code(&state, "bob").await;
    let _one = watching(&state, &t).await;
    let two = watching(&state, &t).await;
    let h = auth(&t);
    let h = [("authorization", &*h)];
    let r = at_link(&state, HOME_IP, "GET", "/Items", &h, None).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    drop(two);
    let r = at_link(&state, HOME_IP, "GET", "/Items", &h, None).await;
    assert_eq!(r.status, StatusCode::OK);
}
