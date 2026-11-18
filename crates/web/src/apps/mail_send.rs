//! Sending webmail (RS-33): `/mail/compose` (form → preview/confirm), `/mail/send`, and the JSON
//! `/api/mail/preview` and `/api/mail/send`, byte-identical to the reference's `mailCompose`,
//! `mailSend`, `apiMailPreview` and `apiMailSend` except where noted.
//!
//! A message to someone with a key is encrypted here to that key before it's handed to the
//! relay (as in the reference, the server sees the plaintext in passing; nothing is stored).
//! The key comes from the member's own record for a crew address, else from the recipient
//! domain's WKD. Crew mail without a key is refused. Unencrypted Markdown mail also gets a
//! styled HTML part (`render_markdown` + `email_html`, the reference's renderer, ported with
//! JavaScript's regex semantics and checked against `/md.mjs` under node).
//!
//! **Differences, on purpose:**
//! - **One relay.** The reference sent `@n3xu5.art` through Resend and `*.n3xu5.art` through
//!   Brevo once `BREVO_ACTIVE`; n3xu5d has the one `[mail]` relay. Members send as
//!   `<handle>@<that relay's from domain>` (the reference: `@n3xu5.art`), with their real
//!   address as Reply-To and named in the display name, exactly as the reference does.
//! - **WKD only to public addresses.** On Cloudflare a lookup couldn't reach anything private;
//!   on the VPS a member-chosen domain could aim at the internal network. So the domain must
//!   be a dotted DNS name (no IP literal, no port), fetched over HTTPS with `crate::net`'s
//!   client, which resolves it itself and connects only to public addresses (a name pointed
//!   at `127.0.0.1` or the tailnet gets nothing). Test mode makes no lookups, as the
//!   reference's harness blocks every outbound fetch.

use std::sync::LazyLock;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use n3xu5_pgp::{Cert, Format, Payload};
use regex::{Captures, Regex};
use serde_json::Value;
use sha1::{Digest, Sha1};
use sqlx::SqlitePool;

use super::admin::{text, truthy};
use super::rows::json_str;
use super::{App, esc};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::mailer::{Attachment, Message};
use crate::ratelimit::Bucket;
use crate::session::Session;
use crate::state::AppState;
use crate::util::json;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/mail/preview", post(api_preview))
        .route("/api/mail/send", post(api_send))
}

// ── who sends, and to which key ─────────────────────────────────────────────────────────

pub struct Identity {
    pub from: String,
    pub from_name: String,
    pub reply_to: Option<String>,
}

/// `senderIdentity`: members with an address on file send as `<handle>@<sending domain>`.
pub async fn sender_identity(
    state: &AppState,
    db: &SqlitePool,
    sess: &Session,
    site_domain: &str,
) -> Result<Option<Identity>, AppError> {
    let row: Option<String> =
        sqlx::query_scalar("SELECT address FROM crew_emails WHERE user_id = ? LIMIT 1")
            .bind(sess.user_id.0)
            .fetch_optional(db)
            .await?;
    // Every member has an address: their handle at the IdP's email domain.
    let real = row.or_else(|| {
        crate::mail_bridge::email_domain(state).map(|d| format!("{}@{d}", sess.handle))
    });
    let Some(real) = real else { return Ok(None) };
    let sending = state
        .0
        .mailer
        .sending_domain()
        .unwrap_or(site_domain)
        .to_ascii_lowercase();
    let real_domain = real
        .split_once('@')
        .map(|(_, d)| d.to_ascii_lowercase())
        .unwrap_or_default();
    let from = format!("{}@{sending}", sess.handle);
    let from_name = if !real_domain.is_empty() && real_domain != sending {
        format!("{} · {real_domain}", sess.handle)
    } else {
        sess.handle.clone()
    };
    let reply_to = (from != real).then_some(real);
    Ok(Some(Identity {
        from,
        from_name,
        reply_to,
    }))
}

