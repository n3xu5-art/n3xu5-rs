//! JMAP mail methods and downloads (`docs/design/JMAP.md` §5) against the seeded mail: alice
//! has two messages in her inbox (one read) and one in the trash; bob has one.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine as _;
use common::*;
use n3xu5_web::jmap::session::account_id;
use n3xu5_web::state::AppState;
use serde_json::{Value, json};

const CAPS: [&str; 2] = ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"];

async fn token(state: &AppState, handle: &str) -> String {
    let mut c = Client::on(state);
    c.host = COOP.into();
    c.jar.insert("n3xu5_session".into(), handle.into());
    let r = c
        .send(
            Request::post("/api/jmap/token").header("origin", "https://n3xu5.art"),
            Body::empty(),
        )
        .await;
    let v: Value = serde_json::from_str(&r.body).unwrap();
    v["token"].as_str().unwrap().to_string()
}

async fn account(state: &AppState, handle: &str) -> String {
    let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    account_id(n3xu5_core::UserId(id))
}

struct Jmap {
    c: Client,
    tok: String,
    acct: String,
}

impl Jmap {
    async fn new(state: &AppState, handle: &str) -> Jmap {
        let mut c = Client::on(state);
        c.host = COOP.into();
        Jmap {
            c,
            tok: token(state, handle).await,
            acct: account(state, handle).await,
        }
    }

    async fn raw(&mut self, body: String, content_type: &str) -> Res {
        self.c
            .send(
                Request::post("/jmap/api")
                    .header("authorization", format!("Bearer {}", self.tok))
                    .header("content-type", content_type),
                Body::from(body),
            )
            .await
    }

    /// The method responses of a request with both capabilities.
    async fn call(&mut self, calls: Value) -> Vec<Value> {
        let r = self
            .raw(
                json!({"using": CAPS, "methodCalls": calls}).to_string(),
                "application/json",
            )
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert!(v["sessionState"].is_string());
        v["methodResponses"].as_array().unwrap().clone()
    }

    async fn get(&mut self, path: &str) -> Res {
        self.c
            .send(
                Request::get(path).header("authorization", format!("Bearer {}", self.tok)),
                Body::empty(),
            )
            .await
    }
}

#[tokio::test]
async fn mailcrafts_first_run_lists_mailboxes_and_emails_with_back_references() {
    let (_, state) = Client::new().await;
    let mut j = Jmap::new(&state, "alice").await;
    let a = j.acct.clone();
    let out = j
        .call(json!([
            ["Mailbox/get", {"accountId": a, "ids": null}, "0"],
            ["Email/query", {"accountId": a, "filter": {"inMailbox": "inbox"},
                             "sort": [{"property": "receivedAt", "isAscending": false}],
                             "calculateTotal": true}, "1"],
            ["Email/get", {"accountId": a,
                           "#ids": {"resultOf": "1", "name": "Email/query", "path": "/ids"},
                           "properties": ["threadId", "subject", "from", "keywords", "mailboxIds",
                                          "size", "receivedAt", "hasAttachment", "preview", "blobId",
                                          "header:Message-ID:asMessageIds"]}, "2"],
            ["Thread/get", {"accountId": a,
                            "#ids": {"resultOf": "2", "name": "Email/get", "path": "/list/*/threadId"}}, "3"],
        ]))
        .await;
    assert_eq!(out.len(), 4);
    let boxes = &out[0][1]["list"];
    assert_eq!(boxes[0]["role"], "inbox");
    assert_eq!(boxes[0]["totalEmails"], 2);
    assert_eq!(boxes[0]["unreadEmails"], 1);
    assert_eq!(boxes[1]["role"], "trash");
    assert_eq!(boxes[1]["totalEmails"], 1);

    let q = &out[1][1];
    assert_eq!(q["total"], 2);
    assert_eq!(q["canCalculateChanges"], false);
    let ids = q["ids"].as_array().unwrap();
    assert_eq!(ids.len(), 2);

    let list = out[2][1]["list"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["id"], ids[0], "Email/get keeps the query's order");
    assert_eq!(list[0]["subject"], "(encrypted)");
    assert_eq!(list[0]["from"], json!([]));
    assert_eq!(list[0]["mailboxIds"], json!({"inbox": true}));
    assert_eq!(list[0]["keywords"], json!({}), "the newer one is unread");
    assert_eq!(list[1]["keywords"], json!({"$seen": true}));
    assert!(list[0]["receivedAt"].as_str().unwrap().ends_with('Z'));
    let mid = list[0]["header:Message-ID:asMessageIds"][0]
        .as_str()
        .unwrap();
    assert!(mid.ends_with("@n3xu5.art"), "{mid}");
    assert_eq!(out[3][1]["list"][0]["emailIds"], json!([ids[0]]));

    // The size Email/get reports is the size of what the download serves.
    let id = ids[0].as_str().unwrap();
    let blob = list[0]["blobId"].as_str().unwrap();
    let r = j
        .get(&format!(
            "/jmap/download/{a}/{blob}/m.eml?accept=message/rfc822"
        ))
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body.len() as u64, list[0]["size"].as_u64().unwrap());
    assert_eq!(r.headers.get("content-type").unwrap(), "message/rfc822");
    assert_eq!(r.headers.get("cache-control").unwrap(), "no-store");
    assert!(r.body.starts_with("Date: "));
    assert!(r.body.contains(&format!("Message-ID: <{id}@n3xu5.art>")));

    // The text part is the stored body, armored.
    let r = j.get(&format!("/jmap/download/{a}/m{id}_1/t.asc")).await;
    assert_eq!(r.headers.get("content-type").unwrap(), "text/plain");
    let b64: String = r
        .body
        .lines()
        .filter(|l| !l.starts_with("-----") && !l.is_empty())
        .collect();
    let stored: Vec<u8> = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .unwrap();
    assert_eq!(stored[0], 0xc1, "a seeded OpenPGP packet");
}

