//! A whole n3xu5 on this computer, with one member who has mail, files and events, to try the
//! desktop app against. Nothing leaves the computer, and everything is gone when it stops.
//!
//! ```text
//! cargo run -p n3xu5-app --example playground      # then, in another terminal, what it prints
//! ```
//!
//! `--new` starts the member as somebody who has only just joined: no mail, no files, and no keys,
//! because the browser makes those the first time mail or Drive is opened.

mod server;

use server::{HANDLE, PASSWORD, serve};

#[tokio::main]
async fn main() -> Result<(), server::Failure> {
    let new = std::env::args().any(|a| a == "--new");
    let (port, running, _) = serve(8099, !new).await?;
    println!(
        "n3xu5 is at http://127.0.0.2:{port} until you press Ctrl+C.\n\n  \
         N3XU5_KEEP=files N3XU5_SITE=http://127.0.0.2:{port} N3XU5_IDP=http://127.0.0.1:{port} \
         cargo run -p n3xu5-app\n\nSign in as {HANDLE}, password {PASSWORD}. The same password unlocks."
    );
    running.await?;
    Ok(())
}
