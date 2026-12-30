//! `/cal/change?id=N`: change or delete an event. Plain forms, so it works with scripts off; the
//! same rules as `PUT` and `DELETE /api/cal/event`, which the desktop app uses.

use super::*;

/// The fields of an event, empty for a new one. Times are UTC here; `datefmt.mjs` turns what is
/// shown and what is typed into the member's zone.
pub(super) fn fields(ev: Option<&Ev>) -> String {
    let of = |get: fn(&Ev) -> &String| ev.map_or_else(String::new, |e| esc(get(e)));
    let at = |t: Option<i64>| {
        t.filter(|&t| t != 0).map_or_else(String::new, |t| {
            let wall = crate::apps::mail::minute(t).replace(' ', "T");
            format!(" value=\"{wall}\" data-unix=\"{t}\"")
        })
    };
    let now = ev.and_then(|e| e.recurrence.as_deref()).unwrap_or("");
    let repeats: String = RECURRENCES
        .iter()
        .map(|r| {
            let on = if *r == now { " selected" } else { "" };
            format!("<option value=\"{r}\"{on}>{}</option>", r.replace('-', " "))
        })
        .collect();
    format!(
        "  <label>{title}</label><input aria-label=\"{title}\" name=\"title\" dir=\"auto\" required value=\"{v_title}\">
  <label>{starts}</label><input aria-label=\"{starts}\" name=\"starts_at\" type=\"datetime-local\" required{v_starts}>
  <label>{ends}</label><input aria-label=\"{ends}\" name=\"ends_at\" type=\"datetime-local\"{v_ends}>
  <noscript><p class=\"hint\">Scripts are off, so these times are in UTC.</p></noscript>
  <label>{repeats_}</label><select aria-label=\"{repeats_}\" name=\"recurrence\"><option value=\"\">never</option>{repeats}</select>
  <label>{location}</label><input aria-label=\"{location}\" name=\"location\" dir=\"auto\" value=\"{v_location}\">
  <label>{descr}</label><textarea aria-label=\"{descr}\" name=\"descr\" dir=\"auto\">{v_descr}</textarea>
  <label>chat link (optional)</label><input aria-label=\"chat link (optional)\" name=\"chat_url\" placeholder=\"matrix/board URL\" value=\"{v_chat}\">",
        title = words::TITLE,
        starts = words::STARTS,
        ends = words::ENDS,
        repeats_ = words::REPEATS,
        location = words::LOCATION,
        descr = words::DESCRIPTION,
        v_title = of(|e| &e.title),
        v_starts = at(ev.map(|e| e.starts_at)),
        v_ends = at(ev.and_then(|e| e.ends_at)),
        v_location = of(|e| &e.location),
        v_descr = of(|e| &e.descr),
        v_chat = of(|e| &e.chat_url),
    )
}

fn failed(status: StatusCode, why: &str) -> Response {
    let why = esc(why);
    let body = format!(
        "<h1>{}</h1><p class=\"err\">{why}</p><p><a href=\"/cal/?view=list\">← back</a></p>",
        words::CALENDAR
    );
    cal_page(&body, status, None)
}

/// The event, if the member may change it. Any other answer is the same, so nobody learns from it
/// which events there are.
async fn theirs(db: &SqlitePool, sess: &Session, id: &str) -> Result<Option<Ev>, AppError> {
    let sql = format!("SELECT {EV_COLS} FROM events WHERE id = ?");
    let ev: Option<Ev> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(id.parse::<i64>().unwrap_or(0))
        .fetch_optional(db)
        .await?;
    Ok(match ev {
        Some(ev) if is_crew(db, Some(sess), &ev.project).await? => Some(ev),
        _ => None,
    })
}

const NOT_THEIRS: &str = "There is no event here that you can change.";