#[tokio::test]
async fn bodies_come_armored_when_asked_and_truncated_to_the_limit() {
    let (_, state) = Client::new().await;
    let mut j = Jmap::new(&state, "alice").await;
    let a = j.acct.clone();
    let out = j
        .call(json!([
            ["Email/query", {"accountId": a}, "q"],
            ["Email/get", {"accountId": a,
                           "#ids": {"resultOf": "q", "name": "Email/query", "path": "/ids"},
                           "properties": ["bodyValues", "textBody"],
                           "fetchTextBodyValues": true, "maxBodyValueBytes": 40}, "g"],
        ]))
        .await;
    let first = &out[1][1]["list"][0];
    let v = &first["bodyValues"]["1"];
    assert_eq!(v["isTruncated"], true);
    assert!(
        v["value"]
            .as_str()
            .unwrap()
            .starts_with("-----BEGIN PGP MESSAGE-----")
    );
    assert_eq!(v["value"].as_str().unwrap().len(), 40);
    assert_eq!(first["textBody"][0]["partId"], "1");
    assert_eq!(first["textBody"][0]["type"], "text/plain");
}

#[tokio::test]
async fn email_set_marks_read_and_moves_to_trash_and_refuses_the_rest() {
    let (_, state) = Client::new().await;
    let mut j = Jmap::new(&state, "alice").await;
    let a = j.acct.clone();
    let out = j
        .call(json!([["Email/query", {"accountId": a, "filter": {"inMailbox": "inbox"}}, "q"]]))
        .await;
    let id = out[0][1]["ids"][0].as_str().unwrap().to_string();
    let other = out[0][1]["ids"][1].as_str().unwrap().to_string();
    let before = out[0][1]["queryState"].clone();

    let out = j
        .call(json!([
            ["Email/set", {"accountId": a, "ifInState": before, "update": {
                &id: {"keywords/$seen": true, "mailboxIds/inbox": null, "mailboxIds/trash": true},
                &other: {"keywords/$flagged": true},
                "nope": {"keywords/$seen": true},
            }, "create": {"k1": {}}, "destroy": [&other]}, "s"],
        ]))
        .await;
    let s = &out[0][1];
    assert_eq!(s["updated"], json!({ &id: null }));
    assert_eq!(s["notUpdated"][&other]["type"], "forbidden");
    assert_eq!(s["notUpdated"]["nope"]["type"], "notFound");
    assert_eq!(s["notCreated"]["k1"]["type"], "forbidden");
    assert_eq!(s["notDestroyed"][&other]["type"], "forbidden");
    assert_eq!(s["oldState"], before);
    assert_ne!(s["newState"], before);

    let key = format!("%/{id}");
    let (read, trashed): (i64, Option<i64>) =
        sqlx::query_as("SELECT read, deleted_at FROM mail_objects WHERE r2_key LIKE ?")
            .bind(&key)
            .fetch_one(&state.db().await)
            .await
            .unwrap();
    assert_eq!(read, 1);
    assert!(trashed.is_some());
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mail_objects")
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    assert!(n > 3, "nothing was destroyed");

    // A stale state is refused whole.
    let out = j
        .call(json!([["Email/set", {"accountId": a, "ifInState": before,
                                    "update": {&other: {"keywords/$seen": true}}}, "s"]]))
        .await;
    assert_eq!(out[0][0], "error");
    assert_eq!(out[0][1]["type"], "stateMismatch");
}

