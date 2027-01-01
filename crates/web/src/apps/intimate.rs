//! Reports of an intimate image that the person in it did not permit, real or made by a computer
//! (`docs/design/INTIMATE-IMAGES.md`).
//!
//! `/report/intimate` asks only for what makes such a report complete: where the image is, a
//! statement, contact data and a signature. No account, no scripts, and never the image. The answers
//! go into a ticket, sealed as any other (`crate::ticket_seal`), with nothing that ties it to an
//! account.
//!
//! **Hidden at once** (Nova, 2026-12-30). The machine hides what the addresses serve, before a person
//! looks: one image if the address is the image's own, else the page or the site. From 36 hours on, or
//! as soon as an admin says "remove", identical copies are not served either. Both are questions of
//! time that the database answers at each request (`hidden_now`, `blocked_images` in 0054), so a job
//! that stops cannot bring an image back. An admin decides, and can show it again.
//!
//! **Nothing is searched.** A copy is found when somebody asks for it: a file by the fingerprint its
//! site already has, a page by the images inside it. What members sealed has no fingerprint here. Only
//! bytes that start as a photo or a video does get one, whatever their name says.

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::{any, post};
use base64::Engine as _;
use n3xu5_core::policy::js_len;
use n3xu5_store::{Key, Namespace};
use sha2::Digest as _;
use sqlx::SqlitePool;

use super::admin_members::admin;
use super::safety::{self, SiteAt};
use super::support::minute;
use super::{App, esc};
use crate::ClientIp;
use crate::access::{self, Caller, ObjectRef, Role};
use crate::error::AppError;
use crate::idp::origin_ok;
use crate::ratelimit::Bucket;
use crate::state::AppState;

/// The kind on `/report`.
pub const KIND: &str = "intimate-image";
const HOUR: i64 = 3600;
/// The promise on the page.
const LIMIT: i64 = 48 * HOUR;
/// When the machine stops serving copies if nobody has decided.
const COPIES: i64 = 36 * HOUR;
/// Alarms after the first one, in hours, until somebody decides.
const ALARMS: [i64; 4] = [12, 24, 36, 44];
/// An image inside a page counts from this size: smaller ones are dots and icons that many pages have.
const SMALLEST: usize = 1024;

/// Why a report did not lead to a removal, as the person who sent it reads it.
const WHYS: [(&str, &str); 4] = [
    ("not-found", "we could not find the image at that address"),
    ("not-here", "the address is not on n3xu5"),
    (
        "not-intimate",
        "we do not think that it is an intimate image",
    ),
    (
        "permitted",
        "we have a good reason to think that the person in the image permitted it",
    ),
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/report/intimate", any(page))
        .route("/admin/intimate/{id}", post(decide))
}

// ── the page ─────────────────────────────────────────────────────────────────────────────

const STATEMENT: &str = "I believe in good faith that the person in the image did not permit anyone to publish it. What I wrote here is correct, as far as I know.";

