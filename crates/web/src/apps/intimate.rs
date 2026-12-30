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
//! time that the database answers at each request (`hidden_now`, `blocked_images` in 0053), so a job
//! that stops cannot bring an image back. An admin decides, and can show it again.
//!
//! **Nothing is searched.** A copy is found when somebody asks for it: a file by the fingerprint its
//! site already has, a page by the images inside it. What members sealed has no fingerprint here.

use std::collections::BTreeMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::{any, post};
use base64::Engine as _;
use n3xu5_core::policy::js_len;
use n3xu5_core::sites::{SitePath, content_type};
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
/// Images of one page whose fingerprints a report keeps.
const MOST_IN_PAGE: usize = 100;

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
<li>When you send the report, n3xu5 hides the address that you give, at once. This works for pages and sites of our members. In the forum, the chat and the git server, a person must do it.</li>
<li>An admin gets an alarm immediately. A person looks at your report. We remove the image as soon as possible, and not later than 48 hours after you send the report.</li>
<li>We also remove the identical copies that we can find. You do not need to report each copy.</li>
<li>You get a number and a private link. The link tells you what we did, and why.</li>
</ol>
<form method=\"post\" action=\"/report/intimate\">
  <label for=\"where\">where is it?</label><textarea id=\"where\" name=\"where\" aria-describedby=\"where-hint\" required>{where_}</textarea>
  <p class=\"hint\" id=\"where-hint\">Write the address of the image. If you do not have it, the address of the page is also OK. Give {most} addresses at most. <strong>Do not send us the image.</strong></p>
  <label for=\"who\">who is in the image?</label><select id=\"who\" name=\"who\" required><option value=\"\"{none}>choose one</option><option value=\"me\"{me}>I am</option><option value=\"other\"{other}>another person, who asked me to report it</option></select>
  <label class=\"chk\"><input type=\"checkbox\" name=\"child\" value=\"yes\"{child}> The person was less than 18 years old in the image.</label>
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
<li>We delete your report {days} days after we close it, unless the law says that we must keep it.</li>
<li>We keep a fingerprint of a removed image. It is a number that we calculate from the image. No one can make the image from it. With it, an identical copy cannot come back.</li>
</ul>
<h2>what we cannot see</h2>
<p>Mail and files on n3xu5 are encrypted, and we cannot look into them. We also cannot find a copy that is different, for example smaller or cut. If you see one, report its address.</p>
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
    let f: BTreeMap<String, String> = crate::util::form_pairs(&body).into_iter().collect();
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

    let (kind, label) = super::policy::INTIMATE;
    let child = field("child") == "yes";
    let words = format!(
        "kind: {kind}\nwhere: {}\nin the image: {}\nless than 18 years old in the image: {}\nstatement: {STATEMENT}\nsignature: {}\n\n{}",
        field("where"),
        if field("who") == "me" {
            "the person who reports"
        } else {
            "another person, who asked for this report"
        },
        if child { "yes" } else { "not said" },
        field("signature"),
        field("about"),
    );
    let db = state.db().await;
    let new = crate::ticket_seal::New {
        subject: &super::policy::report_subject(kind, label),
        ours: true,
        contact: field("contact"),
        body: &words,
    };
    // No session: whose account reported this is nobody's to know.
    let made = crate::ticket_seal::create(&db, None, new).await?;
    received(&state, &db, made.id, field("where")).await?;
    if child {
        safety::on_csam_report(&state, &db, made.id, field("where")).await?;
    }
    super::admin_tickets::keep_names(&state, &db, made.id, field("where")).await?;
    let by: i64 = sqlx::query_scalar("SELECT at + ? FROM intimate_reports WHERE ticket_id = ?")
        .bind(LIMIT)
        .bind(made.id)
        .fetch_one(&db)
        .await?;
    let body = format!(
        "<h1>we have your report</h1>
<p class=\"ok\" role=\"status\">Thank you. This is report number <strong>{id}</strong>. An admin has an alarm now.</p>
<p>If the address is a page or a site on n3xu5, it is hidden now. Load the address again to see that. In some cases a person must do it. We will remove the image not later than <strong>{by} UTC</strong>.</p>
<p>{keep}</p>
<p><a href=\"/support/t/{token}\">/support/t/{token}</a></p>
<p>The link tells you what we did. You can also write to us there.</p>",
        id = made.id,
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

/// A page or a site, or one image in it.
type Item = (i64, String, Option<String>);

/// The fingerprint of the image or video this address serves itself, if it does.
async fn image_at(db: &SqlitePool, at: &SiteAt) -> Result<Vec<String>, AppError> {
    let path = crate::portal::percent_decode(&at.path).unwrap_or_default();
    let path = path.trim_matches('/').trim_end_matches('.');
    let is_image = SitePath::parse(path)
        .ok()
        .and_then(|p| content_type(&p))
        .is_some_and(|t| t.starts_with("image/") || t.starts_with("video/"));
    if !is_image {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT sha256 FROM site_files WHERE version_id = ? AND path = ?",
    )
    .bind(at.version)
    .bind(path)
    .fetch_all(db)
    .await?)
}

