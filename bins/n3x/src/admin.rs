//! `n3x user add`, `n3x oidc client add|set`, `n3x oidc keygen`, `n3x mail-bridge keygen`: bootstrapping a production
//! database (the logic is `n3xu5_web::admin`; this only reads arguments and the terminal).

use std::io::{BufRead, IsTerminal, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use n3xu5_core::Role;
use n3xu5_web::admin::{ClientChange, NewClient, add_oidc_client, add_user, set_oidc_client};
use n3xu5_web::oidc_keys::OidcKeys;
use n3xu5_web::podcasts::index;

/// Read a line with the terminal's echo off (when it is a terminal), so a password never shows.
fn read_secret(prompt: &str) -> Result<String> {
    eprint!("{prompt}");
    std::io::stderr().flush()?;
    let tty = std::io::stdin().is_terminal();
    let stty = |arg: &str| {
        let _ = Command::new("stty")
            .arg(arg)
            .stdin(Stdio::inherit())
            .status();
    };
    if tty {
        stty("-echo");
    }
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line);
    if tty {
        stty("echo");
        eprintln!();
    }
    read?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

pub fn user_add(db: &Path, handle: &str, role: &str) -> Result<()> {
    let role: Role = role
        .parse()
        .map_err(|_| anyhow::anyhow!("role: user, crew or admin"))?;
    let password = read_secret(&format!("password for {handle}: "))?;
    if read_secret("again: ")? != password {
        bail!("the two passwords differ; nothing changed");
    }
    runtime()?.block_on(async {
        let pool = n3xu5_db::open_file(db)
            .await
            .context("opening the database")?;
        let id = add_user(&pool, handle, role, &password).await?;
        eprintln!("added {handle} ({}), id {id}", role.as_str());
        Ok(())
    })
}

/// `n3x user reserved`: opens the database read-only.
pub fn user_reserved(db: &Path) -> Result<()> {
    runtime()?.block_on(async {
        let pool = n3xu5_db::open_read_only(db)
            .await
            .context("opening the database")?;
        let all = n3xu5_web::admin::handles(&pool)
            .await
            .context("reading members")?;
        let hits = all.iter().filter(|h| n3xu5_core::reserved::reserved(h));
        let n = hits.inspect(|h| println!("{h}")).count();
        eprintln!("{n} of {} member(s) have a reserved name", all.len());
        Ok(())
    })
}

/// `n3x inbox hold` and `n3x inbox drop` (`connector`: `None`).
pub fn inbox(db: &Path, handle: &str, group: &str, connector: Option<bool>) -> Result<()> {
    use n3xu5_web::role_mail::{GROUPS, holders, set_holder};
    let groups: Vec<&str> = GROUPS
        .into_iter()
        .filter(|g| group == "all" || *g == group)
        .collect();
    if groups.is_empty() {
        bail!("group: {}, or all", GROUPS.join(", "));
    }
    runtime()?.block_on(async {
        let pool = n3xu5_db::open_existing(db)
            .await
            .context("opening the database")?;
        for g in groups {
            if !set_holder(&pool, handle, g, connector).await? {
                bail!("there is no member {handle}, or the account is disabled");
            }
        }
        for (g, h, c) in holders(&pool).await? {
            println!("{g}: {h}{}", if c { " and their connector" } else { "" });
        }
        Ok(())
    })
}

/// `n3x upstream orphans`: see `n3xu5_web::upstream::orphans`. Nothing changes: the database
/// is opened read-only, and a path with no database is an error, not "0 account(s)".
pub fn upstream_orphans(db: &Path, provider: &str) -> Result<()> {
    runtime()?.block_on(async {
        let pool = n3xu5_db::open_read_only(db)
            .await
            .context("opening the database")?;
        let handles = n3xu5_web::upstream::orphans(&pool, provider)
            .await
            .context("reading links")?;
        for h in &handles {
            println!("{h}");
        }
        eprintln!("{} account(s) sign in only with {provider}", handles.len());
        if handles.is_empty() {
            let linked = n3xu5_web::upstream::links(&pool, provider)
                .await
                .context("reading links")?;
            if linked == 0 {
                eprintln!(
                    "no account has a link to {provider} at all: if that's unexpected, check the \
                     id against the [[upstream]] entries in config.toml"
                );
            } else {
                eprintln!("{linked} account(s) linked to {provider}, each with another way in");
            }
        }
        Ok(())
    })
}

/// `n3x db snapshot`: see `n3xu5_db::snapshot`.
pub fn db_snapshot(db: &Path, out: &Path) -> Result<()> {
    runtime()?.block_on(async {
        let applied = n3xu5_db::snapshot(db, out)
            .await
            .context("taking the snapshot")?;
        println!("ok {applied}");
        Ok(())
    })
}

/// `n3x podcasts index`: see `n3xu5_web::podcasts::index::build`.
pub fn podcasts_index(from: &Path, out: &Path, limits: index::Limits) -> Result<()> {
    let built = runtime()?.block_on(index::build(from, out, limits, n3xu5_web::access::now()))?;
    println!(
        "ok {} shows, {} MiB{}",
        built.shows,
        built.bytes >> 20,
        if built.full { ", full" } else { "" }
    );
    Ok(())
}

pub fn client_add(db: &Path, c: &NewClient<'_>) -> Result<()> {
    let id = c.id;
    runtime()?.block_on(async {
        let pool = n3xu5_db::open_file(db)
            .await
            .context("opening the database")?;
        match add_oidc_client(&pool, c).await? {
            None => eprintln!("added public client {id}"),
            Some(secret) => {
                eprintln!("added client {id}. Its secret, shown this once (only a hash is kept):");
                println!("{secret}");
            }
        }
        Ok(())
    })
}

pub fn client_set(
    db: &Path,
    id: &str,
    pkce_optional: Option<bool>,
    rotate_secret: bool,
) -> Result<()> {
    runtime()?.block_on(async {
        let pool = n3xu5_db::open_file(db)
            .await
            .context("opening the database")?;
        let change = ClientChange {
            pkce_optional,
            rotate_secret,
        };
        let secret = set_oidc_client(&pool, id, &change).await?;
        if let Some(optional) = pkce_optional {
            eprintln!("client {id}: pkce_optional = {optional}");
        }
        if let Some(secret) = secret {
            eprintln!(
                "client {id}: new secret, shown this once (only a hash is kept; the old one no longer works):"
            );
            println!("{secret}");
        }
        Ok(())
    })
}

/// Write a new signing key to `out` (mode 600, never over an existing file). Prints only its kid.
pub fn mail_bridge_keygen(out: &Path) -> Result<()> {
    let (jwk, public) = n3xu5_web::admin::new_mail_bridge_key();
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(out)
        .with_context(|| format!("{} (it must not exist yet)", out.display()))?;
    f.write_all(jwk.as_bytes())?;
    f.sync_all()?;
    eprintln!(
        "wrote {} (mode 600): the private key, for `wrangler secret put MAIL_BRIDGE_KEY`",
        out.display()
    );
    println!("[mail_bridge]\npublic_key = \"{public}\"");
    Ok(())
}

pub fn keygen(out: &Path) -> Result<()> {
    let jwk = OidcKeys::new_private_jwk();
    let kid = OidcKeys::from_jwk(&jwk, None)
        .map_err(|e| anyhow::anyhow!(e))?
        .kid()
        .to_string();
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(out)
        .with_context(|| format!("{} (it must not exist yet)", out.display()))?;
    f.write_all(jwk.as_bytes())?;
    f.sync_all()?;
    eprintln!("wrote {} (mode 600), kid {kid}", out.display());
    Ok(())
}

/// `n3x seal fingerprint`: a key file's short fingerprint, on stdout.
pub fn seal_fingerprint(key_file: &Path) -> Result<()> {
    let seal = n3xu5_web::sealed_rows::read_key_file(key_file).map_err(anyhow::Error::msg)?;
    println!(
        "{}",
        n3xu5_web::sealed_rows::short_fingerprint(seal.fingerprint())
    );
    Ok(())
}

/// `n3x seal prune`: see `n3xu5_web::sealed_rows::prune`. Counts and fingerprints only, never an
/// id or a value.
pub fn seal_prune(
    db: &Path,
    key_file: &Path,
    key_lost: Option<String>,
    expect: Option<u64>,
    apply: bool,
) -> Result<()> {
    let seal = n3xu5_web::sealed_rows::read_key_file(key_file).map_err(anyhow::Error::msg)?;
    let lost = key_lost.map(|recorded| n3xu5_web::sealed_rows::KeyLost { recorded, expect });
    runtime()?.block_on(async {
        let pool = n3xu5_db::open_existing(db)
            .await
            .context("opening the database")?;
        let result = n3xu5_web::sealed_rows::prune(&pool, &seal, lost.as_ref(), apply).await;
        pool.close().await;
        let found = result?;
        eprintln!(
            "key on record: {}; this key: {}",
            found.recorded.as_deref().unwrap_or("none"),
            found.this_key
        );
        eprintln!(
            "{} sealed factor(s) open with this key; {} open with none",
            found.opened, found.unopenable
        );
        if found.other > 0 {
            eprintln!(
                "{} sealed row(s) of another method, left alone",
                found.other
            );
        }
        if apply {
            eprintln!("removed {} factor(s)", found.removed);
            if found.fingerprint_removed {
                eprintln!("the key's fingerprint was cleared: the next start records this key");
            }
        } else {
            if found.unopenable > 0 {
                eprintln!("nothing removed: run again with --apply to remove them");
            }
            if lost.is_some() {
                eprintln!("with --apply, the fingerprint on record is cleared too");
            }
        }
        Ok(())
    })
}
