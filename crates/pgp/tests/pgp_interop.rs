#![cfg(feature = "interop")]
//! rPGP ⇄ openpgp.js 5.11.3 ⇄ gpg 2.4 interop, ported from `tasks/spike-pgp/harness/matrix.sh`
//! plus line-ending and encryption-subkey selection parity. Every key is generated here; none
//! is real key material and nothing prints key bytes.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use n3xu5_pgp::{
    Cert, Format, Payload, PgpError, SecretCert, decrypt_binary, decrypt_text, encrypt, recipients,
};
use pgp::composed::{
    ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;

const PASS: &str = "correct horse battery staple";
const NOW: i64 = 1_800_000_000;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> TestDir {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "n3xu5-pgp-interop-{}-{}-{n}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        TestDir(path)
    }

    fn join(&self, name: impl AsRef<Path>) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn helper() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/interop/openpgp.mjs")
}

fn text(path: &Path) -> String {
    path.to_str().expect("utf-8 test path").to_owned()
}

fn js(args: &[&str]) -> Output {
    let output = Command::new("node")
        .arg(helper())
        .args(args)
        .output()
        .expect("node must be installed for the interop feature");
    assert!(
        output.status.success(),
        "node {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn js_stdout(args: &[&str]) -> Vec<u8> {
    js(args).stdout
}

fn js_string(args: &[&str]) -> String {
    String::from_utf8(js_stdout(args)).expect("openpgp.js text output is utf-8")
}

fn gpg(home: &Path, args: &[&str], input: Option<&str>) -> Output {
    let mut command = Command::new("gpg");
    command.env("GNUPGHOME", home).args(args);
    match input {
        Some(input) => {
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = command.spawn().expect("gpg must be installed");
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            child.wait_with_output().unwrap()
        }
        None => command.output().expect("gpg must be installed"),
    }
}

fn gpg_ok(home: &Path, args: &[&str]) -> Output {
    let output = gpg(home, args, None);
    assert!(
        output.status.success(),
        "gpg {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn gpg_input_ok(home: &Path, args: &[&str], input: &str) -> Output {
    let output = gpg(home, args, Some(input));
    assert!(
        output.status.success(),
        "gpg {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn new_gpg_home(home: &Path) {
    fs::create_dir_all(home).unwrap();
    fs::set_permissions(home, fs::Permissions::from_mode(0o700)).unwrap();
}

fn gpg_fingerprint(home: &Path, email: &str) -> String {
    let output = gpg_ok(home, &["--with-colons", "--list-keys", email]);
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find(|line| line.starts_with("fpr:"))
        .expect("gpg prints a fingerprint")
        .split(':')
        .nth(9)
        .expect("fingerprint field")
        .to_owned()
}

fn write_stdout(path: &Path, output: &Output) {
    fs::write(path, &output.stdout).unwrap();
}

#[derive(Clone)]
struct KeyFiles {
    public: PathBuf,
    secret: PathBuf,
    fingerprint: String,
}

fn gpg_generated_key(home: &Path, dir: &TestDir, name: &str, email: &str) -> KeyFiles {
    let uid = format!("{name} <{email}>");
    gpg_ok(
        home,
        &[
            "--batch",
            "--yes",
            "--pinentry-mode",
            "loopback",
            "--passphrase",
            PASS,
            "--quick-gen-key",
            &uid,
            "default",
            "default",
            "never",
        ],
    );
    let fingerprint = gpg_fingerprint(home, email);
    let public = dir.join(&format!("{name}.pub.asc"));
    let secret = dir.join(&format!("{name}.sec.asc"));
    write_stdout(&public, &gpg_ok(home, &["--armor", "--export", email]));
    write_stdout(
        &secret,
        &gpg_ok(
            home,
            &[
                "--batch",
                "--yes",
                "--pinentry-mode",
                "loopback",
                "--passphrase",
                PASS,
                "--armor",
                "--export-secret-keys",
                email,
            ],
        ),
    );
    KeyFiles {
        public,
        secret,
        fingerprint,
    }
}

fn gpg_rsa_key(home: &Path, dir: &TestDir) -> KeyFiles {
    gpg_ok(
        home,
        &[
            "--batch",
            "--yes",
            "--pinentry-mode",
            "loopback",
            "--passphrase",
            PASS,
            "--quick-gen-key",
            "rsa <rsa@n3xu5.test>",
            "rsa3072",
            "cert",
            "never",
        ],
    );
    let fingerprint = gpg_fingerprint(home, "rsa@n3xu5.test");
    gpg_ok(
        home,
        &[
            "--batch",
            "--yes",
            "--pinentry-mode",
            "loopback",
            "--passphrase",
            PASS,
            "--quick-add-key",
            &fingerprint,
            "rsa3072",
            "encr",
            "never",
        ],
    );
    let public = dir.join("krsa.pub.asc");
    let secret = dir.join("krsa.sec.asc");
    write_stdout(
        &public,
        &gpg_ok(home, &["--armor", "--export", "rsa@n3xu5.test"]),
    );
    write_stdout(
        &secret,
        &gpg_ok(
            home,
            &[
                "--batch",
                "--yes",
                "--pinentry-mode",
                "loopback",
                "--passphrase",
                PASS,
                "--armor",
                "--export-secret-keys",
                "rsa@n3xu5.test",
            ],
        ),
    );
    KeyFiles {
        public,
        secret,
        fingerprint,
    }
}

fn gpg_ok_at(home: &Path, time: i64, args: &[&str]) -> Output {
    let faked = format!("{time}!");
    let mut all = vec!["--faked-system-time", faked.as_str()];
    all.extend_from_slice(args);
    gpg_ok(home, &all)
}

fn gpg_subkey_pair(
    home: &Path,
    dir: &TestDir,
    name: &str,
    email: &str,
    first_expiry: &str,
    second_expiry: &str,
) -> KeyFiles {
    let uid = format!("{name} <{email}>");
    let quick = [
        "--batch",
        "--yes",
        "--pinentry-mode",
        "loopback",
        "--passphrase",
        PASS,
    ];
    let mut generate = quick.to_vec();
    generate.extend_from_slice(&["--quick-gen-key", &uid, "ed25519", "cert", "never"]);
    gpg_ok_at(home, 1_700_000_000, &generate);
    let fingerprint = gpg_fingerprint(home, email);

    let mut first = quick.to_vec();
    first.extend_from_slice(&[
        "--quick-add-key",
        &fingerprint,
        "cv25519",
        "encr",
        first_expiry,
    ]);
    gpg_ok_at(home, 1_700_000_000, &first);

    let mut second = quick.to_vec();
    second.extend_from_slice(&[
        "--quick-add-key",
        &fingerprint,
        "cv25519",
        "encr",
        second_expiry,
    ]);
    gpg_ok_at(home, 1_750_000_000, &second);

    let public = dir.join(format!("{name}.pub.asc"));
    write_stdout(&public, &gpg_ok(home, &["--armor", "--export", email]));
    KeyFiles {
        public,
        secret: dir.join(format!("{name}.sec.asc")),
        fingerprint,
    }
}

fn gpg_revoke_subkey(home: &Path, fingerprint: &str, number: usize) {
    let input = format!("key {number}\nrevkey\ny\n0\n\ny\nsave\n");
    gpg_input_ok(
        home,
        &[
            "--batch",
            "--yes",
            "--pinentry-mode",
            "loopback",
            "--passphrase",
            PASS,
            "--faked-system-time",
            "1790000000!",
            "--command-fd",
            "0",
            "--edit-key",
            fingerprint,
        ],
        &input,
    );
}

fn js_encryption_key(path: &Path, now: i64) -> Output {
    let now = now.to_string();
    let output = Command::new("node")
        .arg(helper())
        .args(["getenc", &text(path), &now])
        .output()
        .expect("node must be installed");
    output
}

fn gpg_encrypt(home: &Path, fingerprint: &str, input: &Path, output: &Path) {
    gpg_ok(
        home,
        &[
            "--batch",
            "--yes",
            "--trust-model",
            "always",
            "--encrypt",
            "--recipient",
            fingerprint,
            "--output",
            &text(output),
            "--",
            &text(input),
        ],
    );
}

fn gpg_decrypt(home: &Path, input: &Path) -> Vec<u8> {
    gpg_ok(
        home,
        &[
            "--batch",
            "--yes",
            "--pinentry-mode",
            "loopback",
            "--passphrase",
            PASS,
            "--decrypt",
            &text(input),
        ],
    )
    .stdout
}

fn cert(path: &Path) -> Cert {
    Cert::from_armored(&fs::read_to_string(path).unwrap()).unwrap()
}

fn secret(path: &Path) -> SecretCert {
    SecretCert::from_armored(&fs::read_to_string(path).unwrap()).unwrap()
}

fn rust_key(dir: &TestDir) -> KeyFiles {
    let subkey = SubkeyParamsBuilder::default()
        .key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
        .can_encrypt(EncryptionCaps::All)
        .passphrase(Some(PASS.into()))
        .build()
        .unwrap();
    let key = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .primary_user_id("rust <rs@n3xu5.test>".into())
        .passphrase(Some(PASS.into()))
        .subkeys(vec![subkey])
        .build()
        .unwrap()
        .generate(rand::thread_rng())
        .unwrap();
    let public = key.to_public_key();
    let public_armored = public.to_armored_string(ArmorOptions::default()).unwrap();
    let secret_armored = key.to_armored_string(ArmorOptions::default()).unwrap();
    let pub_path = dir.join("krs.pub.asc");
    let sec_path = dir.join("krs.sec.asc");
    fs::write(&pub_path, &public_armored).unwrap();
    fs::write(&sec_path, &secret_armored).unwrap();
    let parsed = Cert::from_armored(&public_armored).unwrap();
    KeyFiles {
        public: pub_path,
        secret: sec_path,
        fingerprint: parsed.fingerprint(),
    }
}

fn rust_encrypt(input: &Path, output: &Path, format: Format, certs: &[&Cert]) {
    let ciphertext = encrypt(
        certs,
        Payload::Binary(&fs::read(input).unwrap()),
        format,
        NOW,
    )
    .unwrap();
    fs::write(output, ciphertext).unwrap();
}

fn js_encrypt(input: &Path, output: &Path, mode: &str, public_keys: &[&Path]) {
    let mut args = vec!["enc".to_owned(), text(input), text(output), mode.to_owned()];
    args.extend(public_keys.iter().map(|path| text(path)));
    let refs = args.iter().map(String::as_str).collect::<Vec<_>>();
    js(&refs);
}

fn js_encrypt_binary(input: &Path, output: &Path, mode: &str, public_keys: &[&Path]) {
    let mut args = vec![
        "encbin".to_owned(),
        text(input),
        text(output),
        mode.to_owned(),
    ];
    args.extend(public_keys.iter().map(|path| text(path)));
    let refs = args.iter().map(String::as_str).collect::<Vec<_>>();
    js(&refs);
}

fn js_decrypt(secret: &Path, input: &Path) -> Vec<u8> {
    js_stdout(&["dec", &text(secret), PASS, &text(input)])
}

fn js_decrypt_text(secret: &Path, input: &Path) -> String {
    js_string(&["dectext", &text(secret), PASS, &text(input)])
}

fn js_recipients(input: &Path) -> Vec<String> {
    String::from_utf8(js_stdout(&["recips", &text(input)]))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn sorted(mut values: Vec<String>) -> Vec<String> {
    values.sort();
    values
}

fn mail_body() -> &'static [u8] {
    b"Subject: hi\n\nunicode \xe2\x9c\x93 \xc3\xbcn\xc3\xafc\xc3\xb6d\xc3\xa9 \xe2\x80\x94 line2\r\ncrlf line\n"
}

#[test]
fn openpgp_js_gpg_and_rust_interop_matrix() {
    let dir = TestDir::new("matrix");
    let home = dir.join("gnupg");
    new_gpg_home(&home);
    let mail = dir.join("mail.txt");
    fs::write(&mail, mail_body()).unwrap();

    let rust = rust_key(&dir);
    let js_prefix = text(&dir.join("kjs"));
    js(&["gen", PASS, &js_prefix]);
    let js_public_path = dir.join("kjs.pub.asc");
    let js_key = KeyFiles {
        fingerprint: Cert::from_armored(&fs::read_to_string(&js_public_path).unwrap())
            .unwrap()
            .fingerprint(),
        public: js_public_path,
        secret: dir.join("kjs.sec.asc"),
    };
    let gpg_key = gpg_generated_key(&home, &dir, "kgpg", "gpg@n3xu5.test");
    let rsa_key = gpg_rsa_key(&home, &dir);

    for imported in [&js_key.secret, &rust.secret] {
        gpg_ok(
            &home,
            &[
                "--batch",
                "--yes",
                "--pinentry-mode",
                "loopback",
                "--passphrase",
                PASS,
                "--import",
                &text(imported),
            ],
        );
    }

    let all = [&rust, &js_key, &gpg_key, &rsa_key];

    // Fingerprints agree with openpgp.js for a key from each implementation.
    for key in all {
        let expected = Cert::from_armored(&fs::read_to_string(&key.public).unwrap())
            .unwrap()
            .fingerprint();
        assert_eq!(expected, js_string(&["fpr", &text(&key.public)]));
    }

    let rust_cert = cert(&rust.public);
    let js_cert = cert(&js_key.public);
    let gpg_cert = cert(&gpg_key.public);
    let rsa_cert = cert(&rsa_key.public);

    // Rust encrypt -> openpgp.js decrypt, both encodings, three recipient kinds.
    for (name, key) in [
        ("kjs", (&js_key, &js_cert)),
        ("kgpg", (&gpg_key, &gpg_cert)),
        ("krsa", (&rsa_key, &rsa_cert)),
        ("krs", (&rust, &rust_cert)),
    ] {
        for (format, mode) in [(Format::Armored, "armor"), (Format::Binary, "binary")] {
            let ciphertext = dir.join(format!("e.{name}.{mode}"));
            rust_encrypt(&mail, &ciphertext, format, &[key.1]);
            assert_eq!(
                js_decrypt(&key.0.secret, &ciphertext),
                fs::read(&mail).unwrap(),
                "rust {mode} -> js [{name}]"
            );
        }
    }

    // openpgp.js encrypt -> Rust decrypt; compare against openpgp.js's own decryption.
    for (name, key) in [
        ("kjs", (&js_key, &js_cert)),
        ("kgpg", (&gpg_key, &gpg_cert)),
        ("krsa", (&rsa_key, &rsa_cert)),
    ] {
        for mode in ["armor", "binary"] {
            let ciphertext = dir.join(format!("j.{name}.{mode}"));
            js_encrypt(&mail, &ciphertext, mode, &[&key.0.public]);
            assert_eq!(
                decrypt_binary(
                    &fs::read(&ciphertext).unwrap(),
                    &secret(&key.0.secret),
                    PASS
                )
                .unwrap(),
                js_decrypt(&key.0.secret, &ciphertext),
                "js {mode} -> rust [{name}]"
            );
        }
    }

    // The Rust-generated key, used from openpgp.js in both directions.
    let js_ct = dir.join("krs.js.binary");
    js_encrypt(&mail, &js_ct, "binary", &[&rust.public]);
    assert_eq!(
        decrypt_binary(&fs::read(&js_ct).unwrap(), &secret(&rust.secret), PASS).unwrap(),
        js_decrypt(&rust.secret, &js_ct)
    );
    let rust_ct = dir.join("krs.rust.armor");
    rust_encrypt(&mail, &rust_ct, Format::Armored, &[&rust_cert]);
    assert_eq!(js_decrypt(&rust.secret, &rust_ct), fs::read(&mail).unwrap());

    // Rust encrypt -> gpg decrypt, for all four key sorts.
    for (name, key) in [
        ("kjs", &js_key),
        ("kgpg", &gpg_key),
        ("krsa", &rsa_key),
        ("krs", &rust),
    ] {
        let ciphertext = dir.join(format!("g.{name}"));
        rust_encrypt(&mail, &ciphertext, Format::Binary, &[&cert(&key.public)]);
        assert_eq!(
            gpg_decrypt(&home, &ciphertext),
            fs::read(&mail).unwrap(),
            "rust -> gpg [{name}]"
        );
    }

    // gpg encrypt -> Rust decrypt, for all four key sorts.
    for (name, key) in [
        ("kjs", &js_key),
        ("kgpg", &gpg_key),
        ("krsa", &rsa_key),
        ("krs", &rust),
    ] {
        let ciphertext = dir.join(format!("h.{name}"));
        gpg_encrypt(&home, &key.fingerprint, &mail, &ciphertext);
        assert_eq!(
            decrypt_binary(&fs::read(&ciphertext).unwrap(), &secret(&key.secret), PASS).unwrap(),
            fs::read(&mail).unwrap(),
            "gpg -> rust [{name}]"
        );
    }

    // Multi-recipient (an OpenPGP key plus another key): each side decrypts.
    let multi = dir.join("mr");
    rust_encrypt(&mail, &multi, Format::Binary, &[&js_cert, &gpg_cert]);
    assert_eq!(js_decrypt(&js_key.secret, &multi), fs::read(&mail).unwrap());
    assert_eq!(gpg_decrypt(&home, &multi), fs::read(&mail).unwrap());

    let multi_js = dir.join("mj");
    js_encrypt(&mail, &multi_js, "binary", &[&js_key.public, &rust.public]);
    assert_eq!(
        decrypt_binary(&fs::read(&multi_js).unwrap(), &secret(&rust.secret), PASS).unwrap(),
        js_decrypt(&js_key.secret, &multi_js)
    );

    // Recipient key ids agree, for messages from both implementations.
    assert_eq!(
        sorted(recipients(&fs::read(&multi_js).unwrap()).unwrap()),
        sorted(js_recipients(&multi_js))
    );
    assert_eq!(
        sorted(recipients(&fs::read(&multi).unwrap()).unwrap()),
        sorted(js_recipients(&multi))
    );

    // Rust's recipient ids are real subkey ids on both keys.
    let js_ids = [
        js_string(&["keyids", &text(&js_key.public)]),
        js_string(&["keyids", &text(&gpg_key.public)]),
    ];
    for id in recipients(&fs::read(&multi).unwrap()).unwrap() {
        assert!(
            js_ids.iter().any(|ids| ids.lines().any(|line| line == id)),
            "recipient {id} is a real subkey id"
        );
    }

    // User Data Key wrap and unwrap, binary payload, both directions.
    let udk = dir.join("udk.bin");
    let udk_bytes = (0u8..32).collect::<Vec<_>>();
    fs::write(&udk, &udk_bytes).unwrap();
    let wrapped_js = dir.join("udk.js.armor");
    js_encrypt_binary(&udk, &wrapped_js, "armor", &[&js_key.public]);
    assert_eq!(
        decrypt_binary(
            &fs::read(&wrapped_js).unwrap(),
            &secret(&js_key.secret),
            PASS
        )
        .unwrap(),
        udk_bytes
    );
    let wrapped_rust = dir.join("udk.rust.armor");
    let ciphertext = encrypt(
        &[&js_cert],
        Payload::Binary(&udk_bytes),
        Format::Armored,
        NOW,
    )
    .unwrap();
    fs::write(&wrapped_rust, ciphertext).unwrap();
    assert_eq!(js_decrypt(&js_key.secret, &wrapped_rust), udk_bytes);

    // Negative cases.
    assert_eq!(
        decrypt_text(&fs::read(&multi).unwrap(), &secret(&rust.secret), PASS),
        Err(PgpError::CannotDecrypt)
    );
    let mut tampered = fs::read(dir.join("e.kjs.binary")).unwrap();
    let index = tampered.len() - 50;
    tampered[index] ^= 0x01;
    assert!(
        decrypt_binary(&tampered, &secret(&js_key.secret), PASS).is_err(),
        "tampered ciphertext must not open"
    );

    // A large body, rust -> openpgp.js.
    let big = dir.join("big.bin");
    let big_bytes = (0..1_000_000u32)
        .map(|i| (i % 251) as u8)
        .collect::<Vec<_>>();
    fs::write(&big, &big_bytes).unwrap();
    let big_ct = dir.join("big.ct");
    rust_encrypt(&big, &big_ct, Format::Binary, &[&js_cert]);
    assert_eq!(js_decrypt(&js_key.secret, &big_ct), big_bytes);
}

#[test]
fn encryption_subkey_selection_matches_openpgp_js() {
    let dir = TestDir::new("subkeys");
    let home = dir.join("gnupg");
    new_gpg_home(&home);

    // (a) The newer encryption subkey has expired: both sides pick the older one.
    let expired = gpg_subkey_pair(&home, &dir, "expired", "expired@n3xu5.test", "never", "30d");
    let cert_expired = cert(&expired.public);
    let ids = cert_expired.key_ids();
    assert_eq!(ids.len(), 3, "primary plus two encryption subkeys");
    assert_eq!(
        cert_expired.encryption_key_id(NOW).unwrap(),
        ids[1],
        "the older, still-valid subkey"
    );
    assert_ne!(ids[1], ids[2]);
    assert_eq!(
        js_string(&["getenc", &text(&expired.public), &NOW.to_string()]),
        ids[1]
    );

    // (b) The newer encryption subkey was revoked: both sides pick the older one.
    let revoked = gpg_subkey_pair(
        &home,
        &dir,
        "revoked",
        "revoked@n3xu5.test",
        "never",
        "never",
    );
    gpg_revoke_subkey(&home, &revoked.fingerprint, 2);
    let revoked_public = dir.join("revoked.export.asc");
    write_stdout(
        &revoked_public,
        &gpg_ok(&home, &["--armor", "--export", "revoked@n3xu5.test"]),
    );
    fs::write(&revoked.public, fs::read(&revoked_public).unwrap()).unwrap();
    let cert_revoked = cert(&revoked.public);
    let ids = cert_revoked.key_ids();
    assert_eq!(
        cert_revoked.encryption_key_id(NOW).unwrap(),
        ids[1],
        "the unrevoked subkey"
    );
    assert_eq!(
        js_string(&["getenc", &text(&revoked.public), &NOW.to_string()]),
        ids[1]
    );

    // (c) Every encryption subkey expired: Rust says NoEncryptionKey, openpgp.js throws.
    let all_expired = gpg_subkey_pair(
        &home,
        &dir,
        "allexpired",
        "allexpired@n3xu5.test",
        "30d",
        "30d",
    );
    let cert_all_expired = cert(&all_expired.public);
    assert_eq!(
        cert_all_expired.encryption_key_id(NOW),
        Err(PgpError::NoEncryptionKey)
    );
    let output = js_encryption_key(&all_expired.public, NOW);
    assert!(
        !output.status.success(),
        "openpgp.js must reject a key with no usable encryption subkey"
    );

    // (d) An RSA-3072 primary with an encryption subkey picks the subkey on both sides.
    let rsa = gpg_rsa_key(&home, &dir);
    let cert_rsa = cert(&rsa.public);
    let ids = cert_rsa.key_ids();
    assert_eq!(cert_rsa.encryption_key_id(NOW).unwrap(), ids[1]);
    assert_eq!(
        js_string(&["getenc", &text(&rsa.public), &NOW.to_string()]),
        ids[1]
    );
}

#[test]
fn text_line_endings_match_openpgp_js() {
    let dir = TestDir::new("eol");
    let prefix = text(&dir.join("key"));
    js(&["gen", PASS, &prefix]);
    let public = dir.join("key.pub.asc");
    let secret_path = dir.join("key.sec.asc");
    let cert = cert(&public);
    let secret = secret(&secret_path);

    for (index, value) in [
        "a\nb",
        "a\r\nb",
        "a\rb",
        "a\r\r\nb",
        "x\r",
        "\n\n",
        "tab\tline\n",
    ]
    .into_iter()
    .enumerate()
    {
        let input = dir.join(&format!("text-{index}.txt"));
        fs::write(&input, value).unwrap();

        let js_ciphertext = dir.join(&format!("js-{index}.pgp"));
        js_encrypt(&input, &js_ciphertext, "binary", &[&public]);
        let js_own = js_decrypt_text(&secret_path, &js_ciphertext);

        let rust_ciphertext = dir.join(&format!("rust-{index}.pgp"));
        let ciphertext = encrypt(&[&cert], Payload::Text(value), Format::Binary, NOW).unwrap();
        fs::write(&rust_ciphertext, ciphertext).unwrap();

        assert_eq!(
            js_decrypt_text(&secret_path, &rust_ciphertext),
            js_own,
            "rust -> js for {value:?}"
        );
        assert_eq!(
            decrypt_text(&fs::read(&js_ciphertext).unwrap(), &secret, PASS).unwrap(),
            js_own,
            "js -> rust for {value:?}"
        );
        assert_eq!(
            decrypt_text(&fs::read(&rust_ciphertext).unwrap(), &secret, PASS).unwrap(),
            js_own,
            "rust -> rust for {value:?}"
        );
    }
}

/// A primary (cert-only, `primary_expiry`) plus one never-expiring cv25519 encryption subkey,
/// both created at 1 700 000 000.
fn gpg_primary_with_subkey(
    home: &Path,
    dir: &TestDir,
    name: &str,
    primary_expiry: &str,
) -> KeyFiles {
    let email = format!("{name}@n3xu5.test");
    let uid = format!("{name} <{email}>");
    let quick = [
        "--batch",
        "--yes",
        "--pinentry-mode",
        "loopback",
        "--passphrase",
        PASS,
    ];
    let mut generate = quick.to_vec();
    generate.extend_from_slice(&["--quick-gen-key", &uid, "ed25519", "cert", primary_expiry]);
    gpg_ok_at(home, 1_700_000_000, &generate);
    let fingerprint = gpg_fingerprint(home, &email);
    let mut sub = quick.to_vec();
    sub.extend_from_slice(&["--quick-add-key", &fingerprint, "cv25519", "encr", "never"]);
    gpg_ok_at(home, 1_700_000_000, &sub);
    let public = dir.join(format!("{name}.pub.asc"));
    write_stdout(&public, &gpg_ok(home, &["--armor", "--export", &email]));
    KeyFiles {
        public,
        secret: dir.join(format!("{name}.sec.asc")),
        fingerprint,
    }
}

/// Claude's review of RS-10: openpgp.js `getEncryptionKey` first runs `verifyPrimaryKey(date)`,
/// so a revoked or expired PRIMARY key makes the whole certificate unusable, even when an
/// encryption subkey is itself valid. Encrypting to a subkey of a revoked key is exactly what
/// revocation exists to stop.
#[test]
fn a_revoked_or_expired_primary_key_cannot_be_encrypted_to() {
    let dir = TestDir::new("primary");
    let home = dir.join("gnupg");
    new_gpg_home(&home);

    // (e) Revoked primary: import the revocation certificate gpg wrote at generation time.
    let revoked = gpg_primary_with_subkey(&home, &dir, "primaryrevoked", "never");
    let rev_path = home
        .join("openpgp-revocs.d")
        .join(format!("{}.rev", revoked.fingerprint));
    let rev = fs::read_to_string(&rev_path).expect("gpg writes a revocation certificate");
    let rev = rev.replace(
        ":-----BEGIN PGP PUBLIC KEY BLOCK-----",
        "-----BEGIN PGP PUBLIC KEY BLOCK-----",
    );
    let rev_file = dir.join("primary.rev.asc");
    fs::write(&rev_file, rev).unwrap();
    gpg_ok(&home, &["--batch", "--import", &text(&rev_file)]);
    write_stdout(
        &revoked.public,
        &gpg_ok(&home, &["--armor", "--export", "primaryrevoked@n3xu5.test"]),
    );
    let cert_revoked = cert(&revoked.public);
    assert!(
        !js_encryption_key(&revoked.public, NOW).status.success(),
        "openpgp.js refuses a revoked primary key"
    );
    assert_eq!(
        cert_revoked.encryption_key_id(NOW),
        Err(PgpError::NoEncryptionKey),
        "Rust must refuse it too"
    );

    // (f) Expired primary (30 days from 1 700 000 000; NOW is far later), valid subkey.
    let expired = gpg_primary_with_subkey(&home, &dir, "primaryexpired", "30d");
    let cert_expired = cert(&expired.public);
    assert!(
        !js_encryption_key(&expired.public, NOW).status.success(),
        "openpgp.js refuses an expired primary key"
    );
    assert_eq!(
        cert_expired.encryption_key_id(NOW),
        Err(PgpError::NoEncryptionKey)
    );
    // ...but before it expired, it was fine on both sides
    let before = 1_700_000_000 + 86_400;
    assert_eq!(
        cert_expired.encryption_key_id(before).unwrap(),
        js_string(&["getenc", &text(&expired.public), &before.to_string()])
    );
}
