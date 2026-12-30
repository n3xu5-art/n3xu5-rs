//! A member's session on native clients, shared by `n3x me` and the desktop app
//! (`docs/design/CLIENT-AND-TOOLS.md` step 4). The IO that `n3xu5-client` leaves out: sign-in through
//! the system browser, the API, and keeping keys. Nothing here prints or reads a terminal, and all
//! crypto comes from `n3xu5-client` and `n3xu5-pgp`.
//!
//! **Sign-in:** a public OIDC client with PKCE and a loopback redirect (RFC 8252). The ID token is
//! traded for an API session at `POST /auth/native`.
//!
//! **Staying unlocked:** as the browser's "unlock once per session" (`docs/design/KEYS.md` §2.2), the
//! data key is kept sealed under a key the server holds on the session's row, so it ends with the
//! session, or at [`Member::lock`].

mod keep;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use n3xu5_client::KeyInfo;
use sha2::{Digest as _, Sha256};

pub use keep::Keep;

/// The public client native apps sign in as.
const CLIENT_ID: &str = "n3x";
const SESSION: &str = "session";
const UNLOCK: &str = "unlock";

#[derive(Debug, thiserror::Error)]
pub enum MemberError {
    /// The password, phrase or kept unlock didn't open the keys.
    #[error(transparent)]
    Keys(#[from] n3xu5_client::ClientError),
    /// The session is over: it expired, or it was ended somewhere else. Nothing of it is kept.
    #[error("Your sign-in has ended. Sign in again.")]
    SignedOut,
    /// Nothing answered. What was kept is still there for the next try.
    #[error("The app cannot reach {0}. Check your connection, then try again.")]
    Offline(String),
    /// A browser makes a member's keys the first time they open mail or Drive, and that hasn't
    /// happened yet, so there is nothing a password could open.
    #[error("Your keys do not exist yet. Open your mail in a browser one time to make them.")]
    NoKeys,
    /// The keys exist, but only on the browser that made them.
    #[error(
        "Your keys are only in the browser that you used first. Open your mail there and enter your password, so that it can open your keys here."
    )]
    OnlyInBrowser,
    /// The password has changed since it was last able to open the keys.
    #[error(
        "That did not open your keys. You changed your password, and your keys still use the old one. Enter the old password, or open your mail in a browser and enter the new one there."
    )]
    OldPassword,
    /// Anything else, already worded for a person.
    #[error("{0}")]
    Failed(String),
}

pub type Result<T> = std::result::Result<T, MemberError>;

fn fail(why: impl Into<String>) -> MemberError {
    MemberError::Failed(why.into())
}

/// The co-op site and its IdP. A bare domain means `https://`; a full URL is taken as it is,
/// which is how tests reach a server over plain HTTP.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub site: String,
    pub idp: String,
}

impl Endpoints {
    pub fn new(site: &str, idp: &str) -> Endpoints {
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

/// How long a small answer may take. A file has no such limit ([`Member::transfer`]): how long it
/// takes is up to its size and the line.
const ANSWER: Duration = Duration::from_secs(60);

fn http_client() -> Result<reqwest::blocking::Client> {
    // `timeout` is on a whole request, body and all, so any number here cuts off a file that is
    // big enough on a line that is slow enough. A dead connection is still noticed: TCP stops
    // waiting for it by itself (reqwest's keepalive and user timeout).
    reqwest::blocking::Client::builder()
        .timeout(None)
        .connect_timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| fail(format!("building the HTTP client: {e}")))
}

/// Show a web page in the member's own browser. Doesn't wait for it to close.
pub fn open_in_browser(url: &str) -> Result<()> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(fail("that is not a web address"));
    }
    let (program, args): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        // Not `cmd /c start`, which would read the `&` in an address as its own.
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else {
        ("xdg-open", &[])
    };
    let mut child = std::process::Command::new(program)
        .args(args)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| fail(format!("no browser opened ({program}: {e})")))?;
    // `xdg-open` can stay until the browser it started closes.
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).expect("the OS random number generator is required");
    URL_SAFE_NO_PAD.encode(buf)
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    STANDARD
        .decode(s)
        .or_else(|_| URL_SAFE.decode(s))
        .or_else(|_| URL_SAFE_NO_PAD.decode(s))
        .ok()
}

// ── sign-in ───────────────────────────────────────────

/// How long [`SignIn::finish`] waits for the browser before giving up.
const SIGN_IN_WAIT: Duration = Duration::from_secs(10 * 60);
/// How long one connection to the loopback port may take to send its request line.
const CALLBACK_READ: Duration = Duration::from_secs(5);
/// The longest request line read from it (the callback's is a few hundred bytes).
const CALLBACK_LINE_MAX: u64 = 8 * 1024;

