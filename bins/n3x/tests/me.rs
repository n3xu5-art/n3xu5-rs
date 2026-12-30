//! RS-92: `n3x me` against an in-process `n3xu5d`.
//!
//! The server runs on two loopback addresses (the IdP on `127.0.0.1`, the co-op on `127.0.0.2`)
//! so `Host` picks the tenant the way it does in production. The browser in the sign-in flow is
//! this test: it logs in at the IdP, follows the authorization redirect, and hands the code to
//! `n3x me login`'s loopback listener.

use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedPublicKey,
    SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;
use serde_json::{Value, json};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const PASSWORD: &str = "n3x-test-password";
const FILE_BODY: &[u8] = b"hello file\n";
const FILE_NAME: &str = "secret.txt";
const MAIL_BODY: &str = "hello mail\n";
const ATT_ONE_NAME: &str = "notes.txt";
const ATT_ONE_BODY: &[u8] = b"first attachment\n";
const ATT_TWO_NAME: &str = "../evil";
const ATT_TWO_BODY: &[u8] = &[0, 159, 146, 150, 13, 10];

/// What the test needs from the seeded instance.
struct Fixture {
    port: u16,
    home: PathBuf,
    file_id: i64,
    mail_id: i64,
    attachment_ids: [i64; 2],
    state: AppState,
    /// The server's own runtime, where its database lives.
    runtime: tokio::runtime::Handle,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("n3xu5-me-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// Start an in-process server on a background thread and seed one member with keys, a file and
/// a mail message. Returns once it is listening.
fn instance() -> Fixture {
    let dir = temp_dir("server");
    let seed_path = dir.join("seed.json");
    let mut seed: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{ROOT}/scenarios/seed.json")).unwrap(),
    )
    .unwrap();
    seed["oidc_clients"]
        .as_array_mut()
        .expect("seed has oidc_clients")
        .push(json!({
            "client_id": "n3x",
            "redirects": ["http://127.0.0.1/callback"],
            "label": "n3x",
            "first_party": true
        }));
    std::fs::write(&seed_path, seed.to_string()).unwrap();

    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{seed}"
        [mail_bridge]
        public_key = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
        [[tenant]]
        domain = "127.0.0.1"
        kind = "idp"
        email_domain = "example.test"
        [[tenant]]
        domain = "127.0.0.2"
        kind = "coop"
        idp = "127.0.0.1"
        sso_client = "n3xu5-apex"
        native_client = "n3x"
        "#,
        seed = seed_path.display()
    ))
    .unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let state = AppState::build(config).await.unwrap();
            let fixture = seed_account(&state).await;
            let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tx.send(Fixture { port, ..fixture }).unwrap();
            axum::serve(listener, n3xu5_web::router(state))
                .await
                .unwrap();
        });
    });
    rx.recv().unwrap()
}

