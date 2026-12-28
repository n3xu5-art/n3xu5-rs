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

use std::sync::{Arc, LazyLock};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use n3xu5_auth::sealed::SealKey;
use n3xu5_pgp::{Cert, Format, Payload};
use n3xu5_store::{Key, Namespace, Store, Upload};
use regex::{Captures, Regex};
use serde_json::Value;
use sha1::{Digest, Sha1};
use sqlx::SqlitePool;

use super::admin::{text, truthy};
use super::rows::json_str;
use super::uploads::{Kind, UploadSlot, declared_len, incoming, turn};
use super::{App, esc};
use crate::disk::Room;
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::incoming::{Form, Stop};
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

/// The subject becomes a header, so it's bounded (audit 2026-11-11 §3.7), at
/// `limits.mail.max_subject_chars`.
fn subject_too_long(subject: &str, l: &crate::limits::MailLimits) -> bool {
    subject.chars().count() > l.max_subject_chars
}

fn subject_note(l: &crate::limits::MailLimits) -> String {
    format!(
        "that subject is too long ({} characters at most)",
        crate::util::thousands(l.max_subject_chars)
    )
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

// ── Markdown for email (D-42: the renderer now lives in `n3xu5_core::markdown`) ──────────

/// The reference's email `renderMarkdown` (mail link rules). Kept as a one-line shim for
/// callers and the reference-parity test; the renderer is `n3xu5_core::markdown`.
pub fn render_markdown(src: &str) -> String {
    n3xu5_core::markdown::render(src, n3xu5_core::markdown::Links::Mail)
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
}

// ── attachments ─────────────────────────────────────────

// All of one message's attachments, before encryption, are bounded by
// `limits.mail.max_attachment_bytes` (20 MiB by default: Resend takes 40 MB with base64 included).

/// One letter's attachments between the preview and the send: end to end in one file on disk,
/// sealed with a key that is only here, so nobody who reads the disk or a backup can open it, nor
/// this server once it restarts (`n3xu5d` empties what's left then). The file goes when this does.
struct Stashed {
    /// Each one's name and size, in order.
    files: Vec<(String, u64)>,
    seal: SealKey,
    key: Key,
    store: Store,
}

/// Plaintext in one sealed piece, and what sealing adds: a version byte, a nonce and a tag.
const SEALED_PIECE: usize = 64 * 1024;
const SEALING_ADDS: usize = 1 + 12 + 16;

/// What each piece is sealed with besides the key: its place, so none can be moved or dropped.
fn piece_label(n: u64) -> Vec<u8> {
    format!("mail attachments, piece {n}").into_bytes()
}

impl Drop for Stashed {
    fn drop(&mut self) {
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            let (store, key) = (self.store.clone(), self.key.clone());
            rt.spawn(async move {
                if let Err(e) = store.delete(Namespace::Stash, &key).await {
                    tracing::warn!(%e, "a letter's attachments stay until the next start");
                }
            });
        }
    }
}

impl Stashed {
    fn size(&self) -> u64 {
        self.files.iter().map(|(_, size)| size).sum()
    }

    async fn read(&self) -> Result<Vec<Attachment>, AppError> {
        let gone = || AppError::Internal("waiting attachments can't be read".into());
        let sealed = self.store.get(Namespace::Stash, &self.key).await?;
        let sealed = sealed.ok_or_else(gone)?;
        let mut plain = Vec::with_capacity(sealed.len());
        for (n, piece) in (0..).zip(sealed.chunks(SEALED_PIECE + SEALING_ADDS)) {
            plain.extend(self.seal.open(piece, &piece_label(n)).ok_or_else(gone)?);
        }
        if plain.len() as u64 != self.size() {
            return Err(gone());
        }
        let mut plain = plain.as_slice();
        let mut out = Vec::new();
        for (filename, size) in &self.files {
            let (bytes, rest) = plain.split_at(*size as usize);
            out.push(Attachment {
                filename: filename.clone(),
                bytes: bytes.to_vec(),
            });
            plain = rest;
        }
        Ok(out)
    }
}

/// A [`Stashed`] being written. Dropped before [`Stashing::finish`], it keeps nothing.
struct Stashing {
    files: Vec<(String, u64)>,
    seal: SealKey,
    key: Key,
    store: Store,
    up: Upload,
    /// What doesn't fill a piece yet.
    plain: Vec<u8>,
    pieces: u64,
    room: Room,
}