/// A sign-in under way: the browser goes to [`SignIn::url`], then [`SignIn::finish`] waits for it.
///
/// Any program on this computer can connect to the loopback port, and browsers ask it for things
/// like `/favicon.ico`, so the wait ends only on a `/callback` carrying this sign-in's `state`, on a
/// cancel carrying [`Canceller`]'s secret, or after [`SIGN_IN_WAIT`]. Anything else is answered and
/// ignored (audit 2026-11-12, 15).
pub struct SignIn {
    eps: Endpoints,
    keep: Keep,
    listener: TcpListener,
    addr: SocketAddr,
    redirect: String,
    verifier: String,
    state: String,
    nonce: String,
    cancel_secret: String,
    wait: Duration,
    url: String,
}

impl SignIn {
    pub fn start(eps: &Endpoints, keep: Keep) -> Result<SignIn> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| fail(format!("binding a loopback port: {e}")))?;
        // Polled, so the wait can end on time even when nothing connects.
        listener
            .set_nonblocking(true)
            .map_err(|e| fail(e.to_string()))?;
        let addr = listener.local_addr().map_err(|e| fail(e.to_string()))?;
        let port = addr.port();
        let redirect = format!("http://127.0.0.1:{port}/callback");
        let verifier = random_token(32);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let (state, nonce) = (random_token(16), random_token(16));
        let mut q = url::form_urlencoded::Serializer::new(String::new());
        q.append_pair("response_type", "code")
            .append_pair("client_id", CLIENT_ID)
            .append_pair("redirect_uri", &redirect)
            .append_pair("scope", "openid profile")
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        let url = format!("{}/oidc/authorize?{}", eps.idp, q.finish());
        Ok(SignIn {
            eps: eps.clone(),
            keep,
            listener,
            addr,
            redirect,
            verifier,
            state,
            nonce,
            cancel_secret: random_token(16),
            wait: SIGN_IN_WAIT,
            url,
        })
    }

    /// Where to send the browser.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// A handle that can stop [`SignIn::finish`] from another thread (a Cancel button).
    pub fn canceller(&self) -> Canceller {
        Canceller {
            addr: self.addr,
            secret: self.cancel_secret.clone(),
        }
    }

    /// Wait for the browser's callback with this sign-in's `state`, and return its code.
    fn wait_for_code(&self) -> Result<String> {
        let deadline = Instant::now() + self.wait;
        loop {
            let mut stream = match self.listener.accept() {
                Ok((stream, _)) => stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err(fail("the browser didn't come back in time; sign in again"));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                Err(e) => return Err(fail(format!("waiting for the browser: {e}"))),
            };
            // A connection that sends nothing, or too much, is dropped, not waited on.
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(CALLBACK_READ));
            let mut request = String::new();
            let Ok(reader) = stream.try_clone() else {
                continue;
            };
            if BufReader::new(reader.take(CALLBACK_LINE_MAX))
                .read_line(&mut request)
                .is_err()
                || !request.ends_with('\n')
            {
                continue;
            }
            let target = request.split_whitespace().nth(1).unwrap_or("");
            let (path, query) = target.split_once('?').unwrap_or((target, ""));
            if path != "/callback" {
                respond(&mut stream, 404, "Not here.");
                continue;
            }
            let params: BTreeMap<String, String> = url::form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect();
            if let Some(secret) = params.get("cancelled") {
                if *secret == self.cancel_secret {
                    respond(&mut stream, 200, "Sign-in cancelled.");
                    return Err(fail("sign-in cancelled"));
                }
                respond(&mut stream, 400, "Not this sign-in.");
                continue;
            }
            if params.get("state") != Some(&self.state) {
                respond(&mut stream, 400, "State didn't match. Try again.");
                continue;
            }
            if let Some(error) = params.get("error") {
                respond(&mut stream, 400, "The sign-in didn't finish. Try again.");
                return Err(fail(format!("the IdP ended the sign-in: {error}")));
            }
            let Some(code) = params.get("code") else {
                respond(&mut stream, 400, "No authorization code. Try again.");
                return Err(fail("the IdP returned no authorization code"));
            };
            respond(&mut stream, 200, "Signed in. You can close this window.");
            return Ok(code.clone());
        }
    }

    /// Wait for the browser to come back, then make the session.
    pub fn finish(self) -> Result<Member> {
        let code = self.wait_for_code()?;
        let code = &code;

        let http = http_client()?;
        let response = http
            .post(format!("{}/oidc/token", self.eps.idp))
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code.as_str()),
                ("redirect_uri", self.redirect.as_str()),
                ("client_id", CLIENT_ID),
                ("code_verifier", self.verifier.as_str()),
            ])
            .timeout(ANSWER)
            .send()
            .map_err(|e| unsent(&self.eps.idp, &e))?;
        let tokens = json_of(response, "the token endpoint")?;
        let id_token = tokens["id_token"]
            .as_str()
            .ok_or_else(|| fail("the token response has no id_token"))?;
        check_nonce(id_token, &self.nonce)?;

        let response = http
            .post(format!("{}/auth/native", self.eps.site))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(serde_json::json!({ "id_token": id_token }).to_string())
            .timeout(ANSWER)
            .send()
            .map_err(|e| unsent(&self.eps.site, &e))?;
        let traded = json_of(response, &self.eps.site)?;
        let token = traded["token"]
            .as_str()
            .ok_or_else(|| fail("the site returned no session token"))?;
        let _ = self.keep.delete(UNLOCK);
        self.keep.put(SESSION, token.as_bytes())?;
        Ok(Member {
            eps: self.eps,
            keep: self.keep,
            http,
            token: token.to_string(),
        })
    }
}