/// The fingerprints of the images written into a page (`data:image/png;base64,…`).
fn embedded(html: &str) -> impl Iterator<Item = String> + '_ {
    const LOOK_BACK: usize = 100;
    let b64 = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    let bytes = html.as_bytes();
    html.match_indices(";base64,").filter_map(move |(i, m)| {
        let before = &bytes[i.saturating_sub(LOOK_BACK)..i];
        let kind = before.windows(5).rposition(|w| w == b"data:")? + 5;
        if !(before[kind..].starts_with(b"image/") || before[kind..].starts_with(b"video/")) {
            return None;
        }
        let rest = &html[i + m.len()..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')))
            .unwrap_or(rest.len());
        let image = b64.decode(&rest[..end]).ok()?;
        (image.len() >= SMALLEST).then(|| super::sites::to_hex(&sha2::Sha256::digest(&image)))
    })
}

/// What the addresses in a report serve. A name or a mail address names nothing here, nor does a page
/// that nobody can read at that address.
async fn named(state: &AppState, db: &SqlitePool, where_: &str) -> Result<Vec<Item>, AppError> {
    let mut images: Vec<(String, String)> = Vec::new();
    for at in safety::site_addresses(state, db, where_).await? {
        for sha in image_at(db, &at).await? {
            images.push((safety::site_hold_slug(at.site), sha));
        }
    }
    let by_link = safety::linked_pages(db, where_).await?;
    let mut out: Vec<Item> = Vec::new();
    for (user, slug, by_address) in safety::named(state, db, where_).await? {
        if !by_address {
            continue;
        }
        if slug.starts_with("site:") {
            let mine: Vec<Item> = images
                .iter()
                .filter(|(site, _)| *site == slug)
                .map(|(_, sha)| (user, slug.clone(), Some(sha.clone())))
                .collect();
            if mine.is_empty() {
                out.push((user, slug, None));
            } else {
                out.extend(mine);
            }
            continue;
        }
        let page = ObjectRef::Page {
            user,
            slug: slug.clone(),
        };
        if !by_link.contains(&(user, slug.clone()))
            && !access::can(db, Caller::Anonymous, &page, Role::Read, access::now()).await?
        {
            continue;
        }
        if let Some(html) = crate::user_pages::source(state, db, user, &slug).await? {
            let inside = embedded(&html).take(MOST_IN_PAGE);
            out.extend(inside.map(|sha| (user, slug.clone(), Some(sha))));
        }
        out.push((user, slug, None));
    }
    Ok(out)
}