async fn seed_account(state: &AppState) -> Fixture {
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'carol'")
        .fetch_one(&state.db().await)
        .await
        .unwrap();

    // Fixed key material, made inside the test: a UDK wrapped under the password split's unlock
    // half, and a data keypair wrapped under the UDK.
    let udk = [42u8; 32];
    let salt = STANDARD.encode([9u8; 16]);
    let split = n3xu5_client::split_password(PASSWORD, &salt).unwrap();
    let login_wrapped = STANDARD.encode(n3xu5_client::seal_blob(&split.unlock, &udk).unwrap());
    let kdf = json!({
        "alg": "argon2id",
        "t": n3xu5_client::SPLIT_TIME,
        "m": n3xu5_client::SPLIT_KIB,
        "p": n3xu5_client::SPLIT_LANES,
        "salt": salt,
        "v": 2
    });

    let sk = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id("carol <carol@example.invalid>".into())
        .subkeys(vec![
            SubkeyParamsBuilder::default()
                .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
                .can_encrypt(EncryptionCaps::All)
                .build()
                .unwrap(),
        ])
        .build()
        .unwrap()
        .generate(rand::thread_rng())
        .unwrap();
    let secret_armored = sk.to_armored_string(ArmorOptions::default()).unwrap();
    let public_armored = SignedPublicKey::from(sk)
        .to_armored_string(ArmorOptions::default())
        .unwrap();
    let private_wrapped =
        STANDARD.encode(n3xu5_client::seal_blob(&udk, secret_armored.as_bytes()).unwrap());

    sqlx::query(
        "UPDATE users SET udk_login_kdf = ?, udk_login_wrapped = ?, data_pubkey = ?,
                          data_privkey_wrapped = ? WHERE id = ?",
    )
    .bind(kdf.to_string())
    .bind(&login_wrapped)
    .bind(&public_armored)
    .bind(&private_wrapped)
    .bind(uid)
    .execute(&state.db().await)
    .await
    .unwrap();

    // A file: the object is IV||ciphertext under the UDK, and so is its name.
    let ciphertext = n3xu5_client::seal_blob(&udk, FILE_BODY).unwrap();
    let name_ct = STANDARD.encode(n3xu5_client::seal_blob(&udk, FILE_NAME.as_bytes()).unwrap());
    let file_key = n3xu5_store::keys::file(uid);
    state
        .store()
        .await
        .put(
            n3xu5_store::Namespace::Files,
            &file_key,
            ciphertext.clone().into(),
        )
        .await
        .unwrap();
    let file_id: i64 = sqlx::query_scalar(
        "INSERT INTO user_files (user_id, r2_key, name_ct, size) VALUES (?, ?, ?, ?) RETURNING id",
    )
    .bind(uid)
    .bind(file_key.as_str())
    .bind(&name_ct)
    .bind(ciphertext.len() as i64)
    .fetch_one(&state.db().await)
    .await
    .unwrap();

    // A mail message encrypted to the data key, as the mail bridge stores it.
    let cert = n3xu5_pgp::Cert::from_armored(&public_armored).unwrap();
    let message = n3xu5_pgp::encrypt(
        &[&cert],
        n3xu5_pgp::Payload::Text(MAIL_BODY),
        n3xu5_pgp::Format::Armored,
        now(),
    )
    .unwrap();
    let mail_key = n3xu5_store::Key::parse(&format!("{uid}/me-mail")).unwrap();
    state
        .store()
        .await
        .put(
            n3xu5_store::Namespace::Mail,
            &mail_key,
            message.clone().into(),
        )
        .await
        .unwrap();
    let mail_id: i64 = sqlx::query_scalar(
        "INSERT INTO mail_objects (user_id, r2_key, size, received_at, read, enc_meta)
         VALUES (?, ?, ?, ?, 0, 'x') RETURNING id",
    )
    .bind(uid)
    .bind(mail_key.as_str())
    .bind(message.len() as i64)
    .bind(now())
    .fetch_one(&state.db().await)
    .await
    .unwrap();

    // Two attachments under the message, each its own encrypted object: a normal name and one
    // that tries to climb out of the directory it's saved into.
    let mut attachment_ids = [0i64; 2];
    for (i, (name, body)) in [(ATT_ONE_NAME, ATT_ONE_BODY), (ATT_TWO_NAME, ATT_TWO_BODY)]
        .into_iter()
        .enumerate()
    {
        let meta = json!({ "name": name, "type": "application/octet-stream" }).to_string();
        let meta_ct = String::from_utf8(
            n3xu5_pgp::encrypt(
                &[&cert],
                n3xu5_pgp::Payload::Text(&meta),
                n3xu5_pgp::Format::Armored,
                now(),
            )
            .unwrap(),
        )
        .unwrap();
        let body_ct = n3xu5_pgp::encrypt(
            &[&cert],
            n3xu5_pgp::Payload::Binary(body),
            n3xu5_pgp::Format::Binary,
            now(),
        )
        .unwrap();
        let key = n3xu5_store::Key::parse(&format!("{uid}/att-{i}")).unwrap();
        state
            .store()
            .await
            .put(n3xu5_store::Namespace::Mail, &key, body_ct.clone().into())
            .await
            .unwrap();
        attachment_ids[i] = sqlx::query_scalar(
            "INSERT INTO mail_objects (user_id, r2_key, size, received_at, read, enc_meta, parent_id)
             VALUES (?, ?, ?, ?, 0, ?, ?) RETURNING id",
        )
        .bind(uid)
        .bind(key.as_str())
        .bind(body_ct.len() as i64)
        .bind(now())
        .bind(&meta_ct)
        .bind(mail_id)
        .fetch_one(&state.db().await)
        .await
        .unwrap();
    }

    Fixture {
        port: 0,
        home: temp_dir("home"),
        file_id,
        mail_id,
        attachment_ids,
        state: state.clone(),
        runtime: tokio::runtime::Handle::current(),
    }
}

