//! Page parity: the same page, as the same seeded member, from the JS reference and from
//! `n3xu5d`, must be **byte-identical** (status, `Location`, `Content-Type` and body). This is the
//! "done when" for every area port (RS-23 … RS-33).
//!
//! Pages are listed in `scenarios/pages/*.toml`, one file per area:
//!
//! ```toml
//! [[page]]
//! path = "/board"
//! as = ["bob", "alice", ""]   # seed sessions to fetch as; "" = signed out
//! host = "n3xu5.art"          # default
//! # regexes whose matches are replaced in both bodies before comparing (timestamps etc.)
//! normalize = ['\d{4}-\d\d-\d\d \d\d:\d\d UTC']
//!
//! # method = "POST" and form = {…} (or json = '…') make the compared request a POST
//!
//! # capture = { token = '/t/([a-z0-9]+)' } takes a value from each server's own response;
//! # `{token}` in later paths is that server's value, and bodies show `{token}` in its place.
//!
//! [[page.setup]]              # run on both servers first, in order (after a reset)
//! method = "POST"
//! path = "/board/f/2/new"
//! as = "bob"
//! form = { title = "hello", body = "first post" }
//! ```
//!
//! The reference runs as a child process (`node scripts/ref-server.mjs --port <free>`);
//! `n3xu5d` runs in-process from `n3xu5d.test.toml`. Both are reset before every page and role,
//! so each check starts from the seed. Every mismatch is collected and reported, with the first
//! places the two bodies part.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use axum::body::{Body, to_bytes};
use axum::http::Request;
use n3xu5_web::config::Config;
use n3xu5_web::fonts::FONT_CSS;
use n3xu5_web::state::AppState;
use regex::Regex;
use serde::Deserialize;
use tower::ServiceExt;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const CLIENT_IP: &str = "10.77.0.1";