/// A report arrived: hide what it names, and send the alarm.
async fn received(
    state: &AppState,
    db: &SqlitePool,
    ticket: i64,
    where_: &str,
) -> Result<(), AppError> {
    // The alarm and the 48 hours come first: what the machine cannot find must not stop them.
    let items = named(state, db, where_).await.unwrap_or_else(|e| {
        tracing::error!(error = ?e, "report {ticket}: the machine could not find what it names");
        Vec::new()
    });
    let mut tx = db.begin().await?;
    // Many hidden things that nobody has decided on: more of them wait for a person, or for the time
    // when copies go. One liar must not be able to hide all of n3xu5 in a minute.
    let waiting: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT COALESCE(i.user_id, '') || ':' || i.slug)
           FROM intimate_items i JOIN intimate_reports r ON r.ticket_id = i.ticket_id
          WHERE r.decision IS NULL AND r.hide_at <= unixepoch()",
    )
    .fetch_one(&mut *tx)
    .await?;
    let wait = waiting >= state.0.config.limits.abuse.max_hidden_waiting;
    sqlx::query(
        "INSERT INTO intimate_reports (ticket_id, hide_at, copies_at)
         VALUES (?1, unixepoch() + ?2, unixepoch() + ?3)",
    )
    .bind(ticket)
    .bind(if wait { COPIES } else { 0 })
    .bind(COPIES)
    .execute(&mut *tx)
    .await?;
    for (user, slug, sha) in &items {
        sqlx::query(
            "INSERT INTO intimate_items (ticket_id, user_id, slug, sha256) VALUES (?, ?, ?, ?)",
        )
        .bind(ticket)
        .bind(user)
        .bind(slug)
        .bind(sha)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    if state.0.config.alerts.is_none() {
        tracing::error!(
            "report {ticket} has a limit of 48 hours, and no alarm is set up ([alerts])"
        );
    }
    alarm(state, db, ticket).await
}

/// Tell the operator that a report waits: its number, the time left, and if the machine could help.
/// Never what it is about: the alarm goes through a service of others.
async fn alarm(state: &AppState, db: &SqlitePool, ticket: i64) -> Result<(), AppError> {
    let (at, hidden, found): (i64, bool, bool) = sqlx::query_as(
        "SELECT at, hide_at <= unixepoch(),
                EXISTS (SELECT 1 FROM intimate_items i WHERE i.ticket_id = r.ticket_id)
           FROM intimate_reports r WHERE ticket_id = ?",
    )
    .bind(ticket)
    .fetch_one(db)
    .await?;
    let machine = match (found, hidden) {
        (false, _) => "The machine found nothing that it can hide. Only a person can do it.",
        (true, true) => "What it names is hidden. A person must decide.",
        (true, false) => "It is NOT hidden, because many hidden things wait for a decision.",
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

/// Whether this file of a site is an image that must not be served there.
pub async fn blocked(db: &SqlitePool, site: i64, sha256: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM blocked_images
                         WHERE sha256 = ? AND (only_at IS NULL OR only_at = ?))",
    )
    .bind(sha256)
    .bind(safety::site_hold_slug(site))
    .fetch_one(db)
    .await
}

/// Whether a page has a copy of a removed image in it.
pub async fn shows_removed(db: &SqlitePool, html: &str) -> sqlx::Result<bool> {
    let removed: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT sha256 FROM blocked_images WHERE only_at IS NULL")
            .fetch_all(db)
            .await?;
    Ok(!removed.is_empty() && embedded(html).any(|sha| removed.contains(&sha)))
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
    hide_at: i64,
    decision: Option<String>,
    why: String,
    decided_at: Option<i64>,
    pages: i64,
    sites: i64,
    images: i64,
}