pub(super) fn form(
    app: &App,
    state: &AppState,
    f: &BTreeMap<String, String>,
    note: &str,
) -> Response {
    let v = |k: &str| esc(f.get(k).map_or("", String::as_str));
    let on = |k: &str, is: &str, mark: &'static str| match f.get(k) {
        Some(x) if x == is => mark,
        _ => "",
    };
    let body = format!(
        "<h1>report an intimate image</h1>
{note}
<p>Did someone publish a nude or sexual image of you, and you did not permit it? We are sorry that this happened. It is not your fault. We will remove it from n3xu5.</p>
<p>This page is for photos and videos, real or made by a computer (AI, deepfakes). You do not need an account. You can also report for another person, if they asked you to.</p>
<h2>what happens next</h2>
<ol>
<li>When you send the report, n3xu5 hides the address that you give, at once. This works for pages and sites of our members. A person must do it in the forum, the chat and the git server, and when many reports arrive at the same time.</li>
<li>An admin gets an alarm immediately. A person looks at your report. We remove the image as soon as possible, and not later than 48 hours after you send the report.</li>
<li>We also remove the identical copies that we can find. You do not need to report each copy.</li>
<li>You get a number and a private link. The link tells you what we did, and why.</li>
</ol>
<form method=\"post\" action=\"/report/intimate\">
  <label for=\"where\">where is it?</label><textarea id=\"where\" name=\"where\" aria-describedby=\"where-hint\" required>{where_}</textarea>
  <p class=\"hint\" id=\"where-hint\">Write the address of the image. If you do not have it, the address of the page is also OK. Give {most} addresses at most. <strong>Do not send us the image.</strong></p>
  <label for=\"who\">who is in the image?</label><select id=\"who\" name=\"who\" required><option value=\"\"{none}>choose one</option><option value=\"me\"{me}>I am</option><option value=\"other\"{other}>another person, who asked me to report it</option></select>
  <label class=\"chk\"><input type=\"checkbox\" name=\"child\" value=\"yes\"{child}> The person was less than 18 years old in the image.</label>
  <label class=\"chk\"><input type=\"checkbox\" name=\"danger\" value=\"yes\" aria-describedby=\"danger-hint\"{danger}> A notice can put the person in the image in danger. Do not send one.</label>
  <p class=\"hint\" id=\"danger-hint\">The person who posted the image can still see that it is hidden.</p>
  <label for=\"about\">can you tell us more? (optional)</label><textarea id=\"about\" name=\"about\" aria-describedby=\"about-hint\">{about}</textarea>
  <p class=\"hint\" id=\"about-hint\">For example: how do you know that the person did not permit it? One sentence is sufficient.</p>
  <label for=\"contact\">how can we contact you?</label><input id=\"contact\" name=\"contact\" aria-describedby=\"contact-hint\" required value=\"{contact}\">
  <p class=\"hint\" id=\"contact-hint\">An email address, Signal, or a different way that you use.</p>
  <label class=\"chk\"><input type=\"checkbox\" name=\"statement\" value=\"yes\" required{statement}> {STATEMENT}</label>
  <label for=\"signature\">your signature</label><input id=\"signature\" name=\"signature\" autocomplete=\"name\" aria-describedby=\"signature-hint\" required value=\"{signature}\">
  <p class=\"hint\" id=\"signature-hint\">Write your name. This is your signature.</p>
  <input type=\"submit\" value=\"send the report →\"></form>
<h2>why we ask, and who sees it</h2>
<ul>
<li>The law in the United States says that a report like this must have four parts: the address, the statement, a way to contact you, and a signature. We ask for these and for nothing more. If you do not want to give them, use the <a href=\"/report\">usual report</a>. We read that too.</li>
<li>Only our admins can read your report. Each time that an admin opens it, we write that down, and your link shows you the day.</li>
<li>We do not show your name or your report to the person who published the image, or to the public, unless the law says that we must. If you are signed in, we do not connect the report to your account.</li>
<li>The person who published the image gets a notice: what we did, and which rule it is about. It does not say who sent the report. If the person in the image was less than 18 years old, tick the box above, and we send no notice.</li>
<li>We delete your report {days} days after we close it, unless the law says that we must keep it.</li>
<li>We keep a fingerprint of a removed image. It is a number that we calculate from the image. No one can make the image from it. It helps us to stop identical copies. We also keep the address of the removed image.</li>
</ul>
<h2>what we cannot see</h2>
<p>Mail and files on n3xu5 are encrypted, and we cannot look into them. We also cannot find a copy that is different, for example smaller or cut, or each copy in the forum, the chat and the git server. If you see one, report its address.</p>
<h2>other help</h2>
<ul>
<li>18 years old or more: <a href=\"https://stopncii.org/\" rel=\"noreferrer\">StopNCII.org</a> helps to stop the image on many large sites. The image stays on your device.</li>
<li>Less than 18 years old in the image: <a href=\"https://takeitdown.ncmec.org/\" rel=\"noreferrer\">Take It Down</a> does the same.</li>
<li>If we do not remove the image in 48 hours, you can tell the US government: <a href=\"https://takeitdown.ftc.gov/\" rel=\"noreferrer\">TakeItDown.ftc.gov</a>.</li>
<li>If you are in danger now, call your local emergency number first.</li>
</ul>",
        most = state.0.config.limits.abuse.max_auto_holds,
        days = state.0.config.limits.retention.closed_ticket_days,
        where_ = v("where"),
        about = v("about"),
        contact = v("contact"),
        signature = v("signature"),
        none = if f.contains_key("who") { " disabled" } else { " selected disabled" },
        me = on("who", "me", " selected"),
        other = on("who", "other", " selected"),
        child = on("child", "yes", " checked"),
        danger = on("danger", "yes", " checked"),
        statement = on("statement", "yes", " checked"),
    );
    super::doc(
        "report an intimate image",
        &body,
        StatusCode::OK,
        app.session.as_ref(),
        "",
    )
}

async fn page(
    app: App,
    State(state): State<AppState>,
    axum::Extension(ClientIp(ip)): axum::Extension<ClientIp>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    if method != Method::POST {
        return Ok(form(&app, &state, &BTreeMap::new(), ""));
    }
    let f = super::file_links::form_without_keys(&body);
    let field = |k: &str| f.get(k).map_or("", String::as_str).trim();
    let not_sent = |why: &str| {
        let note =
            format!("<p class=\"err\" role=\"alert\">Your report is not sent yet: {why}</p>");
        Ok(form(&app, &state, &f, &note))
    };
    if !origin_ok(&headers) {
        return not_sent(
            "your browser did not say that it comes from this page. Open the page again.",
        );
    }
    if !state.limiters().await.allow(Bucket::Msg, &ip) {
        return not_sent(
            "there were too many reports from your connection. Wait one minute and send it again.",
        );
    }
    for (k, why) in [
        ("where", "write where the image is."),
        ("who", "choose who is in the image."),
        ("contact", "write how we can contact you."),
        ("statement", "read the statement and tick its box."),
        ("signature", "write your name as a signature."),
    ] {
        if field(k).is_empty() {
            return not_sent(why);
        }
    }
    let max = state.0.config.limits.mail.guest_message_max_chars;
    if f.values().any(|v| js_len(v) > max) {
        return not_sent("one of your answers is too long.");
    }
    let most = state.0.config.limits.abuse.max_auto_holds;
    let addresses = field("where").split(|c: char| c.is_whitespace() || c == ',' || c == ';');
    if addresses
        .filter(|a| a.trim_matches('.').contains('.'))
        .count()
        > most
    {
        return not_sent(&format!(
            "give {most} addresses at most. Send one more report for the others."
        ));
    }

    let child = field("child") == "yes";
    let danger = field("danger") == "yes";
    let words = format!(
        "kind: {KIND}\nwhere: {}\nin the image: {}\nless than 18 years old in the image: {}\na notice can put the person in danger: {}\nstatement: {STATEMENT}\nsignature: {}\n\n{}",
        field("where"),
        if field("who") == "me" {
            "the person who reports"
        } else {
            "another person, who asked for this report"
        },
        if child { "yes" } else { "not said" },
        if danger { "yes" } else { "not said" },
        field("signature"),
        field("about"),
    );
    let new = New {
        words,
        contact: field("contact").to_string(),
        where_: field("where").to_string(),
        child,
        danger,
        reader: match Caller::of(app.session.as_ref()) {
            Caller::Member(id) => Some(id),
            _ => None,
        },
    };
    // In a task of its own: a browser that goes away in the middle must not stop it.
    let task = tokio::spawn({
        let state = state.clone();
        async move { received(&state, new).await }
    });
    let (made, hidden) = task
        .await
        .map_err(|_| AppError::Internal("a report was not stored".into()))??;
    let by = access::now() + LIMIT;
    let body = format!(
        "<h1>we have your report</h1>
<p class=\"ok\" role=\"status\">Thank you. This is report number <strong>{id}</strong>. An admin gets an alarm now.</p>
<p>{now} We will remove the image not later than <strong>{by} UTC</strong>.</p>
<p>{keep}</p>
<p><a href=\"/support/t/{token}\">/support/t/{token}</a></p>
<p>The link tells you what we did. You can also write to us there.</p>",
        id = made.id,
        now = if hidden {
            "If the address is a public page or a site on n3xu5, it is hidden now. Load it again to see that. In the forum, the chat and the git server, a person must do it."
        } else {
            "The machine did not hide the address now, for example because many reports wait. A person must do it."
        },
        by = minute(by),
        keep = made.keep_it(),
        token = made.token,
    );
    Ok(super::doc(
        "report sent",
        &body,
        StatusCode::OK,
        app.session.as_ref(),
        "",
    ))
}

