//! `n3x smoke`: runs `scenarios/**/*.toml` against a server. Format: `scenarios/README.md`.

use anyhow::{Context, Result, bail};
use regex::Regex;
use reqwest::blocking::{Client, Response};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::redirect::Policy;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scenario {
    name: String,
    #[serde(default = "default_host")]
    host: String,
    #[serde(default = "default_true")]
    reset: bool,
    /// Which servers this scenario applies to (`reference`, `n3xu5d`). Default: both.
    /// Used where the port deliberately diverges, e.g. login at the IdP (RS-22).
    servers: Option<Vec<String>>,
    #[serde(rename = "step")]
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    name: String,
    #[serde(default = "default_method")]
    method: String,
    path: String,
    #[serde(rename = "as")]
    as_user: Option<String>,
    form: Option<BTreeMap<String, String>>,
    json: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    client_ip: Option<String>,
    #[serde(default)]
    expect: Expect,
    #[serde(default)]
    capture: BTreeMap<String, Capture>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Expect {
    status: Option<StatusSpec>,
    location: Option<String>,
    location_prefix: Option<String>,
    location_regex: Option<String>,
    #[serde(default)]
    contains: Vec<String>,
    #[serde(default)]
    not_contains: Vec<String>,
    region: Option<String>,
    body_prefix: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    headers_absent: Vec<String>,
    #[serde(default)]
    header_not_contains: BTreeMap<String, String>,
    #[serde(default)]
    set_cookie: Vec<String>,
    #[serde(default)]
    json: BTreeMap<String, serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StatusSpec {
    One(u16),
    Any(Vec<u16>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Capture {
    from: String,
    regex: String,
}

#[derive(Deserialize)]
struct Seed {
    session_cookie: String,
    users: Vec<SeedUser>,
}

#[derive(Deserialize)]
struct SeedUser {
    handle: String,
    session: Option<String>,
}

fn default_host() -> String {
    "n3xu5.art".into()
}
fn default_true() -> bool {
    true
}
fn default_method() -> String {
    "GET".into()
}

/// What a step got back, flattened so checks don't need the live response.
struct Got {
    status: u16,
    headers: HeaderMap,
    body: String,
}

impl Got {
    fn header(&self, name: &str) -> Option<String> {
        let all: Vec<_> = self
            .headers
            .get_all(name)
            .iter()
            .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
            .collect();
        (!all.is_empty()).then(|| all.join(", "))
    }
    fn set_cookies(&self) -> Vec<(String, String)> {
        self.headers
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| {
                let s = String::from_utf8_lossy(v.as_bytes());
                let pair = s.split(';').next()?.trim();
                let (k, v) = pair.split_once('=')?;
                let expired = s.to_ascii_lowercase().contains("max-age=0");
                Some((
                    k.to_string(),
                    if expired {
                        String::new()
                    } else {
                        v.to_string()
                    },
                ))
            })
            .collect()
    }
}

pub fn run(base: &str, server: &str, dir: &Path, only: Option<&str>) -> Result<bool> {
    let base = base.trim_end_matches('/');
    let seed: Seed = serde_json::from_str(
        &std::fs::read_to_string(dir.join("seed.json")).context("reading seed.json")?,
    )
    .context("parsing seed.json")?;
    let sessions: BTreeMap<_, _> = seed
        .users
        .iter()
        .filter_map(|u| Some((u.handle.clone(), u.session.clone()?)))
        .collect();
    let client = Client::builder().redirect(Policy::none()).build()?;

    let mut files = Vec::new();
    collect(dir, &mut files)?;
    files.sort();
    let (mut passed, mut failed) = (0usize, 0usize);

    for (i, file) in files.iter().enumerate() {
        let rel = file.strip_prefix(dir).unwrap_or(file).display().to_string();
        let sc: Scenario = toml::from_str(&std::fs::read_to_string(file)?)
            .with_context(|| format!("parsing {rel}"))?;
        if only.is_some_and(|o| !rel.contains(o) && !sc.name.contains(o)) {
            continue;
        }
        if let Some(servers) = &sc.servers {
            for s in servers {
                if s != "reference" && s != "n3xu5d" {
                    bail!("{rel}: unknown server {s:?} in `servers`");
                }
            }
            if !servers.iter().any(|s| s == server) {
                println!("{rel} — {} (skipped: not for {server})", sc.name);
                continue;
            }
        }
        println!("{rel} — {}", sc.name);
        if sc.reset {
            let r = client.post(format!("{base}/__test/reset")).send()?;
            if !r.status().is_success() {
                bail!(
                    "{base}/__test/reset answered {} — is the server running in test mode?",
                    r.status()
                );
            }
        }
        let default_ip = format!("10.77.{}.{}", i / 250, i % 250 + 1);
        let mut jar: BTreeMap<String, String> = BTreeMap::new();
        let mut vars: BTreeMap<String, String> = BTreeMap::new();

        for step in &sc.steps {
            let failures = match run_step(
                &client,
                base,
                &sc.host,
                &default_ip,
                &seed.session_cookie,
                &sessions,
                &mut jar,
                &mut vars,
                step,
            ) {
                Ok(f) => f,
                Err(e) => vec![format!("{e:#}")],
            };
            if failures.is_empty() {
                passed += 1;
                println!("  ok    {}", step.name);
            } else {
                failed += 1;
                println!("  FAIL  {}", step.name);
                for f in failures {
                    println!("          {f}");
                }
            }
        }
    }
    println!(
        "\n{passed} passed, {failed} failed ({} scenario files)",
        files.len()
    );
    Ok(failed == 0 && passed > 0)
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let p = entry?.path();
        if p.is_dir() {
            // `scenarios/pages/` holds page-parity specs for crates/web/tests/parity.rs, a
            // different format; they're not smoke scenarios.
            if p.file_name().is_some_and(|n| n == "pages") {
                continue;
            }
            collect(&p, out)?;
        } else if p.extension().is_some_and(|e| e == "toml") {
            out.push(p);
        }
    }
    Ok(())
}

fn subst(s: &str, vars: &BTreeMap<String, String>) -> Result<String> {
    let re = Regex::new(r"\$\{([A-Za-z0-9_]+)\}").expect("static regex");
    let mut missing = None;
    let out = re.replace_all(s, |c: &regex::Captures| {
        vars.get(&c[1]).cloned().unwrap_or_else(|| {
            missing = Some(c[1].to_string());
            String::new()
        })
    });
    match missing {
        Some(m) => bail!("unknown capture ${{{m}}} (captured by an earlier step?)"),
        None => Ok(out.into_owned()),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_step(
    client: &Client,
    base: &str,
    host: &str,
    default_ip: &str,
    session_cookie: &str,
    sessions: &BTreeMap<String, String>,
    jar: &mut BTreeMap<String, String>,
    vars: &mut BTreeMap<String, String>,
    step: &Step,
) -> Result<Vec<String>> {
    let url = format!("{base}{}", subst(&step.path, vars)?);
    let method = reqwest::Method::from_bytes(step.method.to_ascii_uppercase().as_bytes())?;
    let ip = step.client_ip.as_deref().unwrap_or(default_ip);

    let mut cookies = jar.clone();
    if let Some(user) = &step.as_user {
        let token = sessions
            .get(user)
            .with_context(|| format!("seed user {user:?} has no session"))?;
        cookies.insert(session_cookie.to_string(), token.clone());
    }
    let mut headers = HeaderMap::new();
    headers.insert("host", HeaderValue::from_str(host)?);
    headers.insert("cf-connecting-ip", HeaderValue::from_str(ip)?);
    headers.insert("x-forwarded-for", HeaderValue::from_str(ip)?);
    if !cookies.is_empty() {
        let c: Vec<_> = cookies
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        headers.insert("cookie", HeaderValue::from_str(&c.join("; "))?);
    }
    for (k, v) in &step.headers {
        headers.insert(
            HeaderName::from_bytes(k.as_bytes())?,
            HeaderValue::from_str(&subst(v, vars)?)?,
        );
    }

    let mut req = client.request(method, url).headers(headers);
    if let Some(form) = &step.form {
        let form: BTreeMap<_, _> = form
            .iter()
            .map(|(k, v)| Ok((k.clone(), subst(v, vars)?)))
            .collect::<Result<_>>()?;
        req = req.form(&form);
    } else if let Some(json) = &step.json {
        req = req
            .header("content-type", "application/json")
            .body(subst(json, vars)?);
    }
    let got = flatten(req.send()?)?;

    for (k, v) in got.set_cookies() {
        jar.insert(k, v);
    }
    let mut failures = check(&step.expect, &got)?;
    for (name, cap) in &step.capture {
        let source = match cap.from.as_str() {
            "location" => got.header("location").unwrap_or_default(),
            "body" => got.body.clone(),
            h if h.starts_with("header:") => got.header(&h[7..]).unwrap_or_default(),
            other => bail!("capture {name}: unknown source {other:?}"),
        };
        let re = Regex::new(&cap.regex)?;
        // A missed capture is reported with the step's other failures, so the cause (often a
        // wrong status) shows instead of only "didn't match".
        match re.captures(&source).and_then(|c| c.get(1)) {
            Some(value) => {
                vars.insert(name.clone(), value.as_str().to_string());
            }
            None => failures.push(format!("capture {name}: {:?} didn't match", cap.regex)),
        }
    }
    Ok(failures)
}

fn flatten(r: Response) -> Result<Got> {
    let status = r.status().as_u16();
    let headers = r.headers().clone();
    let body = String::from_utf8_lossy(&r.bytes()?).into_owned();
    Ok(Got {
        status,
        headers,
        body,
    })
}

fn check(e: &Expect, got: &Got) -> Result<Vec<String>> {
    let mut f = Vec::new();
    match &e.status {
        Some(StatusSpec::One(s)) if got.status != *s => {
            f.push(format!("status {} (want {s})", got.status))
        }
        Some(StatusSpec::Any(v)) if !v.contains(&got.status) => {
            f.push(format!("status {} (want one of {v:?})", got.status))
        }
        _ => {}
    }
    let loc = got.header("location");
    let loc_s = loc.as_deref().unwrap_or("");
    if let Some(want) = &e.location
        && loc_s != want
    {
        f.push(format!("location {loc:?} (want {want:?})"));
    }
    if let Some(want) = &e.location_prefix
        && !loc_s.starts_with(want.as_str())
    {
        f.push(format!("location {loc:?} (want prefix {want:?})"));
    }
    if let Some(re) = &e.location_regex
        && !Regex::new(re)?.is_match(loc_s)
    {
        f.push(format!("location {loc:?} doesn't match {re:?}"));
    }

    let scope = match &e.region {
        Some(re) => match Regex::new(re)?.captures(&got.body).and_then(|c| c.get(1)) {
            Some(m) => m.as_str().to_string(),
            None => {
                f.push(format!("region {re:?} not found in body"));
                String::new()
            }
        },
        None => got.body.clone(),
    };
    let where_ = if e.region.is_some() { "region" } else { "body" };
    for s in &e.contains {
        if !scope.contains(s.as_str()) {
            f.push(format!("{where_} lacks {s:?}"));
        }
    }
    for s in &e.not_contains {
        if scope.contains(s.as_str()) {
            f.push(format!("{where_} unexpectedly contains {s:?}"));
        }
    }
    if let Some(p) = &e.body_prefix
        && !got.body.starts_with(p.as_str())
    {
        let head: String = got.body.chars().take(60).collect();
        f.push(format!("body starts {head:?} (want prefix {p:?})"));
    }

    for (name, want) in &e.headers {
        match got.header(name) {
            Some(v) if v.to_lowercase().contains(&want.to_lowercase()) => {}
            other => f.push(format!(
                "header {name}: {other:?} (want it to contain {want:?})"
            )),
        }
    }
    for name in &e.headers_absent {
        if let Some(v) = got.header(name) {
            f.push(format!("header {name} present ({v:?}), want absent"));
        }
    }
    for (name, bad) in &e.header_not_contains {
        if let Some(v) = got.header(name)
            && v.to_lowercase().contains(&bad.to_lowercase())
        {
            f.push(format!("header {name}: {v:?} contains {bad:?}"));
        }
    }
    let set: Vec<_> = got.set_cookies().into_iter().map(|(k, _)| k).collect();
    for name in &e.set_cookie {
        if !set.contains(name) {
            f.push(format!("cookie {name} not set (got {set:?})"));
        }
    }
    if !e.json.is_empty() {
        match serde_json::from_str::<serde_json::Value>(&got.body) {
            Ok(doc) => {
                for (ptr, want) in &e.json {
                    match doc.pointer(ptr) {
                        Some(v) if v == want => {}
                        other => f.push(format!("json {ptr}: {other:?} (want {want})")),
                    }
                }
            }
            Err(err) => f.push(format!("body is not JSON: {err}")),
        }
    }
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn got(status: u16, headers: &[(&'static str, &str)], body: &str) -> Got {
        let mut h = HeaderMap::new();
        for (k, v) in headers {
            h.append(*k, HeaderValue::from_str(v).unwrap());
        }
        Got {
            status,
            headers: h,
            body: body.into(),
        }
    }

    #[test]
    fn region_scopes_contains() {
        let e: Expect =
            toml::from_str("region = '<div class=\"hub\">(.*?)</div>'\nnot_contains = [\"admin\"]")
                .unwrap();
        let g = got(200, &[], "<nav>admin</nav><div class=\"hub\">mail</div>");
        assert!(check(&e, &g).unwrap().is_empty());
        let g = got(200, &[], "<div class=\"hub\">admin</div>");
        assert_eq!(check(&e, &g).unwrap().len(), 1);
    }

    #[test]
    fn status_location_and_headers() {
        let e: Expect = toml::from_str(
            "status = [302, 303]\nlocation = \"/sso\"\nheaders = { \"x-frame-options\" = \"deny\" }\nheader_not_contains = { \"strict-transport-security\" = \"includeSubDomains\" }",
        )
        .unwrap();
        let ok = got(
            303,
            &[
                ("location", "/sso"),
                ("x-frame-options", "DENY"),
                ("strict-transport-security", "max-age=31536000"),
            ],
            "",
        );
        assert!(check(&e, &ok).unwrap().is_empty());
        let bad = got(
            200,
            &[("strict-transport-security", "max-age=1; includeSubDomains")],
            "",
        );
        assert_eq!(check(&e, &bad).unwrap().len(), 4);
    }

    #[test]
    fn json_pointer_handles_dotted_keys() {
        let e: Expect =
            toml::from_str("json = { \"/m.homeserver/base_url\" = \"https://m.example\" }")
                .unwrap();
        let g = got(
            200,
            &[],
            r#"{"m.homeserver":{"base_url":"https://m.example"}}"#,
        );
        assert!(check(&e, &g).unwrap().is_empty());
    }

    #[test]
    fn set_cookie_parsing_and_expiry() {
        let g = got(
            303,
            &[
                ("set-cookie", "n3xu5_session=abc; Path=/; Secure; HttpOnly"),
                ("set-cookie", "old=; Max-Age=0; Path=/"),
            ],
            "",
        );
        assert_eq!(
            g.set_cookies(),
            vec![
                ("n3xu5_session".into(), "abc".into()),
                ("old".into(), String::new())
            ]
        );
    }

    #[test]
    fn subst_reports_unknown_captures() {
        let mut v = BTreeMap::new();
        v.insert("tid".to_string(), "7".to_string());
        assert_eq!(subst("/board/t/${tid}", &v).unwrap(), "/board/t/7");
        assert!(subst("/x/${nope}", &v).is_err());
    }

    #[test]
    fn scenario_rejects_unknown_fields() {
        let bad = "name = 'x'\n[[step]]\nname = 's'\npath = '/'\nexpcet = {}";
        assert!(toml::from_str::<Scenario>(bad).is_err());
    }
}
