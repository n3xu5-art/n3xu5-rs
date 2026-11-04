//! `/finances`: the public ledger (no login, by design: anyone can check it), its JSON view for
//! admins, and the admin ledger write `POST /auth/ledger` (RS-29). Byte-identical to the
//! reference's `financialsWeb` / `apiFinancesLedger` / `addLedgerEntry`.
//!
//! Numbers print the JavaScript way (`super::js`): `toFixed(2)` for USD, `Number#toString` for
//! native amounts and in the JSON. BTC and LTC balances come live from public block explorers
//! (the reference's URLs, cached 5 minutes) only when a donation address is configured. XMR is
//! logged by hand on purpose; see the page's own text.
//!
//! The ledger write itself is an admin op, so its route (form and JSON) lives in `super::admin`.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use n3xu5_core::Role;
use serde_json::Value;

use super::js::{number_to_string, to_fixed};
use super::{App, esc};
use crate::error::AppError;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/finances", get(page))
        .route("/api/finances/ledger", get(api_ledger))
}

// The page text, cut from the reference's template literal around its interpolations.
const PAGE_0: &str = "<h1>finances</h1>\n<p class=\"lede\">Every dollar in or out, published as it happens. No login required — that's\nthe point. See <a href=\"https://github.com/N0V4P4X/homepage/blob/main/FINANCES.md\">FINANCES.md</a>\nfor how this works and why crypto-only.</p>\n<h2>current balance: $";
const PAGE_1: &str = "</h2>\n<h2>donate</h2>\n<table class=\"stack\">\n<tr><th>coin</th><th>address</th><th>balance</th></tr>\n<tr><td>BTC</td><td><code>";
const PAGE_2: &str = "</code></td><td>";
const PAGE_3: &str = "</td></tr>\n<tr><td>LTC</td><td><code>";
const PAGE_4: &str = "</code></td><td>";
const PAGE_5: &str = "</td></tr>\n<tr><td>XMR</td><td><code>";
const PAGE_6: &str = "</code></td><td>tracked manually — see below</td></tr>\n</table>\n<p class=\"hint\">BTC and LTC balances above are queried live from public block explorers —\ncheck them yourself against those addresses, you don't have to trust us. <strong>XMR is\ndifferent by design.</strong> Monero doesn't reveal balances to observers, which is what\nprotects the people donating, so we log XMR by hand in the ledger. That means the XMR\nline is our word where the other two are math. We could publish the wallet's view key\nand make it verifiable, but that would retroactively expose every donor's transaction to\nanyone who looked — so we don't. We'd rather tell you which number is attested than\nquietly spend someone else's privacy to look more rigorous.</p>\n<h2>ledger</h2>\n<table><tr><th>date</th><th>what</th><th>amount</th></tr>";
const PAGE_7: &str = "</table>";

#[derive(sqlx::FromRow)]
struct Row {
    entry_date: String,
    description: String,
    direction: String,
    amount_usd: f64,
    currency: String,
    amount_native: Option<f64>,
}

/// `env.X ? escHtml(env.X) : '<em>not set up yet</em>'`.
fn address(state: &AppState, key: &str) -> String {
    match state.0.env.get(key).filter(|v| !v.is_empty()) {
        Some(a) => esc(a),
        None => "<em>not set up yet</em>".into(),
    }
}

static CACHE: LazyLock<Mutex<HashMap<String, (Instant, Value)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The reference's `cachedJsonFetch(url, 300)`.
async fn cached_json(url: &str) -> Result<Value, String> {
    if let Some((at, v)) = CACHE.lock().unwrap_or_else(|p| p.into_inner()).get(url)
        && at.elapsed() < Duration::from_secs(300)
    {
        return Ok(v.clone());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let r = client
        .get(url)
        .header("user-agent", "n3xu5-finances/1.0")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("explorer {}", r.status().as_u16()));
    }
    let v: Value = r.json().await.map_err(|e| e.to_string())?;
    CACHE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(url.to_string(), (Instant::now(), v.clone()));
    Ok(v)
}

async fn btc_balance(address: &str) -> Result<f64, String> {
    let d = cached_json(&format!("https://mempool.space/api/address/{address}")).await?;
    let s = &d["chain_stats"];
    let sats = s["funded_txo_sum"].as_f64().ok_or("shape")?
        - s["spent_txo_sum"].as_f64().ok_or("shape")?;
    Ok(sats / 1e8)
}

