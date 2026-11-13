//! Discovery, the token exchange and the key set over HTTPS (feature `http`), for a site that
//! runs on its own. Same order and refusals as `oidc-rp.mjs`'s `begin` and `finish`.
//!
//! ```ignore
//! let rp = Rp::new(Reqwest::new());
//! let (url, pending) = rp.begin(issuer, client_id, redirect_uri, "openid profile", &[]).await?;
//! // …redirect to url; keep pending…
//! let claims = rp.finish(&Finish { issuer, client_id, client_secret: Some(secret), redirect_uri,
//!                                  params: &query_pairs, pending: &pending, now }).await?;
//! ```

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use crate::{Claims, Code, Discovery, Error, Expect, Key, Pending, Result};

/// How long discovery documents and key sets are reused.
pub const CACHE: Duration = Duration::from_secs(600);

/// A token endpoint's answer: the HTTP status and the body as JSON (`{}` when it isn't JSON).
#[derive(Debug, Clone)]
pub struct Answer {
    pub status: u16,
    pub body: Value,
}

/// A request in flight.
pub type InFlight<'a, T> =
    Pin<Box<dyn Future<Output = std::result::Result<T, String>> + Send + 'a>>;

/// The two requests the flow makes. [`Reqwest`] is the real one; tests stand in a provider.
/// Errors are short descriptions for logs. The futures are boxed so a site can hold any
/// transport behind one [`Rp`].
pub trait Transport: Send + Sync {
    /// GET a JSON document; anything but a 2xx JSON answer is an error.
    fn get_json<'a>(&'a self, url: &'a str) -> InFlight<'a, Value>;
    /// POST a form; `basic` is the full `Authorization` value when there is one. An error only
    /// when no answer came back at all.
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        basic: Option<String>,
        form: String,
    ) -> InFlight<'a, Answer>;
}

/// How long one request to the provider may take, start to finish. A provider that never answers
/// must not hold a site's sign-in request open.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// The most a provider's answer may be. Discovery, key sets and token answers are a few KiB.
pub const MAX_BODY: usize = 256 * 1024;

/// The real transport: [`TIMEOUT`], no redirects (the provider's endpoints are named in its
/// discovery document, and a redirect would send the client secret somewhere else), answers
/// capped at [`MAX_BODY`].
#[derive(Debug, Clone)]
pub struct Reqwest(reqwest::Client);

impl Default for Reqwest {
    fn default() -> Self {
        Self::new()
    }
}

impl Reqwest {
    pub fn new() -> Self {
        Self::with_timeout(TIMEOUT)
    }

    /// As [`Reqwest::new`] with another time limit (tests).
    pub fn with_timeout(timeout: Duration) -> Self {
        Self(
            reqwest::Client::builder()
                .timeout(timeout)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("the HTTP client builds (TLS backend available)"),
        )
    }
}

/// The body, refused once it passes [`MAX_BODY`] (whatever `Content-Length` says).
async fn capped(mut res: reqwest::Response) -> std::result::Result<Vec<u8>, String> {
    if res.content_length().is_some_and(|n| n > MAX_BODY as u64) {
        return Err("answer too large".into());
    }
    let mut out = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| e.to_string())? {
        if out.len() + chunk.len() > MAX_BODY {
            return Err("answer too large".into());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

impl Transport for Reqwest {
    fn get_json<'a>(&'a self, url: &'a str) -> InFlight<'a, Value> {
        Box::pin(async move {
            let res = self
                .0
                .get(url)
                .header("Accept", "application/json")
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !res.status().is_success() {
                return Err(format!("{url} answered {}", res.status().as_u16()));
            }
            let bytes = capped(res).await?;
            serde_json::from_slice(&bytes).map_err(|_| format!("{url} isn't JSON"))
        })
    }

    fn post_form<'a>(
        &'a self,
        url: &'a str,
        basic: Option<String>,
        form: String,
    ) -> InFlight<'a, Answer> {
        Box::pin(async move {
            let mut req = self
                .0
                .post(url)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .header("Accept", "application/json")
                .body(form);
            if let Some(b) = basic {
                req = req.header("Authorization", b);
            }
            let res = req.send().await.map_err(|e| e.to_string())?;
            let status = res.status().as_u16();
            // Too large or cut off reads as "not JSON": the flow then refuses the code.
            let bytes = capped(res).await.unwrap_or_default();
            let body = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::Object(Default::default()));
            Ok(Answer { status, body })
        })
    }
}

/// What [`Rp::finish`] needs.
#[derive(Debug, Clone, Copy)]
pub struct Finish<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    /// `None` for a public client (the verifier is the proof).
    pub client_secret: Option<&'a str>,
    pub redirect_uri: &'a str,
    /// The callback's decoded query pairs.
    pub params: &'a [(String, String)],
    pub pending: &'a Pending,
    /// Seconds since the Unix epoch.
    pub now: i64,
}

