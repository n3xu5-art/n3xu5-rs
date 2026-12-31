//! A member's sealed podcast lists (`apps/podcast_lists.rs`, docs/design/PODCASTS.md §6). Their side
//! runs the module their browser gets, under node, against this server.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use n3xu5_client::{open_as, seal_as};
use n3xu5_web::state::AppState;
use serde_json::{Value, json};

const RECORDS: &str = "/api/podcasts/records";

/// The SHA-256 of `a key`, the public key that bob has here.
fn keys_of(public: &str) -> String {
    n3xu5_web::session::sha256_hex(public)
}

/// Bob and alice have keys; the page is on, with room for `most` bytes of lists.
async fn world(most: usize) -> AppState {
    let tail = format!("[podcasts]\nlists_max_bytes = {most}");
    let (_, state) = Client::with_tables(&tail).await;
    sqlx::raw_sql(
        "UPDATE users SET data_pubkey = 'a key' WHERE handle = 'bob';
         UPDATE users SET data_pubkey = 'key of alice' WHERE handle = 'alice'",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
    state
}

async fn put(c: &mut Client, body: &Value) -> Res {
    let req = Request::put(RECORDS)
        .header("content-type", "application/json")
        .header("x-keys-of", keys_of("a key"));
    c.send(req, Body::from(body.to_string())).await
}

async fn try_get(c: &mut Client, name: &str) -> Res {
    let req = Request::get(format!("{RECORDS}/{name}")).header("x-keys-of", keys_of("a key"));
    c.send(req, Body::empty()).await
}

async fn get(c: &mut Client, name: &str) -> Value {
    let r = try_get(c, name).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.headers["cache-control"], "no-store");
    serde_json::from_str(&r.body).unwrap()
}

/// Something that looks sealed.
fn body(n: usize) -> String {
    format!("{n:0>60}")
}

fn save(key_no: i64, records: &[(&str, &Value, usize)]) -> Value {
    let records: Vec<Value> = (records.iter())
        .map(|(name, was, n)| json!({ "name": name, "was": was, "body": body(*n) }))
        .collect();
    json!({ "key_no": key_no, "records": records })
}

/// The server on a real port, for the module's own `fetch`. Every request is for the co-op's site.
async fn serve(state: &AppState) -> String {
    let app = n3xu5_web::router(state.clone());
    let app = axum::Router::new().fallback(move |mut req: axum::extract::Request| {
        req.headers_mut().insert("host", COOP.parse().unwrap());
        tower::ServiceExt::oneshot(app.clone(), req)
    });
    let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = at.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(at, app).await.unwrap() });
    format!("http://127.0.0.1:{port}{RECORDS}")
}

/// `script` in bob's browser. `device()` is a new device of his, and `ask` what each one uses.
async fn browser(at: &str, script: &'static str) -> Value {
    let setup = "
        const data = await crypto.subtle.importKey('raw', new Uint8Array(32).fill(7), 'AES-GCM', false, ['encrypt', 'decrypt']);
        const calls = [];
        // The page's own way to the server. `who.name` is signed in in this browser, in all tabs.
        const who = { name: 'bob' };
        const real = globalThis.fetch;
        globalThis.fetch = async (path, init = {}) => {
          const r = await real(a.at.replace('/api/podcasts/records', '') + path, { ...init, headers: { ...init.headers, cookie: 'n3xu5_session=' + who.name } });
          calls.push([init.method || path, r.status]);
          return r;
        };
        const ask = t.server(a.keys_of);
        const device = (by = ask) => new t.Lists(data, by);
        const show = n => ({ do: 'add', in: 'shows', item: { id: 's' + n, feed: 'https://a.example/' + n, title: 'Show ' + n } });
        const ids = r => (r.shows || []).map(s => s.id).sort().join(' ');
        const fails = p => p.then(() => 'no error', e => e.message);
        ";
    let (script, args) = (
        format!("{setup}{script}"),
        json!({ "at": at, "keys_of": keys_of("a key") }),
    );
    let run = move || common::node::browser("podcast-lists.mjs", &script, &args, "UTC");
    tokio::task::spawn_blocking(run).await.unwrap()
}

