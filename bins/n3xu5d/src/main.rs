//! n3xu5d — The n3xu5 server: every tenant, every route, one binary under systemd.
//!
//! `n3xu5d --config n3xu5d.toml`. Logs go to stdout (journald picks them up); set the level
//! with `RUST_LOG`, e.g. `RUST_LOG=n3xu5_web=debug`.

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Path to the TOML config.
    #[arg(long, default_value = "n3xu5d.toml")]
    config: PathBuf,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let text = std::fs::read_to_string(&args.config)
        .with_context(|| format!("reading {}", args.config.display()))?;
    let config = Config::from_toml(&text).context("parsing config")?;
    let listen = config.listen;
    let test_mode = config.test_mode;
    if !test_mode_listen_ok(test_mode, listen) {
        anyhow::bail!(
            "test_mode needs a loopback listen address (got {listen}): /__test/reset would be public"
        );
    }
    if test_mode {
        tracing::warn!("TEST MODE: in-memory data, seed loaded, POST /__test/reset enabled");
    }
    let state = AppState::build(config).await.context("starting")?;
    tokio::spawn(n3xu5_web::media::kids::watch(state.clone()));
    if !test_mode {
        // Expired rows pile up otherwise (audit 2026-11-11, §7.2): once now, then hourly.
        let db = state.db().await;
        match n3xu5_web::purge::purge_expired(&db).await {
            Ok(n) => tracing::debug!("purged {n} expired rows"),
            Err(e) => tracing::warn!(error = %e, "purging expired rows failed"),
        }
        match n3xu5_web::purge::after_a_restart(&state).await {
            Ok(0) => {}
            Ok(n) => tracing::info!("cleared what unfinished uploads left: {n} file(s)"),
            Err(e) => tracing::warn!(error = %e, "clearing unfinished uploads failed"),
        }
        keep_less(&state).await;
        if let Err(e) = n3xu5_web::apps::invite::after_a_restart(&db).await {
            tracing::warn!(error = %e, "invitations cut off by the restart stay used");
        }
        tokio::spawn(n3xu5_web::remote_files::run(state.clone()));
        let state = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                let db = state.db().await;
                match n3xu5_web::purge::purge_expired(&db).await {
                    Ok(n) => tracing::debug!("purged {n} expired rows"),
                    Err(e) => tracing::warn!(error = %e, "purging expired rows failed"),
                }
                match n3xu5_web::purge::sweep_sites(
                    &db,
                    &state.store().await,
                    &state.0.config.limits.retention,
                )
                .await
                {
                    Ok(n) => tracing::debug!("swept {n} site objects"),
                    Err(e) => tracing::warn!(error = %e, "sweeping site objects failed"),
                }
                match n3xu5_web::apps::sneakernet::sweep(&state.store().await).await {
                    Ok(n) => tracing::debug!("swept {n} expired bundles"),
                    Err(e) => tracing::warn!(error = ?e, "sweeping expired bundles failed"),
                }
                keep_less(&state).await;
                state.limiters().await.shrink();
            }
        });
    }
    let app = n3xu5_web::router(state.clone());
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("binding {listen}"))?;
    tracing::info!(%listen, "n3xu5d listening");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await?;
    // Closing the pool checkpoints and removes the WAL, which is what makes a stopped server's
    // files safe to copy cold. The backup refuses a leftover WAL, and with no close here it got
    // one whenever the last writes hadn't reached a checkpoint (2026-11-06).
    let db = state.db().await;
    if tokio::time::timeout(std::time::Duration::from_secs(5), db.close())
        .await
        .is_err()
    {
        tracing::warn!("the database took too long to close");
    }
    tracing::info!("n3xu5d stopped");
    Ok(())
}

async fn keep_less(state: &AppState) {
    match n3xu5_web::apps::intimate::remind(state).await {
        Ok(n) => tracing::debug!("sent {n} alarms for reports with a limit of 48 hours"),
        Err(e) => tracing::error!(error = ?e, "alarms for reports with a limit of 48 hours failed"),
    }
    match n3xu5_web::apps::notices::tell(state).await {
        Ok(n) => tracing::debug!("{n} new notices to members"),
        Err(e) => tracing::error!(error = ?e, "notices to members failed"),
    }
    let keep = &state.0.config.limits.retention;
    match n3xu5_web::purge::keep_less(&state.db().await, keep).await {
        Ok(n) => tracing::debug!("{n} rows kept no longer than needed"),
        Err(e) => tracing::warn!(error = %e, "dropping old rows failed"),
    }
    match n3xu5_web::role_mail::purge(&state.db().await, keep).await {
        Ok(n) => tracing::debug!("purged {n} old role messages"),
        Err(e) => tracing::warn!(error = %e, "purging role mail failed"),
    }
    match n3xu5_web::apps::files::measure(&state.db().await).await {
        Ok(n) => tracing::debug!("measured the storage of {n} paying members"),
        Err(e) => tracing::warn!(error = ?e, "measuring storage failed"),
    }
    match n3xu5_web::apps::friends::sweep(&state.db().await, &state.0.config.limits.games).await {
        Ok(n) => tracing::debug!("swept {n} games with friends"),
        Err(e) => tracing::warn!(error = %e, "sweeping games with friends failed"),
    }
}

/// Test mode wipes everything at `POST /__test/reset`, so it may only listen where that
/// endpoint can't be reached from another machine.
fn test_mode_listen_ok(test_mode: bool, listen: SocketAddr) -> bool {
    !test_mode || listen.ip().is_loopback()
}

/// Ctrl-C, or SIGTERM: what `docker stop`, Podman and systemd send. As a container's PID 1,
/// n3xu5d gets no default action for SIGTERM, so without this a stop would hang until the
/// runtime kills it.
async fn shutdown() {
    let mut term = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(error = %e, "can't listen for SIGTERM; Ctrl-C only");
            let _ = tokio::signal::ctrl_c().await;
            return;
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
    tracing::info!("shutting down");
}

#[cfg(test)]
mod tests {
    use super::test_mode_listen_ok;

    #[test]
    fn test_mode_only_on_loopback() {
        let ok = |s: &str| test_mode_listen_ok(true, s.parse().unwrap());
        let bad = |s: &str| !test_mode_listen_ok(true, s.parse().unwrap());
        assert!(ok("127.0.0.1:8080"));
        assert!(ok("[::1]:8080"));
        assert!(bad("0.0.0.0:8080"));
        assert!(bad("203.0.113.9:8080"));
        assert!(test_mode_listen_ok(false, "0.0.0.0:8080".parse().unwrap()));
    }
}
