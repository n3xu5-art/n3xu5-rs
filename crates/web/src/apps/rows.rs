//! `SELECT *` rows as the reference's JSON: D1 hands a Worker each row as an object in column
//! order, with each value's *stored* type (SQLite is dynamically typed, so an INTEGER column can
//! hold text a client sent), and `JSON.stringify` writes numbers the JavaScript way. Also the
//! reverse: binding a value from a request body the way D1 binds a JS value.

use serde_json::Value;
use sqlx::sqlite::SqliteRow;
use sqlx::{Column, Row, Sqlite, TypeInfo, ValueRef};

use super::js::number_to_string;

/// One value of a row, as JSON.
fn value(row: &SqliteRow, i: usize) -> String {
    let Ok(raw) = row.try_get_raw(i) else {
        return "null".into();
    };
    if raw.is_null() {
        return "null".into();
    }
    match raw.type_info().name() {
        "INTEGER" => row
            .try_get::<i64, _>(i)
            .map_or_else(|_| "null".into(), |v| v.to_string()),
        "REAL" => row
            .try_get::<f64, _>(i)
            .ok()
            .filter(|v| v.is_finite())
            .map_or_else(|| "null".into(), number_to_string),
        "TEXT" => row
            .try_get::<String, _>(i)
            .map_or_else(|_| "null".into(), |v| json_str(&v)),
        // D1 returns a BLOB as an array of byte values.
        _ => row.try_get::<Vec<u8>, _>(i).map_or_else(
            |_| "null".into(),
            |b| {
                format!(
                    "[{}]",
                    b.iter().map(u8::to_string).collect::<Vec<_>>().join(",")
                )
            },
        ),
    }
}

pub fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// The row as a JSON object, keys in column order.
pub fn row_json(row: &SqliteRow) -> String {
    let fields: Vec<String> = row
        .columns()
        .iter()
        .enumerate()
        .map(|(i, c)| format!("{}:{}", json_str(c.name()), value(row, i)))
        .collect();
    format!("{{{}}}", fields.join(","))
}

/// The rows as a JSON array.
pub fn rows_json(rows: &[SqliteRow]) -> String {
    format!(
        "[{}]",
        rows.iter().map(row_json).collect::<Vec<_>>().join(",")
    )
}

/// `{...row, extra}`: the row's object with more keys after its columns.
pub fn row_json_with(row: &SqliteRow, extra: &[(&str, String)]) -> String {
    let mut out = row_json(row);
    out.pop();
    for (k, v) in extra {
        if !out.ends_with('{') {
            out.push(',');
        }
        out.push_str(&format!("{}:{v}", json_str(k)));
    }
    out.push('}');
    out
}

/// A request value bound the way the reference binds a JS value: `undefined`/`null` as NULL,
/// booleans as 1/0, numbers as REAL, strings as TEXT. Objects and arrays D1 refuses (the caller 500s).
pub fn bind<'q>(
    q: sqlx::query::Query<'q, Sqlite, <Sqlite as sqlx::Database>::Arguments>,
    v: Option<&Value>,
) -> Result<sqlx::query::Query<'q, Sqlite, <Sqlite as sqlx::Database>::Arguments>, String> {
    Ok(match v {
        None | Some(Value::Null) => q.bind(None::<i64>),
        Some(Value::Bool(b)) => q.bind(i64::from(*b)),
        // A JS number is a double, and the reference's harness (`node:sqlite`) binds it as
        // REAL: whole numbers come back as INTEGER from an INTEGER column, but as "7.0" from a
        // TEXT one. (Unverified against production D1.)
        Some(Value::Number(n)) => q.bind(n.as_f64().unwrap_or(f64::NAN)),
        Some(Value::String(s)) => q.bind(s.clone()),
        Some(other) => return Err(format!("D1 can't bind {other}")),
    })
}