#[tokio::test]
async fn only_the_member_and_only_from_this_site() {
    let state = world(1 << 20).await;
    let first = save(0, &[("key", &Value::Null, 1), ("library", &Value::Null, 2)]);
    let mut nobody = Client::on(&state);
    nobody.host = COOP.into();
    assert_eq!(
        try_get(&mut nobody, "key").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        put(&mut nobody, &first).await.status,
        StatusCode::UNAUTHORIZED
    );

    let mut bob = member(&state, "bob");
    let from = Request::put(RECORDS)
        .header("content-type", "application/json")
        .header("origin", "https://evil.example");
    let r = bob.send(from, Body::from(first.to_string())).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let plain = Request::put(RECORDS).header("content-type", "text/plain");
    let r = bob.send(plain, Body::from(first.to_string())).await;
    assert!(r.status.is_client_error());
    assert_eq!(get(&mut bob, "library").await["body"], Value::Null);

    assert_eq!(put(&mut bob, &first).await.status, StatusCode::OK);
    assert_eq!(get(&mut bob, "library").await["body"], body(2));
    let none = json!({ "body": null, "version": null, "key_no": null });
    assert_eq!(get(&mut bob, "heard").await, none);
    for no in ["", "x", "podcasts-key", "KEY"] {
        let r = try_get(&mut bob, no).await;
        assert!(r.status.is_client_error(), "{no}");
    }

    // Without keys there is nothing to seal with, and without the setting there is no page.
    let r = put(&mut member(&state, "root"), &first).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    let (_, off) = Client::with_tables("").await;
    let mut bob = member(&off, "bob");
    assert_eq!(try_get(&mut bob, "key").await.status, StatusCode::NOT_FOUND);
    assert_eq!(put(&mut bob, &first).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_save_changes_all_that_it_read_or_nothing() {
    let state = world(1 << 20).await;
    let mut bob = member(&state, "bob");
    let none = Value::Null;
    // Before there is a key, only what is under the data key.
    let r = put(&mut bob, &save(0, &[("library", &none, 1)])).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    let r = put(&mut bob, &save(0, &[("private", &none, 1)])).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = put(&mut bob, &save(0, &[("key", &none, 1)])).await;
    assert_eq!(serde_json::from_str::<Value>(&r.body).unwrap()["key_no"], 1);
    let r = put(
        &mut bob,
        &save(1, &[("library", &none, 1), ("heard", &none, 1)]),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let (key, library, heard) = (
        get(&mut bob, "key").await,
        get(&mut bob, "library").await,
        get(&mut bob, "heard").await,
    );
    assert_eq!((&key["key_no"], &library["key_no"]), (&json!(1), &json!(1)));
    assert_eq!(get(&mut bob, "private").await["key_no"], 0);
    let (k, l, h) = (&key["version"], &library["version"], &heard["version"]);

    let old = json!("0".repeat(64));
    for (why, bad) in [
        (
            "an old version",
            save(1, &[("heard", h, 9), ("library", &old, 9)]),
        ),
        (
            "none, but there is one",
            save(1, &[("heard", h, 9), ("library", &none, 9)]),
        ),
        (
            "one, but there is none",
            save(1, &[("heard", h, 9), ("places", &old, 9)]),
        ),
        ("an old key", save(0, &[("heard", h, 9)])),
        ("a key that isn't there yet", save(2, &[("heard", h, 9)])),
        (
            "a new key without all records",
            save(1, &[("key", k, 9), ("library", l, 9)]),
        ),
    ] {
        let r = put(&mut bob, &bad).await;
        assert_eq!(r.status, StatusCode::CONFLICT, "{why}: {}", r.body);
    }
    for (why, bad) in [
        ("two times", save(1, &[("heard", h, 9), ("heard", h, 9)])),
        (
            "no such record",
            save(1, &[("heard", h, 9), ("x", &none, 9)]),
        ),
        (
            "not sealed",
            json!({ "key_no": 1, "records": [{ "name": "heard", "was": h, "body": "{}" }] }),
        ),
        (
            "no versions",
            json!({ "key_no": 1, "records": [{ "name": "heard", "body": body(9), "is": h }] }),
        ),
        ("nothing", json!({})),
    ] {
        let r = put(&mut bob, &bad).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{why}: {}", r.body);
    }
    for (name, was) in [("key", &key), ("library", &library), ("heard", &heard)] {
        assert_eq!(&get(&mut bob, name).await, was, "{name} is as it was");
    }

    // A new key with all of them.
    let all = save(1, &[("key", k, 5), ("library", l, 6), ("heard", h, 7)]);
    let r = put(&mut bob, &all).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    for (name, n, no) in [
        ("key", 5, 2),
        ("library", 6, 2),
        ("heard", 7, 2),
        ("private", 1, 0),
    ] {
        let now = get(&mut bob, name).await;
        assert_eq!(
            (&now["body"], &now["key_no"]),
            (&json!(body(n)), &json!(no)),
            "{name}"
        );
    }
}

#[tokio::test]
async fn the_lists_have_a_limit_and_so_do_the_saves() {
    let state = world(10_000).await;
    let mut bob = member(&state, "bob");
    let none = Value::Null;
    let of = |name: &str, was: &Value, size: usize| json!({ "key_no": 0, "records": [{ "name": name, "was": was, "body": "A".repeat(size) }] });
    assert_eq!(
        put(&mut bob, &of("key", &none, 4000)).await.status,
        StatusCode::OK
    );
    let mut more = of("private", &none, 6004);
    more["key_no"] = 1.into();
    assert_eq!(
        put(&mut bob, &more).await.status,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    more["records"][0]["body"] = "A".repeat(6000).into();
    assert_eq!(put(&mut bob, &more).await.status, StatusCode::OK);
    let r = put(&mut bob, &of("private", &none, 20_000)).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    // One that gets smaller counts as what it will be.
    let was = get(&mut bob, "private").await["version"].clone();
    let mut less = of("private", &was, 5000);
    less["key_no"] = 1.into();
    assert_eq!(put(&mut bob, &less).await.status, StatusCode::OK);
    // Lists from before the operator made the limit smaller can shrink, and not grow.
    sqlx::query("UPDATE sealed_records SET body = ? WHERE name = 'podcasts-private'")
        .bind("A".repeat(9000))
        .execute(&state.db().await)
        .await
        .unwrap();
    for (size, status) in [
        (9004, StatusCode::PAYLOAD_TOO_LARGE),
        (8000, StatusCode::OK),
    ] {
        let was = get(&mut bob, "private").await["version"].clone();
        let mut next = of("private", &was, size);
        next["key_no"] = 1.into();
        assert_eq!(put(&mut bob, &next).await.status, status, "{size}");
    }

    let mut status = StatusCode::OK;
    for _ in 0..60 {
        status = put(&mut bob, &json!({})).await.status;
    }
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let bob_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'bob'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    let podcasts = state.0.podcasts.as_ref().unwrap();
    let four: Vec<_> = (0..4)
        .map(|_| podcasts.wait(&bob_id.to_string(), "saves").unwrap())
        .collect();
    assert!(podcasts.wait(&bob_id.to_string(), "saves").is_none());
    drop(four);
    // Reading, and the pages, go on.
    get(&mut bob, "key").await;
    assert_eq!(bob.get("/podcasts").await.status, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn devices_that_save_at_the_same_time_lose_nothing() {
    let state = world(1 << 20).await;
    let at = serve(&state).await;
    let got = browser(&at, "
        // Four new devices at once: one makes the key, and each adds shows.
        const all = [device(), device(), device(), device()];
        await Promise.all(all.flatMap((d, i) => [0, 1, 2].map(n => d.change({ library: [show(i * 3 + n)] }))));
        const seen = await Promise.all([...all, device()].map(d => d.read('library')));
        // A key change in the middle of saves.
        await Promise.all([all[0].changeKey(), all[1].change({ library: [show(12)], heard: [{ do: 'add', in: 'episodes', item: 'e1' }] }), all[2].change({ library: [show(13)] })]);
        const after = await device().read('library');
        return { seen: seen.map(ids), after: ids(after), heard: (await all[3].read('heard')).episodes, refused: calls.filter(c => c[1] === 409).length, other: calls.filter(c => ![200, 409].includes(c[1])) };",
    ).await;
    let names = |n: usize| {
        let mut all: Vec<String> = (0..n).map(|i| format!("s{i}")).collect();
        all.sort();
        all.join(" ")
    };
    assert_eq!(got["seen"], json!(vec![names(12); 5]), "{got}");
    assert_eq!(
        (&got["after"], &got["heard"]),
        (&json!(names(14)), &json!(["e1"]))
    );
    assert!(
        got["refused"].as_i64().unwrap() > 0,
        "they did cross: {got}"
    );
    assert_eq!(got["other"], json!([]));
    assert_eq!(get(&mut member(&state, "bob"), "key").await["key_no"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_change_that_stops_at_any_step_loses_nothing() {
    let state = world(1 << 20).await;
    let at = serve(&state).await;
    let got = browser(&at, "
        await device().change({ library: [show(1)], favorites: [{ do: 'add', in: 'episodes', item: { id: 'f' } }], places: [{ do: 'set', in: 'at', id: 'p', value: [1, 2] }] });
        const out = [];
        // The connection breaks before the n-th request arrives, or after it did its work.
        for (const late of [false, true]) for (let n = 1; n <= 12; n++) {
          let left = n;
          const breaks = async (path, body) => {
            if (--left === 0) { if (late) await ask(path, body); throw new Error('no connection'); }
            return ask(path, body);
          };
          const d = device(breaks);
          const ended = await fails(d.changeKey());
          left = Infinity;
          // The same device goes on, and a new one opens all of it.
          await d.change({ library: [show(1)] });
          const e = device();
          out.push([ended, ids(await e.read('library')), (await e.read('favorites')).episodes.length, (await e.read('places')).at.p[0], ids(await d.read('library'))]);
        }
        return out;",
    ).await;
    let all = got.as_array().unwrap();
    assert!(all.iter().any(|x| x[0] == "no connection") && all.iter().any(|x| x[0] == "no error"));
    for x in all {
        assert_eq!(
            &x.as_array().unwrap()[1..],
            &[json!("s1"), json!(1), json!(1), json!("s1")],
            "{got}"
        );
    }
    // Each time, all records have the same key.
    let mut bob = member(&state, "bob");
    let no = get(&mut bob, "key").await["key_no"].clone();
    assert!(no.as_i64().unwrap() > 5);
    for name in ["library", "favorites", "places"] {
        assert_eq!(get(&mut bob, name).await["key_no"], no);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_key_and_a_server_that_forgets_change_nothing() {
    let state = world(1 << 20).await;
    let at = serve(&state).await;
    let got = browser(&at, "
        const d = device();
        await d.change({ library: [show(1)] });
        const old = {};
        for (const n of ['key', 'library']) old[n] = await ask('/' + n);
        const wrong = await crypto.subtle.importKey('raw', new Uint8Array(32).fill(8), 'AES-GCM', false, ['encrypt', 'decrypt']);
        const stranger = await fails(new t.Lists(wrong, ask).change({ library: [show(2)] }));
        await d.changeKey();
        const puts = calls.filter(c => c[0] === 'PUT').length;
        const from = answers => (path, body) => answers(path) ?? ask(path, body);
        // The server gives back the old key, or says that there is none, to a device that knows more.
        let lie = null;
        const e = device(from(p => lie?.(p)));
        await e.read('library');
        lie = p => p === '/key' ? old.key : p === '/library' ? old.library : null;
        const back = await fails(e.change({ library: [show(3)] }).then(() => e.changeKey()));
        lie = p => p ? { body: null, version: null, key_no: null } : null;
        const gone = [await fails(e.read('library')), await fails(e.changeKey())];
        lie = null;
        // A record in the place of another one.
        const swapped = await fails(device(from(p => p === '/favorites' ? ask('/library') : null)).read('favorites'));
        return { stranger, back, gone, swapped, puts: calls.filter(c => c[0] === 'PUT').length - puts, left: ids(await device().read('library')) };",
    ).await;
    let no = "won't open with your key";
    assert!(got["stranger"].as_str().unwrap().contains(no), "{got}");
    assert!(got["swapped"].as_str().unwrap().contains(no), "{got}");
    for why in got["gone"].as_array().unwrap() {
        assert!(
            why.as_str().unwrap().contains("nothing was changed"),
            "{got}"
        );
    }
    assert!(
        got["back"].as_str().unwrap().contains("not the newest"),
        "{got}"
    );
    assert!(got["left"].as_str().unwrap().contains("s1"), "{got}");
}

#[test]
fn the_steps() {
    let got = common::node::browser(
        "podcast-lists.mjs",
        "const c = (r, ...s) => t.change(r, s);
         const L = { episodes: ['a', 'b', 'c'], new_field: 1 };
         const I = { shows: [{ id: 'a', x: 1, theirs: 5 }, { id: 'b' }, null] };
         const at = { in: 'episodes' };
         const add = (item, more) => ({ do: 'add', ...at, item, ...more });
         return [
           c({}, add('a')),
           c(L, add('b')),
           c(L, add('z', { first: true, max: 3 })),
           c(L, add('z', { max: 3 })),
           c(L, { do: 'drop', ...at, id: 'b' }, { do: 'drop', ...at, id: 'b' }),
           c(L, { do: 'move', ...at, id: 'c', before: 'a' }),
           c(L, { do: 'move', ...at, id: 'a', before: 'gone' }),
           c(L, { do: 'move', ...at, id: 'gone', before: 'a' }),
           c(L, { do: 'move', ...at, id: 'b', before: 'b' }),
           c(I, { do: 'add', in: 'shows', item: { id: 'a', x: 2 } }),
           c(I, { do: 'edit', in: 'shows', id: 'a', fields: { x: 2 } }, { do: 'edit', in: 'shows', id: 'gone', fields: { x: 2 } }),
           c({}, { do: 'drop', ...at, id: 'x' }, { do: 'move', ...at, id: 'x', before: 'y' }, { do: 'edit', ...at, id: 'x', fields: {} }),
           c({ at: { a: 1 } }, { do: 'set', in: 'at', id: 'b', value: 2 }, { do: 'set', in: 'at', id: 'a', value: null }),
           Object.keys(c({}, { do: 'set', in: 'at', id: '__proto__', value: 1 }).at),
           L,
         ];",
        &json!({}),
        "UTC",
    );
    let l = |e: Value| json!({ "episodes": e, "new_field": 1 });
    let shows =
        |x: i64| json!({ "shows": [{ "id": "a", "x": x, "theirs": 5 }, { "id": "b" }, null] });
    assert_eq!(
        got,
        json!([
            { "episodes": ["a"] },
            l(json!(["a", "b", "c"])),
            l(json!(["z", "a", "b"])),
            l(json!(["b", "c", "z"])),
            l(json!(["a", "c"])),
            l(json!(["c", "a", "b"])),
            l(json!(["b", "c", "a"])),
            l(json!(["a", "b", "c"])),
            l(json!(["a", "b", "c"])),
            shows(1),
            shows(2),
            { "episodes": [] },
            { "at": { "b": 2 } },
            ["__proto__"],
            l(json!(["a", "b", "c"])),
        ])
    );
}

/// `docs/formats/podcast-lists/test-data.json`, which other apps test with: the browser and the Rust
/// client open it, and each opens what the other seals now.
#[test]
fn the_public_test_data_opens_in_the_browser_and_in_the_app() {
    let path = format!("{ROOT}/docs/formats/podcast-lists/test-data.json");
    let data: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let key = |name: &str| -> [u8; 32] {
        let hex = data["keys"][name].as_str().unwrap();
        std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
    };
    let sealed_by = |r: &Value| key(r["key"].as_str().unwrap());
    let records = data["records"].as_array().unwrap();
    assert_eq!(records.len(), 6);
    let label = |r: &Value| format!("n3xu5 podcasts-{} v1", r["name"].as_str().unwrap());
    let b64 = |s: &Value| b64url(s.as_str().unwrap());
    let mut mine = Vec::new();
    for r in records {
        let open = open_as(&sealed_by(r), label(r).as_bytes(), &b64(&r["sealed"])).unwrap();
        assert_eq!(open.len() % 4096, 0);
        assert_eq!(
            serde_json::from_slice::<Value>(&open).unwrap(),
            r["content"]
        );
        assert!(open_as(&sealed_by(r), b"", &b64(&r["sealed"])).is_err());
        let again = seal_as(&sealed_by(r), label(r).as_bytes(), &open).unwrap();
        mine.push(json!({ "name": r["name"], "key": sealed_by(r), "theirs": r["sealed"], "app": to_b64url(&again), "content": r["content"] }));
    }
    let got = common::node::browser(
        "podcast-lists.mjs",
        "const out = [];
         for (const r of a.records) {
           const key = await crypto.subtle.importKey('raw', new Uint8Array(r.key), 'AES-GCM', false, ['encrypt', 'decrypt']);
           out.push([await t.openRecord(key, r.name, r.theirs), await t.openRecord(key, r.name, r.app), await t.sealRecord(key, r.name, r.content)]);
         }
         return out;",
        &json!({ "records": mine }),
        "UTC",
    );
    for (r, g) in records.iter().zip(got.as_array().unwrap()) {
        assert_eq!((&g[0], &g[1]), (&r["content"], &r["content"]));
        let open = open_as(&sealed_by(r), label(r).as_bytes(), &b64(&g[2])).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&open).unwrap(),
            r["content"]
        );
    }
    // The names in it follow the rules of the README.
    let show = "https://feeds.example/one";
    let id = n3xu5_podcast::show_id(None, show);
    assert_eq!(records[2]["content"]["shows"][0]["id"], id);
    assert_eq!(
        records[2]["content"]["queue"][0]["id"],
        n3xu5_podcast::episode_id(&id, "episode-2")
    );
}

fn b64url(s: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s)
        .unwrap()
}

fn to_b64url(b: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// Bob's tab stays open, and alice signs in in the same browser.
#[tokio::test(flavor = "multi_thread")]
async fn an_open_page_never_writes_into_the_account_of_somebody_else() {
    let state = world(1 << 20).await;
    let at = serve(&state).await;
    let got = browser(&at, "
        const old = device(), fresh = device();
        await old.change({ library: [show(1)] });
        who.name = 'alice';
        const said = [await fails(old.change({ library: [show(2)] })), await fails(old.change({ private: [show(2)] })), await fails(old.changeKey()), await fails(old.startAgain('key')), await fails(fresh.read('library'))];
        who.name = 'bob';
        // Back again: nothing was lost, and the same page goes on.
        return { said, after: ids(await old.change({ library: [show(3)] }).then(r => r.library)) };",
    ).await;
    for said in got["said"].as_array().unwrap() {
        assert!(
            said.as_str().unwrap().contains("other keys than yours"),
            "{got}"
        );
    }
    assert_eq!(got["after"], "s1 s3");
    let theirs: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sealed_records WHERE user_id = (SELECT id FROM users WHERE handle = 'alice')",
    )
    .fetch_one(&state.db().await)
    .await
    .unwrap();
    assert_eq!(theirs, 0);
    // Each member has lists of their own.
    let mut alice = member(&state, "alice");
    let first = save(0, &[("key", &Value::Null, 1), ("library", &Value::Null, 2)]);
    assert_eq!(put(&mut alice, &first).await.status, StatusCode::FORBIDDEN);
    let hers = Request::put(RECORDS)
        .header("content-type", "application/json")
        .header("x-keys-of", keys_of("key of alice"));
    let r = alice.send(hers, Body::from(first.to_string())).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_ne!(
        get(&mut member(&state, "bob"), "library").await["body"],
        body(2)
    );
}

/// What is stored after the browser saved, opened here with each key.
#[tokio::test(flavor = "multi_thread")]
async fn each_record_is_under_the_right_key_and_a_new_key_closes_the_old_one() {
    let state = world(1 << 20).await;
    let at = serve(&state).await;
    let mut bob = member(&state, "bob");
    let fill = "
        const d = device();
        const one = [{ do: 'add', in: 'x', item: { id: 'secret' } }];
        await d.change({ library: one, favorites: one, places: one, heard: one, private: one });
        return 0;";
    browser(&at, fill).await;
    let data = [7u8; 32];
    let open = |r: &Value, name: &str, key: &[u8; 32]| {
        let label = format!("n3xu5 podcasts-{name} v1");
        open_as(key, label.as_bytes(), &b64url(r["body"].as_str().unwrap()))
    };
    let mut keys = Vec::new();
    for no in 1..=2 {
        let stored = get(&mut bob, "key").await;
        let inside: Value = serde_json::from_slice(&open(&stored, "key", &data).unwrap()).unwrap();
        assert_eq!((&inside["no"], &stored["key_no"]), (&json!(no), &json!(no)));
        let key: [u8; 32] = b64url(inside["key"].as_str().unwrap()).try_into().unwrap();
        assert!(!keys.contains(&key) && key != data && key != [0; 32]);
        let mut seals = Vec::new();
        for name in ["library", "favorites", "places", "heard", "private"] {
            let r = get(&mut bob, name).await;
            let (right, wrong) = if name == "private" {
                (data, key)
            } else {
                (key, data)
            };
            let text = open(&r, name, &right).unwrap();
            assert_eq!(text.len(), 4096, "{name}");
            assert_eq!(
                serde_json::from_slice::<Value>(&text).unwrap()["x"][0]["id"],
                "secret"
            );
            assert!(open(&r, name, &wrong).is_err(), "{name}");
            assert!(
                keys.iter().all(|old| open(&r, name, old).is_err()),
                "{name}"
            );
            seals.push(b64url(r["body"].as_str().unwrap())[..12].to_vec());
        }
        seals.sort();
        seals.dedup();
        assert_eq!(seals.len(), 5, "each seal has its own IV");
        keys.push(key);
        browser(&at, "await device().changeKey(); return 0;").await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_breaks_off_leaves_the_page_right() {
    let state = world(1 << 20).await;
    let at = serve(&state).await;
    let got = browser(&at, "
        const whole = globalThis.fetch;
        let cut = 0;
        globalThis.fetch = async (...x) => { const r = await whole(...x); return --cut === 0 ? new Response('{\"key_no\"', { status: r.status }) : r; };
        let d;
        const out = [];
        // The first answers that a new member ever gets, then those of a key change.
        for (const act of [() => d.change({ library: [show(1)] }), () => d.changeKey()]) for (let n = 1; n <= 9; n++) {
          d = device();
          cut = n;
          const ended = await fails(act());
          cut = 0;
          out.push([ended === 'no error', ids((await d.change({ library: [show(1)] })).library)]);
        }
        return out;",
    ).await;
    let all = got.as_array().unwrap();
    assert!(all.iter().filter(|x| x[0] == false).count() >= 9, "{got}");
    assert!(all.iter().all(|x| x[1] == "s1"), "{got}");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_page_does_with_its_copy_changes_no_list() {
    let state = world(1 << 20).await;
    let at = serve(&state).await;
    let got = browser(
        &at,
        "
        const d = device();
        const steps = { library: [show(1), show(2)] };
        const saved = d.change(steps);
        steps.library[0].item.id = 'other'; steps.library.pop();
        (await saved).library.shows.length = 0;
        (await d.read('library')).shows.pop();
        await d.change({ library: [show(3)] });
        return ids(await device().read('library'));",
    )
    .await;
    assert_eq!(got, "s1 s2 s3");
}

/// Something that isn't sealed for the member: a plugin with a fault, or a stolen session.
#[tokio::test(flavor = "multi_thread")]
async fn a_member_can_start_again_when_a_record_does_not_open() {
    let state = world(1 << 20).await;
    let at = serve(&state).await;
    let got = browser(&at, "
        const d = device(), junk = 'A'.repeat(60);
        const spoil = async name => {
          const [k, r] = [await ask('/key'), await ask('/' + name)];
          await ask('', { key_no: k.key_no, records: [{ name, was: r.version, body: junk }] });
        };
        const why = p => p.then(() => 'no error', e => e.record);
        await d.change({ library: [show(1)], places: [{ do: 'set', in: 'at', id: 'p', value: [1, 2] }], private: [show(5)] });
        await spoil('places');
        const out = [await why(device().changeKey()), await why(device().read('library'))];
        await device().startAgain('library'); // It opens, so it stays.
        await device().startAgain('places');
        await device().changeKey();
        out.push(ids(await device().read('library')), await device().read('places'));
        await d.change({ places: [{ do: 'set', in: 'at', id: 'q', value: [1, 2] }] });

        // The key itself, here an old one in a new place: what it sealed is lost, and the rest is not.
        const old = await ask('/key');
        await d.changeKey();
        const all = [];
        for (const name of ['library', 'places']) all.push({ name, was: (await ask('/' + name)).version, body: junk });
        const k = await ask('/key');
        await ask('', { key_no: k.key_no, records: [{ name: 'key', was: k.version, body: old.body }, ...all] });
        out.push(await why(device().read('library')), await why(d.change({ library: [show(2)] })));
        await device().startAgain('key');
        out.push(ids((await d.change({ library: [show(2)] })).library), ids(await device().read('library')), ids(await device().read('private')), await device().read('places'));
        await device().startAgain('key'); // It opens now.
        out.push(ids(await device().read('library')));
        return out;",
    ).await;
    assert_eq!(
        got,
        json!([
            "places",
            "no error",
            "s1",
            {},
            "key",
            "key",
            "s2",
            "s2",
            "s5",
            {},
            "s2"
        ])
    );
}

/// The other tests have one connection to a database in memory. On a disk there are many.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saves_that_cross_on_a_disk_wait_for_each_other() {
    let on = common::on_disk::on_disk("", "", "[podcasts]").await;
    sqlx::raw_sql("UPDATE users SET data_pubkey = 'a key' WHERE handle = 'bob'")
        .execute(&on.state.db().await)
        .await
        .unwrap();
    let mut bob = member(&on.state, "bob");
    let first = save(0, &[("key", &Value::Null, 1), ("library", &Value::Null, 0)]);
    assert_eq!(put(&mut bob, &first).await.status, StatusCode::OK);
    let mut all = Vec::new();
    for t in 0..4usize {
        let state = on.state.clone();
        all.push(tokio::spawn(async move {
            let mut c = member(&state, "bob");
            let mut good = 0;
            for i in 1..=14 {
                let was = get(&mut c, "library").await["version"].clone();
                let r = put(&mut c, &save(1, &[("library", &was, 100 * t + i)])).await;
                assert!(
                    r.status == StatusCode::OK || r.status == StatusCode::CONFLICT,
                    "{} {}",
                    r.status,
                    r.body
                );
                good += usize::from(r.status == StatusCode::OK);
            }
            good
        }));
    }
    // Of saves that name the same version, one works. So there is at least one for each round.
    let mut good = 0;
    for a in all {
        good += a.await.unwrap();
    }
    assert!(good >= 14, "{good}");
}