/// `wkdHash`: z-base-32 of SHA-1 of the lower-cased local part.
fn wkd_hash(localpart: &str) -> String {
    const ZB: &[u8] = b"ybndrfg8ejkmcpqxot1uwisza345h769";
    let d = Sha1::digest(localpart.to_lowercase().as_bytes());
    let (mut bits, mut val, mut out) = (0u32, 0u32, String::new());
    for b in d {
        val = (val << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            out.push(ZB[((val >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
        val &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(ZB[((val << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// A dotted DNS name: no IP literal, no port, nothing that could aim at the internal network.
fn public_dns_name(d: &str) -> bool {
    let labels: Vec<&str> = d.split('.').collect();
    d.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            (1..=63).contains(&l.len())
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !l.starts_with('-')
                && !l.ends_with('-')
        })
        && labels
            .last()
            .is_some_and(|tld| tld.bytes().any(|b| b.is_ascii_alphabetic()))
}

/// A WKD response body is read with a cap (audit 2026-11-11 §3.6): a real key is a few KiB,
/// so anything near a mebibyte isn't one, and the lookup fetches from a domain the member
/// chose.
const WKD_MAX: usize = 1 << 20;

/// A body read chunk by chunk: `Some(Ok(bytes))` per chunk, `Some(Err(_))` on failure, `None`
/// at the end. [`WkdBody`] wraps `reqwest`'s `Response::chunk()`; tests feed anything.
trait WkdChunks {
    async fn next_chunk(&mut self) -> Option<Result<Bytes, ()>>;
}

struct WkdBody<'a>(&'a mut reqwest::Response);

impl WkdChunks for WkdBody<'_> {
    async fn next_chunk(&mut self) -> Option<Result<Bytes, ()>> {
        match self.0.chunk().await {
            Ok(Some(b)) => Some(Ok(b)),
            Ok(None) => None,
            Err(_) => Some(Err(())),
        }
    }
}

/// Reads the body capped at `max` bytes. Over the cap, or on any chunk error, it's `None`:
/// the lookup fails like any other (audit 2026-11-11 §3.6).
async fn wkd_capped(mut src: impl WkdChunks, max: usize) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    loop {
        match src.next_chunk().await {
            Some(Ok(chunk)) => {
                if buf.len().saturating_add(chunk.len()) > max {
                    return None;
                }
                buf.extend_from_slice(&chunk);
            }
            Some(Err(())) => return None,
            None => return Some(buf),
        }
    }
}

/// The `to` field is exactly one address: no separators or whitespace, one `@` with text on
/// both sides (audit 2026-11-11 §3.7). Anything else would hand the relay more than one
/// recipient, or a display-name form, or an empty side.
fn one_address(v: &str) -> bool {
    !v.is_empty()
        && !v.chars().any(char::is_whitespace)
        && !v.contains([',', ';', '<', '>'])
        && v.matches('@').count() == 1
        && !v.starts_with('@')
        && !v.ends_with('@')
}

/// The subject becomes a header, so it's bounded (audit 2026-11-11 §3.7).
const SUBJECT_MAX: usize = 300;

fn subject_too_long(subject: &str) -> bool {
    subject.chars().count() > SUBJECT_MAX
}

/// `resolveRecipientKey`: (the keys to encrypt to, is this a crew address).
async fn recipient_keys(
    state: &AppState,
    db: &SqlitePool,
    to: &str,
) -> Result<(Vec<Cert>, bool), AppError> {
    let member = crate::mail_bridge::resolve(state, db, to).await?;
    let now = crate::idp::now_secs() as i64;
    let is_crew = member.is_some();
    if let Some((_, pgp, data, _)) = &member {
        let keys: Vec<Cert> = [pgp.as_deref(), data.as_deref()]
            .into_iter()
            .flatten()
            .filter(|a| !a.is_empty())
            .filter_map(|a| Cert::from_armored(a).ok())
            .filter(|c| c.can_encrypt(now))
            .collect();
        if !keys.is_empty() {
            return Ok((keys, true));
        }
    }
    let Some((local, domain)) = to
        .split_once('@')
        .filter(|(l, d)| !l.is_empty() && !d.is_empty())
    else {
        return Ok((Vec::new(), is_crew));
    };
    if state.0.config.test_mode || !public_dns_name(domain) {
        return Ok((Vec::new(), is_crew));
    }
    let url = format!(
        "https://{domain}/.well-known/openpgpkey/hu/{}?l={}",
        wkd_hash(local),
        super::encode_uri_component(local)
    );
    let fetched = async {
        let client = crate::net::public_client(std::time::Duration::from_secs(10)).ok()?;
        let mut res = client.get(url).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        let bytes = wkd_capped(WkdBody(&mut res), WKD_MAX).await?;
        Cert::from_bytes(&bytes).ok()
    }
    .await;
    Ok((fetched.into_iter().collect(), is_crew))
}

fn encrypt(keys: &[Cert], text: &str) -> Result<String, String> {
    let refs: Vec<&Cert> = keys.iter().collect();
    let now = crate::idp::now_secs() as i64;
    let bytes = n3xu5_pgp::encrypt(&refs, Payload::Text(text), Format::Armored, now)
        .map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

// ── Markdown for email (the reference's `renderMarkdown`, served to browsers as /md.mjs) ──

/// JavaScript's `\s` as a character class body.
const JS_WS: &str =
    "\\t\\n\\x0B\\x0C\\r \\u00A0\\u1680\\u2000-\\u200A\\u2028\\u2029\\u202F\\u205F\\u3000\\uFEFF";

fn re(p: &str) -> Regex {
    Regex::new(
        &p.replace("\\S", &format!("[^{JS_WS}]"))
            .replace("\\s", &format!("[{JS_WS}]"))
            .replace("\\d", "[0-9]")
            .replace("\\w", "[A-Za-z0-9_]")
            .replace("(.+)", "([^\\n\\r\\u2028\\u2029]+)"),
    )
    .expect("static regex")
}

static CODE: LazyLock<Regex> = LazyLock::new(|| re(r"`([^`\n]+)`"));
static LINK: LazyLock<Regex> =
    LazyLock::new(|| re(r#"\[([^\]\n]+)\]\((https?://[^\s)"<>]+|mailto:[^\s)"<>]+)\)"#));
static STRONG: LazyLock<Regex> = LazyLock::new(|| re(r"\*\*([^*\n]+)\*\*"));
static EM_STAR: LazyLock<Regex> = LazyLock::new(|| re(r"(^|[^*])\*([^*\n]+)\*"));
static EM_UNDER: LazyLock<Regex> = LazyLock::new(|| re(r"(^|[^A-Za-z0-9_])_([^_\n]+)_"));
static ANCHOR: LazyLock<Regex> = LazyLock::new(|| re(r"<a [^>]*>[\s\S]*?</a>"));
static BARE_URL: LazyLock<Regex> = LazyLock::new(|| re(r"(^|[\s(>])(https?://[^\s<]+)"));
static URL_TAIL: LazyLock<Regex> = LazyLock::new(|| re(r#"(?:[.,;:!?)]|&quot;|&#39;)+$"#));
static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("\u{0}([0-9]+)\u{0}").expect("static regex"));
static LIST: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*([-*]|\d+\.)\s+"));
static OL: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*\d+\."));
static HR: LazyLock<Regex> = LazyLock::new(|| re(r"^(-{3,}|\*{3,}|_{3,})\s*$"));
static HEADING: LazyLock<Regex> = LazyLock::new(|| re(r"^(#{1,3})\s+(.+)$"));
static QUOTE: LazyLock<Regex> = LazyLock::new(|| re(r"^>\s?"));
static PARA_STOP: LazyLock<Regex> = LazyLock::new(|| re(r"^(```|#{1,3}\s|>\s?)"));

/// `s.replace(re, repl)` for a pattern that ends in a negative lookahead, which `regex`
/// lacks: a match followed by a char in `forbid` is rejected, and the search resumes one
/// character later, as a backtracking engine would.
fn replace_unless_followed(
    re: &Regex,
    s: &str,
    forbid: impl Fn(char) -> bool,
    repl: impl Fn(&Captures<'_>) -> String,
) -> String {
    let mut out = String::new();
    let (mut copied, mut at) = (0, 0);
    while at <= s.len() {
        let Some(c) = re.captures_at(s, at) else {
            break;
        };
        let m = c.get(0).expect("whole match");
        if s[m.end()..].chars().next().is_some_and(&forbid) {
            at = m.start() + s[m.start()..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        out.push_str(&s[copied..m.start()]);
        out.push_str(&repl(&c));
        copied = m.end();
        at = if m.end() > m.start() {
            m.end()
        } else {
            m.end() + 1
        };
    }
    out.push_str(&s[copied..]);
    out
}

fn inline(t: &str) -> String {
    let mut codes: Vec<String> = Vec::new();
    let escaped = esc(t);
    let s = CODE.replace_all(&escaped, |c: &Captures<'_>| {
        codes.push(c[1].to_string());
        format!("\u{0}{}\u{0}", codes.len() - 1)
    });
    let s = LINK.replace_all(&s, "<a href=\"$2\" rel=\"noopener noreferrer\">$1</a>");
    let s = STRONG.replace_all(&s, "<strong>$1</strong>");
    let s = replace_unless_followed(
        &EM_STAR,
        &s,
        |c| c == '*',
        |c| format!("{}<em>{}</em>", &c[1], &c[2]),
    );
    let s = replace_unless_followed(
        &EM_UNDER,
        &s,
        |c| c.is_ascii_alphanumeric() || c == '_',
        |c| format!("{}<em>{}</em>", &c[1], &c[2]),
    );
    // Bare URLs, outside the links already made.
    let mut out = String::new();
    let mut last = 0;
    let bare = |seg: &str| {
        BARE_URL
            .replace_all(seg, |c: &Captures<'_>| {
                let u = &c[2];
                let x = URL_TAIL.replace(u, "");
                format!(
                    "{}<a href=\"{x}\" rel=\"noopener noreferrer\">{x}</a>{}",
                    &c[1],
                    &u[x.len()..]
                )
            })
            .into_owned()
    };
    for m in ANCHOR.find_iter(&s) {
        out.push_str(&bare(&s[last..m.start()]));
        out.push_str(m.as_str());
        last = m.end();
    }
    out.push_str(&bare(&s[last..]));
    PLACEHOLDER
        .replace_all(&out, |c: &Captures<'_>| {
            let n: usize = c[1].parse().unwrap_or(usize::MAX);
            format!(
                "<code>{}</code>",
                codes.get(n).map_or("undefined", String::as_str)
            )
        })
        .into_owned()
}

fn js_trim_empty(s: &str) -> bool {
    s.chars().all(|c| {
        matches!(
            c,
            '\t' | '\n'
                | '\u{0B}'
                | '\u{0C}'
                | '\r'
                | ' '
                | '\u{A0}'
                | '\u{1680}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
        ) || ('\u{2000}'..='\u{200A}').contains(&c)
    })
}

/// How deep quotes may nest before the rest is shown as plain text. The renderer calls itself
/// once per level, and a body is up to 21 MiB: without a limit, a body of nothing but `>` ran the
/// stack out and took the whole server with it (audit 2026-11-11). Real mail threads don't get
/// near this.
const MAX_QUOTE_DEPTH: usize = 32;

/// The reference's email `renderMarkdown`.
pub fn render_markdown(src: &str) -> String {
    render_markdown_at(src, 0)
}

fn render_markdown_at(src: &str, depth: usize) -> String {
    let src = src.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = src.split('\n').collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let ln = lines[i];
        if ln.starts_with("```") {
            let mut buf = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].starts_with("```") {
                buf.push(lines[i]);
                i += 1;
            }
            i += 1;
            out.push(format!("<pre>{}</pre>", esc(&buf.join("\n"))));
        } else if js_trim_empty(ln) {
            i += 1;
        } else if let Some(m) = HEADING.captures(ln) {
            let n = m[1].len();
            out.push(format!("<h{n}>{}</h{n}>", inline(&m[2])));
            i += 1;
        } else if HR.is_match(ln) {
            out.push("<hr>".into());
            i += 1;
        } else if QUOTE.is_match(ln) {
            let mut buf = Vec::new();
            while i < lines.len() && QUOTE.is_match(lines[i]) {
                buf.push(QUOTE.replace(lines[i], "").into_owned());
                i += 1;
            }
            let inner = buf.join("\n");
            out.push(format!(
                "<blockquote>{}</blockquote>",
                if depth < MAX_QUOTE_DEPTH {
                    render_markdown_at(&inner, depth + 1)
                } else {
                    format!("<p>{}</p>", esc(&inner))
                }
            ));
        } else if LIST.is_match(ln) {
            let tag = if OL.is_match(ln) { "ol" } else { "ul" };
            let mut items = Vec::new();
            while i < lines.len() && LIST.is_match(lines[i]) {
                items.push(format!("<li>{}</li>", inline(&LIST.replace(lines[i], ""))));
                i += 1;
            }
            out.push(format!("<{tag}>{}</{tag}>", items.concat()));
        } else {
            let mut buf = vec![ln];
            i += 1;
            while i < lines.len()
                && !js_trim_empty(lines[i])
                && !PARA_STOP.is_match(lines[i])
                && !LIST.is_match(lines[i])
                && !HR.is_match(lines[i])
            {
                buf.push(lines[i]);
                i += 1;
            }
            out.push(format!(
                "<p>{}</p>",
                buf.iter()
                    .map(|l| inline(l))
                    .collect::<Vec<_>>()
                    .join("<br>")
            ));
        }
    }
    out.join("\n")
}

static BLOCK_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("<(h[123]|p|blockquote|pre|code|ul|ol|hr)>").expect("static regex")
});

/// `emailHtml`: inline styles (mail clients drop `<style>`), on `render_markdown` output only.
pub fn email_html(rendered: &str) -> String {
    let body = BLOCK_TAG.replace_all(rendered, |c: &Captures<'_>| {
        match &c[1] {
            "h1" => "<h1 style=\"font-size:22px;margin:0 0 12px;color:#2a1b4a\">",
            "h2" => "<h2 style=\"font-size:18px;margin:18px 0 8px;color:#2a1b4a\">",
            "h3" => "<h3 style=\"font-size:15px;margin:14px 0 6px;color:#2a1b4a\">",
            "p" => "<p style=\"margin:0 0 12px\">",
            "blockquote" => "<blockquote style=\"margin:0 0 12px;padding:2px 14px;border-left:3px solid #a855f7;color:#5b5370\">",
            "pre" => "<pre style=\"margin:0 0 12px;padding:10px 12px;background:#f1eef7;border-radius:4px;font:13px/1.45 Menlo,Consolas,monospace;white-space:pre-wrap\">",
            "code" => "<code style=\"background:#f1eef7;padding:1px 4px;border-radius:3px;font:13px Menlo,Consolas,monospace\">",
            "ul" => "<ul style=\"margin:0 0 12px;padding-left:22px\">",
            "ol" => "<ol style=\"margin:0 0 12px;padding-left:22px\">",
            _ => "<hr style=\"border:0;border-top:1px solid #ddd6ea;margin:16px 0\">",
        }
        .to_string()
    });
    let body = body.replace("<a href=", "<a style=\"color:#7e22ce\" href=");
    format!(
        "<!doctype html><html><body style=\"margin:0;padding:0;background:#f6f4fa\"><div style=\"max-width:620px;margin:0 auto;padding:24px 22px;background:#ffffff;color:#1d1a26;font:15px/1.6 -apple-system,Segoe UI,Roboto,Helvetica,Arial,sans-serif\">{body}</div></body></html>"
    )
}

// ── the pages ───────────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Fields {
    to: Option<String>,
    subject: Option<String>,
    body: Option<String>,
    fmt: Option<String>,
    /// The stash holding this message's attachments between preview and send.
    att: Option<String>,
    /// Files that came with this request (multipart compose only).
    files: Vec<Attachment>,
}

// ── attachments ─────────────────────────────────────────

/// All of one message's attachments, before encryption. Resend takes 40 MB with base64 included.
pub const MAX_ATTACHMENTS: usize = 20 * 1024 * 1024;

type Stash = std::collections::HashMap<String, (i64, i64, Vec<Attachment>)>;

/// Attachments between the preview and the send, in memory for an hour, for their owner only. A
/// restart forgets them, and the send then asks to start again.
static STASH: LazyLock<std::sync::Mutex<Stash>> = LazyLock::new(Default::default);

/// Pending previews one member may hold (a second compose tab is fine, a hundred aren't).
const STASH_PER_MEMBER: usize = 2;
/// Everything waiting in memory, for all members together. Past it the oldest previews go, and
/// their senders are asked to start again; before this, repeated previews could fill the RAM.
const STASH_TOTAL: usize = 256 * 1024 * 1024;

fn stash_put(user_id: i64, files: Vec<Attachment>) -> String {
    let now = crate::idp::now_secs() as i64;
    let token = crate::idp::new_token();
    let mut stash = STASH.lock().unwrap_or_else(|p| p.into_inner());
    stash.retain(|_, (_, expires, _)| *expires > now);
    stash_make_room(
        &mut stash,
        user_id,
        files.iter().map(|f| f.bytes.len()).sum(),
    );
    stash.insert(token.clone(), (user_id, now + 3600, files));
    token
}

/// Drops the oldest entries until `user_id` holds fewer than `STASH_PER_MEMBER` and `incoming`
/// more bytes fit under `STASH_TOTAL`.
fn stash_make_room(stash: &mut Stash, user_id: i64, incoming: usize) {
    let oldest = |stash: &Stash, only: Option<i64>| {
        stash
            .iter()
            .filter(|(_, (owner, _, _))| only.is_none_or(|u| *owner == u))
            .min_by_key(|(_, (_, expires, _))| *expires)
            .map(|(token, _)| token.clone())
    };
    while stash
        .values()
        .filter(|(owner, _, _)| *owner == user_id)
        .count()
        >= STASH_PER_MEMBER
    {
        let Some(token) = oldest(stash, Some(user_id)) else {
            break;
        };
        stash.remove(&token);
    }
    let held = |stash: &Stash| -> usize {
        stash
            .values()
            .flat_map(|(_, _, files)| files.iter().map(|f| f.bytes.len()))
            .sum()
    };
    while held(stash).saturating_add(incoming) > STASH_TOTAL {
        let Some(token) = oldest(stash, None) else {
            break;
        };
        stash.remove(&token);
    }
}

fn stash_get(user_id: i64, token: &str) -> Option<Vec<Attachment>> {
    let now = crate::idp::now_secs() as i64;
    let stash = STASH.lock().unwrap_or_else(|p| p.into_inner());
    stash
        .get(token)
        .filter(|(owner, expires, _)| *owner == user_id && *expires > now)
        .map(|(_, _, files)| files.clone())
}

fn stash_drop(token: &str) {
    STASH
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(token);
}

/// A file name as the recipient will see it: no path, no control characters, no quotes.
fn clean_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '"')
        .take(200)
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "attachment".to_string()
    } else {
        cleaned
    }
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from > hay.len() {
        return None;
    }
    hay[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|i| i + from)
}

/// `multipart/form-data`: the text fields, and the files that were chosen (an empty file input
/// sends a part with no filename, which is skipped). `None` if it can't be read.
type Parts = (Vec<(String, String)>, Vec<Attachment>);

fn multipart(body: &[u8], boundary: &str) -> Option<Parts> {
    let delimiter = format!("--{boundary}").into_bytes();
    let mut fields = Vec::new();
    let mut files = Vec::new();
    let mut at = find(body, &delimiter, 0)? + delimiter.len();
    loop {
        if body.get(at..at + 2) == Some(b"--") {
            return Some((fields, files));
        }
        at += 2; // CRLF after the delimiter
        let head_end = find(body, b"\r\n\r\n", at)?;
        let head = std::str::from_utf8(&body[at..head_end]).ok()?;
        let next = find(
            body,
            &[b"\r\n", delimiter.as_slice()].concat(),
            head_end + 4,
        )?;
        let content = &body[head_end + 4..next];
        let disposition = head
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("content-disposition:"))?;
        let param = |key: &str| {
            let pat = format!("{key}=\"");
            let i = disposition.find(&pat)? + pat.len();
            let j = disposition[i..].find('"')? + i;
            Some(disposition[i..j].to_string())
        };
        let name = param("name")?;
        match param("filename") {
            Some(filename) if !filename.is_empty() => files.push(Attachment {
                filename: clean_filename(&filename),
                bytes: content.to_vec(),
            }),
            Some(_) => {}
            None => fields.push((name, String::from_utf8_lossy(content).into_owned())),
        }
        at = next + 2 + delimiter.len();
    }
}