/// Stops a sign-in from another thread: the loopback listener's address, and a request to it
/// carrying a secret only this process knows, so another program can't cancel it.
#[derive(Debug, Clone)]
pub struct Canceller {
    addr: SocketAddr,
    secret: String,
}

impl Canceller {
    /// Make [`SignIn::finish`] return "sign-in cancelled" instead of waiting for a browser.
    pub fn cancel(&self) -> Result<()> {
        let mut stream = TcpStream::connect(self.addr)
            .map_err(|e| fail(format!("stopping the sign-in: {e}")))?;
        let request = format!(
            "GET /callback?cancelled={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            self.secret
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|e| fail(format!("stopping the sign-in: {e}")))?;
        // Read the answer so `finish` can finish writing before this connection closes.
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        Ok(())
    }
}

fn respond(stream: &mut TcpStream, status: u16, line: &str) {
    let body = format!("{line}\n");
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        match status {
            200 => "OK",
            404 => "Not Found",
            _ => "Bad Request",
        },
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// The ID token's `nonce` must be this sign-in's. The site verifies the signature.
fn check_nonce(id_token: &str, nonce: &str) -> Result<()> {
    let claims = id_token
        .split('.')
        .nth(1)
        .and_then(b64_decode)
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .ok_or_else(|| fail("the ID token can't be read"))?;
    if claims["nonce"].as_str() != Some(nonce) {
        return Err(fail("the ID token's nonce doesn't match this sign-in"));
    }
    Ok(())
}

/// Why a request got no answer, without the address it went to, which carries sealed names.
fn unsent(origin: &str, e: &reqwest::Error) -> MemberError {
    let host = origin.split_once("://").map_or(origin, |(_, h)| h);
    if e.is_builder() {
        return fail(format!("{host} is not an address the app can use"));
    }
    MemberError::Offline(host.to_string())
}

fn json_of(response: reqwest::blocking::Response, who: &str) -> Result<serde_json::Value> {
    if !response.status().is_success() {
        return Err(fail(format!("{who} answered {}", response.status())));
    }
    let text = response
        .text()
        .map_err(|e| fail(format!("reading {who}'s answer: {e}")))?;
    serde_json::from_str(&text).map_err(|_| fail(format!("{who}'s answer isn't JSON")))
}

// ── a signed-in member ───────────────────────────────────

/// A member with a session on the site, keys not yet open. Cheap to clone: it's one session.
#[derive(Clone)]
pub struct Member {
    eps: Endpoints,
    keep: Keep,
    http: reqwest::blocking::Client,
    token: String,
}

impl Member {
    /// The session kept from an earlier sign-in, if any.
    pub fn load(eps: &Endpoints, keep: Keep) -> Result<Option<Member>> {
        let Some(token) = keep.get(SESSION)? else {
            return Ok(None);
        };
        let token = String::from_utf8(token).map_err(|_| fail("the kept session is damaged"))?;
        Ok(Some(Member {
            eps: eps.clone(),
            keep,
            http: http_client()?,
            token,
        }))
    }

    /// Send a request to the site and take its answer, or say what went wrong. A 401 is the end of
    /// the session, so what was kept of it goes too, and the next start asks for a sign-in.
    fn send(
        &self,
        path: &str,
        request: reqwest::blocking::RequestBuilder,
    ) -> Result<reqwest::blocking::Response> {
        let response = request
            .bearer_auth(&self.token)
            .send()
            .map_err(|e| unsent(&self.eps.site, &e))?;
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            self.forget();
            return Err(MemberError::SignedOut);
        }
        if status.is_success() {
            return Ok(response);
        }
        let said = response
            .text()
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| v["error"].as_str().map(str::to_string));
        let page = path.split('?').next().unwrap_or(path);
        Err(fail(said.unwrap_or_else(|| {
            format!("n3xu5 answered {status} to {page}")
        })))
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.eps.site)
    }

    fn get_json(&self, path: &str) -> Result<serde_json::Value> {
        json_of(
            self.send(path, self.http.get(self.url(path)).timeout(ANSWER))?,
            path,
        )
    }

    /// A file or a letter, however long it takes.
    fn get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let response = self.send(path, self.http.get(self.url(path)))?;
        let body = response.bytes().map_err(|e| unsent(&self.eps.site, &e))?;
        Ok(body.to_vec())
    }

    /// A file on its way up, however long it takes.
    fn post_bytes(&self, path: &str, body: Vec<u8>) -> Result<serde_json::Value> {
        let request = self
            .http
            .post(self.url(path))
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(body);
        json_of(self.send(path, request)?, path)
    }

    fn post_json(&self, path: &str, body: serde_json::Value) -> Result<serde_json::Value> {
        let request = self
            .http
            .post(self.url(path))
            .timeout(ANSWER)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string());
        json_of(self.send(path, request)?, path)
    }

    /// Send a message. The server encrypts it to the recipient's key when it has one.
    pub fn send_mail(&self, to: &str, subject: &str, body: &str) -> Result<SendReport> {
        let reply = self.post_json(
            "/api/mail/send",
            serde_json::json!({ "to": to, "subject": subject, "body": body }),
        )?;
        Ok(SendReport {
            encrypted: reply["encrypted"].as_bool().unwrap_or(false),
        })
    }

    pub fn key_info(&self) -> Result<KeyInfo> {
        serde_json::from_value(self.get_json("/api/account/keyless")?)
            .map_err(|_| fail("the key settings can't be read"))
    }

    fn session_key(&self) -> Result<[u8; 32]> {
        let reply = self.get_json("/api/account/session-key")?;
        reply["key"]
            .as_str()
            .and_then(b64_decode)
            .and_then(|k| <[u8; 32]>::try_from(k).ok())
            .ok_or_else(|| fail("the session key isn't 32 bytes"))
    }

    /// Open the keys with the unlock kept here, if there is one that still opens. One that doesn't
    /// is thrown away; one that couldn't be tried, with no connection, is kept.
    pub fn remembered(&self) -> Result<Option<Unlocked>> {
        let Some(blob) = self.keep.get(UNLOCK)? else {
            return Ok(None);
        };
        let key = self.session_key()?;
        let udk = n3xu5_client::open_blob(&key, &blob)
            .ok()
            .and_then(|plain| <[u8; 32]>::try_from(plain).ok());
        let Some(udk) = udk else {
            let _ = self.keep.delete(UNLOCK);
            return Ok(None);
        };
        Ok(Some(self.opened(self.key_info()?, udk)))
    }

    /// Open the keys with a password, recovery phrase or passphrase, and keep the unlock.
    pub fn unlock(&self, typed: &str) -> Result<Unlocked> {
        let info = self.key_info()?;
        if info.data_privkey_wrapped.is_none() {
            return Err(MemberError::NoKeys);
        }
        let ways = [
            &info.udk_login_wrapped,
            &info.udk_recovery_wrapped,
            &info.udk_pass_wrapped,
        ];
        if ways.iter().all(|w| w.is_none()) {
            return Err(MemberError::OnlyInBrowser);
        }
        let udk = match n3xu5_client::unlock(typed, &info) {
            Ok(udk) => udk,
            Err(n3xu5_client::ClientError::NotOpened) if info.login_stale => {
                return Err(MemberError::OldPassword);
            }
            Err(e) => return Err(e.into()),
        };
        let blob = n3xu5_client::seal_blob(&self.session_key()?, &udk)?;
        self.keep.put(UNLOCK, &blob)?;
        Ok(self.opened(info, udk))
    }

    fn opened(&self, info: KeyInfo, udk: [u8; 32]) -> Unlocked {
        Unlocked {
            member: self.clone(),
            info,
            udk,
        }
    }

    /// Drop what is kept here of this session, now that it's over. A newer sign-in's is left alone.
    fn forget(&self) {
        if matches!(self.keep.get(SESSION), Ok(Some(kept)) if kept == self.token.as_bytes()) {
            let _ = self.keep.delete(UNLOCK);
            let _ = self.keep.delete(SESSION);
        }
    }

    /// Forget the unlock here and on the server, so the next command asks again.
    pub fn lock(&self) -> Result<()> {
        let _ = self.keep.delete(UNLOCK);
        self.post_json("/api/account/session-key/forget", serde_json::json!({}))?;
        Ok(())
    }

    /// Sign out: the session ends on the server, if it can be reached, and is forgotten here.
    pub fn sign_out(&self) -> Result<()> {
        let _ = self.keep.delete(UNLOCK);
        // Every app of the site has this route, and they all end the one session.
        let request = self.http.post(self.url("/mail/logout")).timeout(ANSWER);
        let _ = request.bearer_auth(&self.token).send();
        self.keep.delete(SESSION)
    }
}