pub(super) async fn page(
    db: &SqlitePool,
    uri: &axum::http::Uri,
    sess: &Session,
) -> Result<Response, AppError> {
    let id = query_param(uri, "id").unwrap_or_default();
    let Some(ev) = theirs(db, sess, &id).await? else {
        return Ok(failed(StatusCode::NOT_FOUND, NOT_THEIRS));
    };
    let title = esc(&ev.title);
    let repeats = ev.recurrence.as_deref().is_some_and(|r| !r.is_empty());
    let body = format!(
        "<h1>{change}: <bdi>{title}</bdi></h1>
<form method=\"post\" action=\"/cal/change\">
  <input type=\"hidden\" name=\"id\" value=\"{id}\">
{fields}
  <input type=\"submit\" value=\"{save}\"></form>
{all}<h2>{delete}</h2>
<form method=\"post\" action=\"/cal/delete\">
  <input type=\"hidden\" name=\"id\" value=\"{id}\">
  <p>This deletes {title}{and}. You cannot undo it.</p>
  <input type=\"submit\" value=\"{delete}\"></form>
<p class=\"hint\"><a href=\"/cal/?view=list\">← back</a></p>",
        change = words::CHANGE,
        id = ev.id,
        fields = fields(Some(&ev)),
        save = words::SAVE,
        all = if repeats {
            "<p class=\"hint\">A change is for all the repeats of this event.</p>\n"
        } else {
            ""
        },
        delete = words::DELETE,
        and = if repeats { " and all its repeats" } else { "" },
    );
    Ok(cal_page(&body, StatusCode::OK, Some(sess)))
}

/// What the API answered, as a page: back to the list with `done`, or why not.
async fn answered(r: Response, done: &str) -> Response {
    let status = r.status();
    if status.is_success() {
        return crate::apps::redirect(&format!(
            "/cal/?view=list&msg={}",
            crate::apps::encode_uri_component(done)
        ));
    }
    let body = axum::body::to_bytes(r.into_body(), 64 * 1024).await;
    let why = body
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["error"].as_str().map(str::to_string))
        .unwrap_or_else(|| "that did not work".into());
    failed(status, &why)
}

pub(super) async fn save(
    db: &SqlitePool,
    limits: &crate::limits::Limits,
    sess: &Session,
    headers: &HeaderMap,
    f: Form,
) -> Result<Response, AppError> {
    if !origin_ok(headers) {
        return Ok(crate::apps::bad_origin("cal", None));
    }
    let get = |k: &str| f.get(k).map_or("", |v| v.trim());
    let Some(ev) = theirs(db, sess, get("id")).await? else {
        return Ok(failed(StatusCode::NOT_FOUND, NOT_THEIRS));
    };
    if get("title").is_empty() || jsdate::parse(get("starts_at")).is_none() {
        return Ok(failed(
            StatusCode::BAD_REQUEST,
            "title and start time required.",
        ));
    }
    let mut b: Body = [
        "title",
        "starts_at",
        "ends_at",
        "recurrence",
        "location",
        "descr",
        "chat_url",
    ]
    .into_iter()
    .map(|k| (k.to_string(), Value::from(get(k))))
    .collect();
    b.insert("id".into(), Value::from(ev.id));
    let r = event_update(db, limits, sess, &b).await?;
    Ok(answered(r, "event changed").await)
}

pub(super) async fn delete(
    db: &SqlitePool,
    sess: &Session,
    headers: &HeaderMap,
    f: Form,
) -> Result<Response, AppError> {
    if !origin_ok(headers) {
        return Ok(crate::apps::bad_origin("cal", None));
    }
    let Some(ev) = theirs(db, sess, f.get("id").map_or("", String::as_str)).await? else {
        return Ok(failed(StatusCode::NOT_FOUND, NOT_THEIRS));
    };
    let b: Body = [("id".to_string(), Value::from(ev.id))]
        .into_iter()
        .collect();
    Ok(answered(event_delete(db, sess, &b).await?, "event deleted").await)
}