fn n3x(fixture: &Fixture, args: &[&str], input: Option<&str>) -> Output {
    let site = format!("http://127.0.0.2:{}", fixture.port);
    let idp = format!("http://127.0.0.1:{}", fixture.port);
    let mut command = Command::new(env!("CARGO_BIN_EXE_n3x"));
    command
        .args(["me", "--site", &site, "--idp", &idp])
        .args(args)
        .env("HOME", &fixture.home)
        // Never touch a real keychain from a test.
        .env("N3XU5_KEEP", "files")
        .env_remove("XDG_CONFIG_HOME")
        // Never launch a real browser from the test; `xdg-open` is looked up here.
        .env("PATH", "")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin.write_all(text.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
    }
    child.wait_with_output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Sign in at the IdP as carol and hand the resulting code to `n3x me login`.
fn sign_in(fixture: &Fixture) {
    let site = format!("http://127.0.0.2:{}", fixture.port);
    let idp = format!("http://127.0.0.1:{}", fixture.port);
    let mut child = Command::new(env!("CARGO_BIN_EXE_n3x"))
        .args(["me", "--site", &site, "--idp", &idp, "login"])
        .env("HOME", &fixture.home)
        // Never touch a real keychain from a test.
        .env("N3XU5_KEEP", "files")
        .env_remove("XDG_CONFIG_HOME")
        .env("PATH", "")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut url = String::new();
    out.read_line(&mut url).unwrap();
    let url = url.trim().to_string();
    assert!(
        url.starts_with(&format!(
            "http://127.0.0.1:{}/oidc/authorize?",
            fixture.port
        )),
        "unexpected authorize URL: {url}"
    );

    let http = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let login = http
        .post(format!("http://127.0.0.1:{}/login", fixture.port))
        .form(&[("handle", "carol"), ("password", "correct-horse-battery")])
        .send()
        .unwrap();
    assert!(
        login.status().is_success() || login.status().is_redirection(),
        "login failed: {}",
        login.status()
    );
    let cookie = login
        .headers()
        .get_all("set-cookie")
        .into_iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|c| {
            let rest = c.strip_prefix("n3xu5_idp=")?;
            Some(rest.split(';').next().unwrap_or("").to_string())
        })
        .expect("login set the IdP cookie");

    let authorize = http
        .get(&url)
        .header("cookie", format!("n3xu5_idp={cookie}"))
        .send()
        .unwrap();
    let location = authorize
        .headers()
        .get("location")
        .expect("the authorization redirect")
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        location.starts_with("http://127.0.0.1:") && location.contains("/callback?"),
        "unexpected redirect: {location}"
    );

    // The "browser" visits the app's callback; `n3x` redeems the code and stores the session.
    let callback = http.get(&location).send().unwrap();
    assert!(callback.status().is_success(), "{}", callback.status());

    let status = child.wait().unwrap();
    let mut rest = String::new();
    out.read_to_string(&mut rest).unwrap();
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert!(status.success(), "login failed: {err}");
    assert!(rest.contains("signed in to"), "stdout: {rest}");
}

