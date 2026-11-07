//! `n3x me`: a member's own client (`docs/design/CLIENT-AND-TOOLS.md`, step 3, RS-92).
//!
//! It signs in at the IdP through the system browser as a public OIDC client (PKCE), trades the
//! ID token for an API session with `POST /auth/native`, and then unlocks the member's keys and
//! decrypts their data locally. All crypto comes from `n3xu5-client` and `n3xu5-pgp`; nothing
//! here invents any.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, IsTerminal, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use clap::Subcommand;
use n3xu5_client::KeyInfo;
use rand::RngCore as _;
use sha2::{Digest as _, Sha256};

/// The public client this tool signs in as (a loopback redirect, RFC 8252).
const CLIENT_ID: &str = "n3x";

#[derive(Subcommand, Debug)]
pub enum MeCmd {
    /// Sign in at the IdP through the system browser and store the API session.
    Login,
    /// Open the user data key with the password (or a recovery phrase).
    Unlock,
    /// Forget the unlock here and on the server, so the next command asks again.
    Lock,
    /// List the member's encrypted files, decrypting their names.
    Files {
        #[command(subcommand)]
        cmd: Option<FilesCmd>,
    },
    /// List mail (ids and ciphertext sizes).
    Mail {
        #[command(subcommand)]
        cmd: Option<MailCmd>,
    },
}