// ── with the keys open ───────────────────────────────────

pub struct FileEntry {
    pub id: i64,
    pub size: i64,
    /// `None` when the name doesn't decrypt.
    pub name: Option<String>,
}

pub struct MailEntry {
    pub id: i64,
    pub size: i64,
}

/// One event in the member's calendar, as the client needs it. `starts_at` and `ends_at` are
/// epoch seconds (UTC), from the same `SELECT *` rows `/api/cal/events` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventEntry {
    pub id: i64,
    pub title: String,
    pub starts_at: i64,
    /// `None` for an event with no end.
    pub ends_at: Option<i64>,
    pub project: String,
    pub visibility: String,
    /// The member's own answer, when the calendar includes it.
    pub my_rsvp: Option<String>,
}

/// One attachment on a message, with its name decrypted from `enc_meta`.
#[derive(Debug, Clone)]
pub struct Attachment {
    pub id: i64,
    /// The sender's file name, or `"attachment"` when its metadata can't be read.
    pub name: String,
    /// The MIME type from the metadata, or empty when it's unknown.
    pub kind: String,
    pub size: i64,
}

/// A name from a stranger, made safe to write: only the last path component (split on `/` and
/// `\`), no control characters, no leading dot, at most 120 characters, and never empty.
pub fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base.chars().filter(|c| !c.is_control()).collect();
    let cleaned = match cleaned.strip_prefix('.') {
        Some(rest) => format!("_{rest}"),
        None => cleaned,
    };
    let mut out = String::new();
    for (i, c) in cleaned.chars().enumerate() {
        if i >= 120 {
            break;
        }
        out.push(c);
    }
    if out.is_empty() {
        "attachment".to_string()
    } else {
        out
    }
}