// ── what the machine does ────────────────────────────────────────────────────────────────

/// What a report names.
struct Item {
    user: i64,
    /// A page, or `site:<id>`.
    slug: String,
    /// The address of an image on its site.
    path: Option<String>,
    /// An image, by its fingerprint. `None`: the page or the site as a whole.
    sha256: Option<String>,
    /// Its copies may go with no decision.
    by_itself: bool,
}

impl Item {
    fn whole(user: i64, slug: String) -> Item {
        Item {
            user,
            slug,
            path: None,
            sha256: None,
            by_itself: true,
        }
    }

    /// What an address named, not an image that is only written into a named page.
    fn is_named(&self) -> bool {
        self.sha256.is_none() || self.path.is_some()
    }
}

/// Whether these bytes start as a photo or a video does. Its name and its label can lie: with them, a
/// copy of somebody's page or style sheet could be "an image", and a report would take theirs down.
fn is_picture(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n")
        || b.starts_with(b"\xff\xd8\xff")
        || b.starts_with(b"GIF87a")
        || b.starts_with(b"GIF89a")
        || (b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP"))
        || b.get(4..8) == Some(b"ftyp") // AVIF, HEIC, MP4
        || b.starts_with(b"\x1a\x45\xdf\xa3") // WebM
}

/// The path and the fingerprint of the image or video that this address serves itself, if it does.
async fn image_at(
    state: &AppState,
    db: &SqlitePool,
    at: &SiteAt,
) -> Result<Option<(String, String)>, AppError> {
    let path = crate::portal::percent_decode(&at.path).unwrap_or_default();
    let path = path.trim_start_matches('/');
    let file: Option<(String, String)> = sqlx::query_as(
        "SELECT f.sha256, b.store_key FROM site_files f JOIN site_blobs b ON b.sha256 = f.sha256
          WHERE f.version_id = ? AND f.path = ? AND b.site_id = ? ORDER BY f.layer = 'review' LIMIT 1",
    )
    .bind(at.version)
    .bind(path)
    .bind(at.site)
    .fetch_optional(db)
    .await?;
    let Some((sha256, key)) = file else {
        return Ok(None);
    };
    let start = match Key::parse(&key) {
        Ok(key) => {
            state
                .store()
                .await
                .get_range(Namespace::Sites, &key, 0..12)
                .await
        }
        Err(_) => Ok(None),
    };
    let start = start.ok().flatten().unwrap_or_default();
    Ok(is_picture(&start).then(|| (path.to_string(), sha256)))
}

/// The fingerprints of the images written into a page (`data:image/png;base64,…`), in the ways that a
/// browser reads them: with spaces and new lines, percent signs, and any capital letters.
fn embedded(html: &str) -> impl Iterator<Item = String> + '_ {
    let b64 = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    );
    // Only ASCII letters change, so a place in one is the same place in the other.
    let small = html.to_ascii_lowercase();
    let starts: Vec<usize> = small
        .match_indices("base64,")
        .map(|(i, m)| i + m.len())
        .collect();
    starts.into_iter().flat_map(move |i| {
        let rest = &html[i..];
        // A comma ends it too, so a page that says `base64,` many times is still read only once.
        let end = rest
            .find(['"', '\'', '<', '>', ')', '\\', '`', ','])
            .unwrap_or(rest.len());
        let all = &rest[..end];
        let joined: String = crate::portal::percent_decode(all)
            .unwrap_or_default()
            .split_ascii_whitespace()
            .collect();
        // With no quotes around it, the first space ends it.
        let first = all
            .split_ascii_whitespace()
            .next()
            .unwrap_or("")
            .to_string();
        let mut found: Vec<String> = [first, joined]
            .iter()
            .filter_map(|s| {
                let end = s
                    .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')))
                    .unwrap_or(s.len());
                b64.decode(&s[..end]).ok()
            })
            .filter(|image| image.len() >= SMALLEST && is_picture(image))
            .map(|image| super::sites::to_hex(&sha2::Sha256::digest(&image)))
            .collect();
        found.dedup();
        found
    })
}

