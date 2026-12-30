//! `n3x store`: members' files in a bucket (`n3xu5_web::remote_files`). It prints counts and the
//! random names objects have in the bucket, never whose a file is.

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use n3xu5_store::remote::{Name, Remote};
use n3xu5_web::config::Config;
use n3xu5_web::remote_files;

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
pub fn check(config: &Path, sample: u32, hide_strangers: bool) -> Result<bool> {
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
        let found = remote_files::check(&db, &seal, &remote, sample).await?;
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
        for name in &found.strangers {
            if hide_strangers {
                remote.hide(&Name::parse(name)?).await?;
                println!("hidden {name}");
            } else {
                println!("without a row {name}");
            }
        }
        Ok(found.missing.is_empty() && found.unreadable.is_empty())
    })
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
