//! `n3xu5-link`: put the Jellyfin on this computer at its n3xu5 address.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

/// Joins the Jellyfin on this computer to its n3xu5 address. Get a key on n3xu5's Watch page and
/// leave this running. It opens no port, and n3xu5 can reach nothing here but that Jellyfin.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// A file holding the key. Without it, the key comes from N3XU5_LINK_KEY. (Never as an
    /// argument: other programs on this computer can read those.)
    #[arg(long, value_name = "FILE")]
    key_file: Option<PathBuf>,
    /// Where Jellyfin is, as this computer reaches it.
    #[arg(
        long,
        value_name = "HOST:PORT",
        env = "N3XU5_LINK_JELLYFIN",
        default_value = "127.0.0.1:8096"
    )]
    jellyfin: String,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    let key = match &args.key_file {
        Some(f) => std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display())),
        None => std::env::var("N3XU5_LINK_KEY")
            .map_err(|_| "give the key in N3XU5_LINK_KEY, or a file with --key-file".into()),
    };
    let key = match key.and_then(|k| k.parse().map_err(|e: &str| e.to_string())) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("n3xu5-link: {e}");
            return ExitCode::from(2);
        }
    };
    tokio::select! {
        r = n3xu5_link::run(key, &args.jellyfin) => {
            if let Err(e) = r {
                eprintln!("n3xu5-link: {e}");
            }
            ExitCode::FAILURE
        }
        _ = tokio::signal::ctrl_c() => ExitCode::SUCCESS,
    }
}