async fn ltc_balance(address: &str) -> Result<f64, String> {
    let d = cached_json(&format!(
        "https://api.blockchair.com/litecoin/dashboards/address/{address}"
    ))
    .await?;
    let litoshis = d["data"][address]["address"]["balance"]
        .as_f64()
        .ok_or("shape")?;
    Ok(litoshis / 1e8)
}

/// `'not configured'`, the balance, or `'balance unavailable'` (the reference's try/catch).
async fn balance(state: &AppState, key: &str, coin: &str) -> String {
    let Some(addr) = state.0.env.get(key).filter(|v| !v.is_empty()) else {
        return "not configured".into();
    };
    let got = if coin == "BTC" {
        btc_balance(addr).await
    } else {
        ltc_balance(addr).await
    };
    match got {
        Ok(b) => format!("{} {coin}", to_fixed(b, 8)),
        Err(_) => "balance unavailable".into(),
    }
}

async fn page(_app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT entry_date, description, direction, amount_usd, currency, amount_native
           FROM financials_ledger ORDER BY entry_date DESC, id DESC",
    )
    .fetch_all(&state.db().await)
    .await?;
    let mut final_balance = 0.0_f64;
    for r in &rows {
        final_balance += if r.direction == "in" {
            r.amount_usd
        } else {
            -r.amount_usd
        };
    }
    let trs: String = rows
        .iter()
        .map(|r| {
            let native = match r.amount_native.filter(|n| *n != 0.0 && !n.is_nan()) {
                Some(n) => format!(" ({} {})", number_to_string(n), esc(&r.currency)),
                None => String::new(),
            };
            let (class, sign) = if r.direction == "in" { ("ok", "+") } else { ("err", "\u{2212}") };
            format!(
                "<tr><td>{}</td><td>{}</td>\n      <td class=\"{class}\">{sign}${}{native}</td></tr>",
                esc(&r.entry_date),
                esc(&r.description),
                to_fixed(r.amount_usd.abs(), 2)
            )
        })
        .collect();
    let btc = balance(&state, "BTC_DONATION_ADDRESS", "BTC").await;
    let ltc = balance(&state, "LTC_DONATION_ADDRESS", "LTC").await;
    // Funding goals (not in the reference): right under the balance, only when configured.
    let goals: String = {
        let g = &state.0.config.finances.goal;
        if g.is_empty() {
            String::new()
        } else {
            let rows: String = g
                .iter()
                .map(|g| {
                    format!(
                        "<tr><td>{}</td><td>${}/month</td><td>{}</td></tr>",
                        esc(&g.title),
                        to_fixed(g.monthly_usd, 2),
                        esc(&g.note)
                    )
                })
                .collect();
            format!(
                "<h2>what we're raising for</h2>\n<table class=\"stack\"><tr><th>goal</th><th>cost</th><th>why</th></tr>{rows}</table>\n"
            )
        }
    };
    let (close_balance, after_balance) = PAGE_1.split_at("</h2>\n".len());
    let body = [
        PAGE_0,
        &to_fixed(final_balance, 2),
        close_balance,
        &goals,
        after_balance,
        &address(&state, "BTC_DONATION_ADDRESS"),
        PAGE_2,
        &esc(&btc),
        PAGE_3,
        &address(&state, "LTC_DONATION_ADDRESS"),
        PAGE_4,
        &esc(&ltc),
        PAGE_5,
        &address(&state, "XMR_DONATION_ADDRESS"),
        PAGE_6,
        &trs,
        PAGE_7,
    ]
    .concat();
    Ok(super::doc("finances", &body, StatusCode::OK, None, ""))
}

fn json_response(body: String) -> Response {
    (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        body,
    )
        .into_response()
}

#[derive(sqlx::FromRow)]
struct ApiRow {
    id: i64,
    entry_date: String,
    description: String,
    direction: String,
    amount_usd: f64,
    currency: String,
    amount_native: Option<f64>,
    created_by: Option<i64>,
}

/// JSON string as `JSON.stringify` writes it (serde's escaping is the same for strings).
fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// A JSON number as JavaScript writes it (`50`, not serde's `50.0`).
fn js_num(x: f64) -> String {
    if x.is_finite() {
        number_to_string(x)
    } else {
        "null".into()
    }
}