#[derive(Deserialize)]
struct PageFile {
    #[serde(default)]
    page: Vec<Page>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Page {
    path: String,
    /// The compared request itself may be a POST (e.g. a validation error page).
    #[serde(default = "get")]
    method: String,
    #[serde(default)]
    form: BTreeMap<String, String>,
    /// A raw JSON body (sent as `application/json`) instead of a form.
    #[serde(default)]
    json: Option<String>,
    /// Values to take from each server's own response (name → regex with one group).
    #[serde(default)]
    capture: BTreeMap<String, String>,
    #[serde(default = "signed_out")]
    r#as: Vec<String>,
    #[serde(default = "default_host")]
    host: String,
    #[serde(default)]
    normalize: Vec<String>,
    #[serde(default)]
    setup: Vec<Step>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Step {
    #[serde(default = "get")]
    method: String,
    path: String,
    #[serde(default)]
    r#as: String,
    #[serde(default)]
    form: BTreeMap<String, String>,
    #[serde(default)]
    json: Option<String>,
    #[serde(default)]
    capture: BTreeMap<String, String>,
}

fn signed_out() -> Vec<String> {
    vec![String::new()]
}
fn default_host() -> String {
    "n3xu5.art".into()
}
fn get() -> String {
    "GET".into()
}

#[derive(Debug, PartialEq, Eq)]
struct Got {
    status: u16,
    location: Option<String>,
    content_type: Option<String>,
    body: Vec<u8>,
}

/// The reference server, killed when dropped.
struct Reference {
    child: Child,
    base: String,
}

impl Drop for Reference {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn start_reference() -> Reference {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let child = Command::new("node")
        .args([
            "--disable-warning=ExperimentalWarning",
            "scripts/ref-server.mjs",
        ])
        .arg(format!("--port={port}"))
        .current_dir(ROOT)
        // Workers run in UTC; without this, node reads a `datetime-local` value as the
        // laptop's local time.
        .env("TZ", "UTC")
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("parity needs `node` (the JS reference runs under it)");
    let r = Reference {
        child,
        base: format!("http://127.0.0.1:{port}"),
    };
    let client = reqwest::Client::new();
    for _ in 0..100 {
        if client.get(&r.base).send().await.is_ok() {
            return r;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the reference server didn't start on {}", r.base);
}

fn form_body(form: &BTreeMap<String, String>) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish()
}

async fn on_reference(client: &reqwest::Client, base: &str, host: &str, step: &Step) -> Got {
    let method = reqwest::Method::from_bytes(step.method.as_bytes()).unwrap();
    let mut req = client
        .request(method, format!("{base}{}", step.path))
        .header("host", host)
        .header("cf-connecting-ip", CLIENT_IP);
    if !step.r#as.is_empty() {
        req = req.header("cookie", format!("n3xu5_session={}", step.r#as));
    }
    if let Some(json) = &step.json {
        req = req
            .header("content-type", "application/json")
            .body(json.clone());
    } else if !step.form.is_empty() {
        req = req
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form_body(&step.form));
    }
    let res = req.send().await.unwrap();
    let h = |n: &str| {
        res.headers()
            .get(n)
            .map(|v| v.to_str().unwrap().to_string())
    };
    let (location, content_type) = (h("location"), h("content-type"));
    Got {
        status: res.status().as_u16(),
        location,
        content_type,
        body: res.bytes().await.unwrap().to_vec(),
    }
}

async fn on_n3xu5d(app: &axum::Router, host: &str, step: &Step) -> Got {
    let mut req = Request::builder()
        .method(step.method.as_str())
        .uri(&step.path)
        .header("host", host)
        .header("x-forwarded-for", CLIENT_IP);
    if !step.r#as.is_empty() {
        req = req.header("cookie", format!("n3xu5_session={}", step.r#as));
    }
    let body = if let Some(json) = &step.json {
        req = req.header("content-type", "application/json");
        Body::from(json.clone())
    } else if step.form.is_empty() {
        Body::empty()
    } else {
        req = req.header("content-type", "application/x-www-form-urlencoded");
        Body::from(form_body(&step.form))
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let h = |n: &str| {
        res.headers()
            .get(n)
            .map(|v| v.to_str().unwrap().to_string())
    };
    let (location, content_type) = (h("location"), h("content-type"));
    Got {
        status: res.status().as_u16(),
        location,
        content_type,
        body: to_bytes(res.into_body(), 1 << 24).await.unwrap().to_vec(),
    }
}

/// The typeface is a deliberate divergence: n3xu5d's pages use Obel Mono (`fonts::FONT_CSS`), the
/// frozen reference doesn't. Applied to both bodies, these put each server's font declarations
/// in one form; nothing else on a page is excused.
fn same_font(s: &str) -> String {
    let mut s = s.replace(FONT_CSS, "");
    for token in [
        "    --font-display:'Cinzel',serif;\n",
        "    --font-body:'Share Tech Mono',ui-monospace,'Courier New',monospace;\n",
    ] {
        s = s.replace(token, "");
    }
    for declaration in [
        "font-family:'Inconsolata',ui-monospace,monospace",
        "font-family:ui-monospace,'Courier New',monospace",
    ] {
        s = s.replace(declaration, "font-family:var(--font-body)");
    }
    s
}

/// The shell is a deliberate divergence too: form fields gained accessible names, and the bar on every page is shorter than the
/// reference's (the rest moved to the home page), with styles of its own for that page.
/// RS-91 adds the date-preference meta, its script, `<time data-unix>` markers and the calendar's
/// own display form; those are deliberate additions the reference doesn't have.
fn same_shell(s: &str) -> String {
    let nav = Regex::new(r#"<nav class="app-nav">.*?</nav>"#).unwrap();
    let css = Regex::new(
        r"(?m)^(@media \(max-width:700px\)\{)?(table)?\.(hub-(head|more|ck)|drive|ck)[^\n]*\n",
    )
    .unwrap();
    let labels = Regex::new(r#"<(input|textarea|select) aria-label="[^"]*""#).unwrap();
    let dates = Regex::new(r#"<meta name="n3xu5-dates"[^>]*>"#).unwrap();
    let datefmt = Regex::new(r#"<script type="module" src="/datefmt.mjs"></script>"#).unwrap();
    let prefs = Regex::new(r#"\n?<details class="display-prefs">[\s\S]*?</details>"#).unwrap();
    let unix = Regex::new(r#" data-unix="\d+""#).unwrap();
    let attach = Regex::new(concat!(
        r#" enctype="multipart/form-data""#,
        r#"|\n  <label for="c-files">[^\n]*"#,
        // The Markdown preview's light card, so it reads as an email on a dark page.
        r#"| style="background:#f6f4fa;color-scheme:light""#
    ))
    .unwrap();
    let split = Regex::new(concat!(
        r#"<script type="module" src="/idp/split.mjs"></script>\n"#,
        r#"|<noscript><p class="fine">With JavaScript off[^\n]*\n"#
    ))
    .unwrap();
    let time = Regex::new(r#"</?time[^>]*>"#).unwrap();
    // Every member can add events now, with a personal calendar, and it says so on the page.
    let add = Regex::new(r#"<a class="cta add-event"[^\n]*\n"#).unwrap();
    let create = Regex::new(concat!(
        r#"(<h2[^>]*>(propose an event|new event)</h2>\n<form method="post" action="/cal/event">[\s\S]*?</form>"#,
        r#"(\n<p class="hint">Calendar events aren't[^\n]*</p>)?"#,
        r#"|<p class="hint">you are not crew on any project yet[^\n]*</p>)"#,
    ))
    .unwrap();
    let s = css
        .replace_all(&nav.replace_all(s, "<nav>"), "")
        .into_owned();
    let s = labels
        .replace_all(&s, "<$1")
        .replace(" for=\"files-input\"", "");
    let s = split.replace_all(&s, "").into_owned();
    let s = attach.replace_all(&s, "").into_owned();
    let s = dates.replace_all(&s, "").into_owned();
    let s = datefmt.replace_all(&s, "").into_owned();
    let s = prefs.replace_all(&s, "").into_owned();
    let s = unix.replace_all(&s, "").into_owned();
    let s = add.replace_all(&s, "").into_owned();
    let s = create.replace_all(&s, "").into_owned();
    // RS-99: the accessible shell is a deliberate divergence from the frozen reference.
    let s = s
        .replace("<a class=\"skip\" href=\"#main\">skip to content</a>", "")
        .replace("<main id=\"main\">", "")
        .replace("</main>", "")
        .replace(
            "\n.skip{position:absolute;left:-999px;top:0;background:var(--bg2);color:var(--fg);padding:.5rem .8rem;z-index:10}.skip:focus{left:0}",
            "",
        )
        .replace(
            "input:focus,textarea:focus{border-color:var(--accent2)}input:focus-visible,textarea:focus-visible{outline:2px solid var(--accent);outline-offset:2px}",
            "input:focus,textarea:focus{outline:none;border-color:var(--accent2)}",
        );
    time.replace_all(&s, "").into_owned()
}

fn normalized(body: &[u8], patterns: &[Regex]) -> Vec<u8> {
    let mut s = same_shell(&same_font(&String::from_utf8_lossy(body)));
    for re in patterns {
        s = re.replace_all(&s, "<normalized>").into_owned();
    }
    s.into_bytes()
}

fn first_difference(a: &[u8], b: &[u8]) -> String {
    let at = a
        .iter()
        .zip(b)
        .position(|(x, y)| x != y)
        .unwrap_or(a.len().min(b.len()));
    let ctx = |s: &[u8]| {
        String::from_utf8_lossy(&s[at.saturating_sub(80)..(at + 80).min(s.len())]).into_owned()
    };
    format!(
        "bodies part at byte {at} (reference {} bytes, n3xu5d {} bytes)\n      reference: {:?}\n      n3xu5d:    {:?}",
        a.len(),
        b.len(),
        ctx(a),
        ctx(b)
    )
}

/// `{name}` in a path → this server's captured value.
fn subst(path: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = path.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// Take `capture`'s values from one server's response (its `Location`, then its body).
fn take_captures(
    capture: &BTreeMap<String, String>,
    got: &Got,
    vars: &mut BTreeMap<String, String>,
    file: &str,
) {
    let text = format!(
        "{}\n{}",
        got.location.as_deref().unwrap_or(""),
        String::from_utf8_lossy(&got.body)
    );
    for (k, re) in capture {
        let re = Regex::new(re).unwrap_or_else(|e| panic!("{file}: capture {k}: {e}"));
        if let Some(c) = re.captures(&text).and_then(|c| c.get(1)) {
            vars.insert(k.clone(), c.as_str().to_string());
        }
    }
}

/// Each server's own captured values shown as `{name}`, so they compare equal.
fn unvar(bytes: &[u8], vars: &BTreeMap<String, String>) -> Vec<u8> {
    let mut s = String::from_utf8_lossy(bytes).into_owned();
    let mut by_len: Vec<_> = vars.iter().filter(|(_, v)| !v.is_empty()).collect();
    by_len.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
    for (k, v) in by_len {
        s = s.replace(v.as_str(), &format!("{{{k}}}"));
    }
    s.into_bytes()
}

fn page_files() -> Vec<PathBuf> {
    let dir = Path::new(ROOT).join("scenarios/pages");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    files.sort();
    files
}

#[tokio::test]
async fn pages_match_the_reference() {
    // Only the files named in PARITY_ONLY (comma-separated substrings), if set.
    let only: Vec<String> = std::env::var("PARITY_ONLY")
        .map(|s| s.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    let reference = start_reference().await;
    let mut config = Config::from_toml(
        &std::fs::read_to_string(Path::new(ROOT).join("n3xu5d.test.toml")).unwrap(),
    )
    .unwrap();
    config.static_dir = Path::new(ROOT).join("static");
    config.seed = Some(Path::new(ROOT).join("scenarios/seed.json"));
    let state = AppState::build(config).await.unwrap();
    let app = n3xu5_web::router(state.clone());
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    let (mut checked, mut failures) = (0, Vec::new());
    for file in page_files() {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        if !only.is_empty() && !only.iter().any(|o| name.contains(o.as_str())) {
            continue;
        }
        let pf: PageFile = toml::from_str(&std::fs::read_to_string(&file).unwrap())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        for page in pf.page {
            let patterns: Vec<Regex> = page
                .normalize
                .iter()
                .map(|p| Regex::new(p).unwrap_or_else(|e| panic!("{name}: {e}")))
                .collect();
            for who in &page.r#as {
                client
                    .post(format!("{}/__test/reset", reference.base))
                    .send()
                    .await
                    .unwrap();
                state.reset().await.unwrap();
                let (mut ref_vars, mut rs_vars) = (BTreeMap::new(), BTreeMap::new());
                for step in &page.setup {
                    let mut ref_step = step.clone();
                    ref_step.path = subst(&step.path, &ref_vars);
                    let mut rs_step = step.clone();
                    rs_step.path = subst(&step.path, &rs_vars);
                    let a = on_reference(&client, &reference.base, &page.host, &ref_step).await;
                    let b = on_n3xu5d(&app, &page.host, &rs_step).await;
                    take_captures(&step.capture, &a, &mut ref_vars, &name);
                    take_captures(&step.capture, &b, &mut rs_vars, &name);
                    let (la, lb) = (
                        a.location
                            .as_deref()
                            .map(|l| unvar(l.as_bytes(), &ref_vars)),
                        b.location.as_deref().map(|l| unvar(l.as_bytes(), &rs_vars)),
                    );
                    if (a.status, &la) != (b.status, &lb) {
                        failures.push(format!(
                            "{name}: setup {} {} as {:?}: reference {} {:?} vs n3xu5d {} {:?}",
                            step.method,
                            step.path,
                            step.r#as,
                            a.status,
                            a.location,
                            b.status,
                            b.location
                        ));
                    }
                }
                let fetch = Step {
                    method: page.method.clone(),
                    path: page.path.clone(),
                    r#as: who.clone(),
                    form: page.form.clone(),
                    json: page.json.clone(),
                    capture: page.capture.clone(),
                };
                let mut ref_fetch = fetch.clone();
                ref_fetch.path = subst(&page.path, &ref_vars);
                let mut rs_fetch = fetch.clone();
                rs_fetch.path = subst(&page.path, &rs_vars);
                let a = on_reference(&client, &reference.base, &page.host, &ref_fetch).await;
                let b = on_n3xu5d(&app, &page.host, &rs_fetch).await;
                take_captures(&page.capture, &a, &mut ref_vars, &name);
                take_captures(&page.capture, &b, &mut rs_vars, &name);
                let a = Got {
                    location: a.location.map(|l| {
                        String::from_utf8_lossy(&unvar(l.as_bytes(), &ref_vars)).into_owned()
                    }),
                    body: unvar(&a.body, &ref_vars),
                    ..a
                };
                let b = Got {
                    location: b.location.map(|l| {
                        String::from_utf8_lossy(&unvar(l.as_bytes(), &rs_vars)).into_owned()
                    }),
                    body: unvar(&b.body, &rs_vars),
                    ..b
                };
                checked += 1;
                let label = format!(
                    "{name}: {} {} as {}",
                    page.method,
                    page.path,
                    if who.is_empty() { "signed-out" } else { who }
                );
                let mut why = Vec::new();
                if a.status != b.status {
                    why.push(format!("status {} vs {}", a.status, b.status));
                }
                if a.location != b.location {
                    why.push(format!("location {:?} vs {:?}", a.location, b.location));
                }
                if a.content_type != b.content_type {
                    why.push(format!(
                        "content-type {:?} vs {:?}",
                        a.content_type, b.content_type
                    ));
                }
                let (ref_body, rs_body) = (
                    normalized(&a.body, &patterns),
                    normalized(&b.body, &patterns),
                );
                if ref_body != rs_body {
                    why.push(first_difference(&ref_body, &rs_body));
                }
                if why.is_empty() {
                    eprintln!("  same   {label}");
                } else {
                    eprintln!("  DIFF   {label}");
                    failures.push(format!("{label}\n    {}", why.join("\n    ")));
                }
            }
        }
    }
    assert!(checked > 0, "no pages checked (PARITY_ONLY={only:?})");
    assert!(
        failures.is_empty(),
        "{} of {checked} page checks differ from the reference:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
    eprintln!("parity: {checked} page checks, all identical");
}
