//! The playground's server and the member's things in it, which `tests/daily.rs` uses too.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;
use serde_json::{Value, json};
use sqlx::SqlitePool;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// The seed's own test member (`scenarios/seed.json`).
pub const HANDLE: &str = "carol";
pub const PASSWORD: &str = "correct-horse-battery";

pub type Failure = Box<dyn std::error::Error>;

/// Start it, with the member's keys and things when `furnished`. Port 0 takes a free one.
pub async fn serve(
    port: u16,
    furnished: bool,
) -> Result<(u16, tokio::task::JoinHandle<()>, AppState), Failure> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    let port = listener.local_addr()?.port();
    let state = AppState::build(config(port)?).await?;
    // As the join page makes a member: the browser opens their things too.
    sqlx::query("UPDATE users SET js_enabled = 1 WHERE handle = ?")
        .bind(HANDLE)
        .execute(&state.db().await)
        .await?;
    if furnished {
        furnish(&state).await?;
    }
    let router = n3xu5_web::router(state.clone());
    let running = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Ok((port, running, state))
}

/// The IdP on one loopback address and the co-op on another, so `Host` picks the tenant.
fn config(port: u16) -> Result<Config, Failure> {
    let mut seed: Value = serde_json::from_str(&std::fs::read_to_string(format!(
        "{ROOT}/scenarios/seed.json"
    ))?)?;
    for client in seed["oidc_clients"].as_array_mut().into_iter().flatten() {
        if client["client_id"] == "n3xu5-apex" {
            client["redirects"] = json!([format!("http://127.0.0.2:{port}/auth/callback")]);
        }
    }
    if let Some(clients) = seed["oidc_clients"].as_array_mut() {
        clients.push(
            json!({"client_id": "n3x", "redirects": ["http://127.0.0.1/callback"],
                            "label": "n3x", "first_party": true}),
        );
    }
    let path = std::env::temp_dir().join(format!(
        "n3xu5-playground-{}-{port}.json",
        std::process::id()
    ));
    std::fs::write(&path, seed.to_string())?;
    Ok(Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{seed}"
        [[tenant]]
        domain = "127.0.0.1"
        origin = "http://127.0.0.1:{port}"
        kind = "idp"
        email_domain = "example.test"
        [[tenant]]
        domain = "127.0.0.2"
        origin = "http://127.0.0.2:{port}"
        kind = "coop"
        idp = "127.0.0.1"
        sso_client = "n3xu5-apex"
        native_client = "n3x"
        # A member has an address only where mail can arrive. Test mode keeps what is sent.
        [mail_bridge]
        public_key = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=" # RFC 8032's first test key
        "#,
        seed = path.display()
    ))?)
}