/// `$rest` is the end of the query. Images inside a hidden page are not counted: the page is.
macro_rules! reports {
    ($rest:literal) => {
        concat!(
            "SELECT r.ticket_id, r.at, r.hide_at, r.decision, r.why, r.decided_at,
                    COUNT(i.slug) FILTER (WHERE i.sha256 IS NULL AND i.slug NOT LIKE 'site:%') AS pages,
                    COUNT(i.slug) FILTER (WHERE i.sha256 IS NULL AND i.slug LIKE 'site:%') AS sites,
                    COUNT(i.slug) FILTER (WHERE i.sha256 IS NOT NULL AND i.slug LIKE 'site:%') AS images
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

    /// What the machine found, with no names: what is public of it is on the ticket.
    fn found(&self) -> String {
        if self.pages + self.sites + self.images == 0 {
            return "The machine found nothing here that it can hide, or its owner deleted it. Open the report, and remove the image by hand.".into();
        }
        format!(
            "Pages: {}. Sites: {}. Images: {}. {}",
            self.pages,
            self.sites,
            self.images,
            match self.decision.as_deref() {
                Some("removed") => "Nobody sees them, and copies of the images are not served.",
                Some(_) => "They are shown again.",
                None if self.hide_at > access::now() =>
                    "They are <strong>not hidden</strong>: many hidden things wait for a decision.",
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
        let remove = format!(
            "{to}<button name=\"do\" value=\"removed\">remove it, and its copies</button></form>"
        );
        let show = format!(
            "{to}<label for=\"why-{id}\">if you do not remove it: why (the person who reported it reads this)</label><select id=\"why-{id}\" name=\"why\">{whys}</select>
<button name=\"do\" value=\"kept\">do not remove it, show it again</button></form>",
            id = self.ticket_id
        );
        match self.decision.as_deref() {
            Some("removed") => show,
            Some(_) => remove,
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
    Ok(report.map_or_else(String::new, |r| {
        format!(
            "<div class=\"panel\"><p>{}.</p>\n<p>{}</p>\n{}\n<p class=\"hint\">You can decide without looking at the image, and you can change the decision later.</p></div>",
            r.state(),
            r.found(),
            r.forms()
        )
    }))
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
    for r in list.iter().take(200) {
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
    let there: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM intimate_reports WHERE ticket_id = ?")
            .bind(id)
            .fetch_optional(&db)
            .await?;
    if there.is_none() {
        return Err(AppError::not_found());
    }
    super::admin_tickets::record(&db, me, &format!("{did} what report {id} names")).await?;
    // The first decision's time stays: the count says how long people waited.
    sqlx::query(
        "UPDATE intimate_reports SET decision = ?, why = ?, decided_at = COALESCE(decided_at, unixepoch())
          WHERE ticket_id = ?",
    )
    .bind(field("do"))
    .bind(reason)
    .bind(id)
    .execute(&db)
    .await?;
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

    fn uri(kind: &str, bytes: &[u8]) -> String {
        let b = base64::engine::general_purpose::STANDARD.encode(bytes);
        format!("data:{kind};base64,{b}")
    }

    #[test]
    fn embedded_finds_images_in_a_page_and_nothing_else() {
        let (one, two, small) = (
            vec![1u8; 2000],
            vec![2u8; SMALLEST],
            vec![3u8; SMALLEST - 1],
        );
        let sha = |b: &[u8]| crate::apps::sites::to_hex(&sha2::Sha256::digest(b));
        let html = format!(
            "<p>é<img src=\"{}\"><div style='background:url({})'></div><img src={}>{} base64,AAAA ;base64,",
            uri("image/png", &one),
            uri("image/webp;x=\"é\"", &two),
            uri("image/gif", &small),
            uri("font/woff2", &one),
        );
        assert_eq!(embedded(&html).collect::<Vec<_>>(), [sha(&one), sha(&two)]);
        // No padding at the end is still the same image.
        let bare = uri("image/png", &one).trim_end_matches('=').to_string();
        assert_eq!(embedded(&bare).collect::<Vec<_>>(), [sha(&one)]);
        assert_eq!(embedded(";base64,").count(), 0);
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