#[tokio::test]
async fn members_see_only_their_own_mail() {
    let (_, state) = Client::new().await;
    let mut bob = Jmap::new(&state, "bob").await;
    let b = bob.acct.clone();
    let out = bob
        .call(json!([["Email/query", {"accountId": b, "calculateTotal": true}, "q"]]))
        .await;
    assert_eq!(out[0][1]["total"], 1);
    let bobs = out[0][1]["ids"][0].as_str().unwrap().to_string();

    let mut alice = Jmap::new(&state, "alice").await;
    let a = alice.acct.clone();
    // Bob's account id, with alice's token.
    let out = alice
        .call(json!([["Email/query", {"accountId": b}, "q"]]))
        .await;
    assert_eq!(out[0][1]["type"], "accountNotFound");
    // Bob's email id, in alice's account.
    let out = alice
        .call(json!([
            ["Email/get", {"accountId": a, "ids": [&bobs]}, "g"],
            ["Email/set", {"accountId": a, "update": {&bobs: {"keywords/$seen": true}}}, "s"],
        ]))
        .await;
    assert_eq!(out[0][1]["notFound"], json!([&bobs]));
    assert_eq!(out[1][1]["notUpdated"][&bobs]["type"], "notFound");
    let r = alice
        .get(&format!("/jmap/download/{a}/m{bobs}/x.eml"))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = alice
        .get(&format!("/jmap/download/{b}/m{bobs}/x.eml"))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn request_and_method_errors_follow_rfc_8620() {
    let (_, state) = Client::new().await;
    let mut j = Jmap::new(&state, "alice").await;
    let a = j.acct.clone();

    let r = j.raw("{}".into(), "text/plain").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(r.body.contains("urn:ietf:params:jmap:error:notJSON"));
    let r = j.raw("{\"using\": []}".into(), "application/json").await;
    assert!(r.body.contains("urn:ietf:params:jmap:error:notRequest"));
    let r = j
        .raw(
            json!({"using": ["urn:example:nope"], "methodCalls": []}).to_string(),
            "application/json",
        )
        .await;
    assert!(r.body.contains("unknownCapability"));
    let calls: Vec<Value> = (0..17)
        .map(|i| json!(["Core/echo", {}, i.to_string()]))
        .collect();
    let r = j
        .raw(
            json!({"using": CAPS, "methodCalls": calls}).to_string(),
            "application/json",
        )
        .await;
    assert!(
        r.body.contains("\"limit\":\"maxCallsInRequest\""),
        "{}",
        r.body
    );

    let out = j
        .call(json!([
            ["Core/echo", {"hello": 1}, "e"],
            ["Email/changes", {"accountId": a, "sinceState": "x"}, "c"],
            ["Email/copy", {"accountId": a}, "u"],
            ["Email/query", {"accountId": a, "filter": {"text": "x"}}, "f"],
            ["Email/get", {"accountId": a, "ids": [], "properties": ["nope"]}, "p"],
        ]))
        .await;
    assert_eq!(out[0], json!(["Core/echo", {"hello": 1}, "e"]));
    assert_eq!(out[1][1]["type"], "cannotCalculateChanges");
    assert_eq!(out[2][1]["type"], "unknownMethod");
    assert_eq!(out[3][1]["type"], "unsupportedFilter");
    assert_eq!(out[4][1]["type"], "invalidArguments");

    // Mail methods need the mail capability in `using`.
    let r = j
        .raw(
            json!({"using": [CAPS[0]], "methodCalls": [["Mailbox/get", {"accountId": a}, "0"]]})
                .to_string(),
            "application/json",
        )
        .await;
    assert!(r.body.contains("unknownMethod"), "{}", r.body);

    // No token: the same refusal as the session resource.
    j.tok = "nope".into();
    let r = j.raw("{}".into(), "application/json").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

async fn user_id(state: &AppState, handle: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(handle)
        .fetch_one(&state.db().await)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_fifth_request_at_once_gets_the_max_concurrent_requests_limit() {
    let (_, state) = Client::new().await;
    let mut j = Jmap::new(&state, "alice").await;
    let a = j.acct.clone();
    let body = json!({"using": CAPS, "methodCalls": [["Core/echo", {"accountId": a}, "e"]]});
    let (alice, bob) = (user_id(&state, "alice").await, user_id(&state, "bob").await);

    // Four requests in flight: the advertised maxConcurrentRequests.
    let mut held: Vec<_> = (0..4).map(|_| state.jmap_permit(alice).unwrap()).collect();
    let r = j.raw(body.to_string(), "application/json").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    let v: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["type"], "urn:ietf:params:jmap:error:limit");
    assert_eq!(v["limit"], "maxConcurrentRequests");

    // The limit is per account: bob is not held up.
    assert!(state.jmap_permit(bob).is_some());

    // One finishes, and the next request runs.
    held.pop();
    let r = j.raw(body.to_string(), "application/json").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // Its permit came back when it ended.
    assert!(state.jmap_permit(alice).is_some());
}

#[tokio::test]
async fn email_get_refuses_more_body_values_than_the_response_cap_with_request_too_large() {
    let (_, state) = Client::new().await;
    let mut j = Jmap::new(&state, "alice").await;
    let a = j.acct.clone();
    // Three stored messages of 10 MB each would be about 40 MB of armored body values.
    sqlx::query(
        "UPDATE mail_objects SET size = 10000000
         WHERE parent_id IS NULL AND user_id = (SELECT id FROM users WHERE handle = 'alice')",
    )
    .execute(&state.db().await)
    .await
    .unwrap();
    let get = |extra: Value| {
        let mut args = json!({"accountId": a, "properties": ["bodyValues"],
                              "fetchTextBodyValues": true});
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!([["Email/get", args, "g"]])
    };
    let out = j.call(get(json!({}))).await;
    assert_eq!(out[0][0], "error", "{}", out[0]);
    assert_eq!(out[0][1]["type"], "requestTooLarge");
    // Truncating brings it under the cap, and so does not asking for the values.
    let out = j.call(get(json!({"maxBodyValueBytes": 1000}))).await;
    assert_eq!(out[0][0], "Email/get", "{}", out[0]);
    let out = j
        .call(json!([["Email/get", {"accountId": a, "properties": ["size"]}, "g"]]))
        .await;
    assert_eq!(out[0][0], "Email/get");
}

#[tokio::test]
async fn downloads_are_sent_with_their_length_whole_and_in_pieces_alike() {
    let (_, state) = Client::new().await;
    let mut j = Jmap::new(&state, "alice").await;
    let a = j.acct.clone();
    let out = j
        .call(json!([
            ["Email/query", {"accountId": a}, "q"],
            ["Email/get", {"accountId": a,
                           "#ids": {"resultOf": "q", "name": "Email/query", "path": "/ids"},
                           "properties": ["blobId", "size"]}, "g"],
        ]))
        .await;
    for m in out[1][1]["list"].as_array().unwrap() {
        let blob = m["blobId"].as_str().unwrap();
        let r = j.get(&format!("/jmap/download/{a}/{blob}/m.eml")).await;
        assert_eq!(r.status, StatusCode::OK);
        let len = r.headers.get("content-length").unwrap().to_str().unwrap();
        assert_eq!(len.parse::<usize>().unwrap(), r.body.len());
        assert_eq!(r.body.len() as u64, m["size"].as_u64().unwrap());
        assert!(r.body.starts_with("Date: "));
        assert!(r.body.ends_with("-----END PGP MESSAGE-----\r\n"));
    }
}