/// The compose form, posted either way.
fn parse_form(headers: &HeaderMap, body: &[u8]) -> Fields {
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let boundary = ct
        .to_ascii_lowercase()
        .starts_with("multipart/form-data")
        .then(|| ct.split("boundary=").nth(1))
        .flatten()
        .map(|b| b.trim_matches('"').to_string());
    let Some(boundary) = boundary else {
        return form_fields(body);
    };
    let Some((pairs, files)) = multipart(body, &boundary) else {
        return Fields::default();
    };
    let encoded: String = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish();
    let mut f = form_fields(encoded.as_bytes());
    f.files = files;
    f
}

fn s(v: &Option<String>) -> &str {
    v.as_deref().unwrap_or("")
}

fn compose_form(f: &Fields, note: &str, sess: &Session) -> Response {
    let checked = matches!(f.fmt.as_deref(), None | Some("md"));
    let body = format!(
        "<h1>compose</h1>
{note}
<form method=\"post\" action=\"/mail/compose\" enctype=\"multipart/form-data\">
  <label for=\"c-to\">to</label><input id=\"c-to\" name=\"to\" type=\"email\" value=\"{to}\" required autocomplete=\"off\">
  <label for=\"c-subject\">subject</label><input id=\"c-subject\" name=\"subject\" value=\"{subject}\">
  <label for=\"c-body\">message</label><textarea id=\"c-body\" class=\"compose\" name=\"body\" required>{text}</textarea>
  <label class=\"chk\"><input type=\"checkbox\" name=\"fmt\" value=\"md\"{chk}> format with Markdown</label>
  <label for=\"c-files\">attach files (up to 20 MB in all, encrypted too when the message is)</label><input id=\"c-files\" name=\"attach\" type=\"file\" multiple>
  <p class=\"hint\">**bold** *italic* `code` [link](https://…) · # headings · - lists · &gt; quotes. Unencrypted mail goes out as styled HTML plus the plain text; encrypted mail carries your Markdown inside the PGP message (plain text in gpg; rendered in n3xu5 webmail).</p>
  <input type=\"submit\" value=\"preview →\"></form>
<p class=\"hint\"><a href=\"/mail\">← inbox</a> · encrypted to the recipient if they have a PGP key.</p>",
        to = esc(s(&f.to)),
        subject = esc(s(&f.subject)),
        text = esc(s(&f.body)),
        chk = if checked { " checked" } else { "" },
    );
    super::doc("compose", &body, StatusCode::OK, Some(sess), "")
}