/// Pages that members share with members only, by the address where these read them
/// (`/share/read/bob/zine`).
pub(super) async fn shared_pages(
    db: &SqlitePool,
    where_: &str,
) -> Result<Vec<(i64, String)>, AppError> {
    let mut out = Vec::new();
    for raw in where_.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let Some((_, rest)) = raw.split_once("/share/read/") else {
            continue;
        };
        let word = |c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-');
        let mut parts = rest.split('/').map(|p| p.split(word).next().unwrap_or(""));
        let (handle, slug) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let page: Option<(i64, String)> = sqlx::query_as(
            "SELECT p.user_id, p.slug FROM user_pages p JOIN users u ON u.id = p.user_id
              WHERE u.handle = ? COLLATE NOCASE AND p.slug = ?",
        )
        .bind(handle)
        .bind(if slug == "_home" { "" } else { slug })
        .fetch_optional(db)
        .await?;
        out.extend(page);
    }
    Ok(out)
}

/// What the addresses in a report serve to the person who sent it. A name or a mail address names
/// nothing here, nor does a page that this person cannot read, or a site that is not published: a guess
/// must not hide or show anything.
async fn named(
    state: &AppState,
    db: &SqlitePool,
    where_: &str,
    reader: Caller<'_>,
) -> Result<Vec<Item>, AppError> {
    let mut out: Vec<Item> = Vec::new();
    let mut fronts: Vec<(i64, String)> = Vec::new();
    for at in safety::site_addresses(state, db, where_).await? {
        if at.version.is_none() {
            continue;
        }
        let slug = safety::site_hold_slug(at.site);
        if let Some((path, sha256)) = image_at(state, db, &at).await? {
            out.push(Item {
                user: at.host,
                slug,
                path: Some(path),
                sha256: Some(sha256),
                by_itself: true,
            });
        } else if at.path == "/" {
            fronts.push((at.host, slug));
        } else if !out.iter().any(|i| i.slug == slug && i.path.is_none()) {
            out.push(Item::whole(at.host, slug));
        }
    }
    // The front page of a site beside the address of an image there says only where that image is.
    for (host, slug) in fronts {
        if !out.iter().any(|i| i.slug == slug) {
            out.push(Item::whole(host, slug));
        }
    }

    let by_link = safety::linked_pages(db, where_).await?;
    let mut pages: Vec<(i64, String)> = by_link.clone();
    pages.extend(shared_pages(db, where_).await?);
    for (user, slug, by_address) in safety::named(state, db, where_).await? {
        if by_address && !slug.starts_with("site:") {
            pages.push((user, slug));
        }
    }
    pages.sort_unstable();
    pages.dedup();
    for (user, slug) in pages {
        let page = ObjectRef::Page {
            user,
            slug: slug.clone(),
        };
        if !by_link.contains(&(user, slug.clone()))
            && !access::can(db, reader, &page, Role::Read, access::now()).await?
        {
            continue;
        }
        if let Some(html) = crate::user_pages::source(state, db, user, &slug).await? {
            let mut inside: Vec<String> = embedded(&html).collect();
            inside.sort_unstable();
            inside.dedup();
            let by_itself = inside.len() == 1;
            out.extend(inside.into_iter().map(|sha256| Item {
                user,
                slug: slug.clone(),
                path: None,
                sha256: Some(sha256),
                by_itself,
            }));
        }
        out.push(Item::whole(user, slug));
    }
    Ok(out)
}

/// A report as it arrives.
struct New {
    words: String,
    contact: String,
    where_: String,
    child: bool,
    /// A notice to the owner can put the person in the image in danger.
    danger: bool,
    /// Who sends it, only to know what they can read. It is stored nowhere.
    reader: Option<i64>,
}

