//! `n3x store`: members' files in a bucket (`n3xu5_web::remote_files`). It prints counts and the
//! random names objects have in the bucket, never whose a file is.

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use n3xu5_store::Store;
use n3xu5_store::remote::{Name, Remote};
use n3xu5_web::config::Config;
use n3xu5_web::remote_files::{self, Checked};

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

/// The config, and the bucket it names if it names one.
fn load(path: &Path) -> Result<(Config, Option<Remote>)> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let config = Config::from_toml(&text).context("parsing the config")?;
    let remote = (config.files.remote.as_ref())
        .map(remote_files::connect)
        .transpose()
        .map_err(|e| anyhow!("[files.remote] {e}"))?;
    Ok((config, remote))
}

/// `n3x store check`. `false`, and so a failed exit, if members' files are missing or don't open.
pub fn check(config: &Path, sample: u32, hide_strangers: Option<usize>) -> Result<bool> {
    let (config, remote) = load(config)?;
    let key_file = (config.secrets_key_file.as_ref()).context("secrets_key_file is required")?;
    let seal = n3xu5_web::sealed_rows::read_key_file(key_file).map_err(anyhow::Error::msg)?;
    runtime()?.block_on(async {
        let db = n3xu5_db::open_read_only(&config.data_dir.join("n3xu5.db"))
            .await
            .context("opening the database")?;
        let Some(remote) = remote else {
            let away = remote_files::away(&db).await?;
            println!("no [files.remote] in the config; {away} files are in a bucket");
            return Ok(away == 0);
        };
        let store = Store::local(&config.data_dir.join("objects"))?;
        let found = remote_files::check(&db, &store, &seal, &remote, sample).await?;
        println!(
            "{} files in the bucket; {} missing or cut short; {} opened, {} didn't open; {} objects without a row",
            found.files,
            found.missing.len(),
            found.opened,
            found.unreadable.len(),
            found.strangers.len()
        );
        for name in &found.missing {
            println!("missing {name}");
        }
        for name in &found.unreadable {
            println!("doesn't open {name}");
        }
        if let Some(count) = hide_strangers {
            may_hide(&found, count)?;
        }
        for name in &found.strangers {
            if hide_strangers.is_some() {
                remote.hide(&Name::parse(name)?).await?;
                println!("hidden {name}");
            } else {
                println!("without a row {name}");
            }
        }
        Ok(found.missing.is_empty() && found.unreadable.is_empty())
    })
}

/// Next to a wrong database, or an old one, every file is a stranger. So whoever hides them says how
/// many they saw, and a database that knows no file, or can't open one, isn't believed.
fn may_hide(found: &Checked, count: usize) -> Result<()> {
    if found.files == 0 {
        bail!("nothing hidden: this database knows no file in the bucket. Is it the right one?");
    }
    if !found.unreadable.is_empty() {
        bail!("nothing hidden: files of this database don't open");
    }
    if found.strangers.len() != count {
        bail!(
            "nothing hidden: {} objects are without a row, not {count}",
            found.strangers.len()
        );
    }
    Ok(())
}

/// `n3x store try`.
pub fn try_out(config: &Path) -> Result<()> {
    let (_, remote) = load(config)?;
    let Some(remote) = remote else {
        bail!("no [files.remote] in the config");
    };
    runtime()?
        .block_on(remote_files::try_out(&remote, |line| {
            println!("ok: {line}")
        }))
        .map_err(anyhow::Error::msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strangers_are_hidden_only_beside_a_database_that_fits() {
        let names = |n: usize| vec![String::new(); n];
        let found = |files, unreadable, strangers| Checked {
            files,
            missing: names(3), // usual after a restore
            opened: 1,
            unreadable: names(unreadable),
            strangers: names(strangers),
        };
        assert!(may_hide(&found(9, 0, 2), 2).is_ok());
        for (wrong, count) in [
            (found(0, 0, 2), 2), // an empty database
            (found(9, 1, 2), 2), // another server's key
            (found(9, 0, 40), 2),
            (found(9, 0, 2), 0),
        ] {
            assert!(may_hide(&wrong, count).is_err(), "{wrong:?}");
        }
    }
}
