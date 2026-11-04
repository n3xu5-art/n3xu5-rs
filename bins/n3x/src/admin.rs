//! `n3x user add`, `n3x oidc client add`, `n3x oidc keygen`, `n3x mail-bridge keygen`: bootstrapping a production
//! database (the logic is `n3xu5_web::admin`; this only reads arguments and the terminal).

use std::io::{BufRead, IsTerminal, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use n3xu5_core::Role;
use n3xu5_web::admin::{NewClient, add_oidc_client, add_user};
use n3xu5_web::oidc_keys::OidcKeys;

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

pub fn client_add(
    db: &Path,
    id: &str,
    redirects: &[String],
    label: &str,
    public: bool,
    first_party: bool,
    require_scope: &str,
) -> Result<()> {
    runtime()?.block_on(async {
        let pool = n3xu5_db::open_file(db)
            .await
            .context("opening the database")?;
        let c = NewClient {
            id,
            redirects,
            label,
            public,
            first_party,
            require_scope,
        };
        match add_oidc_client(&pool, &c).await? {
            None => eprintln!("added public client {id}"),
            Some(secret) => {
                eprintln!("added client {id}. Its secret, shown this once (only a hash is kept):");
                println!("{secret}");
            }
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