/// Store a report, hide what it names, and send the alarm. The ticket and its 48 hours are stored
/// together or not at all. Answers the ticket, and whether the machine hides what it names now.
async fn received(
    state: &AppState,
    new: New,
) -> Result<(crate::ticket_seal::Made, bool), AppError> {
    let db = state.db().await;
    let reader = new.reader.map_or(Caller::Anonymous, Caller::Member);
    // What the machine cannot find must not stop the report.
    let items = named(state, &db, &new.where_, reader)
        .await
        .unwrap_or_else(|e| {
            tracing::error!(error = ?e, "the machine could not find what a report names");
            Vec::new()
        });
    let things = items.iter().filter(|i| i.is_named()).count();
    let limits = &state.0.config.limits.abuse;
    let readers = crate::ticket_seal::readers(&db).await?;
    let (kind, label) = super::policy::INTIMATE;

    // It writes from the start: a transaction that reads first can lose its turn, and fail.
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let made = crate::ticket_seal::create_in(
        &mut tx,
        readers,
        // No session: whose account reported this is nobody's to know.
        None,
        crate::ticket_seal::New {
            subject: &super::policy::report_subject(kind, label),
            ours: true,
            contact: &new.contact,
            body: &new.words,
        },
    )
    .await?;
    // Many hidden things that nobody has decided on: more of them wait for a person, or for the time
    // when copies go. One liar must not be able to hide all of n3xu5 in a minute.
    let waiting: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT COALESCE(i.user_id, '') || ':' || i.slug || ':' || COALESCE(i.path, ''))
           FROM intimate_items i JOIN intimate_reports r ON r.ticket_id = i.ticket_id
          WHERE r.decision IS NULL AND r.hide_at <= unixepoch()
            AND (i.sha256 IS NULL OR i.path IS NOT NULL)",
    )
    .fetch_one(&mut *tx)
    .await?;
    let hide_after = if things > limits.max_auto_holds {
        None // The page asks for fewer, so somebody went around it. A person decides.
    } else if waiting + things as i64 > limits.max_hidden_waiting {
        Some(COPIES)
    } else {
        Some(0)
    };
    sqlx::query(
        "INSERT INTO intimate_reports (ticket_id, hide_at, copies_at, quiet, danger)
         VALUES (?1, unixepoch() + ?2, unixepoch() + ?3, ?4, ?5)",
    )
    .bind(made.id)
    .bind(hide_after)
    .bind(COPIES)
    .bind(new.child || new.danger)
    .bind(new.danger)
    .execute(&mut *tx)
    .await?;
    for i in &items {
        sqlx::query(
            "INSERT INTO intimate_items (ticket_id, user_id, slug, path, sha256, by_itself)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(made.id)
        .bind(i.user)
        .bind(&i.slug)
        .bind(&i.path)
        .bind(&i.sha256)
        .bind(i.by_itself)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    // From here on the report stands, and its sender must get the link whatever else fails.
    if state.0.config.alerts.is_none() {
        let id = made.id;
        tracing::error!("report {id} has a limit of 48 hours, and no alarm is set up ([alerts])");
    }
    if let Err(e) = alarm(state, &db, made.id).await {
        tracing::error!(error = ?e, "the first alarm of report {} failed", made.id);
    }
    if new.child
        && let Err(e) = safety::on_csam_report(state, &db, made.id, &new.where_).await
    {
        tracing::error!(error = ?e, "holding what report {} names failed", made.id);
    }
    if let Err(e) = super::admin_tickets::keep_names(state, &db, made.id, &new.where_).await {
        tracing::error!(error = ?e, "keeping what report {} points at failed", made.id);
    }
    super::notices::tell_now(state).await;
    Ok((made, hide_after == Some(0)))
}

/// Tell the operator that a report waits: its number, the time left, and if the machine could help.
/// Never what it is about: the alarm goes through a service of others.
async fn alarm(state: &AppState, db: &SqlitePool, ticket: i64) -> Result<(), AppError> {
    let (at, hidden, found): (i64, bool, bool) = sqlx::query_as(
        "SELECT at, COALESCE(hide_at <= unixepoch(), 0),
                EXISTS (SELECT 1 FROM intimate_items i WHERE i.ticket_id = r.ticket_id)
           FROM intimate_reports r WHERE ticket_id = ?",
    )
    .bind(ticket)
    .fetch_one(db)
    .await?;
    let machine = match (found, hidden) {
        (false, _) => "The machine found nothing that it can hide. Only a person can do it.",
        (true, true) => "What it names is hidden. A person must decide.",
        (true, false) => {
            "It is NOT hidden: it names too many things, or many hidden things wait for a decision."
        }
    };
    crate::alerts::notify(
        state,
        "n3xu5: a report with a limit of 48 hours",
        format!(
            "Report #{ticket}: {}. {machine} /admin/ticket/{ticket}",
            left(at)
        ),
    );
    Ok(())
}

/// Hourly: more alarms for reports that nobody has decided on. Returns how many went out.
pub async fn remind(state: &AppState) -> Result<u64, AppError> {
    let db = state.db().await;
    let open: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT ticket_id, at, alarms FROM intimate_reports WHERE decision IS NULL ORDER BY at",
    )
    .fetch_all(&db)
    .await?;
    let mut sent = 0;
    for (ticket, at, alarms) in open {
        let due = ALARMS
            .iter()
            .filter(|h| at + **h * HOUR <= access::now())
            .count() as i64;
        if due > alarms {
            sqlx::query("UPDATE intimate_reports SET alarms = ? WHERE ticket_id = ?")
                .bind(due)
                .bind(ticket)
                .execute(&db)
                .await?;
            alarm(state, &db, ticket).await?;
            sent += 1;
        }
    }
    Ok(sent)
}

/// Whether this file of a site must not be served: a removed image, or the address where one was.
pub async fn blocked(db: &SqlitePool, site: i64, path: &str, sha256: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM blocked_images
                         WHERE sha256 = ?1 AND (only_at IS NULL OR only_at = ?2))
             OR EXISTS (SELECT 1 FROM blocked_images WHERE slug = ?2 AND path = ?3)",
    )
    .bind(sha256)
    .bind(safety::site_hold_slug(site))
    .bind(path)
    .fetch_one(db)
    .await
}

/// Whether there is any image whose copies are not served.
pub async fn any_removed(db: &SqlitePool) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM blocked_images WHERE only_at IS NULL)")
        .fetch_one(db)
        .await
}

/// Whether a page has a copy of a removed image in it.
pub async fn shows_removed(db: &SqlitePool, html: &str) -> sqlx::Result<bool> {
    if !any_removed(db).await? {
        return Ok(false);
    }
    // An image has 1 KB at least, so a page has not many of them.
    let inside: Vec<String> = embedded(html).collect();
    for sha in inside {
        let removed: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM blocked_images WHERE sha256 = ? AND only_at IS NULL)",
        )
        .bind(sha)
        .fetch_one(db)
        .await?;
        if removed {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether this ticket is a report of an intimate image.
pub(super) async fn is_one(db: &SqlitePool, ticket: i64) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM intimate_reports WHERE ticket_id = ?)")
        .bind(ticket)
        .fetch_one(db)
        .await
}