/// A relying party: a transport plus the discovery and key-set cache.
pub struct Rp {
    transport: Box<dyn Transport>,
    cache: Mutex<HashMap<String, (Instant, Value)>>,
}

impl Rp {
    pub fn new(transport: impl Transport + 'static) -> Self {
        Self {
            transport: Box::new(transport),
            cache: Mutex::new(HashMap::new()),
        }
    }

    async fn get_json(&self, url: &str, fresh: bool) -> Result<Value> {
        if !fresh {
            let cache = self
                .cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((_, v)) = cache.get(url).filter(|(at, _)| at.elapsed() < CACHE) {
                return Ok(v.clone());
            }
        }
        let v = self.transport.get_json(url).await.map_err(|detail| Error {
            code: Code::IdpUnreachable,
            detail,
        })?;
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(url.to_string(), (Instant::now(), v.clone()));
        Ok(v)
    }

    /// The provider's discovery document, checked.
    pub async fn discover(&self, issuer: &str) -> Result<Discovery> {
        let doc = self
            .get_json(&format!("{issuer}/.well-known/openid-configuration"), false)
            .await?;
        Discovery::from_json(&doc, issuer)
    }

    /// Start a sign-in: where to send the member, and what to keep until they return.
    pub async fn begin(
        &self,
        issuer: &str,
        client_id: &str,
        redirect_uri: &str,
        scope: &str,
        extra: &[(&str, &str)],
    ) -> Result<(String, Pending)> {
        let doc = self.discover(issuer).await?;
        let pending = Pending::new();
        let url = doc.authorize_url(client_id, redirect_uri, scope, extra, &pending);
        Ok((url, pending))
    }

    /// Finish a sign-in: check the callback, redeem the code, verify the ID token. A code is
    /// single-use even when this fails: start again from [`Rp::begin`].
    pub async fn finish(&self, f: &Finish<'_>) -> Result<Claims> {
        let code = crate::check_callback(f.params, f.pending, f.issuer)?;
        let doc = self.discover(f.issuer).await?;
        // Built in a block: the form builder isn't `Send`, so it mustn't live across an await.
        let (basic, form) = {
            let mut form = url::form_urlencoded::Serializer::new(String::new());
            form.append_pair("grant_type", "authorization_code")
                .append_pair("code", &code)
                .append_pair("redirect_uri", f.redirect_uri)
                .append_pair("code_verifier", &f.pending.verifier);
            let basic = match f.client_secret {
                Some(secret) => Some(format!(
                    "Basic {}",
                    STANDARD.encode(format!(
                        "{}:{}",
                        encode_uri_component(f.client_id),
                        encode_uri_component(secret)
                    ))
                )),
                None => {
                    form.append_pair("client_id", f.client_id);
                    None
                }
            };
            (basic, form.finish())
        };
        let answer = self
            .transport
            .post_form(&doc.token_endpoint, basic, form)
            .await
            .map_err(|detail| Error {
                code: Code::IdpUnreachable,
                detail,
            })?;
        let id_token = answer.body["id_token"].as_str().filter(|t| !t.is_empty());
        let (true, Some(id_token)) = ((200..300).contains(&answer.status), id_token) else {
            let why = answer.body["error"]
                .as_str()
                .map_or_else(|| answer.status.to_string(), str::to_string);
            return Err(Error {
                code: Code::TokenExchangeFailed,
                detail: why,
            });
        };
        let expect = Expect {
            issuer: f.issuer,
            client_id: f.client_id,
            nonce: Some(&f.pending.nonce),
            now: f.now,
            skew_secs: crate::SKEW_SECS,
        };
        let kid = crate::token_kid(id_token);
        // A key we haven't seen may be a rotation: ask once more, then give up.
        let mut keys: Vec<Key> = crate::keys_from_json(&self.get_json(&doc.jwks_uri, false).await?);
        if !crate::has_key(&keys, kid.as_deref()) {
            keys = crate::keys_from_json(&self.get_json(&doc.jwks_uri, true).await?);
        }
        crate::verify_id_token(id_token, &keys, &expect)
    }
}

/// JavaScript's `encodeURIComponent`, which `oidc-rp.mjs` applies before HTTP Basic (RFC 6749
/// §2.3.1 asks for form-encoding first; the provider decodes either).
fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    /// A site serves sign-in from a multi-threaded runtime: every future here must be `Send`.
    #[allow(dead_code)]
    fn futures_are_send(rp: &super::Rp, f: &super::Finish<'_>) {
        fn is_send<T: Send>(_: &T) {}
        is_send(&rp.discover("x"));
        is_send(&rp.begin("x", "c", "r", "openid", &[]));
        is_send(&rp.finish(f));
    }

    #[test]
    fn encode_uri_component_matches_javascript() {
        assert_eq!(
            super::encode_uri_component("a b+c/d:é~*'()!"),
            "a%20b%2Bc%2Fd%3A%C3%A9~*'()!"
        );
    }
}