/// Write `bytes` into `dir` as a new file, adding ` (1)`, ` (2)`… before the extension when the
/// name is taken. It never replaces a file, even in a race. On Unix it's readable only by its
/// owner.
pub fn write_new_file(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf> {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => (stem, ext),
        _ => (name, ""),
    };
    for n in 0.. {
        let candidate = if n == 0 {
            name.to_string()
        } else if ext.is_empty() {
            format!("{stem} ({n})")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let path = dir.join(candidate);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(mut file) => {
                file.write_all(bytes)
                    .map_err(|e| fail(format!("writing {}: {e}", path.display())))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(fail(format!("writing {}: {e}", path.display()))),
        }
    }
    unreachable!()
}

/// What happened to a sent message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendReport {
    /// The server encrypted it to the recipient's PGP key.
    pub encrypted: bool,
}

/// A member whose keys are open on this device.
pub struct Unlocked {
    member: Member,
    info: KeyInfo,
    udk: [u8; 32],
}

impl Unlocked {
    pub fn member(&self) -> &Member {
        &self.member
    }

    pub fn files(&self) -> Result<Vec<FileEntry>> {
        let list = self.member.get_json("/api/files")?;
        Ok(list["files"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .map(|f| FileEntry {
                id: f["id"].as_i64().unwrap_or_default(),
                size: f["size"].as_i64().unwrap_or_default(),
                name: f["name_ct"]
                    .as_str()
                    .and_then(b64_decode)
                    .and_then(|blob| n3xu5_client::open_blob(&self.udk, &blob).ok())
                    .and_then(|plain| String::from_utf8(plain).ok()),
            })
            .collect())
    }

    pub fn file(&self, id: i64) -> Result<Vec<u8>> {
        let blob = self.member.get_bytes(&format!("/api/files/dl?id={id}"))?;
        Ok(n3xu5_client::open_blob(&self.udk, &blob)?)
    }

    /// Add a file: seal its name and its body under the data key, then upload the ciphertext.
    /// The server only ever sees the sealed bytes.
    pub fn upload(&self, name: &str, bytes: &[u8]) -> Result<i64> {
        let name_ct = URL_SAFE_NO_PAD.encode(n3xu5_client::seal_blob(&self.udk, name.as_bytes())?);
        let body = n3xu5_client::seal_blob(&self.udk, bytes)?;
        let reply = self
            .member
            .post_bytes(&format!("/api/files?name={name_ct}"), body)?;
        reply["id"]
            .as_i64()
            .ok_or_else(|| fail("the upload reply has no id"))
    }

    pub fn mail(&self) -> Result<Vec<MailEntry>> {
        let list = self.member.get_json("/api/mail/list")?;
        Ok(list
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .map(|m| MailEntry {
                id: m["id"].as_i64().unwrap_or_default(),
                size: m["size"].as_i64().unwrap_or_default(),
            })
            .collect())
    }

    pub fn message(&self, id: i64) -> Result<String> {
        let blob = self.member.get_bytes(&format!("/api/mail/obj?id={id}"))?;
        let key = self.mail_key()?;
        n3xu5_pgp::decrypt_text(&blob, &key, "").map_err(|_| fail("that message doesn't decrypt"))
    }

    /// The member's events from now on, soonest first (the calendar includes the last day too).
    pub fn events(&self) -> Result<Vec<EventEntry>> {
        let list = self.member.get_json("/api/cal/events")?;
        Ok(list
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .map(|e| EventEntry {
                id: e["id"].as_i64().unwrap_or_default(),
                title: e["title"].as_str().unwrap_or_default().to_string(),
                starts_at: e["starts_at"].as_i64().unwrap_or_default(),
                ends_at: e["ends_at"].as_i64(),
                project: e["project"].as_str().unwrap_or_default().to_string(),
                visibility: e["visibility"].as_str().unwrap_or_default().to_string(),
                my_rsvp: e["my_rsvp"].as_str().map(str::to_string),
            })
            .collect())
    }

    /// Answer an event: `going`, `maybe` or `no`. The server keeps it against this member.
    pub fn rsvp(&self, event_id: i64, stance: &str) -> Result<()> {
        let reply = self.member.post_json(
            "/api/cal/action",
            serde_json::json!({
                "action": "rsvp",
                "event_id": event_id,
                "rsvp": stance,
            }),
        )?;
        if reply["ok"].as_bool() == Some(true) {
            Ok(())
        } else {
            Err(fail("the calendar refused that answer"))
        }
    }

    /// A message's attachments, each with its name decrypted from `enc_meta`. One whose metadata
    /// can't be read is still listed, as `attachment`.
    pub fn attachments(&self, message_id: i64) -> Result<Vec<Attachment>> {
        let list = self
            .member
            .get_json(&format!("/api/mail/attachments?id={message_id}"))?;
        let key = self.mail_key()?;
        Ok(list
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .map(|a| {
                let meta = a["enc_meta"]
                    .as_str()
                    .and_then(|m| n3xu5_pgp::decrypt_text(m.as_bytes(), &key, "").ok())
                    .and_then(|plain| serde_json::from_str::<serde_json::Value>(&plain).ok());
                Attachment {
                    id: a["id"].as_i64().unwrap_or_default(),
                    name: meta
                        .as_ref()
                        .and_then(|m| m["name"].as_str())
                        .filter(|name| !name.is_empty())
                        .unwrap_or("attachment")
                        .to_string(),
                    kind: meta
                        .as_ref()
                        .and_then(|m| m["type"].as_str())
                        .unwrap_or("")
                        .to_string(),
                    size: a["size"].as_i64().unwrap_or_default(),
                }
            })
            .collect())
    }

    /// Download and decrypt one attachment's bytes.
    pub fn attachment(&self, id: i64) -> Result<Vec<u8>> {
        let blob = self.member.get_bytes(&format!("/api/mail/obj?id={id}"))?;
        let key = self.mail_key()?;
        n3xu5_pgp::decrypt_binary(&blob, &key, "")
            .map_err(|_| fail("that attachment doesn't decrypt"))
    }

    fn mail_key(&self) -> Result<n3xu5_pgp::SecretCert> {
        let armored = n3xu5_client::data_private_key(&self.udk, &self.info)?;
        n3xu5_pgp::SecretCert::from_armored(&armored)
            .map_err(|_| fail("the mail key can't be read"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_can_be_cancelled_from_another_thread() {
        let eps = Endpoints::new("example.test", "idp.test");
        let keep = Keep::for_site(&eps.site);
        let sign_in = SignIn::start(&eps, keep).expect("bind a loopback port");
        let canceller = sign_in.canceller();
        let waiting = std::thread::spawn(move || sign_in.finish());
        canceller.cancel().expect("reach the loopback listener");
        let result = waiting.join().expect("the waiting thread");
        let error = result.err().expect("a cancelled sign-in isn't a session");
        assert!(error.to_string().contains("sign-in cancelled"));
    }

    fn sign_in() -> SignIn {
        let eps = Endpoints::new("example.test", "idp.test");
        SignIn::start(&eps, Keep::for_site(&eps.site)).expect("bind a loopback port")
    }

    /// One request to the loopback port, as a browser or another program would send it.
    fn hit(addr: SocketAddr, target: &str) -> String {
        let mut stream = TcpStream::connect(addr).expect("connect");
        write!(stream, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").expect("write");
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    #[test]
    fn strays_and_wrong_states_dont_end_the_wait() {
        let sign_in = sign_in();
        let (addr, state) = (sign_in.addr, sign_in.state.clone());
        let waiting = std::thread::spawn(move || sign_in.wait_for_code());
        assert!(hit(addr, "/favicon.ico").starts_with("HTTP/1.1 404"));
        assert!(hit(addr, "/callback?state=guess&code=evil").starts_with("HTTP/1.1 400"));
        // A connection that never says anything is dropped after the read timeout.
        let silent = TcpStream::connect(addr).expect("connect");
        let answer = hit(addr, &format!("/callback?state={state}&code=the-code"));
        drop(silent);
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        let code = waiting.join().expect("the waiting thread").expect("a code");
        assert_eq!(code, "the-code");
    }

    #[test]
    fn only_the_canceller_can_cancel() {
        let sign_in = sign_in();
        let (addr, canceller) = (sign_in.addr, sign_in.canceller());
        let waiting = std::thread::spawn(move || sign_in.wait_for_code());
        assert!(hit(addr, "/callback?cancelled=1").starts_with("HTTP/1.1 400"));
        canceller.cancel().expect("reach the loopback listener");
        let error = waiting
            .join()
            .expect("the waiting thread")
            .expect_err("cancelled");
        assert!(error.to_string().contains("sign-in cancelled"));
    }

    #[test]
    fn the_idps_refusal_ends_the_sign_in() {
        let sign_in = sign_in();
        let (addr, state) = (sign_in.addr, sign_in.state.clone());
        let waiting = std::thread::spawn(move || sign_in.wait_for_code());
        hit(
            addr,
            &format!("/callback?state={state}&error=access_denied"),
        );
        let error = waiting
            .join()
            .expect("the waiting thread")
            .expect_err("refused");
        assert!(error.to_string().contains("access_denied"), "{error}");
    }

    #[test]
    fn the_wait_ends_on_time() {
        let mut sign_in = sign_in();
        sign_in.wait = Duration::from_millis(300);
        let error = sign_in.wait_for_code().expect_err("nobody came back");
        assert!(error.to_string().contains("in time"), "{error}");
    }

    #[test]
    fn a_strangers_name_is_reduced_to_a_safe_file_name() {
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_file_name("C:\\x\\y.txt"), "y.txt");
        assert_eq!(safe_file_name(".bashrc"), "_bashrc");
        assert_eq!(safe_file_name(""), "attachment");
        assert_eq!(safe_file_name("bad\nname\x1b[2J"), "badname[2J");
        assert_eq!(safe_file_name(&"a".repeat(300)), "a".repeat(120));
    }

    /// One request, answered with `answer` and recorded as `<request line><body>`.
    fn fake_site(
        answer: &'static str,
    ) -> (Endpoints, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        site_answering("200 OK", answer)
    }

    fn site_answering(
        status: &'static str,
        answer: &'static str,
    ) -> (Endpoints, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::sync::{Arc, Mutex};
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = seen.clone();
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        let addr = listener.local_addr().expect("the listener's address");
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("one connection");
            let mut reader = BufReader::new(stream.try_clone().expect("clone the stream"));
            let mut line = String::new();
            reader.read_line(&mut line).expect("the request line");
            let mut length = 0usize;
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).expect("a header") == 0 || header == "\r\n" {
                    break;
                }
                if let Some(v) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).expect("the body");
            record
                .lock()
                .unwrap()
                .push(format!("{line}{}", String::from_utf8_lossy(&body)));
            let response = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                answer.len(),
                answer
            );
            stream.write_all(response.as_bytes()).expect("respond");
        });
        let site = format!("http://{addr}");
        (Endpoints::new(&site, &site), seen)
    }