#[derive(Subcommand, Debug)]
pub enum FilesCmd {
    /// Download and decrypt one file.
    Get {
        /// The file id (`n3x me files`).
        id: i64,
        /// Where to write the decrypted bytes. It never overwrites.
        path: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
pub enum MailCmd {
    /// Download and decrypt one message.
    Read {
        /// The message id (`n3x me mail`).
        id: i64,
    },
}

/// The two origins commands talk to. A bare domain means `https://`; a full URL (with a scheme)
/// is taken as-is, which is how the integration test reaches an in-process server over HTTP.
struct Endpoints {
    site: String,
    idp: String,
}

impl Endpoints {
    fn new(site: &str, idp: &str) -> Endpoints {
        Endpoints {
            site: base(site),
            idp: base(idp),
        }
    }
}

fn base(value: &str) -> String {
    let value = value.trim_end_matches('/');
    if value.contains("://") {
        value.to_string()
    } else {
        format!("https://{value}")
    }
}

pub fn run(cmd: &MeCmd, site: &str, idp: &str) -> Result<()> {
    let eps = Endpoints::new(site, idp);
    match cmd {
        MeCmd::Login => login(&eps),
        MeCmd::Unlock => {
            unlocked(&eps)?;
            println!("unlocked");
            Ok(())
        }
        MeCmd::Lock => lock(&eps),
        MeCmd::Files { cmd: None } => files(&eps),
        MeCmd::Files {
            cmd: Some(FilesCmd::Get { id, path }),
        } => get(&eps, *id, path),
        MeCmd::Mail { cmd: None } => mail(&eps),
        MeCmd::Mail {
            cmd: Some(MailCmd::Read { id }),
        } => read(&eps, *id),
    }
}

// ── sign-in ─────────────────────────────────────────────────────────────────────────────

fn login(eps: &Endpoints) -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").context("binding a loopback port")?;
    let port = listener.local_addr()?.port();
    let redirect = format!("http://127.0.0.1:{port}/callback");

    let verifier = random_token(32);
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(hasher.finalize());
    let state = random_token(16);
    let nonce = random_token(16);

    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("response_type", "code")
        .append_pair("client_id", CLIENT_ID)
        .append_pair("redirect_uri", &redirect)
        .append_pair("scope", "openid profile")
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    let authorize = format!("{}/oidc/authorize?{}", eps.idp, q.finish());

    println!("{authorize}");
    std::io::stdout().flush().ok();
    // Best-effort: in the test the browser is the test itself, and an absent `xdg-open` is fine.
    if std::process::Command::new("xdg-open")
        .arg(&authorize)
        .status()
        .is_err()
    {
        eprintln!("opens this URL in your browser: {authorize}");
    }

    let (mut stream, _) = listener.accept().context("waiting for the browser")?;
    let mut request = String::new();
    BufReader::new(stream.try_clone()?)
        .read_line(&mut request)
        .context("reading the callback")?;
    let target = request.split_whitespace().nth(1).unwrap_or("");
    let query = target.split_once('?').map_or("", |(_, q)| q);
    let params: BTreeMap<String, String> = url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect();

    if params.get("state") != Some(&state) {
        respond(&mut stream, 400, "State didn't match. Try again.");
        bail!("the callback state didn't match");
    }
    let Some(code) = params.get("code") else {
        respond(&mut stream, 400, "No authorization code. Try again.");
        bail!("the IdP returned no authorization code");
    };
    respond(&mut stream, 200, "Signed in. You can close this window.");

    let http = http_client()?;
    let response = http
        .post(format!("{}/oidc/token", eps.idp))
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("client_id", CLIENT_ID),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .context("redeeming the authorization code")?;
    if !response.status().is_success() {
        bail!("the token endpoint answered {}", response.status());
    }
    let tokens: serde_json::Value =
        serde_json::from_str(&response.text().context("reading the token response")?)
            .context("the token response isn't JSON")?;
    let id_token = tokens["id_token"]
        .as_str()
        .context("the token response has no id_token")?;

    check_nonce(id_token, &nonce)?;

    let response = http
        .post(format!("{}/auth/native", eps.site))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(serde_json::json!({ "id_token": id_token }).to_string())
        .send()
        .context("trading the ID token")?;
    if !response.status().is_success() {
        bail!("{} answered {}", eps.site, response.status());
    }
    let traded: serde_json::Value =
        serde_json::from_str(&response.text().context("reading the session")?)
            .context("the session response isn't JSON")?;
    let token = traded["token"]
        .as_str()
        .context("the site returned no session token")?;
    store_session(&eps.site, token)?;
    forget_local();
    println!("signed in to {}", eps.site);
    Ok(())
}

fn respond(stream: &mut std::net::TcpStream, status: u16, line: &str) {
    let body = format!("{line}\n");
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        if status == 200 { "OK" } else { "Bad Request" },
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// The ID token's `nonce` must be the one this sign-in asked for. The server verifies the
/// signature; this stops a token for another sign-in being replayed here.
fn check_nonce(id_token: &str, nonce: &str) -> Result<()> {
    let payload = id_token
        .split('.')
        .nth(1)
        .context("the ID token isn't a JWT")?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| URL_SAFE.decode(payload))
        .map_err(|_| anyhow::anyhow!("the ID token payload isn't base64url"))?;
    let claims: serde_json::Value =
        serde_json::from_slice(&bytes).context("the ID token payload isn't JSON")?;
    if claims["nonce"].as_str() != Some(nonce) {
        bail!("the ID token's nonce doesn't match this sign-in");
    }
    Ok(())
}

// ── unlock and data ─────────────────────────────────────────────────────────────────────

struct Me {
    eps: Endpoints,
    http: reqwest::blocking::Client,
    token: String,
    info: KeyInfo,
    udk: [u8; 32],
}

impl Me {
    fn connect(eps: &Endpoints) -> Result<Me> {
        let token = load_session()?;
        let http = http_client()?;
        let info: KeyInfo = serde_json::from_str(&get_text(
            &http,
            &format!("{}/api/account/keyless", eps.site),
            &token,
        )?)
        .context("the key settings aren't valid JSON")?;
        let udk = match remembered(&http, eps, &token) {
            Some(udk) => udk,
            None => {
                let typed = read_secret("password or recovery phrase: ")?;
                let udk = n3xu5_client::unlock(&typed, &info).map_err(|e| anyhow::anyhow!(e))?;
                remember(&http, eps, &token, &udk)?;
                udk
            }
        };
        Ok(Me {
            eps: Endpoints::new(&eps.site, &eps.idp),
            http,
            token,
            info,
            udk,
        })
    }