/// Give the member keys, as a browser would make them, then things to look at.
async fn furnish(state: &AppState) -> Result<(), Failure> {
    let db = state.db().await;
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = ?")
        .bind(HANDLE)
        .fetch_one(&db)
        .await?;
    let now: i64 = sqlx::query_scalar("SELECT unixepoch()")
        .fetch_one(&db)
        .await?;

    let udk: [u8; 32] = rand::random();
    let salt = STANDARD.encode(rand::random::<[u8; 16]>());
    let split = n3xu5_client::split_password(PASSWORD, &salt)?;
    let kdf = json!({"alg": "argon2id", "t": n3xu5_client::SPLIT_TIME, "m": n3xu5_client::SPLIT_KIB,
                     "p": n3xu5_client::SPLIT_LANES, "salt": salt, "v": 2});
    let (secret, public) = keypair()?;
    // Which sign-in password the keys were wrapped for, or the browser asks for it again.
    let pass: String = sqlx::query_scalar("SELECT pass_hash FROM users WHERE id = ?")
        .bind(uid)
        .fetch_one(&db)
        .await?;
    let login_for = n3xu5_site::sha256_hex(&pass);
    sqlx::query(
        "UPDATE users SET udk_login_kdf = ?, udk_login_wrapped = ?, data_pubkey = ?,
                          data_privkey_wrapped = ?, udk_login_for = ? WHERE id = ?",
    )
    .bind(kdf.to_string())
    .bind(STANDARD.encode(n3xu5_client::seal_blob(&split.unlock, &udk)?))
    .bind(&public)
    .bind(STANDARD.encode(n3xu5_client::seal_blob(&udk, secret.as_bytes())?))
    .bind(login_for)
    .bind(uid)
    .execute(&db)
    .await?;

    let cert = n3xu5_pgp::Cert::from_armored(&public)?;
    for (hours, read, from, subject, body) in LETTERS {
        letter(
            state,
            uid,
            &cert,
            now - hours * 3600,
            *read,
            from,
            subject,
            body,
        )
        .await?;
    }
    choir(state, uid, &cert).await?;
    let seal = |name: &str| -> Result<String, Failure> {
        Ok(URL_SAFE_NO_PAD.encode(n3xu5_client::seal_blob(&udk, name.as_bytes())?))
    };
    for (folder, files) in [
        (None, ["Lease 2027.pdf", "notes.txt", "a very long file name that somebody typed without thinking about how wide the window is.odt"].as_slice()),
        (Some("Photos"), ["beach.jpg", "cat.jpg"].as_slice()),
        (Some("Taxes"), ["2025.zip", "2026.zip"].as_slice()),
    ] {
        let parent: Option<i64> = match folder {
            None => None,
            Some(name) => Some(
                sqlx::query("INSERT INTO drive_folders (user_id, name_ct) VALUES (?, ?)")
                    .bind(uid)
                    .bind(seal(name)?)
                    .execute(&db)
                    .await?
                    .last_insert_rowid(),
            ),
        };
        for (i, name) in files.iter().enumerate() {
            let body = n3xu5_client::seal_blob(&udk, format!("{name}\n").repeat(900 * (i + 1)).as_bytes())?;
            let key = n3xu5_store::keys::file(uid);
            let size = body.len() as i64;
            state.store().await.put(n3xu5_store::Namespace::Files, &key, body.into()).await?;
            sqlx::query(
                "INSERT INTO user_files (user_id, r2_key, name_ct, size, folder_id) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(uid)
            .bind(key.as_str())
            .bind(seal(name)?)
            .bind(size)
            .bind(parent)
            .execute(&db)
            .await?;
        }
    }
    events(&db, uid, now).await
}

/// Hours ago, whether it's been read, and what the mail gate writes.
const LETTERS: &[(i64, bool, &str, &str, &str)] = &[
    (
        1,
        false,
        "Rosa <rosa@example.net>",
        "Dinner on Friday?",
        "Hi Carol,\n\nAre you free on Friday at 7? I found a new noodle place.\n\nRosa",
    ),
    (
        5,
        false,
        "City Library <no-reply@library.example>",
        "A book you asked for is here",
        "Your hold is ready until Saturday (https://library.example/holds?id=7).\n\nThe Dispossessed, Ursula K. Le Guin",
    ),
    (
        27,
        true,
        "Sam <sam@example.org>",
        "Re: the van",
        "It starts now. I left the key under the pot.\n\n> does it start yet",
    ),
    (
        90,
        true,
        "Rent Office <office@rent.example>",
        "Your lease for 2027",
        "# Your lease\n\nPlease **read the lease** and tell us by the *end of the month*:\n\n- the names of all who live there\n- if you keep the parking place\n\n1. Sign it.\n2. Send it to [the office](https://rent.example/office).\n\n> We will come on Monday.\n\n```\nDoor code: ask us\n```",
    ),
    (
        400,
        true,
        "Mum <mum@example.net>",
        "photos!!",
        "Here are the photos from the beach. Your aunt says hello.",
    ),
];

#[allow(clippy::too_many_arguments)]
async fn letter(
    state: &AppState,
    uid: i64,
    cert: &n3xu5_pgp::Cert,
    at: i64,
    read: bool,
    from: &str,
    subject: &str,
    body: &str,
) -> Result<(), Failure> {
    // Encrypted now, since the key is no older than that.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    let meta = json!({"from": from, "subject": subject, "date": ""}).to_string();
    let text = format!("Subject: {subject}\nFrom: {from}\n\n{body}\n");
    let meta = n3xu5_pgp::encrypt(
        &[cert],
        n3xu5_pgp::Payload::Text(&meta),
        n3xu5_pgp::Format::Armored,
        now,
    )?;
    let sealed = n3xu5_pgp::encrypt(
        &[cert],
        n3xu5_pgp::Payload::Text(&text),
        n3xu5_pgp::Format::Binary,
        now,
    )?;
    let key = n3xu5_store::Key::parse(&format!("{uid}/letter-{at}"))?;
    let size = sealed.len() as i64;
    state
        .store()
        .await
        .put(n3xu5_store::Namespace::Mail, &key, sealed.into())
        .await?;
    sqlx::query(
        "INSERT INTO mail_objects (user_id, r2_key, size, received_at, read, enc_meta) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(uid)
    .bind(key.as_str())
    .bind(size)
    .bind(at)
    .bind(read)
    .bind(String::from_utf8(meta)?)
    .execute(&state.db().await)
    .await?;
    Ok(())
}

async fn events(db: &SqlitePool, uid: i64, now: i64) -> Result<(), Failure> {
    let project = format!("me:{uid}");
    sqlx::query("INSERT OR IGNORE INTO projects (id, name) VALUES (?, 'carol''s calendar')")
        .bind(&project)
        .execute(db)
        .await?;
    // The second began five weeks ago and repeats.
    for (hours, lasts, title, place, repeats) in [
        (30, 2, "Dinner with Rosa", "Noodle place", None),
        (-840, 1, "Band practice", "Sam's garage", Some("weekly")),
        (200, 0, "Lease is due", "", None),
    ] {
        let at = (now + hours * 3600) / 3600 * 3600;
        sqlx::query(
            "INSERT INTO events (project, title, location, starts_at, ends_at, uid, created_by, recurrence)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&project)
        .bind(title)
        .bind(place)
        .bind(at)
        .bind((lasts > 0).then_some(at + lasts * 3600))
        .bind(format!("playground-{hours}"))
        .bind(uid)
        .bind(repeats)
        .execute(db)
        .await?;
    }
    Ok(())
}

/// An OpenPGP pair of the kind `udk.mjs` makes: Ed25519 to sign, Curve25519 to encrypt.
/// A secret key and its public key, as a browser makes them.
pub fn keypair() -> Result<(String, String), Failure> {
    let secret = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id(format!("{HANDLE} <{HANDLE}@example.test>"))
        .subkeys(vec![
            SubkeyParamsBuilder::default()
                .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
                .can_encrypt(EncryptionCaps::All)
                .build()?,
        ])
        .build()?
        .generate(rand::thread_rng())?;
    let armored = secret.to_armored_string(ArmorOptions::default())?;
    let public = SignedPublicKey::from(secret).to_armored_string(ArmorOptions::default())?;
    Ok((armored, public))
}

/// A folder that others share with her. Somebody left it, so it has a second key: the name of the
/// folder and the older file keep the first one.
async fn choir(state: &AppState, uid: i64, cert: &n3xu5_pgp::Cert) -> Result<(), Failure> {
    let db = state.db().await;
    let seal = |key: u8, text: &str| -> Result<Vec<u8>, Failure> {
        Ok(n3xu5_client::seal_blob(&[key; 32], text.as_bytes())?)
    };
    let name = |key: u8, text: &str| Ok::<_, Failure>(URL_SAFE_NO_PAD.encode(seal(key, text)?));
    let group = sqlx::query("INSERT INTO groups (kind, owner_id, name_ct, key_version) SELECT 'shared', id, ?, 2 FROM users WHERE id != ? LIMIT 1")
        .bind(name(1, "The choir")?)
        .bind(uid)
        .execute(&db)
        .await?
        .last_insert_rowid();
    sqlx::query("INSERT INTO key_group_members (group_id, user_id, role) VALUES (?, ?, 'member')")
        .bind(group)
        .bind(uid)
        .execute(&db)
        .await?;
    // Its owner has a key too, so the list of the people shows one.
    let owner = "INSERT INTO key_group_members (group_id, user_id, role) SELECT id, owner_id, 'owner' FROM groups WHERE id = ?";
    sqlx::query(owner).bind(group).execute(&db).await?;
    sqlx::query(
        "UPDATE users SET data_pubkey = ? WHERE id = (SELECT owner_id FROM groups WHERE id = ?)",
    )
    .bind(keypair()?.1)
    .bind(group)
    .execute(&db)
    .await?;
    for version in [1_u8, 2] {
        let wrapped = n3xu5_pgp::encrypt(
            &[cert],
            n3xu5_pgp::Payload::Binary(&[version; 32]),
            n3xu5_pgp::Format::Armored,
            jiff::Timestamp::now().as_second(),
        )?;
        sqlx::query(
            "INSERT INTO group_keys (group_id, version, user_id, wrapped) VALUES (?, ?, ?, ?)",
        )
        .bind(group)
        .bind(version)
        .bind(uid)
        .bind(String::from_utf8(wrapped)?)
        .execute(&db)
        .await?;
    }
    let folder =
        sqlx::query("INSERT INTO drive_folders (group_id, key_version, name_ct) VALUES (?, 2, ?)")
            .bind(group)
            .bind(name(2, "Spring")?)
            .execute(&db)
            .await?
            .last_insert_rowid();
    for (version, file, inside) in [(1, "Songs.txt", None), (2, "Dates.txt", Some(folder))] {
        let body = seal(version, &format!("{file} of the choir\n"))?;
        let key = n3xu5_store::Key::parse(&format!("g{group}/{version}"))?;
        sqlx::query("INSERT INTO group_files (group_id, key_version, r2_key, name_ct, size, folder_id) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(group)
            .bind(version)
            .bind(key.as_str())
            .bind(name(version, file)?)
            .bind(body.len() as i64)
            .bind(inside)
            .execute(&db)
            .await?;
        let store = state.store().await;
        store
            .put(n3xu5_store::Namespace::Files, &key, body.into())
            .await?;
    }
    Ok(())
}
