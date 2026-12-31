//! `n3xu5-meet <address:port> <folder>`: the meeting point of the swarm (`docs/design/SWARM.md`, S-4). In the folder:
//!
//! - `pass-key`: the secret of the member pass, the same file that n3xu5d reads. It must be there.
//! - `identity`: the certificate of this program. It makes one at the first start, and says its name, which goes in the
//!   config of n3xu5d.
//! - `refuse`: who gets nothing, one on each line: an address, a part of the internet (`203.0.113.0/24`), the name of a
//!   node, or `*` for all. It reads this file again every 10 seconds. It must be there, and can be empty: without a good
//!   one, the program gives nothing to anybody, or goes on with the last good one.

use std::path::Path;
use std::time::Duration;

use n3xu5_meet::{Meet, Refused};
use n3xu5_swarm_base::quic::{Failure, Identity};
use n3xu5_swarm_base::wire;

fn main() -> Result<(), Failure> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [listen, folder] = args.as_slice() else {
        return Err("usage: n3xu5-meet <address:port> <folder>".into());
    };
    let folder = Path::new(folder);
    let secret = std::fs::read(folder.join("pass-key"))
        .map_err(|e| format!("{}: {e}", folder.join("pass-key").display()))?;
    if secret.len() < 32 {
        return Err("pass-key has fewer than 32 bytes".into());
    }
    let me = identity(&folder.join("identity"))?;
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        let meet = Meet::new(secret, wire::is_public);
        let end = meet.open(listen.parse()?, &me)?;
        // The only two things that it ever says: no address and no name of a node.
        println!("n3xu5-meet is ready. Its name: {}", me.id());
        let file = folder.join("refuse");
        // Until there is a list that it can read, it gives nothing to anybody.
        meet.refuse(Refused::all());
        let mut bad = false;
        loop {
            let refused = std::fs::read_to_string(&file)
                .ok()
                .and_then(|text| Refused::read(&text));
            if refused.is_none() && !bad {
                eprintln!("The file `refuse` is not there or has a mistake in it. The one before counts. At the start, this is: refuse all.");
            }
            meet.forget();
            bad = refused.is_none();
            if let Some(refused) = refused {
                meet.refuse(refused);
            }
            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(10)) => {}
                () = until_told_to_stop() => break,
            }
        }
        end.close(0_u8.into(), b"");
        end.wait_idle().await;
        Ok(())
    })
}

async fn until_told_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn identity(file: &Path) -> Result<Identity, Failure> {
    match std::fs::read_to_string(file) {
        Ok(text) => {
            Identity::from_text(&text).ok_or_else(|| "the file `identity` is broken".into())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let me = Identity::new()?;
            let mut options = std::fs::File::options();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            std::io::Write::write_all(&mut options.open(file)?, me.to_text().as_bytes())?;
            Ok(me)
        }
        Err(e) => Err(e.into()),
    }
}
