//! `n3x import d1|r2|check` (RS-50): bring the reference's data into a fresh n3xu5d, once, at
//! the cutover (RS-51), and prove nothing went missing. The logic is `n3xu5_db::import` and
//! `n3xu5_store::import`; this reads arguments and prints the reports.

use std::path::Path;

use anyhow::{Context, Result, bail};
use n3xu5_store::import::{load_dir, namespace_for};
use n3xu5_store::{Key, Namespace, Store};

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

pub fn d1(db: &Path, dump: &Path) -> Result<()> {
    let sql =
        std::fs::read_to_string(dump).with_context(|| format!("reading {}", dump.display()))?;
    runtime()?.block_on(async {
        let r = n3xu5_db::import::import_d1(db, &sql).await?;
        for (t, n) in &r.copied {
            println!("copied   {t}: {n}");
        }
        for t in &r.skipped_tables {
            println!("skipped  {t}");
        }
        for (t, c) in &r.dropped_columns {
            println!("dropped  {t}.{c}");
        }
        Ok(())
    })
}

/// Every bucket folder under `from` (`n3xu5-mail`, `n3xu5-pages`, `n3xu5-files`) into the
/// store at `<data_dir>/objects`. An unknown folder stops the import before anything is written.
pub fn r2(data_dir: &Path, from: &Path) -> Result<bool> {
    let mut folders = Vec::new();
    for e in std::fs::read_dir(from).with_context(|| format!("reading {}", from.display()))? {
        let e = e?;
        let name = e.file_name().to_string_lossy().to_string();
        let Some(ns) = namespace_for(&name) else {
            bail!("{name}: not a bucket this import knows (n3xu5-mail, n3xu5-pages, n3xu5-files)");
        };
        folders.push((name, ns, e.path()));
    }
    let store = Store::local(&data_dir.join("objects"))?;
    runtime()?.block_on(async {
        let mut clean = true;
        for (name, ns, path) in folders {
            let l = load_dir(&store, ns, &path).await?;
            println!(
                "{name} → {}: {} objects, {} bytes",
                ns.as_str(),
                l.objects,
                l.bytes
            );
            for r in &l.refused {
                clean = false;
                println!("  refused {r}");
            }
        }
        Ok(clean)
    })
}

/// Every object the database refers to exists in the store. Prints what's missing. Files in a bucket
/// (`[files.remote]`) aren't looked for: this knows only the disk.
pub fn check(db: &Path, data_dir: &Path) -> Result<bool> {
    let store = Store::local(&data_dir.join("objects"))?;
    runtime()?.block_on(async {
        let pool = n3xu5_db::open_file(db).await?;
        let mut missing = 0u64;
        let mut seen = 0u64;
        for (ns, sql) in [
            (Namespace::Mail, "SELECT r2_key FROM mail_objects"),
            (Namespace::Pages, "SELECT r2_key FROM user_pages"),
            (
                Namespace::Files,
                "SELECT r2_key FROM (SELECT r2_key FROM user_files UNION ALL SELECT r2_key FROM group_files) f
                  WHERE NOT EXISTS (SELECT 1 FROM remote_objects o
                                     WHERE o.store_key = f.r2_key AND o.state IN ('both', 'there'))",
            ),
        ] {
            let keys: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .fetch_all(&pool)
                .await?;
            for k in keys {
                seen += 1;
                let present = match Key::parse(&k) {
                    Ok(key) => store.head(ns, &key).await?.is_some(),
                    Err(_) => false,
                };
                if !present {
                    missing += 1;
                    println!("missing {} {k}", ns.as_str());
                }
            }
        }
        println!("{seen} objects referenced, {missing} missing");
        Ok(missing == 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_in_a_bucket_is_not_missing_and_one_nowhere_is() {
        let dir = std::env::temp_dir().join(format!("n3x-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("n3xu5.db");
        let run = |sql: &str| {
            runtime().unwrap().block_on(async {
                let pool = n3xu5_db::open_file(&db).await.unwrap();
                sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                    .execute(&pool)
                    .await
                    .unwrap();
                pool.close().await;
            });
        };
        run("INSERT INTO users (id, handle, pass_hash) VALUES (1, 'bob', 'x');
             INSERT INTO groups (id, owner_id, kind, name_ct) VALUES (7, 1, 'shared', 'x');
             INSERT INTO user_files (user_id, r2_key, name_ct, size) VALUES (1, 'u/1/a.bin', 'n', 1);
             INSERT INTO group_files (group_id, key_version, r2_key, name_ct, size)
               VALUES (7, 1, 'u/1/b.bin', 'n', 1);");
        assert!(!check(&db, &dir).unwrap(), "neither is anywhere");
        run("INSERT INTO remote_objects SELECT substr(hex(r2_key) || printf('%032d', 0), 1, 32), r2_key, x'00', 1, 'there'
               FROM (SELECT r2_key FROM user_files UNION ALL SELECT r2_key FROM group_files)");
        assert!(check(&db, &dir).unwrap());
        run("UPDATE remote_objects SET state = 'copying' WHERE store_key = 'u/1/b.bin'");
        assert!(
            !check(&db, &dir).unwrap(),
            "a copy nobody checked doesn't count"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
