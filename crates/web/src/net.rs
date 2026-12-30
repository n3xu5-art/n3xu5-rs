//! Outbound HTTP to addresses that a member or a feed chose: WKD key lookups (`apps::mail_send`)
//! and podcasts (`docs/design/PODCASTS.md` §4.3). On the VPS, n3xu5d sits on the Docker network
//! next to Caddy, Gitea and Headscale, and on the tailnet, so such an address must never reach any
//! of them. Checking the *name* isn't enough (anyone can point `x.example` at `127.0.0.1`), and
//! checking what a name resolves to isn't either (the HTTP library resolves nothing for
//! `http://127.0.0.1/`). So [`Outside`] does both, for the first address and for each redirect, and
//! never gives its client away. It ignores proxy settings, and its errors name no address, since a
//! feed's address can be a password.

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderMap, StatusCode, header};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::{Host, Url};

/// Publicly routable: not loopback, private, shared (CGNAT, which the tailnet uses), link-local,
/// documentation, benchmarking, multicast, broadcast, reserved or unspecified, and no IPv6 form
/// that carries an IPv4 address to somewhere else (6to4, Teredo, NAT64).
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or_else(|| public_v6(v6), public_v4),
    }
}

/// Only 2000::/3 is given out for the public internet, and these parts of it aren't.
fn public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    (s[0] & 0xe000) == 0x2000
        && !((s[0] == 0x2001 && s[1] < 0x0200) // protocol assignments: Teredo, benchmarking, ORCHID
            || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
            || s[0] == 0x2002 // 6to4
            || (s[0] == 0x3fff && s[1] < 0x1000)) // documentation
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10: CGNAT, the tailnet
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF protocol assignments
        || (o[0] == 192 && o[1] == 88 && o[2] == 99) // the old 6to4 relays
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // benchmarking
        || o[0] >= 240) // reserved
}

/// A dotted DNS name: no IP literal, no port, nothing that could aim at the internal network.
pub fn public_dns_name(d: &str) -> bool {
    let labels: Vec<&str> = d.split('.').collect();
    d.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            (1..=63).contains(&l.len())
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !l.starts_with('-')
                && !l.ends_with('-')
        })
        && labels
            .last()
            .is_some_and(|tld| tld.bytes().any(|b| b.is_ascii_alphabetic()))
}

/// What is ours, and so never "outside": these domains with everything under them, and these
/// addresses (the server's own public ones, which a stranger's name can point at).
#[derive(Debug, Clone, Default)]
pub struct Ours {
    pub domains: Vec<String>,
    pub addresses: Vec<IpAddr>,
}

impl Ours {
    /// One form for each, the one that an address has once it is parsed.
    fn plain(self) -> Self {
        let domain = |d: String| d.trim_matches('.').to_ascii_lowercase();
        Self {
            domains: self.domains.into_iter().map(domain).collect(),
            addresses: self.addresses.iter().map(IpAddr::to_canonical).collect(),
        }
    }

    fn has_host(&self, host: &str) -> bool {
        self.domains.iter().any(|d| {
            host.strip_suffix(d.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        })
    }
}

/// Why nothing came back. None of these says which address it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("this is not a public web address")]
    Address,
    #[error("it moved too many times")]
    Moves,
    #[error("it moved from a protected address (https) to an open one (http)")]
    Downgrade,
    #[error("the answer took too long")]
    Slow,
    #[error("the answer is too large")]
    Size,
    #[error("the answer is packed in a way that does not open")]
    Packing,
    #[error("the other server did not answer")]
    Network,
}

/// One question to a server outside. No `Debug`, as for [`Page`]: both can hold a secret address.
#[derive(Clone)]
pub struct Ask {
    /// How many times the address may move.
    pub moves: usize,
    /// The most bytes of an answer, counted after unpacking.
    pub max_bytes: usize,
    /// A name and password in the address are used, at the first host only. Without this, such an
    /// address is refused.
    pub login: bool,
    /// More request headers (`Accept`, `If-None-Match`, `Range`…). Every host on the way sees them.
    pub headers: HeaderMap,
}

impl Ask {
    pub fn new(moves: usize, max_bytes: usize) -> Self {
        Self {
            moves,
            max_bytes,
            login: false,
            headers: HeaderMap::new(),
        }
    }
}