/// How many images of a live site are not served, for the people on it.
pub(super) async fn blocked_on(db: &SqlitePool, site: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT COUNT(DISTINCT f.sha256) FROM sites s
           JOIN site_files f ON f.version_id = s.live_version
           JOIN blocked_images b ON b.sha256 = f.sha256
          WHERE s.id = ?1 AND (b.only_at IS NULL OR b.only_at = 'site:' || ?1)",
    )
    .bind(site)
    .fetch_one(db)
    .await
}

// ── what a person does ───────────────────────────────────────────────────────────────────

/// The time left of the 48 hours.
fn left(at: i64) -> String {
    let left = at + LIMIT - access::now();
    match left.div_euclid(HOUR) {
        ..0 => format!(
            "the 48 hours ended {} hours ago",
            left.unsigned_abs() / 3600
        ),
        0 => "less than 1 hour left".into(),
        1 => "1 hour left".into(),
        h => format!("{h} hours left"),
    }
}

#[derive(sqlx::FromRow)]
struct Report {
    ticket_id: i64,
    at: i64,
    hide_at: Option<i64>,
    decision: Option<String>,
    why: String,
    decided_at: Option<i64>,
    quiet: bool,
    danger: bool,
    pages: i64,
    sites: i64,
    files: i64,
    images: i64,
    inside: i64,
}

/// `$rest` is the end of the query.
macro_rules! reports {
    ($rest:literal) => {
        concat!(
            "SELECT r.ticket_id, r.at, r.hide_at, r.decision, r.why, r.decided_at, r.quiet, r.danger,
                    COUNT(i.slug) FILTER (WHERE i.sha256 IS NULL AND i.slug NOT LIKE '%:%') AS pages,
                    COUNT(i.slug) FILTER (WHERE i.sha256 IS NULL AND i.slug LIKE 'site:%') AS sites,
                    COUNT(i.slug) FILTER (WHERE i.sha256 IS NULL AND i.slug LIKE 'file:%') AS files,
                    COUNT(i.slug) FILTER (WHERE i.path IS NOT NULL AND i.slug LIKE 'site:%') AS images,
                    COUNT(i.slug) FILTER (WHERE i.sha256 IS NOT NULL AND i.path IS NULL) AS inside
               FROM intimate_reports r LEFT JOIN intimate_items i ON i.ticket_id = r.ticket_id ",
            $rest
        )
    };
}

fn why(name: &str) -> &'static str {
    WHYS.iter().find(|(k, _)| *k == name).map_or("", |(_, w)| w)
}

/// A length of time, for the count.
fn took(secs: i64) -> String {
    if secs < HOUR {
        format!("{} minutes", secs / 60)
    } else {
        format!("{} hours", secs / HOUR)
    }
}

impl Report {
    fn state(&self) -> String {
        match (self.decision.as_deref(), self.decided_at) {
            (Some("removed"), Some(t)) => format!("removed after {}", took(t - self.at)),
            (Some(_), Some(t)) => {
                format!(
                    "shown again after {}: {}",
                    took(t - self.at),
                    why(&self.why)
                )
            }
            _ => format!(
                "<strong>{}</strong>, decide before {} UTC",
                left(self.at),
                minute(self.at + LIMIT)
            ),
        }
    }

    fn anything(&self) -> bool {
        self.pages + self.sites + self.files + self.images > 0
    }

    /// What the machine found, with no names: what is public of it is on the ticket.
    fn found(&self) -> String {
        if !self.anything() {
            return "The machine found nothing here that it can hide, or its owner deleted it. Open the report, and remove the image by hand.".into();
        }
        let files = match self.files {
            0 => String::new(),
            n => format!("Files with a link: {n}. "),
        };
        format!(
            "{files}Pages: {}. Sites: {}. Images: {}. {}",
            self.pages,
            self.sites,
            self.images,
            match self.decision.as_deref() {
                Some("removed") => "Nobody sees them, and copies of the images are not served.",
                Some(_) => "They are shown again.",
                None if self.hide_at.is_none_or(|t| t > access::now()) =>
                    "They are <strong>not hidden</strong>: the report names too many things, or many hidden things wait for a decision.",
                None => "They are hidden until you decide.",
            }
        )
    }

    fn forms(&self) -> String {
        let to = format!(
            "<form method=\"post\" action=\"/admin/intimate/{}\">",
            self.ticket_id
        );
        let whys: String = WHYS
            .iter()
            .map(|(k, w)| format!("<option value=\"{k}\">{w}</option>"))
            .collect();
        let quiet = format!(
            "<label class=\"chk\"><input type=\"checkbox\" name=\"quiet\" value=\"1\"{}> Send no notice to the owner: a child is possibly in the image, a notice can put a person in danger, or the police asked for this.</label>",
            if self.quiet { " checked" } else { "" }
        );
        let remove = format!(
            "{to}{quiet}<button name=\"do\" value=\"removed\">{}</button></form>",
            if !self.anything() {
                "I removed it by hand"
            } else {
                "remove it, and its copies"
            }
        );
        let show = format!(
            "{to}<label for=\"why-{id}\">if you do not remove it: why (the person who reported it reads this)</label><select id=\"why-{id}\" name=\"why\">{whys}</select>
{quiet}<button name=\"do\" value=\"kept\">do not remove it, show it again</button></form>",
            id = self.ticket_id
        );
        // The notice alone: the decision stays.
        let notice = format!(
            "{to}{quiet}<button name=\"do\" value=\"notice\">save this about the notice</button></form>"
        );
        match self.decision.as_deref() {
            Some("removed") => show + "\n" + &notice,
            Some(_) => remove + "\n" + &notice,
            None => remove + "\n" + &show,
        }
    }
}