impl Stashing {
    async fn begin(state: &AppState, bytes: u64) -> Result<Stashing, AppError> {
        let room = crate::disk::reserve(state, bytes)?;
        let (store, key) = (state.store().await, Key::parse(&crate::idp::new_token())?);
        Ok(Stashing {
            files: Vec::new(),
            seal: SealKey::from_bytes(&SealKey::generate_bytes()),
            up: store.begin(Namespace::Stash, &key).await?,
            key,
            store,
            plain: Vec::new(),
            pieces: 0,
            room,
        })
    }

    /// The next bytes of the last of `files`.
    async fn write(&mut self, bytes: &[u8]) -> Result<(), AppError> {
        self.room.used(bytes.len() as u64)?;
        self.plain.extend_from_slice(bytes);
        while self.plain.len() >= SEALED_PIECE {
            let rest = self.plain.split_off(SEALED_PIECE);
            self.seal_piece().await?;
            self.plain = rest;
        }
        Ok(())
    }

    async fn seal_piece(&mut self) -> Result<(), AppError> {
        let sealed = self.seal.seal(&self.plain, &piece_label(self.pieces));
        self.pieces += 1;
        self.up.write(sealed.into()).await?;
        Ok(())
    }

    /// On a task of its own, as `uploads::keep` is: if the request ends meanwhile, the file is
    /// made first and then goes with the [`Stashed`] nobody took.
    async fn finish(mut self) -> Result<Stashed, AppError> {
        let made = tokio::spawn(async move {
            if !self.plain.is_empty() {
                self.seal_piece().await?;
            }
            self.up.finish().await?;
            Ok(Stashed {
                files: self.files,
                seal: self.seal,
                key: self.key,
                store: self.store,
            })
        });
        made.await
            .map_err(|e| AppError::Internal(format!("attachments: {e}")))?
    }
}

type Stash = std::collections::HashMap<String, (i64, i64, Arc<Stashed>)>;

/// Attachments between the preview and the send, for an hour, for their owner only. A restart
/// forgets them, and the send then asks to start again.
static STASH: LazyLock<std::sync::Mutex<Stash>> = LazyLock::new(Default::default);

// Pending previews one member may hold (`limits.mail.stash_per_member`: a second compose tab
// is fine, a hundred aren't), and everything waiting for all members together
// (`stash_total_bytes`). Past that the oldest previews go, and their senders are asked to start
// again; before this, repeated previews could fill the RAM.

fn stash_put(user_id: i64, l: &crate::limits::MailLimits, files: Stashed) -> String {
    let token = crate::idp::new_token();
    stash_expire();
    let mut stash = STASH.lock().unwrap_or_else(|p| p.into_inner());
    stash_make_room(&mut stash, l, user_id, files.size());
    let expires = crate::idp::now_secs() as i64 + 3600;
    stash.insert(token.clone(), (user_id, expires, Arc::new(files)));
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_secs(3601)).await;
        stash_expire();
    });
    token
}

/// Forget the attachments whose hour is over.
fn stash_expire() {
    let now = crate::idp::now_secs() as i64;
    let mut stash = STASH.lock().unwrap_or_else(|p| p.into_inner());
    stash.retain(|_, (_, expires, _)| *expires > now);
}

/// Drops the oldest entries until `user_id` holds fewer than `stash_per_member` and `incoming`
/// more bytes fit under `stash_total_bytes`.
fn stash_make_room(stash: &mut Stash, l: &crate::limits::MailLimits, user_id: i64, incoming: u64) {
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
        >= l.stash_per_member
    {
        let Some(token) = oldest(stash, Some(user_id)) else {
            break;
        };
        stash.remove(&token);
    }
    let held = |stash: &Stash| -> u64 { stash.values().map(|(_, _, files)| files.size()).sum() };
    while held(stash).saturating_add(incoming) > l.stash_total_bytes as u64 {
        let Some(token) = oldest(stash, None) else {
            break;
        };
        stash.remove(&token);
    }
}