    fn get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let response = self
            .http
            .get(format!("{}{}", self.eps.site, path))
            .bearer_auth(&self.token)
            .send()
            .with_context(|| format!("GET {path}"))?;
        if !response.status().is_success() {
            bail!("GET {path} answered {}", response.status());
        }
        Ok(response.bytes()?.to_vec())
    }
}

fn unlocked(eps: &Endpoints) -> Result<[u8; 32]> {
    Ok(Me::connect(eps)?.udk)
}

// ── staying unlocked ────────────────────────────
//
// The browser's "unlock once per session" (`remember` in `udk.mjs`, `docs/design/KEYS.md` §2.2).
// The UDK stays here sealed under a key the server holds on this session's row, so it ends with
// the session, and `n3x me lock` ends it sooner.

fn session_key(http: &reqwest::blocking::Client, eps: &Endpoints, token: &str) -> Result<[u8; 32]> {
    let text = get_text(
        http,
        &format!("{}/api/account/session-key", eps.site),
        token,
    )?;
    let reply: serde_json::Value =
        serde_json::from_str(&text).context("the session key isn't JSON")?;
    let key = reply["key"].as_str().context("no session key")?;
    b64_decode(key)
        .ok()
        .and_then(|k| <[u8; 32]>::try_from(k).ok())
        .context("the session key isn't 32 bytes")
}

/// The unlock this device kept, if it still opens. One that doesn't is thrown away.
fn remembered(http: &reqwest::blocking::Client, eps: &Endpoints, token: &str) -> Option<[u8; 32]> {
    let blob = std::fs::read(unlock_path()).ok()?;
    let key = session_key(http, eps, token).ok()?;
    let udk = n3xu5_client::open_blob(&key, &blob)
        .ok()
        .and_then(|plain| <[u8; 32]>::try_from(plain).ok());
    if udk.is_none() {
        forget_local();
    }
    udk
}

fn remember(
    http: &reqwest::blocking::Client,
    eps: &Endpoints,
    token: &str,
    udk: &[u8; 32],
) -> Result<()> {
    let key = session_key(http, eps, token)?;
    let blob = n3xu5_client::seal_blob(&key, udk).map_err(|e| anyhow::anyhow!(e))?;
    write_private(&unlock_path(), &blob)
}

fn forget_local() {
    let _ = std::fs::remove_file(unlock_path());
}

fn lock(eps: &Endpoints) -> Result<()> {
    forget_local();
    let token = load_session()?;
    let response = http_client()?
        .post(format!("{}/api/account/session-key/forget", eps.site))
        .bearer_auth(&token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body("{}")
        .send()
        .context("telling the server to forget the session key")?;
    if !response.status().is_success() {
        bail!("the server answered {}", response.status());
    }
    println!("locked");
    Ok(())
}

fn files(eps: &Endpoints) -> Result<()> {
    let me = Me::connect(eps)?;
    let list: serde_json::Value =
        serde_json::from_slice(&me.get_bytes("/api/files")?).context("the file list isn't JSON")?;
    for f in list["files"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        let id = f["id"].as_i64().unwrap_or_default();
        let size = f["size"].as_i64().unwrap_or_default();
        let name = f["name_ct"]
            .as_str()
            .and_then(|s| b64_decode(s).ok())
            .and_then(|blob| n3xu5_client::open_blob(&me.udk, &blob).ok())
            .and_then(|plain| String::from_utf8(plain).ok())
            .unwrap_or_else(|| "(unreadable)".to_string());
        println!("{id} {size} {}", printable(&name));
    }
    Ok(())
}

fn get(eps: &Endpoints, id: i64, path: &Path) -> Result<()> {
    let me = Me::connect(eps)?;
    let ciphertext = me.get_bytes(&format!("/api/files/dl?id={id}"))?;
    let plain = n3xu5_client::open_blob(&me.udk, &ciphertext).map_err(|e| anyhow::anyhow!(e))?;
    write_new(path, &plain)?;
    println!("wrote {}", path.display());
    Ok(())
}

fn mail(eps: &Endpoints) -> Result<()> {
    let me = Me::connect(eps)?;
    let list: serde_json::Value = serde_json::from_slice(&me.get_bytes("/api/mail/list")?)
        .context("the mail list isn't JSON")?;
    for m in list.as_array().map(Vec::as_slice).unwrap_or(&[]) {
        println!(
            "{} {}",
            m["id"].as_i64().unwrap_or_default(),
            m["size"].as_i64().unwrap_or_default()
        );
    }
    Ok(())
}

fn read(eps: &Endpoints, id: i64) -> Result<()> {
    let me = Me::connect(eps)?;
    let ciphertext = me.get_bytes(&format!("/api/mail/obj?id={id}"))?;
    let armored =
        n3xu5_client::data_private_key(&me.udk, &me.info).map_err(|e| anyhow::anyhow!(e))?;
    let key = n3xu5_pgp::SecretCert::from_armored(&armored)?;
    let text = n3xu5_pgp::decrypt_text(&ciphertext, &key, "")?;
    print!("{}", printable(&text));
    Ok(())
}

/// Mail and file names come from strangers: an escape sequence printed as it arrived could rewrite
/// the terminal, so control characters other than a newline or tab become `?`.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                '?'
            } else {
                c
            }
        })
        .collect()
}

