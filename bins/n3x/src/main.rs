//! n3x — Operator CLI: migrate, import/export, smoke, stalwart sync, oidc client register, deploy.
//!
//! Only `smoke` exists so far (RS-02); the rest land with their tasks (see `tasks/TASKS.md`).

mod smoke;

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run HTTP parity scenarios (scenarios/README.md) against a running server.
    Smoke {
        /// Server under test, e.g. http://127.0.0.1:8787 (reference) or :8080 (n3xu5d).
        #[arg(long, default_value = "http://127.0.0.1:8787")]
        base: String,
        /// Which server that is: `reference` or `n3xu5d`. Scenarios can be limited to one
        /// with `servers = [...]`.
        #[arg(long, default_value = "reference", value_parser = ["reference", "n3xu5d"])]
        server: String,
        /// Only run scenario files whose path or name contains this.
        #[arg(long)]
        only: Option<String>,
        /// Scenario directory (holds seed.json).
        #[arg(default_value = "scenarios")]
        dir: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.cmd {
        Cmd::Smoke {
            base,
            server,
            only,
            dir,
        } => smoke::run(&base, &server, &dir, only.as_deref()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("n3x: {e:#}");
            ExitCode::from(2)
        }
    }
}
