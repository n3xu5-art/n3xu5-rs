//! The warrant canary (D-29) at `/canary`, and its archive at `/canary/archive`: each signed canary, and what
//! changed in its words. The archive joins two folders. `static/canary/` is in the public repository and comes with the
//! build; `canary-archive/`, beside the live canary, has the ones that were replaced since. A file is never
//! left out: one that does not verify, or that is not the same in the two folders, shows as exactly that.

use std::path::{Path, PathBuf};

use axum::extract::{Path as UrlPath, State};
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use n3xu5_pgp::Cert;

use super::policy::policy;
use super::{App, esc, jsdate};
use crate::Tenant;
use crate::config::{CanaryConfig, Config};
use crate::error::AppError;
use crate::state::AppState;

const DAY: i64 = 86_400;
const REPOSITORY: &str = "https://github.com/n3xu5-art/n3xu5-rs/tree/canaries/static/canary";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/canary", get(canary))
        .route("/canary.asc", get(canary_signed))
        .route("/canary/key.asc", get(canary_key))
        .route("/canary/archive", get(archive))
        .route("/canary/archive/{name}", get(archive_file))
        .route("/canary/archive/server/{name}", get(archive_server_file))
        .route("/canary/archive/notes/{name}", get(archive_note))
        .route("/canary/archive/keys/{name}", get(archive_key))
}

fn day(t: i64) -> String {
    let p = jsdate::parts(t);
    format!("{:04}-{:02}-{:02}", p.year, p.month0 + 1, p.day)
}

// ── The words ──

/// One paragraph or numbered statement, on one line: where the lines break is layout, not words.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Block {
    number: Option<u32>,
    words: String,
}

impl Block {
    fn name(&self) -> String {
        self.number
            .map_or("a paragraph".into(), |n| format!("statement {n}"))
    }
}

/// A number starts a statement only if it is 1 or the next one. In all other places it is one of the words, because a
/// line can also start with "0. " in the middle of a sentence.
fn blocks(text: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut open = false;
    let mut last = 0;
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            open = false;
            continue;
        }
        let item = line
            .split_once(". ")
            .filter(|(n, _)| *n == "1" || *n == (last + 1).to_string())
            .and_then(|(n, rest)| Some((n.parse::<u32>().ok()?, rest.trim())));
        let (number, words) = item.map_or((None, line), |(n, rest)| (Some(n), rest));
        match out.last_mut() {
            Some(b) if open && number.is_none() => {
                b.words.push(' ');
                b.words.push_str(words);
            }
            _ => out.push(Block {
                number,
                words: words.into(),
            }),
        }
        last = number.unwrap_or(last);
        open = true;
    }
    out
}

/// A signed text: its words, and apart from them what must be different each time. Only the date at the end of the title
/// and the line of the Bitcoin block in this exact form are apart. All else is words, so that a change there shows.
struct Read {
    words: Vec<Block>,
    date: Option<i64>,
    height: Option<u64>,
}

fn read(text: &str) -> Read {
    let mut words = blocks(text);
    let mut date = None;
    if let Some(title) = words.first_mut()
        && let Some((rest, last)) = title.words.rsplit_once(", ")
        && let Some(ms) = jsdate::parse(last)
        && day(ms / 1000) == last
    {
        date = Some(ms / 1000);
        title.words = rest.to_string();
    }
    let block = |b: &Block| {
        let (height, hash) = (b.number.is_none().then_some(b)?)
            .words
            .strip_prefix("Latest Bitcoin block at signing: height ")?
            .split_once(", hash ")?;
        let ok = hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit());
        height
            .parse()
            .ok()
            .filter(|h: &u64| ok && h.to_string() == height)
    };
    let at = words.iter().position(|b| block(b).is_some());
    let height = at.and_then(|i| block(&words.remove(i)));
    Read {
        words,
        date,
        height,
    }
}

/// In how many days the text itself says that the next one comes ("at least every 30 days").
fn promised(text: &str) -> Option<i64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.windows(3).find_map(|w| {
        let days = w[1].parse().ok().filter(|d| (1..=366).contains(d))?;
        (w[0] == "every" && w[2].starts_with("days")).then_some(days)
    })
}

