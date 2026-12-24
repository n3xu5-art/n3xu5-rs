//! The member's end of a media link (`docs/design/MEDIA-LINKS.md` §6). It calls out to n3xu5 and
//! joins what n3xu5 asks for to one Jellyfin: the address given on this computer, and never
//! another. The bytes said on a waiting connection are described in `n3xu5_web::media::tunnel`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context as _, bail};
use hyper::header;
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

const PROTOCOL: &str = "n3xu5-link/1";
const BEAT: Duration = Duration::from_secs(20);
const QUIET: Duration = Duration::from_secs(50);
/// Connections kept waiting, and the most when many are asked for at once.
const WAITING: usize = 4;
const WAITING_MAX: usize = 32;

/// What `/watch` gives a member: `<site>/<64 hex digits>`. Kept out of every message.
#[derive(Clone)]
pub struct Key {
    host: String,
    port: u16,
    tls: bool,
    secret: String,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Key({})", self.host)
    }
}

impl std::str::FromStr for Key {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Key, Self::Err> {
        const SHAPE: &str = "that isn't a key from n3xu5's Watch page";
        let s = s.trim();
        // In the open only to this computer itself, for tests.
        let (tls, rest) = match s.strip_prefix("http://") {
            Some(r) => (false, r),
            None => (true, s.strip_prefix("https://").unwrap_or(s)),
        };
        let (at, secret) = rest.rsplit_once('/').ok_or(SHAPE)?;
        let (host, port) = match at.split_once(':') {
            Some((h, p)) => (h, p.parse().map_err(|_| SHAPE)?),
            None => (at, if tls { 443 } else { 80 }),
        };
        let named = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
        if !named || secret.len() != 64 || !secret.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(SHAPE);
        }
        if !tls && host != "127.0.0.1" && host != "localhost" && !host.ends_with(".localhost") {
            return Err("a key can't be sent over plain http");
        }
        Ok(Key {
            host: host.into(),
            port,
            tls,
            secret: secret.into(),
        })
    }
}

trait Wire: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Wire for T {}