// ── plumbing ───────────────────────────────────────────────────────────────────────────

fn http_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .context("building the HTTP client")
}

fn get_text(http: &reqwest::blocking::Client, url: &str, token: &str) -> Result<String> {
    let response = http
        .get(url)
        .bearer_auth(token)
        .send()
        .with_context(|| format!("GET {url}"))?;
    if !response.status().is_success() {
        bail!("GET {url} answered {}", response.status());
    }
    response.text().context("reading the response")
}

fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

fn b64_decode(s: &str) -> Result<Vec<u8>, base64::DecodeError> {
    STANDARD
        .decode(s)
        .or_else(|_| URL_SAFE.decode(s))
        .or_else(|_| URL_SAFE_NO_PAD.decode(s))
}

fn session_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("n3xu5").join("session.json")
}

fn unlock_path() -> PathBuf {
    session_path().with_file_name("unlocked.bin")
}

fn store_session(site: &str, token: &str) -> Result<()> {
    let path = session_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let body = serde_json::json!({ "site": site, "token": token }).to_string();
    write_private(&path, body.as_bytes())
}

fn load_session() -> Result<String> {
    let path = session_path();
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("reading {} (run `n3x me login` first)", path.display()))?;
    let session: serde_json::Value =
        serde_json::from_str(&text).context("the stored session isn't valid JSON")?;
    session["token"]
        .as_str()
        .map(str::to_string)
        .context("the stored session has no token")
}

/// A new file only this user can read. Never replaces one, even in a race.
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path).with_context(|| {
        format!(
            "refusing to overwrite {}, or can't write it",
            path.display()
        )
    })?;
    file.write_all(bytes)?;
    Ok(())
}

/// Write a file only this user can read.
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .with_context(|| format!("writing {}", path.display()))?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Read a secret from the terminal without echoing it. On a pipe (tests, scripts) it just reads
/// a line, so automation can feed it.
fn read_secret(prompt: &str) -> Result<String> {
    eprint!("{prompt}");
    std::io::stderr().flush().ok();
    let stdin = std::io::stdin();
    let echo = EchoOff::new(stdin.is_terminal());
    let mut line = String::new();
    stdin
        .lock()
        .read_line(&mut line)
        .context("reading the secret")?;
    drop(echo);
    eprintln!();
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

/// `stty -echo` while reading, restored by `Drop` even on an error path.
struct EchoOff {
    on: bool,
}

impl EchoOff {
    fn new(on: bool) -> EchoOff {
        if on {
            let _ = std::process::Command::new("stty").arg("-echo").status();
        }
        EchoOff { on }
    }
}

impl Drop for EchoOff {
    fn drop(&mut self) {
        if self.on {
            let _ = std::process::Command::new("stty").arg("echo").status();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_strangers_escape_sequence_cant_reach_the_terminal() {
        assert_eq!(super::printable("a\x1b[2Jb\nc\td\r"), "a?[2Jb\nc\td?");
    }
}