    fn unlocked(eps: Endpoints) -> Unlocked {
        Unlocked {
            member: Member {
                eps,
                keep: Keep::for_site("test"),
                http: http_client().expect("an HTTP client"),
                token: "test-token".to_string(),
            },
            info: KeyInfo::default(),
            udk: [0u8; 32],
        }
    }

    fn member(eps: Endpoints) -> Member {
        unlocked(eps).member
    }

    fn unlock_says(settings: &'static str) -> MemberError {
        let (eps, _) = fake_site(settings);
        member(eps)
            .unlock("the right password")
            .err()
            .expect("nothing here opens")
    }

    #[test]
    fn an_unlock_that_cannot_work_says_what_to_do() {
        // Joined, but no browser has made the keys yet.
        let e = unlock_says(r#"{"kdf":null,"udk_pass_wrapped":null,"data_privkey_wrapped":null}"#);
        assert!(matches!(e, MemberError::NoKeys), "{e}");
        // The browser has them and was never given the password for other devices.
        let e =
            unlock_says(r#"{"kdf":null,"udk_pass_wrapped":null,"data_privkey_wrapped":"AAAA"}"#);
        assert!(matches!(e, MemberError::OnlyInBrowser), "{e}");
        // The password changed after the keys were wrapped under it.
        let kdf =
            r#""login_kdf":{"alg":"argon2id","t":1,"m":8,"p":1,"salt":"AAAAAAAAAAAAAAAAAAAAAA=="}"#;
        for (stale, old) in [("true", true), ("false", false)] {
            let settings = format!(
                r#"{{"data_privkey_wrapped":"AAAA","udk_login_wrapped":"{}",{kdf},"login_stale":{stale}}}"#,
                STANDARD.encode([0u8; 60])
            );
            let e = unlock_says(settings.leak());
            assert_eq!(matches!(e, MemberError::OldPassword), old, "{e}");
            assert_eq!(matches!(e, MemberError::Keys(_)), !old, "{e}");
        }
    }

    #[test]
    fn an_ended_session_is_told_apart_and_an_error_keeps_the_path_private() {
        let (eps, _) = site_answering("401 Unauthorized", r#"{"error":"no session"}"#);
        let e = member(eps).session_key().expect_err("no session");
        assert!(matches!(e, MemberError::SignedOut), "{e}");

        let (eps, _) = site_answering("502 Bad Gateway", "<html>");
        let e = unlocked(eps).upload("a secret name", b"x").err().unwrap();
        assert_eq!(
            e.to_string(),
            "n3xu5 answered 502 Bad Gateway to /api/files"
        );

        let (eps, _) = site_answering("413 Payload Too Large", r#"{"error":"over quota"}"#);
        let e = unlocked(eps).upload("big", b"x").err().unwrap();
        assert_eq!(e.to_string(), "over quota");
    }

    #[test]
    fn no_connection_is_said_plainly_and_without_the_address_asked_for() {
        // A port nothing listens on any more.
        let gone = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let eps = Endpoints::new(&format!("http://{gone}"), "x");
        let e = unlocked(eps).upload("a secret name", b"x").err().unwrap();
        assert!(
            matches!(&e, MemberError::Offline(host) if *host == gone.to_string()),
            "{e}"
        );
        assert!(!e.to_string().contains("name="), "{e}");
    }

    #[test]
    fn only_web_addresses_are_handed_to_the_browser() {
        for bad in [
            "file:///etc/passwd",
            "calc.exe",
            "--help",
            "javascript:1",
            "",
        ] {
            assert!(open_in_browser(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn events_read_the_calendar_list() {
        let (eps, seen) = fake_site(
            r#"[{"id":7,"title":"standup","starts_at":1700000000,"ends_at":1700000600,"project":"coop","visibility":"crew","my_rsvp":"maybe"}]"#,
        );
        let events = unlocked(eps).events().expect("the events");
        assert_eq!(
            events,
            vec![EventEntry {
                id: 7,
                title: "standup".to_string(),
                starts_at: 1_700_000_000,
                ends_at: Some(1_700_000_600),
                project: "coop".to_string(),
                visibility: "crew".to_string(),
                my_rsvp: Some("maybe".to_string()),
            }]
        );
        let request = seen.lock().unwrap().join("");
        assert!(request.starts_with("GET /api/cal/events "), "{request}");
    }

    #[test]
    fn rsvp_posts_the_answer() {
        let (eps, seen) = fake_site(r#"{"ok":true,"actions":[]}"#);
        unlocked(eps).rsvp(7, "going").expect("the answer");
        let request = seen.lock().unwrap().join("");
        assert!(request.starts_with("POST /api/cal/action "), "{request}");
        assert!(request.contains("\"event_id\":7"), "{request}");
        assert!(request.contains("\"rsvp\":\"going\""), "{request}");
    }

    #[test]
    fn rsvp_reports_a_refusal() {
        let (eps, _seen) = fake_site(r#"{"ok":false}"#);
        let error = unlocked(eps).rsvp(7, "no").expect_err("a refusal");
        assert!(error.to_string().contains("refused that answer"), "{error}");
    }
}