fn form_fields(body: &[u8]) -> Fields {
    let mut f = Fields::default();
    for (k, v) in crate::util::form_pairs(body) {
        let slot = match k.as_str() {
            "to" => &mut f.to,
            "subject" => &mut f.subject,
            "body" => &mut f.body,
            "fmt" => &mut f.fmt,
            "att" => &mut f.att,
            _ => continue,
        };
        *slot = Some(v); // formData → object: the last value wins
    }
    // A pasted or autofilled address often carries a space at either end; it's still one address.
    f.to = f.to.map(|t| t.trim().to_string());
    f
}

fn err_note(m: &str) -> String {
    format!("<p class=\"err\">{m}</p>")
}

pub async fn web(
    state: &AppState,
    app: &App,
    sess: &Session,
    uri: &axum::http::Uri,
    method: &Method,
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<Response, AppError> {
    let db = state.db().await;
    let site = app.site.domain();
    if uri.path() == "/mail/send" {
        return send(state, &db, sess, site, method, headers, body).await;
    }
    if method == Method::GET {
        let q: Vec<(String, String)> = crate::util::query_pairs(uri);
        let get = |k: &str| {
            q.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        let f = Fields {
            to: Some(get("to")),
            subject: Some(get("subject")),
            ..Fields::default()
        };
        let note = match too_new(state, sess).await {
            Some(why) => err_note(&esc(&why)),
            None => String::new(),
        };
        return Ok(compose_form(&f, &note, sess));
    }
    if !origin_ok(headers) {
        return Ok(super::doc(
            "compose",
            "<p class=\"err\">bad origin</p>",
            StatusCode::FORBIDDEN,
            Some(sess),
            "",
        ));
    }
    let mut f = parse_form(headers, body);
    if s(&f.to).is_empty() || s(&f.body).is_empty() {
        return Ok(compose_form(&f, &err_note("to and message required"), sess));
    }
    if !one_address(s(&f.to)) {
        return Ok(compose_form(&f, &err_note("one address, please"), sess));
    }
    if subject_too_long(s(&f.subject)) {
        return Ok(compose_form(
            &f,
            &err_note("that subject is too long (300 characters at most)"),
            sess,
        ));
    }
    let total: usize = f.files.iter().map(|a| a.bytes.len()).sum();
    if total > MAX_ATTACHMENTS {
        return Ok(compose_form(
            &f,
            &err_note("attachments: up to 20 MB in all"),
            sess,
        ));
    }
    if !f.files.is_empty() {
        f.att = Some(stash_put(sess.user_id.0, std::mem::take(&mut f.files)));
    }
    let attached = match f.att.as_deref() {
        Some(t) => stash_get(sess.user_id.0, t).unwrap_or_default(),
        None => Vec::new(),
    };
    if let Some(why) = too_new(state, sess).await {
        return Ok(compose_form(&f, &err_note(&esc(&why)), sess));
    }
    let Some(identity) = sender_identity(state, &db, sess, site).await? else {
        return Ok(compose_form(
            &f,
            &err_note("you have no sending address on file (ask admin)"),
            sess,
        ));
    };
    let (keys, is_crew) = recipient_keys(state, &db, &s(&f.to).to_lowercase()).await?;
    if is_crew && keys.is_empty() {
        return Ok(compose_form(
            &f,
            &err_note("recipient is crew but has no key — blocked (crew mail must be encrypted)"),
            sess,
        ));
    }
    let has_key = !keys.is_empty();
    let status = if has_key {
        "<p class=\"ok\">✔ recipient key found — this will be sent PGP-encrypted.</p>"
    } else {
        "<p class=\"err\">⚠ no PGP key for this recipient — this will be sent <strong>unencrypted</strong>.</p>"
    };
    let from_line = match &identity.reply_to {
        Some(r) => format!(
            "{} &lt;{}&gt; <span class=\"hint\">(replies go to {})</span>",
            esc(&identity.from_name),
            esc(&identity.from),
            esc(r)
        ),
        None => esc(&identity.from),
    };
    let md = f.fmt.as_deref() == Some("md");
    let shown = if md {
        format!(
            "<p class=\"hint\">preview{}:</p><div class=\"md-preview\" style=\"background:#f6f4fa;color-scheme:light\">{}</div>",
            if has_key {
                " (the recipient sees this only in a Markdown-aware reader; gpg shows the source)"
            } else {
                ""
            },
            email_html(&render_markdown(s(&f.body)))
        )
    } else {
        format!(
            "<div class=\"panel\">{}</div>",
            esc(s(&f.body)).replace('\n', "<br>")
        )
    };
    let subject = s(&f.subject);
    let hidden = format!(
        "  <input type=\"hidden\" name=\"fmt\" value=\"{}\">
  <input type=\"hidden\" name=\"to\" value=\"{}\">
  <input type=\"hidden\" name=\"subject\" value=\"{}\">
  <input type=\"hidden\" name=\"body\" value=\"{}\">{}",
        if md { "md" } else { "" },
        esc(s(&f.to)),
        esc(subject),
        esc(s(&f.body)),
        f.att.as_deref().map_or(String::new(), |t| format!(
            "\n  <input type=\"hidden\" name=\"att\" value=\"{}\">",
            esc(t)
        ))
    );
    let shown = if attached.is_empty() {
        shown
    } else {
        let list: Vec<String> = attached
            .iter()
            .map(|a| format!("{} ({} KB)", esc(&a.filename), a.bytes.len().div_ceil(1024)))
            .collect();
        format!(
            "{shown}\n<p><strong>attached</strong> {}{}</p>",
            list.join(", "),
            if has_key {
                ", each encrypted to the recipient"
            } else {
                ""
            }
        )
    };
    let page = format!(
        "<h1>send this?</h1>
{status}
<div class=\"panel\"><strong>from</strong> {from_line}<br><strong>to</strong> {to}<br>
<strong>subject</strong> {subj}</div>
{shown}
<form method=\"post\" action=\"/mail/send\">
{hidden}
  <input type=\"submit\" value=\"{submit}\"></form>
<form method=\"post\" action=\"/mail/compose\" class=\"bare\">
{hidden}
  <p class=\"hint\">changed your mind? <a href=\"/mail/compose?to={to_q}&amp;subject={subj_q}\">start the message over</a> or <a href=\"/mail\">go back to the inbox</a> (this draft is not saved).</p></form>",
        to = esc(s(&f.to)),
        subj = esc(if subject.is_empty() { "(none)" } else { subject }),
        submit = if has_key { "encrypt &amp; send →" } else { "send unencrypted →" },
        to_q = super::encode_uri_component(s(&f.to)),
        subj_q = super::encode_uri_component(subject),
    );
    Ok(super::doc(
        "compose — preview",
        &page,
        StatusCode::OK,
        Some(sess),
        "",
    ))
}

async fn send(
    state: &AppState,
    db: &SqlitePool,
    sess: &Session,
    site: &str,
    method: &Method,
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<Response, AppError> {
    if method != Method::POST {
        return Ok(super::redirect("/mail/compose"));
    }
    if !origin_ok(headers) {
        return Ok(super::doc(
            "compose",
            "<p class=\"err\">bad origin</p>",
            StatusCode::FORBIDDEN,
            Some(sess),
            "",
        ));
    }
    let f = form_fields(body);
    let attachments = match f.att.as_deref() {
        Some(t) => match stash_get(sess.user_id.0, t) {
            Some(files) => files,
            None => {
                return Ok(compose_form(
                    &f,
                    &err_note("the attachments were too old to send: add them again"),
                    sess,
                ));
            }
        },
        None => Vec::new(),
    };
    let identity = sender_identity(state, db, sess, site).await?;
    let (Some(identity), false, false) = (identity, s(&f.to).is_empty(), s(&f.body).is_empty())
    else {
        return Ok(compose_form(&f, &err_note("missing fields"), sess));
    };
    if !one_address(s(&f.to)) {
        return Ok(compose_form(&f, &err_note("one address, please"), sess));
    }
    if subject_too_long(s(&f.subject)) {
        return Ok(compose_form(
            &f,
            &err_note("that subject is too long (300 characters at most)"),
            sess,
        ));
    }
    let to = s(&f.to);
    let (keys, is_crew) = recipient_keys(state, db, &to.to_lowercase()).await?;
    if is_crew && keys.is_empty() {
        return Ok(compose_form(
            &f,
            &err_note("recipient is crew but has no key — blocked"),
            sess,
        ));
    }
    let text = if keys.is_empty() {
        s(&f.body).to_string()
    } else {
        match encrypt(&keys, s(&f.body)) {
            Ok(ct) => ct,
            Err(e) => {
                return Ok(compose_form(
                    &f,
                    &err_note(&format!("encryption failed: {}", esc(&e))),
                    sess,
                ));
            }
        }
    };
    let attachments = if keys.is_empty() {
        attachments
    } else {
        let refs: Vec<&Cert> = keys.iter().collect();
        let now = crate::idp::now_secs() as i64;
        let mut sealed = Vec::new();
        for a in attachments {
            match n3xu5_pgp::encrypt(&refs, Payload::Binary(&a.bytes), Format::Binary, now) {
                Ok(bytes) => sealed.push(Attachment {
                    filename: format!("{}.pgp", a.filename),
                    bytes,
                }),
                Err(e) => {
                    return Ok(compose_form(
                        &f,
                        &err_note(&format!("encryption failed: {}", esc(&e.to_string()))),
                        sess,
                    ));
                }
            }
        }
        sealed
    };
    let html = (keys.is_empty() && f.fmt.as_deref() == Some("md"))
        .then(|| email_html(&render_markdown(s(&f.body))));
    let subject = if s(&f.subject).is_empty() {
        "(no subject)"
    } else {
        s(&f.subject)
    };
    if let Err(e) = relay(state, sess, &identity, to, subject, text, html, attachments).await {
        return Ok(compose_form(&f, &err_note(&esc(&e)), sess));
    }
    if let Some(t) = f.att.as_deref() {
        stash_drop(t);
    }
    Ok(super::doc(
        "sent",
        &format!(
            "<h1>sent ✓</h1><p class=\"ok\" role=\"status\">{}delivered to {}.</p>
<p><a href=\"/mail/compose\">compose another</a> · <a href=\"/mail\">inbox</a></p>",
            if keys.is_empty() {
                ""
            } else {
                "encrypted and "
            },
            esc(to)
        ),
        StatusCode::OK,
        Some(sess),
        "",
    ))
}

/// A member's first hours: `Some(message)` while the account is younger than `SEND_MIN_AGE`
/// (crew and admins are exempt; 0 turns the wait off). Says when sending opens, nothing more.
async fn too_new(state: &AppState, sess: &Session) -> Option<String> {
    let min_age = state.0.rate_limits.send_min_age;
    if min_age == 0 || sess.role != n3xu5_core::Role::User {
        return None;
    }
    let created: i64 = sqlx::query_scalar("SELECT created_at FROM users WHERE id = ?")
        .bind(sess.user_id.0)
        .fetch_optional(&state.db().await)
        .await
        .ok()
        .flatten()?;
    let wait = created
        .saturating_add(i64::try_from(min_age).unwrap_or(i64::MAX))
        .saturating_sub(crate::idp::now_secs() as i64);
    if wait <= 0 {
        return None;
    }
    let when = if wait >= 3600 {
        let h = (wait + 3599) / 3600;
        format!("{h} hour{}", if h == 1 { "" } else { "s" })
    } else {
        let m = (wait + 59) / 60;
        format!("{m} minute{}", if m == 1 { "" } else { "s" })
    };
    Some(format!(
        "new accounts can't send mail at first: you'll be able to in about {when}. You can still read and receive mail"
    ))
}

/// `sendMail` through the configured relay.
#[allow(clippy::too_many_arguments)] // each is one part of the message
async fn relay(
    state: &AppState,
    sess: &Session,
    id: &Identity,
    to: &str,
    subject: &str,
    text: String,
    html: Option<String>,
    attachments: Vec<Attachment>,
) -> Result<(), String> {
    if let Some(why) = too_new(state, sess).await {
        return Err(why);
    }
    let limiters = state.limiters().await;
    if sess.role == n3xu5_core::Role::User
        && !limiters.allow(Bucket::Send, &sess.user_id.0.to_string())
    {
        return Err("you've reached today's sending limit: try again tomorrow".to_string());
    }
    // Everyone's send counts against the site cap; only admins get through once it's full.
    if !limiters.allow(Bucket::SendSite, "site") && sess.role != n3xu5_core::Role::Admin {
        return Err(
            "n3xu5 has reached its daily limit for outgoing mail: try again later today"
                .to_string(),
        );
    }
    state
        .0
        .mailer
        .send(Message {
            to: to.to_string(),
            subject: subject.to_string(),
            text,
            from: Some(id.from.clone()),
            from_name: Some(id.from_name.clone()),
            reply_to: id.reply_to.clone(),
            attachments,
            html,
        })
        .await
        .map_err(|e| match e {
            crate::mailer::MailError::Off => "no sending relay configured".to_string(),
            crate::mailer::MailError::Relay(m) => format!("relay error {m}"),
        })
}

// ── the JSON API ────────────────────────────────────────────────────────────────────────

async fn api_preview(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    if let Some(r) = super::json_only(&headers) {
        return Ok(r);
    }
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let b: serde_json::Map<String, Value> = serde_json::from_slice(&body).unwrap_or_default();
    if !truthy(b.get("to")) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "to required").into_response());
    }
    if !one_address(text(b.get("to")).trim()) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "one address, please").into_response());
    }
    let db = state.db().await;
    if let Some(why) = too_new(&state, sess).await {
        return Ok(AppError::new(StatusCode::FORBIDDEN, why).into_response());
    }
    let Some(id) = sender_identity(&state, &db, sess, app.site.domain()).await? else {
        return Ok(AppError::new(
            StatusCode::FORBIDDEN,
            "no sending address on file (ask admin)",
        )
        .into_response());
    };
    let to = text(b.get("to")).trim().to_string();
    let (keys, is_crew) = recipient_keys(&state, &db, &to.to_lowercase()).await?;
    let has_key = !keys.is_empty();
    Ok(json(
        StatusCode::OK,
        format!(
            "{{\"from\":{},\"fromName\":{},\"replyTo\":{},\"to\":{},\"hasKey\":{has_key},\"isCrew\":{is_crew},\"blocked\":{}}}",
            json_str(&id.from),
            json_str(&id.from_name),
            id.reply_to
                .as_deref()
                .map_or_else(|| "null".into(), json_str),
            super::admin::raw(b.get("to").unwrap_or(&Value::Null)),
            is_crew && !has_key
        ),
    ))
}