/// The best way to pair two lists in order: the pairs with the largest total of `score`, where 0 is no pair.
fn pair(n: usize, m: usize, score: impl Fn(usize, usize) -> usize) -> Vec<(usize, usize)> {
    let scores: Vec<Vec<usize>> = (0..n)
        .map(|i| (0..m).map(|j| score(i, j)).collect())
        .collect();
    let mut best = vec![vec![0; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            best[i][j] = (best[i + 1][j + 1] + scores[i][j])
                .max(best[i + 1][j])
                .max(best[i][j + 1]);
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if scores[i][j] > 0 && best[i][j] == best[i + 1][j + 1] + scores[i][j] {
            out.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[i][j] == best[i + 1][j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

fn same_words(a: &str, b: &str) -> Vec<(usize, usize)> {
    let (a, b): (Vec<_>, Vec<_>) = (a.split(' ').collect(), b.split(' ').collect());
    pair(a.len(), b.len(), |i, j| usize::from(a[i] == b[j]))
}

/// The words, with each run that is not in `kept` inside `<tag>`.
fn marked(words: &str, kept: &[usize], tag: &str) -> String {
    let (mut out, mut inside) = (String::new(), false);
    for (i, w) in words.split(' ').enumerate() {
        let new = !kept.contains(&i);
        if inside && !new {
            out.push_str(&format!("</{tag}>"));
        }
        if i > 0 {
            out.push(' ');
        }
        if new && !inside {
            out.push_str(&format!("<{tag}>"));
        }
        out.push_str(&esc(w));
        inside = new;
    }
    if inside {
        out.push_str(&format!("</{tag}>"));
    }
    out
}

/// Each change from `old` to `new` as a list item, whole sentences first and marks second, so that it reads aloud.
fn changes(old: &[Block], new: &[Block]) -> Vec<String> {
    let pairs = pair(old.len(), new.len(), |i, j| {
        let (a, b) = (&old[i].words, &new[j].words);
        let all = a.split(' ').count() + b.split(' ').count();
        let alike = 2000 * same_words(a, b).len() / all;
        if alike < 500 { 0 } else { alike }
    });
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (pi, pj) in pairs.into_iter().chain([(old.len(), new.len())]) {
        for b in &old[i..pi] {
            out.push(format!(
                "<li><p class=\"err\"><strong>Removed: {}.</strong></p><p>Before: <del>{}</del></p></li>",
                b.name(),
                esc(&b.words)
            ));
        }
        for b in &new[j..pj] {
            out.push(format!(
                "<li><p class=\"err\"><strong>Added: {}.</strong></p><p>After: <ins>{}</ins></p></li>",
                b.name(),
                esc(&b.words)
            ));
        }
        if let (Some(a), Some(b)) = (old.get(pi), new.get(pj))
            && a.number != b.number
        {
            out.push(format!(
                "<li><p>Before, this was {}. Now it is {}: {}</p></li>",
                a.name(),
                b.name(),
                esc(&b.words)
            ));
        }
        if let (Some(a), Some(b)) = (old.get(pi), new.get(pj))
            && a.words != b.words
        {
            let (was, is): (Vec<_>, Vec<_>) = same_words(&a.words, &b.words).into_iter().unzip();
            out.push(format!(
                "<li><p class=\"err\"><strong>Changed: {}.</strong></p><p>Before: {}</p><p>After: {}</p></li>",
                a.name(),
                marked(&a.words, &was, "del"),
                marked(&b.words, &is, "ins")
            ));
        }
        (i, j) = (pi + 1, pj + 1);
    }
    out
}

/// The signed text to read: paragraphs and a numbered list, with the numbers that were signed.
fn text_html(text: &str) -> String {
    let mut out = String::from("<div class=\"panel canary\">");
    let mut list = false;
    for b in blocks(text) {
        if list != b.number.is_some() {
            out.push_str(if list { "</ol>" } else { "<ol>" });
            list = !list;
        }
        out.push_str(&match b.number {
            Some(n) => format!("<li value=\"{n}\">{}</li>", esc(&b.words)),
            None => format!("<p>{}</p>", esc(&b.words)),
        });
    }
    out.push_str(if list { "</ol></div>" } else { "</div>" });
    out
}

// ── The archive ──

enum What {
    Signed {
        text: String,
        key: String,
        revoked: bool,
    },
    /// A file that is there and is not a good canary; what it holds, to show.
    Bad { raw: String, note: bool },
    /// A canary that we know of, whose file is gone (`<date>.lost`).
    Lost,
}

struct Entry {
    at: i64,
    /// The name of its file in the archive; none for the live canary when it is only at `/canary.asc`.
    file: Option<String>,
    raw: Vec<u8>,
    what: What,
    /// Our two folders each have a file of this name, and they are different. This is the one of the server.
    differs: bool,
}

impl Entry {
    /// The text and the key of a good canary.
    fn signed(&self) -> Option<(&str, &str)> {
        match &self.what {
            What::Signed { text, key, .. } => Some((text, key)),
            _ => None,
        }
    }
}

fn folders(config: &Config, cfg: &CanaryConfig) -> [PathBuf; 2] {
    [
        config.static_dir.join("canary"),
        cfg.signed.with_file_name("canary-archive"),
    ]
}

/// The files of a folder: name and content. A folder that is not there is an error too.
fn files(dir: &Path) -> std::io::Result<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.path().is_dir() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // A file that can't be read shows as a bad one.
            out.push((name, std::fs::read(entry.path()).unwrap_or_default()));
        }
    }
    out.sort();
    Ok(out)
}

/// The public keys of the archive and of the live canary, and whether we could read the folder of keys. If one copy of a
/// key is revoked, the copies that do not know it do not count.
fn certs(config: &Config, cfg: &CanaryConfig, now: i64) -> (Vec<Cert>, bool) {
    let keys = files(&config.static_dir.join("canary/keys"));
    let whole = keys.is_ok();
    let mut certs: Vec<Cert> = keys
        .unwrap_or_default()
        .into_iter()
        .map(|(_, k)| k)
        .chain(std::fs::read(&cfg.signer))
        .filter_map(|k| Cert::from_armored(std::str::from_utf8(&k).ok()?).ok())
        .collect();
    let revoked: Vec<String> = certs
        .iter()
        .filter(|c| c.revoked(now))
        .map(Cert::fingerprint)
        .collect();
    certs.retain(|c| c.revoked(now) || !revoked.contains(&c.fingerprint()));
    (certs, whole)
}

/// A signed note about a gap (`scripts/canary-note.sh`). The same key signs it, so it must never count as a canary.
fn is_note(text: &str) -> bool {
    blocks(text)
        .first()
        .is_some_and(|title| title.words.contains("canary note"))
}

struct Note {
    file: String,
    at: i64,
    text: String,
    key: String,
}

/// The notes with a good signature, the names of the other files in their folder, and whether we could read it.
fn notes(config: &Config, cfg: &CanaryConfig, now: i64) -> (Vec<Note>, Vec<String>, bool) {
    let (certs, _) = certs(config, cfg, now);
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    let found = files(&config.static_dir.join("canary/notes"));
    let whole = !matches!(&found, Err(e) if e.kind() != std::io::ErrorKind::NotFound);
    for (file, raw) in found.unwrap_or_default() {
        let raw = String::from_utf8_lossy(&raw);
        let signed = certs
            .iter()
            .filter(|c| !c.revoked(now))
            .find_map(|c| Some((c.verify_when_signed(&raw, now).ok()?, c.fingerprint())))
            .filter(|(s, _)| is_note(&s.text));
        match signed {
            Some((s, key)) => good.push(Note {
                file,
                at: s.signed_at,
                text: s.text,
                key,
            }),
            // The `.txt` files are the texts to sign.
            None if file.ends_with(".txt") => {}
            None => bad.push(file),
        }
    }
    (good, bad, whole)
}

/// All the canaries that we have, newest first, and whether we could read both folders.
fn entries(config: &Config, cfg: &CanaryConfig, now: i64) -> (Vec<Entry>, bool) {
    let [ours, since] = folders(config, cfg);
    let (certs, mut whole) = certs(config, cfg, now);
    let mut out: Vec<Entry> = Vec::new();
    let mut add = |file: Option<String>, raw: Vec<u8>| {
        // Only a good canary that is here already is one too many: an empty file is like all other empty files.
        let twice = |e: &Entry| e.signed().is_some() && e.raw == raw;
        if file.as_deref() == Some("README.md") || out.iter().any(twice) {
            return;
        }
        let text = String::from_utf8_lossy(&raw).into_owned();
        let good = certs
            .iter()
            .find_map(|c| Some((c.verify_when_signed(&text, now).ok()?, c)));
        let named = file
            .as_ref()
            .and_then(|f| jsdate::parse(f.get(..10)?))
            .map_or(now, |ms| ms / 1000);
        let (at, what) = match good {
            Some((s, _)) if is_note(&s.text) => (
                s.signed_at,
                What::Bad {
                    raw: text,
                    note: true,
                },
            ),
            Some((s, c)) => {
                let (key, revoked) = (c.fingerprint(), c.revoked(now));
                (
                    s.signed_at,
                    What::Signed {
                        text: s.text,
                        key,
                        revoked,
                    },
                )
            }
            None if file.as_ref().is_some_and(|f| f.ends_with(".lost")) => (named, What::Lost),
            None => (
                named,
                What::Bad {
                    raw: text,
                    note: false,
                },
            ),
        };
        let differs = file.is_some() && out.iter().any(|e| e.file == file && e.raw != raw);
        out.push(Entry {
            at,
            file,
            raw,
            what,
            differs,
        });
    };
    for (dir, required) in [(&ours, true), (&since, false)] {
        match files(dir) {
            Ok(found) => found
                .into_iter()
                .for_each(|(name, raw)| add(Some(name), raw)),
            // Before the first canary is replaced, the second folder isn't there.
            Err(e) if !required && e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => whole = false,
        }
    }
    match std::fs::read(&cfg.signed) {
        Ok(raw) => add(None, raw),
        Err(_) => whole = false,
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.at));
    (out, whole)
}

/// The day a canary was due again, if the next one (or today) is later than that, and by how much.
fn late(from: i64, every: i64, to: i64) -> Option<(String, String)> {
    let due = from + every * DAY;
    let days = to.div_euclid(DAY) - due.div_euclid(DAY);
    (to > due).then(|| {
        let by = match days {
            0 => "less than one day".into(),
            1 => "1 day".into(),
            n => format!("{n} days"),
        };
        (day(due), by)
    })
}

/// What a reader must see of the signed canary `all[i]`: what is wrong with it, or different from the signed one before
/// it, each with a short name. Then the changes in the words, and the day of the one before.
#[derive(Default)]
struct Look {
    alarms: Vec<(&'static str, String)>,
    changes: Vec<String>,
    before: Option<String>,
}

fn look(all: &[Entry], i: usize) -> Look {
    let What::Signed { text, key, revoked } = &all[i].what else {
        return Look::default();
    };
    let (at, new) = (all[i].at, read(text));
    let mut alarms = Vec::new();
    if *revoked {
        alarms.push((
            "a revoked key",
            "The owner of this key revoked it. A signature by a revoked key is not proof.".into(),
        ));
    }
    if let Some(date) = new.date
        && (date.div_euclid(DAY) - at.div_euclid(DAY)).abs() > 1
    {
        alarms.push((
            "two dates",
            format!(
                "The date in the text is {}, but the date of the signature is {}.",
                day(date),
                day(at)
            ),
        ));
    }
    let Some((e, (old, old_key))) = all[i + 1..].iter().find_map(|e| Some((e, e.signed()?))) else {
        return Look {
            alarms,
            ..Look::default()
        };
    };
    let (of, old) = (day(e.at), read(old));
    if old_key != key {
        alarms.push((
            "a different key",
            format!("This is not the key of the canary of {of}."),
        ));
    }
    if old.date.is_some() && new.date.is_none() {
        alarms.push((
            "no date in the text",
            format!("The title has no date. The canary of {of} had one."),
        ));
    }
    match (old.height, new.height) {
        (Some(_), None) => alarms.push((
            "no Bitcoin block",
            format!("The text has no Bitcoin block. The canary of {of} had one."),
        )),
        // The same block again is normal only for a canary that was signed again at once.
        (Some(a), Some(b)) if b < a || (b == a && at - e.at > DAY) => {
            alarms.push((
                "an old Bitcoin block",
                format!("The Bitcoin block is not newer than the one in the canary of {of}."),
            ));
        }
        _ => {}
    }
    let changes = changes(&old.words, &new.words);
    if !changes.is_empty() {
        alarms.push((
            "the words changed",
            format!("The words are not the same as in the canary of {of}."),
        ));
    }
    Look {
        alarms,
        changes,
        before: Some(of),
    }
}

/// The day of the newest signed canary, if the site shows an older one as its canary (`live`).
fn newer_than_live(all: &[Entry], live: &[u8]) -> Option<String> {
    let live = all
        .iter()
        .position(|e| e.signed().is_some() && e.raw == live)?;
    let newest = all.iter().position(|e| e.signed().is_some())?;
    (newest < live).then(|| day(all[newest].at))
}

fn alarm(text: &str) -> String {
    format!("<p class=\"err\"><strong>{text}</strong></p>\n")
}

fn archive_body(config: &Config, cfg: &CanaryConfig, now: i64) -> String {
    let (all, whole) = entries(config, cfg, now);
    let (mut notes, unread, notes_whole) = notes(config, cfg, now);
    let mut signals = Vec::new();
    if !whole || !notes_whole {
        signals.push(
            "We cannot read a part of the archive at this time, so this page is not complete."
                .into(),
        );
    }
    if let Some(newest) = newer_than_live(&all, &std::fs::read(&cfg.signed).unwrap_or_default()) {
        signals.push(format!("The <a href=\"/canary\">canary page</a> shows an old canary. The canary of {newest} is newer."));
    }
    let mut list = String::new();
    let mut compared = false;
    // Bad files are no proof that a canary was on time.
    let mut newer = (now, None);
    for (i, e) in all.iter().enumerate() {
        let date = day(e.at);
        if !matches!(e.what, What::Bad { .. }) {
            let every = e.signed().and_then(|(text, _)| promised(text));
            if let Some((due, by)) = late(e.at, every.unwrap_or(cfg.every_days), newer.0) {
                let (title, next) = match &newer.1 {
                    Some(n) => (
                        format!("No canary from {due} to {n}"),
                        format!("The next one is of {n}, {by} late."),
                    ),
                    None => (
                        format!("No canary since {due}"),
                        format!("There is no newer one. It is {by} late."),
                    ),
                };
                signals.push(format!("<a href=\"#late{i}\">{title}</a>"));
                let mut body = alarm(&format!(
                    "The canary of {date} was due again by {due}. {next}"
                ));
                // A note is about this gap only if its signed text names the three days. Its file name proves nothing.
                let days = [Some(&date), Some(&due), newer.1.as_ref()];
                let here = |n: &mut Note| {
                    days.iter()
                        .all(|d| d.is_some_and(|d| n.text.contains(d.as_str())))
                };
                for n in notes.extract_if(.., here) {
                    let p = jsdate::parts(n.at);
                    body.push_str(&format!(
                        "<p>We signed a note about this gap on {} at {:02}:{:02} UTC, with the key <code>{}</code>. The gap stays.</p>\n{}\n<p>File: <a href=\"/canary/archive/notes/{}\">the signed note</a>.</p>",
                        day(n.at), p.hour, p.minute, esc(&n.key), text_html(&n.text), esc(&n.file)
                    ));
                }
                list.push_str(&format!(
                    "<section class=\"panel canary\"><h2 id=\"late{i}\">{title}</h2>\n{body}</section>\n"
                ));
            }
            newer = (e.at, Some(date.clone()));
        }
        let name = esc(e.file.as_deref().unwrap_or("canary.asc"));
        let title = match e.what {
            What::Bad { .. } => format!("File {name}"),
            _ => format!("Canary of {date}"),
        };
        let link = match (&e.file, e.differs) {
            (None, _) => "/canary.asc".into(),
            (_, true) => format!("/canary/archive/server/{name}"),
            (_, false) => format!("/canary/archive/{name}"),
        };
        let mut signal =
            |what: &str| signals.push(format!("<a href=\"#c{i}\">{title}: {what}</a>"));
        let mut body = String::new();
        if e.differs {
            signal("our two copies are different");
            body.push_str(&alarm("Our server and our code repository each have a file with this name, and the two are different. This is the one from the server."));
        }
        match &e.what {
            What::Lost => {
                signal("the signed file is not here");
                body.push_str(&alarm(
                    "We signed a canary on this day, but we do not have its signed file.",
                ));
                body.push_str("<p>This line has no signature, so it does not prove anything.</p>");
            }
            What::Bad { raw, note } => {
                let (short, text) = if *note {
                    (
                        "a note in the place of a canary",
                        "This file is a signed note. It is not a canary.",
                    )
                } else {
                    (
                        "no good signature",
                        "This file is not a canary with a good signature by one of our keys.",
                    )
                };
                signal(short);
                body.push_str(&alarm(text));
                body.push_str(&format!(
                    "<details><summary>read the text of {name}</summary><div class=\"panel canary\"><p>{}</p></div></details>",
                    esc(raw)
                ));
                if name.ends_with(".asc") {
                    body.push_str(&format!("\n<p>File: <a href=\"{link}\">{name}</a>.</p>"));
                }
            }
            What::Signed { text, key, .. } => {
                let p = jsdate::parts(e.at);
                body.push_str(&format!(
                    "<p class=\"ok\">The signature is good.</p>\n<p>Signed {date} at {:02}:{:02} UTC by the key <code>{}</code>.</p>\n",
                    p.hour, p.minute, esc(key)
                ));
                let look = look(&all, i);
                for (what, text) in &look.alarms {
                    signal(what);
                    body.push_str(&alarm(text));
                }
                compared |= look.before.is_some();
                body.push_str(&match &look.before {
                    None => "<p>There is no earlier file to compare the words with.</p>\n".into(),
                    Some(of) if look.changes.is_empty() => {
                        format!("<p>The words are the same as in the canary of {of}.</p>\n")
                    }
                    Some(_) => format!("<ul>{}</ul>\n", look.changes.concat()),
                });
                let read = read(text);
                body.push_str(&format!(
                    "<p class=\"hint\">Apart from the words: date in the text {}, Bitcoin block {}.</p>\n",
                    read.date.map_or("none".into(), day),
                    read.height.map_or("none".into(), |h| h.to_string())
                ));
                let key_link = if config
                    .static_dir
                    .join(format!("canary/keys/{key}.asc"))
                    .is_file()
                {
                    format!("/canary/archive/keys/{key}.asc")
                } else {
                    "/canary/key.asc".into()
                };
                body.push_str(&format!(
                    "<details><summary>read the full text of {date}</summary>{}</details>\n<p>Files: <a href=\"{link}\">the signed canary of {date}</a> and <a href=\"{key_link}\">its public key</a>.</p>",
                    text_html(text)
                ));
            }
        }
        list.push_str(&format!(
            "<section class=\"panel canary\"><h2 id=\"c{i}\">{title}</h2>\n{body}</section>\n"
        ));
    }
    for file in unread.into_iter().chain(notes.into_iter().map(|n| n.file)) {
        signals.push(format!(
            "We do not show the note {}: it has no good signature, or it is not about a gap on this page.",
            esc(&file)
        ));
    }
    let signals = match (signals.is_empty(), compared) {
        (false, _) => format!(
            "<h2>Look at these</h2>\n<ul class=\"canary\"><li>{}</li></ul>",
            signals.join("</li><li>")
        ),
        (true, true) => {
            "<p class=\"ok\">The words did not change, and no canary was late.</p>".into()
        }
        (true, false) => "<p>There is only one canary, so there is nothing to compare.</p>".into(),
    };
    format!(
        "<h1>canary archive</h1>
<p class=\"sub\">Each signed <a href=\"/canary\">canary</a> that we have, with the newest first, and what changed in its words.</p>
<p>A canary that is late, or that loses a statement, can be a warning. We show each change and each gap. A signed note can give a reason for a gap, but it does not remove the gap. Draw your own conclusions.</p>
{signals}
{list}<h2>How to check this page</h2>
<div class=\"canary\"><p>Each day, GitHub copies a new canary from this site to <a href=\"{REPOSITORY}\">our public code repository</a>. If a canary is there and not here, or if it is different there, do not trust this page.</p>
<p>To check a signature, download the signed canary and its public key. Then use <code>gpg --import</code> on the key and <code>gpg --verify</code> on the canary.</p>
<p>The full text has the newest Bitcoin block at the time of the signature. Look for that block on a site that shows Bitcoin blocks. If the hash is the same, nobody signed that text before the block existed.</p></div>"
    )
}

// ── The page of the live canary ──

/// What the canary page says, from the files and the clock. Every failure is shown, never hidden.
/// `deploy/n3xu5d-watch.sh` looks for "Current", "Overdue", "does not verify" and "can't be read" here.
fn canary_body(config: &Config, cfg: &CanaryConfig, now: i64) -> String {
    let help = "<p><a href=\"/canary/archive\">The archive</a> has the earlier canaries, and shows each change in the words.</p>
<p class=\"hint\">Check it yourself: download <a href=\"/canary.asc\">the signed canary</a> and <a href=\"/canary/key.asc\">the signing key</a>, then <code>gpg --import key.asc</code> and <code>gpg --verify canary.asc</code>. Compare the key's fingerprint with one you got another way.</p>";
    let warn = |msg: &str| {
        format!(
            "<h1>canary</h1>\n<p class=\"err\" role=\"alert\"><strong>{msg}</strong></p>\n<p>Draw your own conclusions. This page doesn't hide a failed or late canary.</p>\n{help}"
        )
    };
    let (Ok(signed), Ok(key)) = (
        std::fs::read_to_string(&cfg.signed),
        std::fs::read_to_string(&cfg.signer),
    ) else {
        return warn("The canary can't be read right now.");
    };
    let Ok(cert) = Cert::from_armored(&key) else {
        return warn("The canary's signing key can't be read right now.");
    };
    let Ok(v) = cert.verify_clearsigned(&signed, now) else {
        return warn("The canary's signature does not verify.");
    };
    if is_note(&v.text) {
        return warn("The canary can't be read right now: the file in its place is a note.");
    }
    let due = v.signed_at + cfg.every_days * DAY;
    let state = if now > due {
        format!(
            "<p class=\"err\" role=\"alert\"><strong>Overdue.</strong> It was due by {}. Draw your own conclusions.</p>",
            day(due)
        )
    } else {
        format!(
            "<p class=\"ok\">Current. The next one is due by {}.</p>",
            day(due)
        )
    };
    let (all, _) = entries(config, cfg, now);
    let here = all.iter().position(|e| e.raw == signed.as_bytes());
    let mut alarms: String = here
        .map(|i| look(&all, i).alarms)
        .into_iter()
        .flatten()
        .map(|(_, text)| alarm(&text))
        .collect();
    if let Some(newest) = newer_than_live(&all, signed.as_bytes()) {
        alarms.push_str(&alarm(&format!(
            "This is an old canary. The archive has a newer one, of {newest}."
        )));
    }
    if !alarms.is_empty() {
        alarms.push_str("<p><a href=\"/canary/archive\">See the archive.</a></p>\n");
    }
    format!(
        "<h1>canary</h1>\n{state}\n{alarms}{}\n<p class=\"hint\">Signed {} by the key <code>{}</code>; the signature was checked just now.</p>\n{help}",
        text_html(&v.text),
        day(v.signed_at),
        esc(&cert.fingerprint()),
    )
}

// ── The routes ──

async fn page(
    state: AppState,
    t: Tenant,
    app: Result<App, AppError>,
    title: &str,
    body: fn(&Config, &CanaryConfig, i64) -> String,
) -> Response {
    let config = &state.0.config;
    let Some(cfg) = config.canary.as_ref() else {
        return AppError::not_found().into_response();
    };
    let body = body(config, cfg, crate::idp::now_secs() as i64);
    policy(&state, &t, app, title, &body)
}

async fn canary(
    State(state): State<AppState>,
    Extension(t): Extension<Tenant>,
    app: Result<App, AppError>,
) -> Response {
    page(state, t, app, "canary", canary_body).await
}

async fn archive(
    State(state): State<AppState>,
    Extension(t): Extension<Tenant>,
    app: Result<App, AppError>,
) -> Response {
    page(state, t, app, "canary archive", archive_body).await
}

/// The first file of `dirs` with exactly this name. The name is only compared, never made into a path.
fn named(dirs: &[PathBuf], name: &str) -> Option<Vec<u8>> {
    dirs.iter()
        .flat_map(|d| files(d).unwrap_or_default())
        .find(|(n, _)| n == name && n.ends_with(".asc"))
        .map(|(_, bytes)| bytes)
}

fn text_file(bytes: Option<Vec<u8>>) -> Response {
    match bytes {
        Some(b) => ([(CONTENT_TYPE, "text/plain; charset=utf-8")], b).into_response(),
        None => AppError::not_found().into_response(),
    }
}

async fn canary_signed(State(state): State<AppState>) -> Response {
    text_file(
        state
            .0
            .config
            .canary
            .as_ref()
            .and_then(|c| std::fs::read(&c.signed).ok()),
    )
}

async fn canary_key(State(state): State<AppState>) -> Response {
    text_file(
        state
            .0
            .config
            .canary
            .as_ref()
            .and_then(|c| std::fs::read(&c.signer).ok()),
    )
}

async fn archive_file(State(state): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    let config = &state.0.config;
    text_file(
        config
            .canary
            .as_ref()
            .and_then(|c| named(&folders(config, c), &name)),
    )
}

/// The server's own file, for when it is different from the one with the same name in the repository.
async fn archive_server_file(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
) -> Response {
    let config = &state.0.config;
    let server = |c| named(&folders(config, c)[1..], &name);
    text_file(config.canary.as_ref().and_then(server))
}

async fn archive_note(State(state): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    let config = &state.0.config;
    let notes = config.static_dir.join("canary/notes");
    text_file(config.canary.as_ref().and_then(|_| named(&[notes], &name)))
}

async fn archive_key(State(state): State<AppState>, UrlPath(name): UrlPath<String>) -> Response {
    let config = &state.0.config;
    let keys = config.static_dir.join("canary/keys");
    text_file(config.canary.as_ref().and_then(|_| named(&[keys], &name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "2026-02-01.asc";
    const SAME: &str = "2026-03-01.asc";
    const WEAKER: &str = "2026-03-30.asc";
    const NEW_KEY: &str = "2026-05-10.asc";

    fn at(date: &str) -> i64 {
        jsdate::parse(date).unwrap() / 1000
    }

    /// A server with these files: `static/…`, `data/…` and `keys/…`, each from the fixture of that name.
    struct Site(PathBuf, Config);

    impl Site {
        fn new(name: &str, put: &[(&str, &str)]) -> Site {
            let root = std::env::temp_dir().join(format!("canary-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            for dir in ["static/canary/keys", "data", "keys"] {
                std::fs::create_dir_all(root.join(dir)).unwrap();
            }
            let config = Config::from_toml(&format!(
                "listen = \"127.0.0.1:0\"\nstatic_dir = \"{0}/static\"\n[canary]\nsigned = \"{0}/data/canary.asc\"\nsigner = \"{0}/keys/signer.asc\"\n[[tenant]]\ndomain = \"x.test\"\nkind = \"coop\"\n",
                root.display()
            ))
            .unwrap();
            let site = Site(root, config);
            for (to, from) in put {
                site.write(to, &fixture(from));
            }
            site
        }

        fn write(&self, to: &str, what: &[u8]) {
            let to = self.0.join(to);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, what).unwrap();
        }

        fn cfg(&self) -> &CanaryConfig {
            self.1.canary.as_ref().unwrap()
        }

        fn archive(&self, now: &str) -> String {
            archive_body(&self.1, self.cfg(), at(now))
        }
    }

    impl Drop for Site {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!(
            "{}/tests/canary-archive/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    /// The part of the page for the canary of `date`.
    fn part<'a>(page: &'a str, date: &str) -> &'a str {
        let from = page
            .find(&format!(">Canary of {date}</h2>"))
            .or(page.find(&format!(">File {date}.asc</h2>")))
            .unwrap_or_else(|| panic!("no {date}: {page}"));
        page[from..].split("</section>").next().unwrap()
    }

    #[test]
    fn the_history_shows_each_change_and_each_late_canary() {
        let s = Site::new(
            "history",
            &[
                ("static/canary/a.asc", FIRST),
                ("static/canary/keys/one.asc", "one.pub.asc"),
                ("data/canary-archive/b.asc", SAME),
                ("data/canary-archive/c.asc", WEAKER),
                ("data/canary.asc", NEW_KEY),
                ("keys/signer.asc", "two.pub.asc"),
            ],
        );
        let page = s.archive("2026-05-20");
        let order: Vec<_> = ["2026-05-10", "2026-03-30", "2026-03-01", "2026-02-01"]
            .iter()
            .map(|d| page.find(&format!(">Canary of {d}<")).unwrap())
            .collect();
        assert!(order.is_sorted(), "newest first");
        assert_eq!(
            page.matches("The signature is good.").count(),
            4,
            "a key that expired since is good for its time"
        );

        let first = part(&page, "2026-02-01");
        assert!(
            first.contains("There is no earlier file to compare the words with."),
            "{first}"
        );
        let same = part(&page, "2026-03-01");
        assert!(
            same.contains("The words are the same as in the canary of 2026-02-01."),
            "another layout is no change: {same}"
        );
        assert!(
            same.contains("date in the text 2026-03-01, Bitcoin block 102"),
            "{same}"
        );
        assert!(!same.contains("class=\"err\""), "{same}");

        let weaker = part(&page, "2026-03-30");
        assert!(
            weaker.contains(
                "<strong>The words are not the same as in the canary of 2026-03-01.</strong>"
            ),
            "{weaker}"
        );
        assert!(weaker.contains("Changed: statement 1.</strong></p><p>Before: We have <del>not</del> received any &lt;b&gt;order&lt;/b&gt;"), "{weaker}");
        assert!(weaker.contains("Removed: statement 3.</strong></p><p>Before: <del>No one has searched our servers.</del>"), "{weaker}");
        assert!(
            weaker.contains(
                "Added: a paragraph.</strong></p><p>After: <ins>Our onion address: abc.onion</ins>"
            ),
            "{weaker}"
        );
        assert_eq!(
            weaker.matches("<li><p class=\"err\">").count(),
            3,
            "{weaker}"
        );
        assert!(
            weaker.contains("<li><p>Before, this was statement 4. Now it is statement 3: We have not handed data"),
            "{weaker}"
        );
        assert!(!page.contains("<b>"), "the text can't add markup");

        let new_key = part(&page, "2026-05-10");
        assert!(
            new_key.contains("This is not the key of the canary of 2026-03-30."),
            "{new_key}"
        );
        assert!(
            new_key.contains("href=\"/canary.asc\"")
                && new_key.contains("href=\"/canary/key.asc\""),
            "{new_key}"
        );
        assert!(
            page.contains(">No canary from 2026-04-29 to 2026-05-10</h2>"),
            "{page}"
        );
        assert!(
            page.contains("The next one is of 2026-05-10, 11 days late."),
            "{page}"
        );
        assert_eq!(page.matches("<h2 id=\"late").count(), 1);

        // Everything to look at is at the top too, as a link that has a target.
        let top = page.split("<section").next().unwrap();
        for signal in [
            "2026-05-10: a different key",
            "2026-03-30: the words changed",
            "No canary from 2026-04-29",
        ] {
            assert!(top.contains(signal), "{signal}: {top}");
        }
        for link in top.split("href=\"#").skip(1) {
            let id = link.split('"').next().unwrap();
            assert_eq!(page.matches(&format!("id=\"{id}\"")).count(), 1, "{id}");
        }
        assert!(
            s.archive("2026-06-10")
                .contains(">No canary since 2026-06-09</h2>"),
            "late now"
        );
    }

    #[test]
    fn nothing_to_see_says_so() {
        let s = Site::new(
            "quiet",
            &[
                ("static/canary/a.asc", FIRST),
                ("data/canary.asc", SAME),
                ("keys/signer.asc", "one.pub.asc"),
            ],
        );
        let page = s.archive("2026-03-10");
        assert!(
            page.contains("The words did not change, and no canary was late."),
            "{page}"
        );
        assert!(!page.contains("class=\"err\""), "{page}");
    }

    #[test]
    fn a_file_in_two_places_shows_once_and_two_versions_of_it_show_twice() {
        let s = Site::new(
            "twice",
            &[
                ("static/canary/a.asc", FIRST),
                ("data/canary-archive/other-name.asc", FIRST),
                ("data/canary-archive/b.asc", SAME),
                ("data/canary.asc", SAME),
                ("keys/signer.asc", "one.pub.asc"),
            ],
        );
        let page = s.archive("2026-03-10");
        assert_eq!(page.matches(">Canary of ").count(), 2, "{page}");
        s.write(
            "data/canary-archive/a.asc",
            &String::from_utf8(fixture(FIRST))
                .unwrap()
                .replace("We have not handed", "We handed")
                .into_bytes(),
        );
        let page = s.archive("2026-03-10");
        assert_eq!(page.matches(">Canary of ").count(), 2, "{page}");
        assert!(
            page.contains(">File a.asc</h2>")
                && page.contains("href=\"/canary/archive/server/a.asc\""),
            "each version has a link: {page}"
        );
        assert!(page.contains("our two copies are different"), "{page}");
        assert!(
            page.contains("This file is not a canary with a good signature"),
            "{page}"
        );
        assert!(
            page.contains("The signature is good."),
            "the good one stays: {page}"
        );
    }

    #[test]
    fn bad_unknown_lost_and_unreadable_files_are_never_left_out() {
        let s = Site::new(
            "bad",
            &[
                ("data/canary.asc", NEW_KEY),
                ("keys/signer.asc", "two.pub.asc"),
                ("static/canary/2026-02-01.asc", FIRST),
            ],
        );
        s.write("static/canary/2026-04-05.lost", b"");
        s.write("static/canary/2026-04-20.asc", b"\xff<script>");
        s.write("static/canary/README.md", b"not a canary");
        let page = s.archive("2026-05-20");
        assert!(
            part(&page, "2026-02-01").contains("This file is not a canary with a good signature"),
            "no key for it: {page}"
        );
        let bad = part(&page, "2026-04-20");
        assert!(
            bad.contains("This file is not a canary with a good signature")
                && bad.contains("&lt;script&gt;"),
            "{bad}"
        );
        assert!(
            part(&page, "2026-04-05").contains("we do not have its signed file"),
            "{page}"
        );
        assert!(
            page.contains(">No canary from 2026-05-05 to 2026-05-10</h2>"),
            "a bad file is no canary, a lost one was: {page}"
        );
        assert!(
            !page.contains("<p>not a canary"),
            "only the README has no line"
        );
        assert!(!page.contains("not complete"), "{page}");

        std::fs::remove_file(s.0.join("data/canary.asc")).unwrap();
        assert!(
            s.archive("2026-05-20")
                .contains("this page is not complete"),
            "no live canary"
        );
        s.write("data/canary.asc", &fixture(NEW_KEY));
        std::fs::remove_dir_all(s.0.join("static/canary")).unwrap();
        assert!(
            s.archive("2026-05-20")
                .contains("this page is not complete"),
            "no copy from the repository"
        );
    }

    #[test]
    fn a_canary_dated_after_today_is_not_good() {
        let s = Site::new(
            "future",
            &[
                ("data/canary.asc", FIRST),
                ("keys/signer.asc", "one.pub.asc"),
            ],
        );
        assert!(
            s.archive("2026-01-20")
                .contains("This file is not a canary with a good signature")
        );
    }

    #[test]
    fn the_live_page_says_when_the_words_changed() {
        let s = Site::new(
            "live",
            &[
                ("static/canary/a.asc", SAME),
                ("data/canary.asc", WEAKER),
                ("keys/signer.asc", "one.pub.asc"),
            ],
        );
        let page = canary_body(&s.1, s.cfg(), at("2026-04-01"));
        assert!(
            page.contains("Current.")
                && page.contains("The words are not the same as in the canary of 2026-03-01."),
            "{page}"
        );
        s.write("data/canary.asc", &fixture(SAME));
        s.write("static/canary/a.asc", &fixture(FIRST));
        let page = canary_body(&s.1, s.cfg(), at("2026-03-10"));
        assert!(!page.contains("not the same"), "{page}");
        assert!(page.contains("<ol><li value=\"1\">We have not received any &lt;b&gt;order&lt;/b&gt; that came with an instruction"), "{page}");
        // The watch on the server reads this page: no word of the archive may look like an alarm to it.
        assert!(
            !["Overdue", "does not verify", "can't be read"]
                .iter()
                .any(|w| page.contains(w)),
            "{page}"
        );
    }

    #[test]
    fn a_file_with_nothing_or_with_another_name_is_not_left_out() {
        let s = Site::new(
            "odd",
            &[
                ("static/canary/a.asc", FIRST),
                ("keys/signer.asc", "one.pub.asc"),
            ],
        );
        s.write("static/canary/2026-02-20.lost", b"");
        s.write("data/canary-archive/2026-02-25.asc", b"");
        s.write("data/canary-archive/note.txt", b"");
        s.write("data/canary.asc", b"");
        std::os::unix::fs::symlink("nowhere", s.0.join("data/canary-archive/link.asc")).unwrap();
        let page = s.archive("2026-02-28");
        for file in ["2026-02-25.asc", "note.txt", "link.asc", "canary.asc"] {
            assert!(
                page.contains(&format!(">File {file}</h2>")),
                "{file}: {page}"
            );
        }
        assert_eq!(page.matches(": no good signature</a>").count(), 4, "{page}");
    }

    #[test]
    fn an_old_text_signed_again_does_not_look_new() {
        let s = Site::new(
            "stale",
            &[
                ("static/canary/a.asc", FIRST),
                ("data/canary.asc", "2026-03-05.asc"),
                ("keys/signer.asc", "one.pub.asc"),
            ],
        );
        let both = |s: &Site| {
            [
                s.archive("2026-03-06"),
                canary_body(&s.1, s.cfg(), at("2026-03-06T13:00Z")),
            ]
        };
        for page in both(&s) {
            assert!(page.contains("The date in the text is 2026-02-01, but the date of the signature is 2026-03-05."), "{page}");
            assert!(
                page.contains(
                    "The Bitcoin block is not newer than the one in the canary of 2026-02-01."
                ),
                "{page}"
            );
        }
        s.write("data/canary.asc", &fixture("2026-03-06.asc"));
        for page in [
            s.archive("2026-03-07"),
            canary_body(&s.1, s.cfg(), at("2026-03-07")),
        ] {
            assert!(
                page.contains("The title has no date. The canary of 2026-02-01 had one."),
                "{page}"
            );
            assert!(
                page.contains("The text has no Bitcoin block. The canary of 2026-02-01 had one."),
                "{page}"
            );
        }
    }

    #[test]
    fn a_canary_signed_again_at_once_is_no_alarm() {
        let s = Site::new(
            "again",
            &[
                ("static/canary/a.asc", "2026-03-08.asc"),
                ("data/canary.asc", "2026-03-08-again.asc"),
                ("keys/signer.asc", "one.pub.asc"),
            ],
        );
        for page in [
            s.archive("2026-03-10"),
            canary_body(&s.1, s.cfg(), at("2026-03-10")),
        ] {
            assert!(!page.contains("class=\"err\""), "{page}");
        }
        // The same bad file in both folders is bad, and it is not different.
        s.write("static/canary/bad.asc", b"bad");
        s.write("data/canary-archive/bad.asc", b"bad");
        assert!(!s.archive("2026-03-10").contains("are different"));
    }

    #[test]
    fn an_old_canary_in_place_of_a_newer_one_shows_on_both_pages() {
        let s = Site::new(
            "back",
            &[
                ("static/canary/b.asc", SAME),
                ("data/canary.asc", FIRST),
                ("keys/signer.asc", "one.pub.asc"),
            ],
        );
        assert!(
            s.archive("2026-03-02")
                .contains("shows an old canary. The canary of 2026-03-01 is newer.")
        );
        let page = canary_body(&s.1, s.cfg(), at("2026-03-02"));
        assert!(
            page.contains("This is an old canary. The archive has a newer one, of 2026-03-01."),
            "{page}"
        );
    }

    #[test]
    fn a_signed_note_shows_at_its_gap_and_changes_nothing_else() {
        let site = |name: &str, note: &str| {
            let s = Site::new(
                name,
                &[
                    ("static/canary/a.asc", WEAKER),
                    ("static/canary/keys/one.asc", "one.pub.asc"),
                    ("data/canary.asc", NEW_KEY),
                    ("keys/signer.asc", "two.pub.asc"),
                ],
            );
            s.write("static/canary/notes/n.txt", b"the text to sign");
            let without = s.archive("2026-06-20");
            s.write("static/canary/notes/n.asc", &fixture(note));
            (s, without)
        };
        let (s, without) = site("note", "note-2026-05-12.asc");
        let page = s.archive("2026-06-20");
        let gap = page
            .split("<h2 id=\"late")
            .skip(1)
            .find(|p| p.contains("from 2026-04-29 to 2026-05-10"))
            .unwrap();
        let gap = gap.split("</section>").next().unwrap();
        assert!(
            gap.contains("The next one is of 2026-05-10, 11 days late."),
            "the gap stays: {gap}"
        );
        assert!(
            gap.contains("We signed a note about this gap on 2026-05-12 at 12:00 UTC"),
            "{gap}"
        );
        assert!(
            gap.contains("<p>We forgot &lt;b&gt;it&lt;/b&gt;.</p>")
                && gap.contains("href=\"/canary/archive/notes/n.asc\""),
            "{gap}"
        );
        assert_eq!(
            page.matches("We forgot").count(),
            1,
            "at one place only: {page}"
        );
        // All else is as it was: the same list at the top, and late now since 30 days after the canary, not after the note.
        let top = |p: &str| p.split("<section").next().unwrap().to_string();
        assert_eq!(top(&page), top(&without));
        assert!(page.contains(">No canary since 2026-06-09</h2>"), "{page}");

        // Not shown: about a different gap, not signed, a canary, or changed.
        let refused = "We do not show the note n.asc";
        for (i, other) in ["note-2026-05-13.asc", "one.pub.asc", FIRST]
            .iter()
            .enumerate()
        {
            let (s, _) = site(&format!("note{i}"), other);
            let page = s.archive("2026-06-20");
            assert!(
                page.contains(refused) && !page.contains("We signed a note"),
                "{other}: {page}"
            );
        }
        let (s, _) = site("note-changed", "note-2026-05-12.asc");
        let text = String::from_utf8(fixture("note-2026-05-12.asc")).unwrap();
        s.write(
            "static/canary/notes/n.asc",
            text.replace("We forgot", "They forgot").as_bytes(),
        );
        assert!(s.archive("2026-06-20").contains(refused));

        std::fs::remove_dir_all(s.0.join("static/canary/notes")).unwrap();
        assert!(
            !s.archive("2026-06-20").contains("not complete"),
            "no notes at all is normal"
        );
        s.write("static/canary/notes", b"a file");
        assert!(
            s.archive("2026-06-20")
                .contains("this page is not complete")
        );
    }

    #[test]
    fn a_note_is_never_a_canary() {
        let s = Site::new(
            "note-as-canary",
            &[
                ("static/canary/a.asc", WEAKER),
                ("static/canary/2026-05-12.asc", "note-2026-05-12.asc"),
                ("static/canary/keys/one.asc", "one.pub.asc"),
                ("data/canary.asc", "note-2026-05-12.asc"),
                ("keys/signer.asc", "two.pub.asc"),
            ],
        );
        let page = canary_body(&s.1, s.cfg(), at("2026-05-13"));
        assert!(
            page.contains("can't be read right now") && !page.contains("Current"),
            "the watch sees it: {page}"
        );
        let page = s.archive("2026-05-13");
        assert!(
            page.contains("File 2026-05-12.asc: a note in the place of a canary</a>"),
            "{page}"
        );
        assert!(
            page.contains(">No canary since 2026-04-29</h2>"),
            "it does not end the gap: {page}"
        );
    }

    #[test]
    fn a_revoked_key_shows() {
        let s = Site::new(
            "revoked",
            &[
                ("static/canary/a.asc", FIRST),
                ("data/canary.asc", SAME),
                ("keys/signer.asc", "one.revoked.asc"),
            ],
        );
        let page = s.archive("2026-04-20");
        assert_eq!(page.matches(": a revoked key</a>").count(), 2, "{page}");
        assert!(
            !s.archive("2026-03-05").contains("revoked"),
            "not before the revocation"
        );

        // Also when the server has an old copy of the key that does not know it, and then no note by this key shows.
        s.write("static/canary/keys/one.asc", &fixture("one.revoked.asc"));
        s.write("keys/signer.asc", &fixture("one.pub.asc"));
        assert_eq!(
            s.archive("2026-04-20")
                .matches(": a revoked key</a>")
                .count(),
            2
        );
        s.write("static/canary/a.asc", &fixture(WEAKER));
        s.write("static/canary/b.asc", &fixture(FIRST));
        s.write("data/canary.asc", &fixture(NEW_KEY));
        s.write("static/canary/keys/two.asc", &fixture("two.pub.asc"));
        s.write("static/canary/notes/n.asc", &fixture("note-2026-04-09.asc"));
        assert!(
            s.archive("2026-05-20")
                .contains("We do not show the note n.asc")
        );
        s.write("static/canary/keys/one.asc", &fixture("one.pub.asc"));
        assert!(
            s.archive("2026-05-20")
                .contains("We signed a note about this gap on 2026-04-09"),
            "the key alone made the difference"
        );
    }

    #[test]
    fn one_canary_is_nothing_to_compare() {
        let s = Site::new(
            "one",
            &[
                ("data/canary.asc", FIRST),
                ("keys/signer.asc", "one.pub.asc"),
            ],
        );
        let page = s.archive("2026-02-02");
        assert!(
            page.contains("There is only one canary, so there is nothing to compare."),
            "{page}"
        );
    }

    #[test]
    fn a_number_is_a_statement_only_in_its_place() {
        let changed = |a: &str, b: &str| changes(&read(a).words, &read(b).words);
        assert!(
            text_html("1. a\n2. b\n\nc")
                .contains("<ol><li value=\"1\">a</li><li value=\"2\">b</li></ol><p>c</p>")
        );
        assert!(
            text_html("1. a\n\n3. b").contains("</ol><p>3. b</p>"),
            "a gap shows"
        );
        let count = |n: u32| {
            format!("1. The number of secret orders is\n   {n}. We will say if this changes.")
        };
        assert_eq!(blocks(&count(0)).len(), 1);
        for n in 1..4 {
            assert!(!changed(&count(0), &count(n)).is_empty(), "0 to {n}");
        }
        for odd in ["a b c", "+1. a b c", "01. a b c"] {
            assert!(!changed("1. a b c", odd).is_empty(), "{odd}");
        }
        assert!(changed("1. a b\n   c", "1. a\n\n\n").len() == 1);
        assert!(changed("", "").is_empty());
        assert_eq!(changed("a b", "").len(), 1);
    }

    #[test]
    fn only_the_exact_date_and_block_are_apart_from_the_words() {
        let block = |height: &str| {
            format!(
                "Latest Bitcoin block at signing: height {height}, hash {}",
                "a".repeat(64)
            )
        };
        let parts = |text: &str| {
            let r = read(text);
            (r.words.len(), r.date.map(day), r.height)
        };
        let seven = block("7");
        assert_eq!(
            parts(&format!("T, 2026-01-02\n\nx\n\n{seven}")),
            (2, Some("2026-01-02".into()), Some(7))
        );
        assert_eq!(
            parts(&format!(
                "T, 2026-02-31\n\n{seven} and we lied\n\n{seven}\n\n{seven}"
            )),
            (3, None, Some(7))
        );
        for odd in ["", "+7", "07", "7 "] {
            assert_eq!(
                parts(&format!("T\n\n{}", block(odd))),
                (2, None, None),
                "{odd:?}"
            );
        }
        assert_eq!(
            parts(&format!("T\n\n1. {seven}")),
            (2, None, None),
            "a statement"
        );
    }

    #[test]
    fn the_text_says_when_it_is_due_again() {
        assert_eq!(
            promised("This is re-signed at least every 30 days. If"),
            Some(30)
        );
        assert_eq!(promised("every year, every 0 days, every -3 days"), None);
        let mut s = Site::new(
            "promise",
            &[
                ("data/canary.asc", FIRST),
                ("keys/signer.asc", "one.pub.asc"),
            ],
        );
        assert!(
            s.archive("2026-03-10")
                .contains("No canary since 2026-03-03")
        );
        s.1.canary.as_mut().unwrap().every_days = 90;
        assert!(
            !s.archive("2026-03-10").contains("No canary since"),
            "this text has no number, so the config counts"
        );
    }
}