/// An answer read to its end.
pub struct Page {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// Where the address moved for good (301 or 308 at each step from the start), if it did. Worth
    /// keeping only after a good answer: a move can also lead to an error.
    pub moved: Option<Url>,
    /// Empty unless the status is 200.
    pub body: Vec<u8>,
}

/// Time for a connection and the first byte of an answer, at each step.
const FIRST_BYTE: Duration = Duration::from_secs(10);
/// Time for an answer read to its end, with every step on the way.
const WHOLE: Duration = Duration::from_secs(30);

/// Resolves with the system resolver, then keeps only public addresses that aren't ours.
struct PublicOnly(Vec<IpAddr>);

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let (host, ours) = (name.as_str().to_string(), self.0.clone());
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .filter(|a| is_public(a.ip()) && !ours.contains(&a.ip().to_canonical()))
                .collect();
            if addrs.is_empty() {
                return Err("no public address".into());
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

/// `*.test` leads to this computer, and every other name goes through [`PublicOnly`]. The HTTP
/// library uses the port that comes from here if the address names none.
struct ToTheTest(u16);

impl Resolve for ToTheTest {
    fn resolve(&self, name: Name) -> Resolving {
        if name.as_str().ends_with(".test") {
            let at = SocketAddr::from(([127, 0, 0, 1], self.0));
            return Box::pin(async move { Ok(Box::new(std::iter::once(at)) as Addrs) });
        }
        PublicOnly(vec![]).resolve(name)
    }
}

/// The way to servers outside, with every rule above.
#[derive(Clone)]
pub struct Outside {
    client: reqwest::Client,
    ours: Arc<Ours>,
    first_byte: Duration,
    whole: Duration,
}

impl Outside {
    /// `agent` is what the other server reads as `User-Agent`.
    pub fn new(ours: Ours, agent: &str) -> reqwest::Result<Self> {
        let ours = ours.plain();
        let resolver = PublicOnly(ours.addresses.clone());
        Self::with_resolver(ours, agent, Arc::new(resolver))
    }

    fn with_resolver(ours: Ours, agent: &str, resolver: Arc<dyn Resolve>) -> reqwest::Result<Self> {
        Ok(Self {
            client: reqwest::Client::builder()
                .dns_resolver(resolver)
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .referer(false)
                .user_agent(agent)
                .build()?,
            ours: Arc::new(ours),
            first_byte: FIRST_BYTE,
            whole: WHOLE,
        })
    }

    /// Test mode only (`AppState::use_podcast_stand_in`): `*.test` is a server on this computer. All
    /// other rules hold.
    pub(crate) fn stand_in(port: u16, agent: &str) -> reqwest::Result<Self> {
        let ours = Ours {
            domains: vec!["ours.test".into()],
            addresses: vec![],
        };
        Self::with_resolver(ours, agent, Arc::new(ToTheTest(port)))
    }

    /// `http` or `https`, a DNS name that isn't ours, port 80 or 443.
    fn check(&self, url: &Url) -> Result<(), Refused> {
        let ok = matches!(url.scheme(), "http" | "https")
            && matches!(url.port_or_known_default(), Some(80 | 443))
            && matches!(url.host(), Some(Host::Domain(d)) if public_dns_name(d) && !self.ours.has_host(d));
        ok.then_some(()).ok_or(Refused::Address)
    }

    /// Asks, follows the moves, and gives the last answer with its body unread, for a body that is
    /// passed on as it comes. The second value is where the address moved for good. **The body has
    /// no limit here, in size or in time:** the caller ends one that sends nothing.
    pub async fn open(
        &self,
        address: &str,
        ask: &Ask,
    ) -> Result<(reqwest::Response, Option<Url>), Refused> {
        let mut url = Url::parse(address).map_err(|_| Refused::Address)?;
        if has_login(&url) && !ask.login {
            return Err(Refused::Address);
        }
        let first = url.clone();
        let (mut moved, mut for_good) = (None, true);
        for _ in 0..=ask.moves {
            self.check(&url)?;
            // The library sends the name and password of the address as `Authorization`.
            let req = self.client.get(url.clone()).headers(ask.headers.clone());
            let res = tokio::time::timeout(self.first_byte, req.send())
                .await
                .map_err(|_| Refused::Slow)?
                .map_err(|_| Refused::Network)?;
            if !matches!(res.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                return Ok((res, moved));
            }
            for_good &= matches!(res.status().as_u16(), 301 | 308);
            url = next(&url, res.headers())?;
            if keeps_login(&first, &url) {
                let _ = url.set_username(first.username());
                let _ = url.set_password(first.password());
            }
            if for_good {
                moved = Some(url.clone());
            }
        }
        Err(Refused::Moves)
    }

    /// Asks, and reads the answer to its end, unpacked.
    pub async fn read(&self, address: &str, ask: &Ask) -> Result<Page, Refused> {
        let mut ask = ask.clone();
        ask.headers.insert(
            header::ACCEPT_ENCODING,
            header::HeaderValue::from_static("gzip"),
        );
        let all = async {
            let (mut res, moved) = self.open(address, &ask).await?;
            let status = res.status();
            let headers = std::mem::take(res.headers_mut());
            let mut body = Vec::new();
            if status == StatusCode::OK {
                let mut out = Unpack::new(&headers, ask.max_bytes)?;
                while let Some(chunk) = res.chunk().await.map_err(|_| Refused::Network)? {
                    out.write(&chunk)?;
                }
                body = out.end()?;
            }
            Ok(Page {
                status,
                headers,
                moved,
                body,
            })
        };
        tokio::time::timeout(self.whole, all)
            .await
            .map_err(|_| Refused::Slow)?
    }
}

fn has_login(url: &Url) -> bool {
    !url.username().is_empty() || url.password().is_some()
}

/// The name and password stay for the first host: at the same address, or when it moves from http
/// to https.
fn keeps_login(first: &Url, to: &Url) -> bool {
    first.host() == to.host() && (first.scheme() == to.scheme() || to.scheme() == "https")
}

/// Where a redirect goes: never from https to http, never with a name and password in it.
fn next(from: &Url, headers: &HeaderMap) -> Result<Url, Refused> {
    let mut from = from.clone();
    // A move inside the same host would inherit the login, and look as if it named one itself.
    let _ = from.set_username("");
    let _ = from.set_password(None);
    let to = headers
        .get(header::LOCATION)
        .and_then(|v| std::str::from_utf8(v.as_bytes()).ok())
        .and_then(|v| from.join(v).ok())
        .ok_or(Refused::Address)?;
    if from.scheme() == "https" && to.scheme() == "http" {
        return Err(Refused::Downgrade);
    }
    if has_login(&to) {
        return Err(Refused::Address);
    }
    Ok(to)
}

/// A body with a limit that counts what comes out, so a small packed file can't fill the memory.
struct Capped(Vec<u8>, usize);

impl Write for Capped {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.0.len().saturating_add(b.len()) > self.1 {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Unpacks as the bytes come. They are counted on the way in too: a packed file can be endless and
/// give nothing.
struct Unpack {
    how: How,
    left: usize,
}

enum How {
    Plain(Capped),
    /// One gzip file, not many in a row: 20 bytes make an empty one, and each costs a new decoder.
    Gzip(Box<flate2::write::GzDecoder<Capped>>),
}

fn packing(e: std::io::Error) -> Refused {
    match e.kind() {
        std::io::ErrorKind::FileTooLarge => Refused::Size,
        _ => Refused::Packing,
    }
}

impl Unpack {
    fn new(headers: &HeaderMap, max: usize) -> Result<Self, Refused> {
        let out = Capped(Vec::new(), max);
        let named = headers.get(header::CONTENT_ENCODING);
        let how = match named.map(|v| v.as_bytes().to_ascii_lowercase()).as_deref() {
            None | Some(b"" | b"identity") => How::Plain(out),
            Some(b"gzip" | b"x-gzip") => How::Gzip(Box::new(flate2::write::GzDecoder::new(out))),
            Some(_) => return Err(Refused::Packing),
        };
        // Packing makes what can't be packed a little larger.
        let left = max.saturating_add(max / 8 + 1024);
        Ok(Self { how, left })
    }

    fn write(&mut self, chunk: &[u8]) -> Result<(), Refused> {
        self.left = self.left.checked_sub(chunk.len()).ok_or(Refused::Size)?;
        match &mut self.how {
            How::Plain(w) => w.write_all(chunk),
            How::Gzip(w) => w.write_all(chunk),
        }
        .map_err(packing)
    }

    fn end(self) -> Result<Vec<u8>, Refused> {
        match self.how {
            How::Plain(w) => Ok(w.0),
            How::Gzip(w) => w.finish().map(|w| w.0).map_err(packing),
        }
    }
}

#[cfg(test)]
mod tests;
