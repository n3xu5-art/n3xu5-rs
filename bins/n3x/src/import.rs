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

/// Every object the database refers to exists in the store. Prints what's missing.
pub fn check(db: &Path, data_dir: &Path) -> Result<bool> {
    let store = Store::local(&data_dir.join("objects"))?;
    runtime()?.block_on(async {
        let pool = n3xu5_db::open_file(db).await?;
        let mut missing = 0u64;
        let mut seen = 0u64;
        for (ns, sql) in [
            (Namespace::Mail, "SELECT r2_key FROM mail_objects"),
            (Namespace::Pages, "SELECT r2_key FROM user_pages"),
            (Namespace::Files, "SELECT r2_key FROM user_files"),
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