/// The time left on each report that waits, for the top of the queue.
pub(super) async fn waiting(db: &SqlitePool) -> Result<String, AppError> {
    let open: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT ticket_id, at FROM intimate_reports WHERE decision IS NULL ORDER BY at",
    )
    .fetch_all(db)
    .await?;
    Ok(open
        .iter()
        .map(|(id, at)| {
            format!(
                "<p class=\"err\"><a href=\"/admin/ticket/{id}\">Report #{id}</a> has a limit of 48 hours: <strong>{}</strong>.</p>\n",
                left(*at)
            )
        })
        .collect())
}

/// On the ticket's page: the time left, what is hidden, and the decision.
pub(super) async fn panel(db: &SqlitePool, ticket: i64) -> Result<String, AppError> {
    let report: Option<Report> =
        sqlx::query_as(reports!("WHERE r.ticket_id = ? GROUP BY r.ticket_id"))
            .bind(ticket)
            .fetch_optional(db)
            .await?;
    let Some(r) = report else {
        return Ok(String::new());
    };
    // Somebody can copy a member's own picture and report the copy. This number shows it.
    let others: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT s.id) FROM intimate_items i
           JOIN site_files f ON f.sha256 = i.sha256 JOIN sites s ON s.live_version = f.version_id
          WHERE i.ticket_id = ? AND i.slug != 'site:' || s.id",
    )
    .bind(ticket)
    .fetch_one(db)
    .await?;
    let copies = if r.inside > 0 || others > 0 {
        format!(
            " Images inside the page: {}. Other sites that have the same images: {others}. If you press \"remove\", n3xu5 shows none of these images anywhere.",
            r.inside
        )
    } else {
        String::new()
    };
    let quiet = match (r.quiet, r.danger) {
        (false, false) => "",
        (false, true) => {
            "<p class=\"err\"><strong>The person who reported this wrote that a notice can put the person in the image in danger.</strong> An admin permitted the notice.</p>\n"
        }
        (true, danger) => {
            if danger {
                "<p class=\"err\"><strong>The owner gets no notice.</strong> The person who reported this wrote that a notice can put the person in the image in danger. If the owner asks, answer only: \"We hid it after a report. We do not send a notice each time.\" Do not say that a person asked for this.</p>\n"
            } else {
                "<p class=\"err\"><strong>The owner gets no notice.</strong> If the owner asks, answer only: \"We hid it after a report. We do not send a notice each time.\"</p>\n"
            }
        }
    };
    Ok(format!(
        "<div class=\"panel\"><p>{}.</p>\n<p>{}{copies}</p>\n{quiet}{}\n<p class=\"hint\">You can decide without looking at the image, and you can change the decision later.</p></div>",
        r.state(),
        r.found(),
        r.forms()
    ))
}

/// On `/admin/safety`: the count, and each report with no names and no addresses.
pub(super) async fn all(db: &SqlitePool) -> Result<String, AppError> {
    let list: Vec<Report> = sqlx::query_as(reports!(
        "GROUP BY r.ticket_id ORDER BY r.decision IS NOT NULL, r.at DESC"
    ))
    .fetch_all(db)
    .await?;
    if list.is_empty() {
        return Ok(String::new());
    }
    let mut times: Vec<i64> = list
        .iter()
        .filter_map(|r| Some(r.decided_at? - r.at))
        .collect();
    times.sort_unstable();
    let is = |d: &str| {
        list.iter()
            .filter(|r| r.decision.as_deref() == Some(d))
            .count()
    };
    let mut html = format!(
        "<h2>reports of intimate images</h2>\n<p>All: {}. Removed: {}. Shown again: {}. They wait for you: {}.{}</p>\n",
        list.len(),
        is("removed"),
        is("kept"),
        list.len() - times.len(),
        match (times.get(times.len() / 2), times.last()) {
            (Some(middle), Some(longest)) => format!(
                " Time to a decision: {} in the middle, {} at most.",
                took(*middle),
                took(*longest)
            ),
            _ => String::new(),
        }
    );
    // An admin can always reach a quiet one: its silence ends only here.
    for (_, r) in list.iter().enumerate().filter(|(n, r)| *n < 200 || r.quiet) {
        html.push_str(&format!(
            "<details><summary>#{}, {} UTC: {}</summary>\n<p>{}</p>\n{}</details>\n",
            r.ticket_id,
            minute(r.at),
            r.state(),
            r.found(),
            r.forms()
        ));
    }
    Ok(html)
}

/// What the person who reported it reads on their private link.
pub(super) async fn answer(db: &SqlitePool, ticket: i64) -> Result<String, AppError> {
    let row: Option<(i64, Option<String>, String)> =
        sqlx::query_as("SELECT at, decision, why FROM intimate_reports WHERE ticket_id = ?")
            .bind(ticket)
            .fetch_optional(db)
            .await?;
    Ok(match row {
        None => String::new(),
        Some((_, Some(d), _)) if d == "removed" => format!(
            "<p class=\"ok\">Report number {ticket}: <strong>we removed the image</strong>, and we do not show identical copies. If you still see it on n3xu5, write the address here.</p>"
        ),
        Some((_, Some(_), w)) => format!(
            "<p class=\"err\">Report number {ticket}: <strong>we did not remove it</strong>, because {}. If this is not correct, write to us here.</p>",
            why(&w)
        ),
        Some((at, None, _)) => format!(
            "<p>Report number {ticket}: a person has not decided yet. We will do it before <strong>{} UTC</strong>.</p>",
            minute(at + LIMIT)
        ),
    })
}

