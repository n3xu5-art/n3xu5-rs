//! `/account/export`: everything n3xu5 holds about a member, in one archive they can take
//! anywhere (PLAN-2026-11 §1.2, promised on the terms page). Encrypted things stay encrypted, and
//! the archive carries the member's own locked keys, so their passphrase opens it offline or on
//! another instance; README.txt says exactly how. Left out on purpose: the password hash, sealed
//! authenticator secrets and the key verifier, which are useless elsewhere and risky to carry.
//!
//! A plain ustar archive, streamed as it's built (a member may hold 10 GiB), after a recent
//! sign-in like account deletion.

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::StreamExt as _;
use n3xu5_store::{Key, Namespace};
use serde_json::{Value, json};
use sqlx::{Column, Row, SqlitePool};
use tokio::sync::mpsc;

use super::App;
use crate::error::AppError;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/account/export", get(export))
}

/// One 512-byte ustar header for a regular file.
pub(super) fn tar_header(name: &str, size: u64, mtime: u64) -> [u8; 512] {
    let mut h = [0u8; 512];
    let put = |h: &mut [u8; 512], at: usize, bytes: &[u8]| {
        h[at..at + bytes.len()].copy_from_slice(bytes);
    };
    let name = name.as_bytes();
    put(&mut h, 0, &name[..name.len().min(100)]);
    put(&mut h, 100, b"0000644\0");
    put(&mut h, 108, b"0000000\0");
    put(&mut h, 116, b"0000000\0");
    if size < 1 << 33 {
        put(&mut h, 124, format!("{size:011o}\0").as_bytes());
    } else {
        // From 8 GiB the octal digits run out; GNU tar, bsdtar and the rest read this instead.
        h[124] = 0x80;
        put(&mut h, 128, &size.to_be_bytes());
    }
    put(&mut h, 136, format!("{mtime:011o}\0").as_bytes());
    put(&mut h, 148, b"        ");
    h[156] = b'0';
    put(&mut h, 257, b"ustar\0");
    put(&mut h, 263, b"00");
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    put(&mut h, 148, format!("{sum:06o}\0 ").as_bytes());
    h
}

/// A file entry: header, data, padding to a 512-byte boundary.
pub(super) fn tar_entry(name: &str, data: &[u8], mtime: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(512 + data.len() + 512);
    out.extend_from_slice(&tar_header(name, data.len() as u64, mtime));
    out.extend_from_slice(data);
    out.resize(out.len().div_ceil(512) * 512, 0);
    out
}

/// Every row of a query as JSON objects (column names as keys), for the plain-data files.
async fn rows_json(db: &SqlitePool, sql: &'static str, id: i64) -> Result<Value, AppError> {
    let rows = sqlx::query(sql).bind(id).fetch_all(db).await?;
    let list: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mut o = serde_json::Map::new();
            for (i, c) in r.columns().iter().enumerate() {
                let v = if let Ok(Some(n)) = r.try_get::<Option<i64>, _>(i) {
                    json!(n)
                } else if let Ok(Some(s)) = r.try_get::<Option<String>, _>(i) {
                    json!(s)
                } else if let Ok(Some(f)) = r.try_get::<Option<f64>, _>(i) {
                    json!(f)
                } else {
                    Value::Null
                };
                o.insert(c.name().to_string(), v);
            }
            Value::Object(o)
        })
        .collect();
    Ok(Value::Array(list))
}

const README: &str = "n3xu5 export
============

Everything n3xu5 held about your account when you made this archive. Plain parts are plain;
encrypted parts are exactly as stored, so nobody (us included) could read them on the way.

account.json   your account, settings and your LOCKED keys (see below)
files/         your files: <id>.bin is the encrypted file, index.json lists their encrypted
               names, sizes and dates (and which are in the trash)
mail/          your mail: <id>.pgp is each message (OpenPGP), index.json its encrypted
               summary (sender, subject, date) and flags
pages/         your public pages as you wrote them (Markdown or HTML), index.json the titles
calendar.json  events you created, your sealed ones as stored (see 4 below), and your RSVPs
podcasts.json  your podcast lists, sealed as stored (see 6 below)
forum.json     your forum threads and posts
board.json     your crew-board posts (encrypted to the crew, as stored)
upgrades.json  extra storage or pages given to your account, and any donation noted with them
storage.json   if you pay for storage: how much you stored, as an average for each month
tickets.json   your support tickets and their messages. A sealed one is as stored: only its private
               link opens it, so read it there
               It also has the notices about things of yours that were hidden or removed
watch.json     your Jellyfin link and who is on it, whose you use, and your children's profiles
sneakernet/    the Sneakernet mailboxes you registered (mailboxes.json) and the bundles
               waiting in your inbox (inbox/<sha256>.bundle), sealed as they came