fn stash_get(user_id: i64, token: &str) -> Option<Arc<Stashed>> {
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

/// The words of one letter's form.
const TEXT_MAX: usize = 2 * 1024 * 1024;
const PART_COSTS: usize = 100;
/// How many uploads' turns sending a letter with attachments takes, for the memory it holds.
const SEND_TURNS: u32 = 8;

/// The compose form, posted either way: its words, and the files that were chosen with it. An `Err`
/// inside is a note for the member, whose words are still there: the files couldn't be taken.
async fn read_form(
    state: &AppState,
    sess: &Session,
    headers: &HeaderMap,
    body: Body,
) -> Result<(Fields, Result<Option<Stashed>, String>), AppError> {
    let most = state.0.config.limits.mail.max_attachment_bytes as u64;
    let limit = most.saturating_add(TEXT_MAX as u64);
    let declared = declared_len(headers, &body).unwrap_or(limit);
    if declared > limit {
        return Err(Stop::TooLong.into());
    }
    let _slot = UploadSlot::take(state, Kind::Mail, sess.user_id.0)?;
    // Taken with the first file: words alone don't wait for anybody's upload.
    let mut held = None;
    let mut form = match Form::new(headers, incoming(state, body, limit)) {
        Ok(form) => form,
        Err(body) => return Ok((form_fields(&body.all(TEXT_MAX).await?), Ok(None))),
    };
    let mut pairs = Vec::new();
    let mut text = 0;
    let mut files = Ok(None);
    loop {
        let part = match form.part().await {
            Ok(Some(part)) => part,
            Ok(None) => break,
            Err(Stop::Malformed) => return Ok((Fields::default(), Ok(None))),
            Err(stop) => return Err(stop.into()),
        };
        // What is kept for a part besides its bytes counts as words too.
        text += PART_COSTS + part.name.len() + part.filename.as_ref().map_or(0, String::len);
        match part.filename {
            _ if text > TEXT_MAX => return Err(Stop::TooLong.into()),
            None => {
                let value = form.take(TEXT_MAX - text).await?;
                text += value.len();
                if text > TEXT_MAX {
                    return Err(Stop::TooLong.into());
                }
                pairs.push((part.name, String::from_utf8_lossy(&value).into_owned()));
            }
            // An empty file input sends a part with no filename. Once the files are refused, the
            // rest are only read past, for the words that may follow.
            Some(name) if !name.is_empty() && files.is_ok() => {
                if held.is_none() {
                    held = Some(turn(state, 1).await?);
                }
                let so_far = files.unwrap_or_default();
                files = match add_file(state, &mut form, &name, so_far, declared, most).await {
                    Ok(all) => Ok(Some(all)),
                    Err(AppError::Status(StatusCode::INSUFFICIENT_STORAGE, why)) => Err(why),
                    Err(e) => return Err(e),
                };
            }
            Some(_) => {}
        }
    }
    let files = match files {
        Ok(Some(all)) => Ok(Some(all.finish().await?)),
        Ok(None) => Ok(None),
        Err(why) => Err(why),
    };
    let encoded: String = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish();
    Ok((form_fields(encoded.as_bytes()), files))
}

/// Add the form's current part to a letter's attachments, `most` bytes in all.
async fn add_file(
    state: &AppState,
    form: &mut Form,
    name: &str,
    so_far: Option<Stashing>,
    declared: u64,
    most: u64,
) -> Result<Stashing, AppError> {
    let mut all = match so_far {
        Some(all) => all,
        None => Stashing::begin(state, declared).await?,
    };
    let before: u64 = all.files.iter().map(|(_, size)| size).sum();
    let mut size = 0;
    while let Some(piece) = form.piece().await? {
        size += piece.len() as u64;
        if before + size > most {
            // The status `read_form` takes for a note.
            return Err(AppError::new(
                StatusCode::INSUFFICIENT_STORAGE,
                format!(
                    "attachments: up to {} in all",
                    crate::util::binary_size(most)
                ),
            ));
        }
        all.write(&piece).await?;
    }
    all.files.push((clean_filename(name), size));
    Ok(all)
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

pub async fn compose(
    state: &AppState,
    app: &App,
    sess: &Session,
    uri: &axum::http::Uri,
    method: &Method,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, AppError> {
    let db = state.db().await;
    let site = app.site.domain();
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
        return Ok(compose_form(&f, "", sess));
    }
    if !origin_ok(headers) {
        return Ok(super::bad_origin("compose", Some(sess)));
    }
    let (mut f, files) = match read_form(state, sess, headers, body).await {
        Ok(form) => form,
        Err(AppError::Status(status, why)) => {
            let page = format!(
                "<h1>compose</h1>{}<p class=\"hint\">Your browser's Back button brings your message back.</p>",
                err_note(&esc(&why))
            );
            return Ok(super::doc("compose", &page, status, Some(sess), ""));
        }
        Err(e) => return Err(e),
    };
    if s(&f.to).is_empty() || s(&f.body).is_empty() {
        return Ok(compose_form(&f, &err_note("to and message required"), sess));
    }
    if !one_address(s(&f.to)) {
        return Ok(compose_form(&f, &err_note("one address, please"), sess));
    }
    if subject_too_long(s(&f.subject), &state.0.config.limits.mail) {
        return Ok(compose_form(
            &f,
            &err_note(&subject_note(&state.0.config.limits.mail)),
            sess,
        ));
    }
    let files = match files {
        Ok(files) => files,
        Err(why) => return Ok(compose_form(&f, &err_note(&why), sess)),
    };
    if let Some(files) = files {
        let l = &state.0.config.limits.mail;
        f.att = Some(stash_put(sess.user_id.0, l, files));
    }
    let attached = (f.att.as_deref()).and_then(|t| stash_get(sess.user_id.0, t));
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
    let shown = if let Some(attached) = attached {
        let list: Vec<String> = (attached.files.iter())
            .map(|(name, size)| format!("{} ({} KB)", esc(name), size.div_ceil(1024)))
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
    } else {
        shown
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

pub async fn send(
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
        return Ok(super::bad_origin("compose", Some(sess)));
    }
    let f = form_fields(body);
    let attachments = match f.att.as_deref() {
        Some(t) => match stash_get(sess.user_id.0, t) {
            Some(files) => Some(files),
            None => {
                return Ok(compose_form(
                    &f,
                    &err_note("the attachments were too old to send: add them again"),
                    sess,
                ));
            }
        },
        None => None,
    };
    let identity = sender_identity(state, db, sess, site).await?;
    let (Some(identity), false, false) = (identity, s(&f.to).is_empty(), s(&f.body).is_empty())
    else {
        return Ok(compose_form(&f, &err_note("missing fields"), sess));
    };
    if !one_address(s(&f.to)) {
        return Ok(compose_form(&f, &err_note("one address, please"), sess));
    }
    if subject_too_long(s(&f.subject), &state.0.config.limits.mail) {
        return Ok(compose_form(
            &f,
            &err_note(&subject_note(&state.0.config.limits.mail)),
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
    // The relay takes a letter in one piece, so sending one holds its attachments in memory.
    let (_turn, attachments) = match attachments {
        Some(a) => (Some(turn(state, SEND_TURNS).await?), a.read().await?),
        None => (None, Vec::new()),
    };
    let refs: Vec<&Cert> = keys.iter().collect();
    let now = crate::idp::now_secs() as i64;
    let mut ready = Vec::new();
    for a in attachments {
        if keys.is_empty() {
            ready.push(a);
            continue;
        }
        match n3xu5_pgp::encrypt(&refs, Payload::Binary(&a.bytes), Format::Binary, now) {
            Ok(bytes) => ready.push(Attachment {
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
    let html = (keys.is_empty() && f.fmt.as_deref() == Some("md"))
        .then(|| email_html(&render_markdown(s(&f.body))));
    let subject = if s(&f.subject).is_empty() {
        "(no subject)"
    } else {
        s(&f.subject)
    };
    if !crate::abuse::may_send(state, sess.user_id.0).await? {
        let note = crate::abuse::slowed_note(state.0.rate_limits.slowed);
        return Ok(compose_form(&f, &err_note(&note), sess));
    }
    if let Err(e) = relay(state, sess, &identity, to, subject, text, html, ready).await {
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
    // Members' mail isn't capped (D-52). The site cap stays: it keeps the relay's daily quota
    // from running out, which would stop sign-in codes too.
    let limiters = state.limiters().await;
    let admin = sess.role == n3xu5_core::Role::Admin;
    let day = crate::ratelimit::utc_day();
    // While the day's mail is short, each member gets a fair share (D-54). Admins never wait.
    if !admin && !limiters.share_allows(sess.user_id.0, day) {
        return Err("n3xu5's outgoing mail is running low today, so each member's share is limited: try again tomorrow".to_string());
    }
    // Everyone's send counts against the site cap; only admins get through once it's full.
    if !limiters.allow(Bucket::SendSite, "site") && !admin {
        return Err(
            "n3xu5 has reached its daily limit for outgoing mail: try again later today"
                .to_string(),
        );
    }
    note_send(state, sess.user_id.0, admin, day).await;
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
        .map_err(|e| send_error_text(&e))
}

/// Count one member send toward the day's share, and tell the operator when mail has run
/// short on 3 of the last 7 days (D-54). `day` is the UTC day number.
pub async fn note_send(state: &AppState, user: i64, admin: bool, day: i64) {
    let limiters = state.limiters().await;
    let before = limiters.short_record();
    let due = limiters.share_record(user, admin, day);
    let after = limiters.short_record();
    // RS-140: remember short days across a restart, but never in test mode. Only a change
    // writes, so a send on a day the share was already counted touches no disk.
    if !state.0.config.test_mode && before != after {
        let path = state.0.config.data_dir.join("mail-short-days.json");
        if let Err(e) = crate::ratelimit::save_short(&path, &after.0, after.1) {
            tracing::warn!(error = %e, "could not write the mail short-day record");
        }
    }
    if due {
        crate::alerts::notify(
            state,
            "n3xu5: outgoing mail is running short",
            "Outgoing mail has run short on 3 of the last 7 days: time to look at the relay plan."
                .into(),
        );
    }
}

/// What a member is told when a send fails. The relay's own words can name hosts, accounts or
/// the recipient, so neither the member nor the log gets them: the log keeps the status code
/// (`mailer.rs` writes `"<status>: <reply>"`) or the transport error's first part.
fn send_error_text(e: &crate::mailer::MailError) -> String {
    match e {
        crate::mailer::MailError::Off => "no sending relay configured".to_string(),
        crate::mailer::MailError::Relay(m) => {
            let status = m.split(':').next().unwrap_or("");
            tracing::warn!(status, "mail relay refused a message");
            "the mail relay refused this message".to_string()
        }
    }
}

// ── the JSON API ────────────────────────────────────────────────────────────────────────

async fn api_preview(
    app: App,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let sess = try_r!(super::json_session(&app, &headers));
    let b: serde_json::Map<String, Value> = serde_json::from_slice(&body).unwrap_or_default();
    if !truthy(b.get("to")) {
        return Ok(AppError::new(StatusCode::BAD_REQUEST, "to required").into_response());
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
    let sess = try_r!(super::json_session(&app, &headers));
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
    if subject_too_long(&subject, &state.0.config.limits.mail) {
        return Ok(AppError::new(
            StatusCode::BAD_REQUEST,
            subject_note(&state.0.config.limits.mail),
        )
        .into_response());
    }
    if !crate::abuse::may_send(&state, sess.user_id.0).await? {
        let rate = state.0.rate_limits.slowed;
        let mut r = AppError::new(
            StatusCode::TOO_MANY_REQUESTS,
            crate::abuse::slowed_note(rate),
        )
        .into_response();
        r.headers_mut().insert(
            axum::http::header::RETRY_AFTER,
            axum::http::HeaderValue::from(rate.period),
        );
        return Ok(r);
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
    fn a_relay_failure_never_shows_the_relays_own_words() {
        let e = crate::mailer::MailError::Relay("550 smtp.internal.example: user a@b".into());
        assert_eq!(send_error_text(&e), "the mail relay refused this message");
    }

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
        assert!(!subject_too_long(
            &"a".repeat(300),
            &crate::limits::MailLimits::default()
        ));
        assert!(subject_too_long(
            &"a".repeat(301),
            &crate::limits::MailLimits::default()
        ));
        // Non-ASCII counts as characters, not bytes.
        assert!(!subject_too_long(
            &"é".repeat(300),
            &crate::limits::MailLimits::default()
        ));
        assert!(subject_too_long(
            &"é".repeat(301),
            &crate::limits::MailLimits::default()
        ));
        // An astral character is one character (JS String length would say 2; ours is
        // characters either way, as RS-98's GUEST_MESSAGE_MAX port is).
        assert!(!subject_too_long(
            &"🦀".repeat(300),
            &crate::limits::MailLimits::default()
        ));
        assert!(subject_too_long(
            &"🦀".repeat(301),
            &crate::limits::MailLimits::default()
        ));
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
    fn the_attachment_stash_is_bounded_per_member_and_in_total() {
        let file = |n: u64| {
            Arc::new(Stashed {
                files: vec![("f".into(), n)],
                seal: SealKey::from_bytes(&SealKey::generate_bytes()),
                key: Key::parse("k").unwrap(),
                store: Store::memory(),
            })
        };
        let mut stash = Stash::new();
        for (i, user) in [(1, 7), (2, 7), (3, 8)] {
            stash.insert(format!("t{i}"), (user, i, file(10)));
        }
        // Member 7 already holds two: the older one goes, member 8's stays.
        let l = crate::limits::MailLimits::default();
        stash_make_room(&mut stash, &l, 7, 10);
        let mut left: Vec<_> = stash.keys().cloned().collect();
        left.sort();
        assert_eq!(left, ["t2", "t3"]);
        // Something that only fits alone pushes out everything, oldest first.
        stash_make_room(&mut stash, &l, 9, l.stash_total_bytes as u64 - 5);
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