async fn api_ledger(app: App, State(state): State<AppState>) -> Result<Response, AppError> {
    if !app.session.as_ref().is_some_and(|s| s.role == Role::Admin) {
        return Ok(AppError::new(StatusCode::FORBIDDEN, "admin only").into_response());
    }
    let rows: Vec<ApiRow> = sqlx::query_as(
        "SELECT id, entry_date, description, direction, amount_usd, currency, amount_native, created_by
           FROM financials_ledger ORDER BY entry_date DESC, id DESC LIMIT 100",
    )
    .fetch_all(&state.db().await)
    .await?;
    let items: Vec<String> = rows
        .iter()
        .map(|r| {
            format!(
                "{{\"id\":{},\"entry_date\":{},\"description\":{},\"direction\":{},\"amount_usd\":{},\"currency\":{},\"amount_native\":{},\"created_by\":{}}}",
                r.id,
                js_str(&r.entry_date),
                js_str(&r.description),
                js_str(&r.direction),
                js_num(r.amount_usd),
                js_str(&r.currency),
                r.amount_native.map_or("null".into(), js_num),
                r.created_by.map_or("null".into(), |c| c.to_string()),
            )
        })
        .collect();
    Ok(json_response(format!("[{}]", items.join(","))))
}

/// JavaScript truthiness of a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `String(v)` for the scalar values a form or JSON body carries.
fn js_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), number_to_string),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".into(),
        other => other.to_string(),
    }
}

/// JavaScript `parseFloat`: the longest numeric prefix after leading whitespace, else NaN.
fn parse_float(v: &Value) -> f64 {
    if let Value::Number(n) = v {
        return n.as_f64().unwrap_or(f64::NAN);
    }
    static NUM: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^[+-]?(Infinity|(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?)").expect("static")
    });
    let s = js_string(v);
    let s = s.trim_start();
    match NUM.find(s) {
        Some(m) => {
            let t = m.as_str();
            if t.ends_with("Infinity") {
                if t.starts_with('-') {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            } else {
                t.parse().unwrap_or(f64::NAN)
            }
        }
        None => f64::NAN,
    }
}

/// `addLedgerEntry`, for an admin (the caller checks), on the request's fields.
pub(crate) async fn add_entry(
    state: &AppState,
    admin: &crate::session::Session,
    b: &serde_json::Map<String, Value>,
) -> Result<super::admin::Op, AppError> {
    use super::admin::Op;
    let get = |k: &str| b.get(k).cloned().unwrap_or(Value::Null);
    let (entry_date, description, direction, amount_usd) = (
        get("entry_date"),
        get("description"),
        get("direction"),
        get("amount_usd"),
    );
    let dir_ok = matches!(&direction, Value::String(d) if d == "in" || d == "out");
    if !truthy(&entry_date) || !truthy(&description) || !dir_ok || !truthy(&amount_usd) {
        return Ok(Op::Err(
            StatusCode::BAD_REQUEST,
            "entry_date, description, direction (in/out), amount_usd required",
        ));
    }
    let usd = parse_float(&amount_usd);
    if !usd.is_finite() {
        // D1 stores a NaN as NULL, which the NOT NULL column refuses: the reference 500s too.
        return Err(AppError::Internal(
            "ledger amount_usd is not a number".into(),
        ));
    }
    let currency = get("currency");
    let currency = if truthy(&currency) {
        js_string(&currency)
    } else {
        "USD".into()
    };
    let native = get("amount_native");
    let native = truthy(&native)
        .then(|| parse_float(&native))
        .filter(|n| n.is_finite());
    sqlx::query(
        "INSERT INTO financials_ledger (entry_date, description, direction, amount_usd, currency, amount_native, created_by)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(js_string(&entry_date))
    .bind(js_string(&description))
    .bind(js_string(&direction))
    .bind(usd)
    .bind(currency)
    .bind(native)
    .bind(admin.user_id.0)
    .execute(&state.db().await)
    .await?;
    Ok(Op::Ok("{\"ok\":true}".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_float_takes_the_numeric_prefix() {
        let s = |x: &str| parse_float(&Value::String(x.into()));
        assert_eq!(s("12.5"), 12.5);
        assert_eq!(s("  50 dollars"), 50.0);
        assert_eq!(s(".5e1x"), 5.0);
        assert!(s("abc").is_nan());
        assert_eq!(parse_float(&serde_json::json!(3)), 3.0);
    }
}