games.json     your games with friends, and the moves made from your seat

Not included, on purpose: your password hash, your authenticator secrets (sealed with a server
key, useless elsewhere) and the internal check value for your data key.

How to open the encrypted parts with your passphrase (what your browser does on n3xu5):

1. Your passphrase is normalised: Unicode NFKC, trimmed, lowercased, and every run of spaces or
   dashes turned into one dash.
2. Argon2id (version 0x13) of that, with the salt and t, m, p in account.json's
   udk_pass_kdf, 32 bytes, gives a key.
3. udk_pass_wrapped (base64) is 12 bytes of IV followed by AES-256-GCM ciphertext; that key
   opens it to your 32-byte data key. (Your recovery phrase opens udk_recovery_wrapped the
   same way, with udk_recovery_kdf, and your password udk_login_wrapped, with udk_login_kdf.)
4. Each files/<id>.bin, each file name in files/index.json and each sealed event in
   calendar.json (both base64url), is 12 bytes of IV then AES-256-GCM ciphertext under the data
   key. An event is JSON, with spaces after it. A file that has key_ct in files/index.json has a
   key of its own: its name and body open with that key. key_ct opens with the data key, and its
   additional data is n3xu5 file key v1. The additional data of the name is n3xu5 file name v1.
5. data_privkey_wrapped (base64) opens the same way to your mail key, an armored OpenPGP private
   key; mail/<id>.pgp and mail/index.json's summaries are OpenPGP messages to it (gpg can read
   them once you've imported that key).
6. Each record in podcasts.json opens like a sealed event, with one more thing: its additional data
   is its name with n3xu5 before it and v1 after it, for example: n3xu5 podcasts-library v1. podcasts-key and podcasts-private open with the data key, and
   the others with the key inside podcasts-key (base64url).
   docs/formats/podcast-lists in n3xu5's code says what is in them.

Mail from before passphrase unlock may be encrypted to your own PGP key instead.
";