#[test]
fn the_me_commands_work_against_a_live_instance() {
    let fixture = instance();

    // Sign in: the session file is private and holds a token.
    sign_in(&fixture);
    let kept_as = |suffix: &str| {
        std::fs::read_dir(fixture.home.join(".config/n3xu5"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().ends_with(suffix))
    };
    let session = kept_as(".session").expect("the session is kept");
    assert!(!std::fs::read(&session).unwrap().is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&session).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "the session file is private");
    }

    // Unlock.
    let unlocked = n3x(&fixture, &["unlock"], Some(PASSWORD));
    assert!(unlocked.status.success(), "{}", stderr(&unlocked));
    assert!(stdout(&unlocked).contains("unlocked"));

    // Files: the name decrypts.
    let files = n3x(&fixture, &["files"], None);
    assert!(files.status.success(), "{}", stderr(&files));
    let listing = stdout(&files);
    assert!(listing.contains(FILE_NAME), "listing: {listing}");
    assert!(
        listing.contains(&fixture.file_id.to_string()),
        "listing: {listing}"
    );

    // Download, then refuse to overwrite.
    let path = fixture.home.join("downloaded.bin");
    let got = n3x(
        &fixture,
        &[
            "files",
            "get",
            &fixture.file_id.to_string(),
            path.to_str().unwrap(),
        ],
        None,
    );
    assert!(got.status.success(), "{}", stderr(&got));
    assert_eq!(std::fs::read(&path).unwrap(), FILE_BODY);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "the file is private");
    }
    let again = n3x(
        &fixture,
        &[
            "files",
            "get",
            &fixture.file_id.to_string(),
            path.to_str().unwrap(),
        ],
        None,
    );
    assert!(!again.status.success());
    assert!(
        stderr(&again).contains("refusing to overwrite"),
        "{}",
        stderr(&again)
    );

    // Upload: a local file goes up sealed, and comes back byte for byte.
    let source = fixture.home.join("to-upload.txt");
    let uploaded_body = b"uploaded from n3x\n";
    std::fs::write(&source, uploaded_body).unwrap();
    let put = n3x(&fixture, &["files", "put", source.to_str().unwrap()], None);
    assert!(put.status.success(), "{}", stderr(&put));
    let new_id: i64 = stdout(&put)
        .trim()
        .rsplit(' ')
        .next()
        .expect("uploaded <id>")
        .parse()
        .expect("the upload prints an id");
    assert_ne!(new_id, fixture.file_id);
    let round_trip = fixture.home.join("round-trip.bin");
    let got_new = n3x(
        &fixture,
        &[
            "files",
            "get",
            &new_id.to_string(),
            round_trip.to_str().unwrap(),
        ],
        None,
    );
    assert!(got_new.status.success(), "{}", stderr(&got_new));
    assert_eq!(std::fs::read(&round_trip).unwrap(), uploaded_body);

    // Mail: the list, then the decrypted body.
    let mail = n3x(&fixture, &["mail"], None);
    assert!(mail.status.success(), "{}", stderr(&mail));
    assert!(
        stdout(&mail).contains(&fixture.mail_id.to_string()),
        "mail: {}",
        stdout(&mail)
    );
    let read = n3x(
        &fixture,
        &["mail", "read", &fixture.mail_id.to_string()],
        None,
    );
    assert!(read.status.success(), "{}", stderr(&read));
    let read_text = stdout(&read);
    assert!(
        read_text.starts_with(MAIL_BODY),
        "read: {read_text}\nstderr: {}",
        stderr(&read)
    );
    assert!(read_text.contains("attachments:"), "read: {read_text}");
    assert!(
        read_text.contains(ATT_ONE_NAME),
        "read: {read_text}\nstderr: {}",
        stderr(&read)
    );
    assert!(read_text.contains("evil"), "read: {read_text}");
    for id in fixture.attachment_ids {
        assert!(read_text.contains(&id.to_string()), "read: {read_text}");
    }

    // Attachments decrypt byte for byte, and a name that climbs paths stays inside the directory.
    let saves = fixture.home.join("saved");
    std::fs::create_dir_all(&saves).unwrap();
    let save = |id: i64| {
        n3x(
            &fixture,
            &[
                "mail",
                "save",
                &id.to_string(),
                "--from",
                &fixture.mail_id.to_string(),
                "--to",
                saves.to_str().unwrap(),
            ],
            None,
        )
    };
    let first = save(fixture.attachment_ids[0]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(
        std::fs::read(saves.join(ATT_ONE_NAME)).unwrap(),
        ATT_ONE_BODY
    );
    let second = save(fixture.attachment_ids[1]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(std::fs::read(saves.join("evil")).unwrap(), ATT_TWO_BODY);
    assert!(
        !fixture.home.join("evil").exists(),
        "nothing was written outside the directory"
    );

    // Saving the same one again doesn't replace the first.
    let again = save(fixture.attachment_ids[0]);
    assert!(again.status.success(), "{}", stderr(&again));
    assert_eq!(
        std::fs::read(saves.join(ATT_ONE_NAME)).unwrap(),
        ATT_ONE_BODY
    );
    assert_eq!(
        std::fs::read(saves.join("notes (1).txt")).unwrap(),
        ATT_ONE_BODY
    );

    // Send: the server encrypts when it can, and test mode keeps the message in its outbox.
    let sent = n3x(
        &fixture,
        &[
            "mail",
            "send",
            "--to",
            "friend@example.net",
            "--subject",
            "hello from n3x",
        ],
        Some("a body from standard input"),
    );
    assert!(sent.status.success(), "{}", stderr(&sent));
    assert!(
        stdout(&sent).contains("sent, not encrypted"),
        "{}",
        stdout(&sent)
    );
    let outbox = fixture.state.0.mailer.outbox();
    let last = outbox.last().expect("the message reached the outbox");
    assert_eq!(last.to, "friend@example.net");
    assert_eq!(last.subject, "hello from n3x");
    assert!(
        last.text.contains("a body from standard input"),
        "outbox body: {}",
        last.text
    );

    // What's kept here doesn't hold the key in the clear, and locking ends it on both sides.
    let kept = kept_as(".unlock").expect("the unlock is kept");
    assert!(kept.exists());
    let blob = std::fs::read(&kept).unwrap();
    let locked = n3x(&fixture, &["lock"], None);
    assert!(locked.status.success(), "{}", stderr(&locked));
    assert!(!kept.exists());
    let asks = n3x(&fixture, &["files"], None);
    assert!(!asks.status.success(), "the next command asks again");

    // A copy of the blob from before the lock opens nothing, because the server's half is gone.
    std::fs::write(&kept, &blob).unwrap();
    let copied = n3x(&fixture, &["files"], None);
    assert!(!copied.status.success());
    assert!(!kept.exists(), "a blob that doesn't open is thrown away");

    let unlocked = n3x(&fixture, &["unlock"], Some(PASSWORD));
    assert!(unlocked.status.success(), "{}", stderr(&unlocked));
    let sessions = "SELECT COUNT(*) FROM sessions s JOIN users u ON u.id = s.user_id
                     WHERE u.handle = 'carol' AND s.expires_at > unixepoch()";
    let count = || in_db(&fixture, sessions);
    assert_eq!(count(), 1);

    // A session that has ended: the next command says so, and forgets it, so the one after asks
    // for a sign-in instead of failing the same way for good.
    in_db(
        &fixture,
        "UPDATE sessions SET expires_at = 1 RETURNING user_id",
    );
    let ended = n3x(&fixture, &["files"], None);
    assert!(
        stderr(&ended).contains("Sign in again"),
        "{}",
        stderr(&ended)
    );
    assert!(!session.exists() && !kept.exists());
    let after = n3x(&fixture, &["files"], None);
    assert!(
        stderr(&after).contains("not signed in"),
        "{}",
        stderr(&after)
    );
}

/// One number out of the server's own database.
fn in_db(fixture: &Fixture, sql: &'static str) -> i64 {
    let state = fixture.state.clone();
    fixture
        .runtime
        .block_on(async move { sqlx::query_scalar(sql).fetch_one(&state.db().await).await })
        .unwrap()
}

/// A sign-in ends when the IdP sends the browser back with a refusal; another program's cancel,
/// without the app's secret, doesn't end it.
#[test]
fn a_refused_sign_in_returns_an_error_and_strangers_cant_cancel() {
    let fixture = instance();
    let site = format!("http://127.0.0.2:{}", fixture.port);
    let idp = format!("http://127.0.0.1:{}", fixture.port);
    let mut child = Command::new(env!("CARGO_BIN_EXE_n3x"))
        .args(["me", "--site", &site, "--idp", &idp, "login"])
        .env("HOME", &fixture.home)
        .env("N3XU5_KEEP", "files")
        .env_remove("XDG_CONFIG_HOME")
        .env("PATH", "")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut url = String::new();
    out.read_line(&mut url).unwrap();
    let url = url.trim();
    let redirect = url
        .split("redirect_uri=")
        .nth(1)
        .expect("the authorize URL names the redirect")
        .split('&')
        .next()
        .unwrap()
        .replace("%3A", ":")
        .replace("%2F", "/");
    let port: u16 = redirect
        .rsplit(':')
        .next()
        .and_then(|rest| rest.split('/').next())
        .and_then(|p| p.parse().ok())
        .expect("the redirect's loopback port");

    let state = url
        .split("state=")
        .nth(1)
        .expect("the authorize URL carries a state")
        .split('&')
        .next()
        .unwrap();

    // Another program's cancel, without the app's secret, is ignored (audit 11-12, 15).
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .write_all(
            b"GET /callback?cancelled=1 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.contains("Not this sign-in"), "answer: {answer}");

    // The IdP sending the browser back with a refusal ends it.
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "GET /callback?state={state}&error=access_denied HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.contains("didn't finish"), "answer: {answer}");

    let status = child.wait().unwrap();
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert!(!status.success(), "a refused sign-in isn't a success");
    assert!(err.contains("access_denied"), "stderr: {err}");
    assert!(
        !fixture.home.join(".config/n3xu5").exists(),
        "a cancelled sign-in keeps nothing"
    );
}