/// Why a connection ended before it was used.
enum Lost {
    /// n3xu5 said no; asking again soon won't change it.
    Refused(String),
    Broken(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Lost {
    fn from(e: E) -> Self {
        Lost::Broken(e.into())
    }
}

enum Event {
    Waiting,
    /// Taken, and this many more are wanted.
    Used(usize),
    Lost(Lost),
}

/// Call in and wait to be asked for.
async fn call(key: &Key) -> Result<TokioIo<hyper::upgrade::Upgraded>, Lost> {
    let io: Box<dyn Wire> = tokio::time::timeout(Duration::from_secs(20), async {
        let tcp = TcpStream::connect((key.host.as_str(), key.port)).await?;
        tcp.set_nodelay(true)?;
        anyhow::Ok(if key.tls {
            let tls = tokio_native_tls::TlsConnector::from(native_tls::TlsConnector::new()?);
            Box::new(tls.connect(&key.host, tcp).await?) as Box<dyn Wire>
        } else {
            Box::new(tcp)
        })
    })
    .await??;
    let (mut send, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io)).await?;
    tokio::spawn(conn.with_upgrades());
    let host = match key.port {
        80 | 443 => key.host.clone(),
        p => format!("{}:{p}", key.host),
    };
    let req = hyper::Request::builder()
        .uri("/watch/link")
        .header(header::HOST, host)
        .header(
            header::USER_AGENT,
            concat!("n3xu5-link/", env!("CARGO_PKG_VERSION")),
        )
        .header(header::AUTHORIZATION, format!("Bearer {}", key.secret))
        .header(header::CONNECTION, "Upgrade")
        .header(header::UPGRADE, PROTOCOL)
        .body(String::new())?;
    let res = tokio::time::timeout(Duration::from_secs(20), send.send_request(req)).await??;
    match res.status().as_u16() {
        101 => Ok(TokioIo::new(hyper::upgrade::on(res).await?)),
        401 => Err(Lost::Refused(
            "n3xu5 doesn't know this key. Make a new one on its Watch page.".into(),
        )),
        403 => Err(Lost::Refused(
            "n3xu5's operator has turned this link off.".into(),
        )),
        404 => Err(Lost::Refused("This n3xu5 has no media links.".into())),
        s => Err(Lost::Broken(anyhow::anyhow!("n3xu5 answered {s}"))),
    }
}

/// One connection, from calling in to the end of what it was used for.
async fn one(key: Arc<Key>, jellyfin: Arc<str>, tell: mpsc::UnboundedSender<Event>) {
    let mut io = match call(&key).await {
        Ok(io) => io,
        Err(e) => {
            let _ = tell.send(Event::Lost(e));
            return;
        }
    };
    let _ = tell.send(Event::Waiting);
    let more = match wait(&mut io).await {
        Ok(n) => n,
        Err(e) => {
            let _ = tell.send(Event::Lost(Lost::Broken(e)));
            return;
        }
    };
    let _ = tell.send(Event::Used(more));
    let local = tokio::time::timeout(
        Duration::from_secs(4),
        TcpStream::connect(jellyfin.as_ref()),
    );
    let Ok(Ok(mut local)) = local.await else {
        eprintln!("Jellyfin isn't answering at {jellyfin}.");
        let _ = io.write_all(&[2]).await;
        let _ = io.shutdown().await;
        return;
    };
    let _ = local.set_nodelay(true);
    if io.write_all(&[1]).await.is_ok() {
        // Either side hanging up ends it.
        let _ = tokio::io::copy_bidirectional_with_sizes(&mut io, &mut local, 64 * 1024, 64 * 1024)
            .await;
    }
}

/// Keep a waiting connection alive until n3xu5 takes it: how many more it wants.
async fn wait(io: &mut (impl AsyncRead + AsyncWrite + Unpin)) -> anyhow::Result<usize> {
    let mut beat = tokio::time::interval(BEAT);
    // After a sleep, one beat and not all the missed ones.
    beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut heard = tokio::time::Instant::now();
    let mut b = [0u8; 1];
    loop {
        tokio::select! {
            r = io.read(&mut b) => {
                if r? == 0 {
                    bail!("n3xu5 closed the connection");
                }
                heard = tokio::time::Instant::now();
                if b[0] > 0 {
                    return Ok(usize::from(b[0] - 1));
                }
            }
            _ = beat.tick() => {
                if heard.elapsed() > QUIET {
                    bail!("n3xu5 went quiet");
                }
                io.write_all(&[0]).await?;
            }
        }
    }
}

/// Keep the link up for as long as this runs. `jellyfin` is `<host>:<port>` as this computer
/// reaches it.
pub async fn run(key: Key, jellyfin: &str) -> anyhow::Result<()> {
    let (key, jellyfin) = (Arc::new(key), Arc::<str>::from(jellyfin));
    if TcpStream::connect(jellyfin.as_ref()).await.is_err() {
        eprintln!("Jellyfin isn't answering at {jellyfin} yet. Carrying on: it may start later.");
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    let up = AtomicBool::new(false);
    let mut waiting = 0;
    let mut want = WAITING;
    let mut pause = Duration::ZERO;
    let mut calm = tokio::time::interval(Duration::from_secs(60));
    loop {
        while waiting < want {
            waiting += 1;
            let (key, jellyfin, tx) = (key.clone(), jellyfin.clone(), tx.clone());
            let first = pause;
            tokio::spawn(async move {
                tokio::time::sleep(first).await;
                one(key, jellyfin, tx).await;
            });
        }
        let event = tokio::select! {
            e = rx.recv() => e.context("no sender left")?,
            _ = calm.tick() => {
                want = WAITING;
                continue;
            }
        };
        match event {
            Event::Waiting => {
                pause = Duration::ZERO;
                if !up.swap(true, Ordering::Relaxed) {
                    println!("Connected to {}.", key.host);
                }
            }
            Event::Used(more) => {
                waiting -= 1;
                want = (WAITING + more).min(WAITING_MAX).max(want);
            }
            Event::Lost(why) => {
                waiting -= 1;
                want = WAITING;
                let was_up = up.swap(false, Ordering::Relaxed);
                pause = match &why {
                    Lost::Refused(_) => Duration::from_secs(60),
                    Lost::Broken(_) => {
                        (pause * 2).clamp(Duration::from_secs(1), Duration::from_secs(60))
                    }
                };
                match why {
                    Lost::Refused(s) => eprintln!("{s}"),
                    Lost::Broken(e) if was_up => eprintln!("Lost n3xu5, trying again: {e}"),
                    Lost::Broken(e) => eprintln!("Can't reach n3xu5, trying again: {e}"),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_says_where_and_never_shows_itself() {
        let s = "ab".repeat(32);
        let k: Key = format!(" n3xu5.art/{s}\n").parse().unwrap();
        assert_eq!((k.host.as_str(), k.port, k.tls), ("n3xu5.art", 443, true));
        assert_eq!(format!("{k:?}"), "Key(n3xu5.art)");
        for bad in [
            "",
            "n3xu5.art",
            "n3xu5.art/short",
            &format!("/{s}"),
            &format!("http://n3xu5.art/{s}"),
            &format!("http://evillocalhost/{s}"),
            &format!("n3xu5.art@evil.example/{s}"),
            &format!("n3xu5.art/{}", "zz".repeat(32)),
        ] {
            assert!(bad.parse::<Key>().is_err(), "{bad}");
        }
        assert!(format!("http://127.0.0.1:8080/{s}").parse::<Key>().is_ok());
    }
}