async fn export(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let Some(sess) = app.session.clone() else {
        return Ok(super::sign_in(&app.site, "/account"));
    };
    if !super::account::fresh(&sess) {
        return Ok(super::doc(
            "export",
            "<h1>export your data</h1>
<p class=\"err\">For your safety this needs a recent sign-in.</p>
<p><a href=\"/account/login?fresh=1\">Sign in again →</a>, then come back within 10 minutes.</p>",
            StatusCode::OK,
            Some(&sess),
            "",
        ));
    }
    let db = state.db().await;
    let uid = sess.user_id.0;
    let now = crate::idp::now_secs();

    // The small, plain parts, gathered up front.
    let account = rows_json(
        &db,
        "SELECT id, handle, role, created_at, home_domain, pgp_pubkey, pgp_fpr, data_pubkey,
                udk_pass_kdf, udk_pass_wrapped, udk_recovery_kdf, udk_recovery_wrapped,
                udk_login_kdf, udk_login_wrapped, data_privkey_wrapped, files_quota, max_project_pages, week_start,
                clock_24h, js_enabled, date_format, time_zone, calendar_system, numerals
           FROM users WHERE id = ?",
        uid,
    )
    .await?;
    let files = rows_json(
        &db,
        "SELECT id, name_ct, size, uploaded_at, deleted_at, key_ct FROM user_files WHERE user_id = ? ORDER BY id",
        uid,
    )
    .await?;
    let mail = rows_json(
        &db,
        "SELECT id, enc_meta, size, received_at, read, deleted_at FROM mail_objects WHERE user_id = ? ORDER BY id",
        uid,
    )
    .await?;
    let pages = rows_json(
        &db,
        "SELECT slug, title, format, published, updated_at FROM user_pages WHERE user_id = ? ORDER BY slug",
        uid,
    )
    .await?;
    let calendar = json!({
        "events": rows_json(&db, "SELECT * FROM events WHERE created_by = ? ORDER BY id", uid).await?,
        "sealed": rows_json(&db, "SELECT id, body FROM sealed_events WHERE user_id = ? ORDER BY id", uid).await?,
        "my_rsvps": rows_json(&db, "SELECT event_id, stance, rsvp, updated_at FROM event_actions WHERE user_id = ?", uid).await?,
    });
    let podcasts = rows_json(
        &db,
        "SELECT name, key_no, body FROM sealed_records WHERE user_id = ? ORDER BY name",
        uid,
    )
    .await?;
    let forum = json!({
        "threads": rows_json(&db, "SELECT id, forum_id, title, created_at, deleted_at FROM forum_threads WHERE author_id = ? ORDER BY id", uid).await?,
        "posts": rows_json(&db, "SELECT id, thread_id, body, created_at, edited_at, deleted_at FROM forum_posts WHERE author_id = ? ORDER BY id", uid).await?,
    });
    let upgrades = rows_json(
        &db,
        "SELECT kind, storage_bytes, project_pages, amount, reference, note, created_at FROM upgrades WHERE user_id = ? ORDER BY id",
        uid,
    )
    .await?;
    let stored = rows_json(
        &db,
        "SELECT month, bytes / days AS average_bytes, days FROM storage_usage WHERE user_id = ? ORDER BY month",
        uid,
    )
    .await?;
    let board = rows_json(
        &db,
        "SELECT id, body_ct, created_at FROM board_posts WHERE author_id = ? ORDER BY id",
        uid,
    )
    .await?;
    let tickets = json!({
        "tickets": rows_json(&db, "SELECT id, subject, status, created_at, updated_at, key_link, head FROM tickets WHERE user_id = ? ORDER BY id", uid).await?,
        "messages": rows_json(&db, "SELECT m.ticket_id, m.author, m.body, m.created_at FROM ticket_messages m JOIN tickets t ON t.id = m.ticket_id WHERE t.user_id = ? ORDER BY m.id", uid).await?,
        "notices": rows_json(&db, "SELECT slug, path, name, state, rule, person, at, seen_at FROM notices WHERE user_id = ? AND NOT silent ORDER BY id", uid).await?,
    });
    let sneakernet = json!({
        "mailboxes": rows_json(&db, "SELECT 'dtn://sn/' || mailbox AS mailbox, added_at FROM sneakernet_mailboxes WHERE user_id = ? ORDER BY added_at, mailbox", uid).await?,
    });
    let inbox = super::sneakernet::inbox_bundles(&state.store().await, uid).await?;
    let watch = json!({
        // Never the sealed key, nor who else is on someone else's server.
        "server": rows_json(&db, "SELECT server_name, local_accounts, paused, created_at FROM media_links WHERE user_id = ?", uid).await?,
        "people_on_it": rows_json(&db, "SELECT u.handle, p.added_at FROM media_people p JOIN media_links l ON l.id = p.link_id JOIN users u ON u.id = p.user_id WHERE l.user_id = ? ORDER BY u.handle", uid).await?,
        "servers_you_use": rows_json(&db, "SELECT u.handle, p.added_at FROM media_people p JOIN media_links l ON l.id = p.link_id JOIN users u ON u.id = l.user_id WHERE p.user_id = ? ORDER BY u.handle", uid).await?,
        "children": rows_json(&db, "SELECT u.handle AS on_the_jellyfin_of, k.name, k.rating, k.opens, k.closes, k.minutes, k.ahead, k.day, k.used FROM media_kids k JOIN media_links l ON l.id = k.link_id JOIN users u ON u.id = l.user_id WHERE k.user_id = ? ORDER BY k.id", uid).await?,
    });
    // Which games, and their own moves: never who else played.
    let games = json!({
        "with_friends": rows_json(&db, "SELECT t.id, t.kind, t.setup, t.seats, s.seat, s.away, t.started_at, t.ended_at FROM game_seats s JOIN game_tables t ON t.id = s.table_id WHERE s.user_id = ? ORDER BY t.id", uid).await?,
        "my_moves": rows_json(&db, "SELECT m.table_id, m.n, m.action FROM game_moves m JOIN game_seats s ON s.table_id = m.table_id AND s.seat = m.seat WHERE s.user_id = ? ORDER BY m.table_id, m.n", uid).await?,
    });
    let objects: Vec<(Namespace, String, String)> = {
        let mut v = Vec::new();
        for (ns, sql, name) in [
            (
                Namespace::Files,
                "SELECT id, r2_key FROM user_files WHERE user_id = ? ORDER BY id",
                "files/{}.bin",
            ),
            (
                Namespace::Mail,
                "SELECT id, r2_key FROM mail_objects WHERE user_id = ? ORDER BY id",
                "mail/{}.pgp",
            ),
        ] {
            let rows: Vec<(i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
                .bind(uid)
                .fetch_all(&db)
                .await?;
            v.extend(
                rows.into_iter()
                    .map(|(id, k)| (ns, k, name.replace("{}", &id.to_string()))),
            );
        }
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT slug, format, r2_key FROM user_pages WHERE user_id = ? ORDER BY slug",
        )
        .bind(uid)
        .fetch_all(&db)
        .await?;
        v.extend(rows.into_iter().map(|(slug, format, k)| {
            let name = if slug.is_empty() {
                "_home".to_string()
            } else {
                slug
            };
            (Namespace::Pages, k, format!("pages/{name}.{format}"))
        }));
        v.extend(inbox.into_iter().map(|(k, sha)| {
            (
                Namespace::Sneakernet,
                k.as_str().to_string(),
                format!("sneakernet/inbox/{sha}.bundle"),
            )
        }));
        v
    };

    let pretty = |v: &Value| serde_json::to_vec_pretty(v).unwrap_or_default();
    let mut head: Vec<u8> = Vec::new();
    head.extend(tar_entry("README.txt", README.as_bytes(), now));
    head.extend(tar_entry("account.json", &pretty(&account[0]), now));
    head.extend(tar_entry("upgrades.json", &pretty(&upgrades), now));
    head.extend(tar_entry("storage.json", &pretty(&stored), now));
    head.extend(tar_entry("files/index.json", &pretty(&files), now));
    head.extend(tar_entry("mail/index.json", &pretty(&mail), now));
    head.extend(tar_entry("pages/index.json", &pretty(&pages), now));
    head.extend(tar_entry("calendar.json", &pretty(&calendar), now));
    head.extend(tar_entry("podcasts.json", &pretty(&podcasts), now));
    head.extend(tar_entry("forum.json", &pretty(&forum), now));
    head.extend(tar_entry("board.json", &pretty(&board), now));
    head.extend(tar_entry("tickets.json", &pretty(&tickets), now));
    head.extend(tar_entry(
        "sneakernet/mailboxes.json",
        &pretty(&sneakernet),
        now,
    ));
    head.extend(tar_entry("watch.json", &pretty(&watch), now));
    head.extend(tar_entry("games.json", &pretty(&games), now));

    // The objects one at a time, each a piece at a time.
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(2);
    let store = state.store().await;
    tokio::spawn(async move {
        if tx.send(Ok(Bytes::from(head))).await.is_err() {
            return;
        }
        for (ns, key, name) in objects {
            let found = match (ns, Key::parse(&key)) {
                (Namespace::Files, _) => match crate::remote_files::open(&state, &key).await {
                    Ok(found) => found,
                    // It exists and can't be read now, so this archive would only look whole.
                    Err(_) => {
                        let _ = tx.send(Err(std::io::Error::other("storage"))).await;
                        return;
                    }
                },
                (_, Ok(k)) => store.get_stream(ns, &k).await.ok().flatten(),
                (_, Err(_)) => None,
            };
            // A missing object is noted in place of its data, so the archive says what's absent.
            let Some((size, mut data)) = found else {
                let entry = tar_entry(
                    &format!("{name}.missing"),
                    b"this object was missing from storage when the export was made\n",
                    now,
                );
                if tx.send(Ok(Bytes::from(entry))).await.is_err() {
                    return;
                }
                continue;
            };
            let header = Bytes::copy_from_slice(&tar_header(&name, size, now));
            if tx.send(Ok(header)).await.is_err() {
                return;
            }
            while let Some(piece) = data.next().await {
                // One that can't be read to its end breaks the download off, so an archive that
                // arrives whole is whole.
                let piece = piece.map_err(std::io::Error::other);
                let broken = piece.is_err();
                if tx.send(piece).await.is_err() || broken {
                    return;
                }
            }
            let padding = vec![0u8; (size.next_multiple_of(512) - size) as usize];
            if tx.send(Ok(Bytes::from(padding))).await.is_err() {
                return;
            }
        }
        let _ = tx.send(Ok(Bytes::from(vec![0u8; 1024]))).await;
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });

    let date = {
        let p = super::jsdate::parts(now as i64);
        format!("{:04}-{:02}-{:02}", p.year, p.month0 + 1, p.day)
    };
    let filename = format!("n3xu5-{}-{date}.tar", sess.handle);
    let mut r = Response::new(Body::from_stream(stream));
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-tar"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(r.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_has_a_valid_checksum_and_size() {
        let h = tar_header("files/1.bin", 1234, 0);
        let mut sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        sum -= h[148..156].iter().map(|&b| u32::from(b)).sum::<u32>();
        sum += 8 * u32::from(b' ');
        let stored = u32::from_str_radix(std::str::from_utf8(&h[148..154]).unwrap(), 8).unwrap();
        assert_eq!(stored, sum);
        assert_eq!(
            std::str::from_utf8(&h[124..135]).unwrap(),
            format!("{:011o}", 1234)
        );
        assert_eq!(tar_entry("x", &[1, 2, 3], 0).len(), 1024);
        // 8 GiB less one still fits the octal digits; past it, base 256 behind a set top bit.
        assert_eq!(
            &tar_header("f", (1 << 33) - 1, 0)[124..136],
            b"77777777777\0"
        );
        let big = tar_header("f", (1 << 33) + 5, 0);
        assert_eq!(big[124..136], [0x80, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 5]);
    }
}