async fn api_send(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    if let Some(r) = super::json_only(&headers) {
        return Ok(r);
    }
    let Some(sess) = app.session.as_ref() else {
        return Ok(AppError::new(StatusCode::UNAUTHORIZED, "no session").into_response());
    };
    let b: serde_json::Map<String, Value> = serde_json::from_slice(&body).unwrap_or_default();
    if !truthy(b.get("to")) || !truthy(b.get("body")) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "to and body required").into_response());
    }
    if !one_address(text(b.get("to")).trim()) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "one address, please").into_response());
    }
    let db = state.db().await;
    let Some(id) = sender_identity(&state, &db, sess, app.site.domain()).await? else {
        return Ok(AppError::new(
            StatusCode::FORBIDDEN,
            "no sending address on file (ask admin)",
        )
        .into_response());
    };
    let to = text(b.get("to")).trim().to_string();
    let (keys, is_crew) = recipient_keys(&state, &db, &to.to_lowercase()).await?;
    if is_crew && keys.is_empty() {
        return Ok(AppError::new(
            StatusCode::CONFLICT,
            "recipient is crew but has no key — blocked (crew mail must be encrypted)",
        )
        .into_response());
    }
    let plain = text(b.get("body"));
    let body_text = if keys.is_empty() {
        plain
    } else {
        match encrypt(&keys, &plain) {
            Ok(ct) => ct,
            Err(e) => {
                return Ok(AppError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("encryption failed: {e}"),
                )
                .into_response());
            }
        }
    };
    let subject = if truthy(b.get("subject")) {
        text(b.get("subject"))
    } else {
        "(no subject)".into()
    };
    if subject_too_long(&subject) {
        return Ok(AppError::new(
            StatusCode::BAD_REQUEST,
            "that subject is too long (300 characters at most)",
        )
        .into_response());
    }
    if let Err(e) = relay(
        &state,
        sess,
        &id,
        &to,
        &subject,
        body_text,
        None,
        Vec::new(),
    )
    .await
    {
        return Ok(AppError::new(StatusCode::BAD_GATEWAY, e).into_response());
    }
    Ok(json(
        StatusCode::OK,
        format!(
            "{{\"ok\":true,\"encrypted\":{},\"to\":{}}}",
            !keys.is_empty(),
            super::admin::raw(b.get("to").unwrap_or(&Value::Null))
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_address_is_a_single_bare_address() {
        assert!(one_address("a@x.example"));
        assert!(one_address("crew@n3xu5.art"));
        assert!(!one_address(""));
        assert!(!one_address("a@x.example, b@x.example"));
        assert!(!one_address("a@x.example; b@x.example"));
        assert!(!one_address("Name <a@x.example>"));
        assert!(!one_address("a b@x.example"));
        assert!(!one_address("no-at-sign"));
        assert!(!one_address("two@x.example@y.example"));
        assert!(!one_address("@x.example"));
        assert!(!one_address("a@"));
    }

    #[test]
    fn the_subject_limit_is_counted_in_characters() {
        assert!(!subject_too_long(&"a".repeat(300)));
        assert!(subject_too_long(&"a".repeat(301)));
        // Non-ASCII counts as characters, not bytes.
        assert!(!subject_too_long(&"é".repeat(300)));
        assert!(subject_too_long(&"é".repeat(301)));
        // An astral character is one character (JS String length would say 2; ours is
        // characters either way, as RS-98's GUEST_MESSAGE_MAX port is).
        assert!(!subject_too_long(&"🦀".repeat(300)));
        assert!(subject_too_long(&"🦀".repeat(301)));
    }

    #[tokio::test]
    async fn the_wkd_reader_stops_at_the_cap_and_on_errors() {
        fn chunks(v: Vec<Result<Vec<u8>, ()>>) -> impl WkdChunks {
            struct T(std::vec::IntoIter<Result<Vec<u8>, ()>>);
            impl WkdChunks for T {
                async fn next_chunk(&mut self) -> Option<Result<Bytes, ()>> {
                    self.0.next().map(|r| r.map(Bytes::from))
                }
            }
            T(v.into_iter())
        }
        let kib = |n: usize| vec![0u8; n];
        // Exactly at the cap is fine; one byte over is not.
        assert_eq!(
            wkd_capped(chunks(vec![Ok(kib(64)), Ok(kib(WKD_MAX - 64))]), WKD_MAX)
                .await
                .unwrap()
                .len(),
            WKD_MAX
        );
        assert!(
            wkd_capped(chunks(vec![Ok(kib(64)), Ok(kib(WKD_MAX - 63))]), WKD_MAX)
                .await
                .is_none()
        );
        assert!(wkd_capped(chunks(vec![Err(())]), WKD_MAX).await.is_none());
        assert!(
            wkd_capped(chunks(vec![Ok(kib(10)), Err(()), Ok(kib(10))]), WKD_MAX)
                .await
                .is_none()
        );
        assert_eq!(
            wkd_capped(chunks(vec![]), WKD_MAX).await.unwrap(),
            Vec::<u8>::new()
        );
    }

    #[test]
    fn a_body_of_nothing_but_quote_marks_renders_instead_of_overflowing() {
        // 200,000 levels overflowed the stack before the depth limit.
        let html = render_markdown(&">".repeat(200_000));
        assert_eq!(html.matches("<blockquote>").count(), MAX_QUOTE_DEPTH + 1);
        assert_eq!(
            render_markdown("> a\n>> b"),
            render_markdown_at("> a\n>> b", 0)
        );
        assert!(render_markdown("> a\n>> b").contains("<blockquote><p>a</p>"));
    }

    #[test]
    fn the_attachment_stash_is_bounded_per_member_and_in_total() {
        let file = |n: usize| Attachment {
            filename: "f".into(),
            bytes: vec![0; n],
        };
        let mut stash = Stash::new();
        for (i, user) in [(1, 7), (2, 7), (3, 8)] {
            stash.insert(format!("t{i}"), (user, i, vec![file(10)]));
        }
        // Member 7 already holds two: the older one goes, member 8's stays.
        stash_make_room(&mut stash, 7, 10);
        let mut left: Vec<_> = stash.keys().cloned().collect();
        left.sort();
        assert_eq!(left, ["t2", "t3"]);
        // Something that only fits alone pushes out everything, oldest first.
        stash_make_room(&mut stash, 9, STASH_TOTAL - 5);
        assert!(stash.is_empty());
    }

    #[test]
    fn wkd_hash_matches_the_spec_example() {
        // draft-koch-openpgp-webkey-service: "Joe.Doe" → iy9q119eutrkn8s1mk4r39qejnbu3n5q
        assert_eq!(wkd_hash("Joe.Doe"), "iy9q119eutrkn8s1mk4r39qejnbu3n5q");
    }

    #[test]
    fn only_public_dns_names_get_a_wkd_lookup() {
        for ok in ["example.org", "mail.example.co.uk", "xn--bcher-kva.example"] {
            assert!(public_dns_name(ok), "{ok}");
        }
        for bad in [
            "localhost",
            "gitea",
            "127.0.0.1",
            "[::1]",
            "example.org:8443",
            "a/b.example",
            "-x.example",
            "example.123",
            "",
        ] {
            assert!(!public_dns_name(bad), "{bad}");
        }
    }
}