async fn decide(
    app: App,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, AppError> {
    let me = try_r!(admin(&app));
    if !origin_ok(&headers) {
        return Ok(super::bad_origin("admin", None));
    }
    let f: BTreeMap<String, String> = crate::util::form_pairs(&body).into_iter().collect();
    let field = |k: &str| f.get(k).map_or("", String::as_str);
    let (did, reason) = match field("do") {
        "notice" => ("change the notice about", ""),
        "removed" => ("remove", ""),
        "kept" if !why(field("why")).is_empty() => ("show again", field("why")),
        _ => {
            return Err(AppError::new(
                StatusCode::BAD_REQUEST,
                "say what to do, and why",
            ));
        }
    };
    let db = state.db().await;
    let was_quiet: bool =
        sqlx::query_scalar("SELECT quiet FROM intimate_reports WHERE ticket_id = ?")
            .bind(id)
            .fetch_optional(&db)
            .await?
            .ok_or_else(AppError::not_found)?;
    super::admin_tickets::record(&db, me, &format!("{did} what report {id} names")).await?;
    // The first decision's time stays: the count says how long people waited.
    if field("do") != "notice" {
        sqlx::query(
            "UPDATE intimate_reports SET decision = ?, why = ?, decided_at = COALESCE(decided_at, unixepoch())
              WHERE ticket_id = ?",
        )
        .bind(field("do"))
        .bind(reason)
        .bind(id)
        .execute(&db)
        .await?;
    }
    sqlx::query("UPDATE intimate_reports SET quiet = ? WHERE ticket_id = ?")
        .bind(field("quiet") == "1")
        .bind(id)
        .execute(&db)
        .await?;
    if was_quiet && field("quiet") != "1" {
        super::notices::no_longer_quiet(&db, id).await?;
    }
    super::notices::tell_now(&state).await;
    let ticket: Option<i64> = sqlx::query_scalar("SELECT 1 FROM tickets WHERE id = ?")
        .bind(id)
        .fetch_optional(&db)
        .await?;
    Ok(super::redirect(&match ticket {
        Some(_) => format!("/admin/ticket/{id}"),
        None => "/admin/safety".into(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

    fn picture(fill: u8, len: usize) -> Vec<u8> {
        let mut b = PNG.to_vec();
        b.resize(len, fill);
        b
    }

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    fn found(html: &str) -> Vec<String> {
        embedded(html).collect()
    }

    fn sha(b: &[u8]) -> String {
        crate::apps::sites::to_hex(&sha2::Sha256::digest(b))
    }

    #[test]
    fn embedded_finds_pictures_by_their_bytes_and_nothing_else() {
        let (one, two) = (picture(1, 2000), picture(2, SMALLEST));
        let html = format!(
            "<p>é<img src=\"data:image/png;base64,{}\"><div style='background:url(data:x;y=\"é\";base64,{})'></div>
             <img src=data:image/gif;base64,{}><link href='data:image/png;base64,{}'> base64, ;base64,",
            b64(&one),
            b64(&two),
            b64(&picture(3, SMALLEST - 1)),
            b64(&vec![b'a'; 3000]), // a style sheet that says it is an image
        );
        assert_eq!(found(&html), [sha(&one), sha(&two)]);
        assert!(found("base64,").is_empty() && found("").is_empty());
        assert!(
            found(&"base64,".repeat(200 * 1024 / 7)).is_empty(),
            "and in no time"
        );
    }

    #[test]
    fn embedded_reads_an_image_in_each_way_that_a_browser_does() {
        let one = picture(0xfb, 2001);
        let text = b64(&one);
        assert!(text.contains('+') || text.contains('/'));
        let lines = text
            .as_bytes()
            .chunks(76)
            .map(|l| String::from_utf8_lossy(l).into_owned());
        let lines: Vec<String> = lines.collect();
        for html in [
            format!("<img src=\"data:image/png;base64,{}\">", lines.join("\n")),
            format!("<img src=\"data:image/png;base64, {text}\">"),
            format!("<img src=\"DATA:IMAGE/PNG;BASE64,{text}\">"),
            format!("<img src=\"data:;base64,{text}\">"),
            format!("<img src=data:image/png;base64,{text} alt=me>"),
            format!(
                "<img src='data:image/png;base64,{}'>",
                text.replace('/', "%2F")
                    .replace('+', "%2B")
                    .replace('=', "%3D")
            ),
            format!("data:image/png;base64,{}", text.trim_end_matches('=')),
        ] {
            assert!(found(&html).contains(&sha(&one)), "{}", &html[..60]);
        }
    }

    #[test]
    fn a_picture_is_known_by_how_it_starts() {
        for b in [
            &b"\xff\xd8\xff\xe0"[..],
            b"GIF89a",
            b"RIFF\0\0\0\0WEBPVP8 ",
            b"\0\0\0\x20ftypavif",
            b"\x1a\x45\xdf\xa3",
            PNG,
        ] {
            assert!(is_picture(b), "{b:?}");
        }
        for b in [
            &b""[..],
            b"RIFF",
            b"RIFF\0\0\0\0WAVE",
            b"<html>",
            b"body{color:red}",
            b"<svg",
        ] {
            assert!(!is_picture(b), "{b:?}");
        }
    }

    #[test]
    fn the_time_left_is_never_more_than_there_is() {
        let now = access::now();
        assert_eq!(left(now - 60), "47 hours left");
        assert_eq!(left(now - 47 * HOUR + 60), "1 hour left");
        assert_eq!(left(now - 47 * HOUR - 60), "less than 1 hour left");
        assert_eq!(left(now - 51 * HOUR - 60), "the 48 hours ended 3 hours ago");
    }
}
