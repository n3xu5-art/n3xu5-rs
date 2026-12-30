//! What reports turned out to be (Nova, 2026-12-30: "for all reports we should statistically track
//! truth vs lie").
//!
//! An admin picks one of four results when they close a report. A wrong report is not always a lie, so a
//! mistake has a result of its own. The result stays with the ticket while the ticket exists, so an
//! admin can correct it, and then only a number stays: by type and by month, with no name, no address and
//! nothing that leads to the person who sent it (0055). The person who sent it does not see the result.

use std::collections::BTreeMap;

use sqlx::SqlitePool;

/// The results, and what an admin reads.
const RESULTS: [(&str, &str); 4] = [
    ("true", "true"),
    ("mistake", "a mistake: honest, but not correct"),
    ("false", "false on purpose"),
    ("unknown", "not known"),
];

pub(super) fn is_result(s: &str) -> bool {
    RESULTS.iter().any(|(k, _)| *k == s)
}

/// The result of a report that has one.
pub(super) async fn given(db: &SqlitePool, ticket: i64) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("SELECT result FROM report_results WHERE ticket_id = ?")
        .bind(ticket)
        .fetch_optional(db)
        .await
}

pub(super) async fn note(
    db: &SqlitePool,
    ticket: i64,
    kind: &str,
    result: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO report_results (ticket_id, kind, month, result)
         SELECT id, ?, strftime('%Y-%m', created_at, 'unixepoch'), ? FROM tickets WHERE id = ?
             ON CONFLICT (ticket_id) DO UPDATE SET result = excluded.result",
    )
    .bind(kind)
    .bind(result)
    .bind(ticket)
    .execute(db)
    .await?;
    Ok(())
}

/// The question in the form that closes a report. `given`: the answer it has.
pub(super) fn question(kind: &str, given: Option<&str>) -> String {
    // Nobody looks at what such a report names (CP-11), so nobody here can know.
    let child = kind == "child-abuse";
    let chosen = given.or(child.then_some("unknown"));
    let options: String = RESULTS
        .iter()
        .map(|(k, says)| {
            let on = if chosen == Some(*k) { " selected" } else { "" };
            format!("<option value=\"{k}\"{on}>{says}</option>")
        })
        .collect();
    format!(
        "  <label for=\"result\">was the report true? (necessary to close it)</label><select id=\"result\" name=\"result\"><option value=\"\">choose one</option>{options}</select>
  <p class=\"hint\">{}We only keep the count of the results, by type and by month. The person who sent the report does not see the result.</p>\n",
        if child {
            "Nobody looks at the page, so the result is \"not known\", unless an authority gives you the answer. "
        } else {
            ""
        }
    )
}

/// The count, for `/admin/safety`.
pub(super) async fn count(db: &SqlitePool) -> sqlx::Result<String> {
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT month, kind, result, SUM(n) FROM (
           SELECT month, kind, result, n FROM report_counts
            UNION ALL
           SELECT month, kind, result, 1 FROM report_results)
          GROUP BY month, kind, result",
    )
    .fetch_all(db)
    .await?;
    if rows.is_empty() {
        return Ok(String::new());
    }
    // Results in the order of `RESULTS`, by type for all months, and by month and type.
    let mut types: BTreeMap<&str, [i64; 4]> = BTreeMap::new();
    let mut months: BTreeMap<(&str, &str), [i64; 4]> = BTreeMap::new();
    let mut all = [0; 4];
    for (month, kind, result, n) in &rows {
        let Some(i) = RESULTS.iter().position(|(k, _)| k == result) else {
            continue;
        };
        types.entry(kind).or_default()[i] += n;
        months.entry((month, kind)).or_default()[i] += n;
        all[i] += n;
    }
    let row = |first: &str, n: &[i64; 4]| {
        let cells: String = n.iter().map(|n| format!("<td>{n}</td>")).collect();
        format!("<tr><td>{first}</td>{cells}</tr>")
    };
    let head = |first: &str| {
        format!(
            "<table class=\"stack\"><tr><th>{first}</th><th>true</th><th>mistake</th><th>false</th><th>not known</th></tr>"
        )
    };
    let types: String = types.iter().map(|(k, n)| row(&super::esc(k), n)).collect();
    let months: String = months
        .iter()
        .rev()
        .map(|((m, k), n)| row(&format!("{m}, {}", super::esc(k)), n))
        .collect();
    let known = all[0] + all[1] + all[2];
    let share = if known == 0 {
        "No report has a known result yet.".to_string()
    } else {
        format!(
            "Of {known} reports with a known result, {} were true, {} were a mistake, and {} were false on purpose.",
            all[0], all[1], all[2]
        )
    };
    Ok(format!(
        "<h2>were the reports true?</h2>\n<p>{share}</p>\n{}{types}{}</table>\n<details><summary>by month</summary>\n{}{months}</table></details>\n<p class=\"hint\">Closed reports, by the month in which they arrived (UTC). An admin gives the result, so it is an opinion and not a proof.</p>\n",
        head("type"),
        row("<strong>all</strong>", &all),
        head("month and type"),
    ))
}
