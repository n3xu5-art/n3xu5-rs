//! Podcast feeds (docs/design/PODCASTS.md §4): RSS 2.0 with Apple's and Podcasting 2.0's names, the
//! notes of an episode as clean HTML, chapters and transcripts. The server, the browser and the
//! desktop app read a feed with this same code.
//!
//! **Nothing here trusts what it reads.** A feed is a file that a stranger wrote. So a bad file is an
//! error or an empty result, never a panic; each list and text has a limit; an address is only ever
//! `http` or `https`; and no HTML of a feed is passed on: [`notes::clean`] reads the words, and writes
//! new HTML.

pub mod chapters;
pub mod dates;
pub mod feed;
pub mod notes;
pub mod transcript;

pub use feed::{Bad, Episode, Feed, Kind, Person, Sound, Support, Transcript, parse};

use sha2::{Digest, Sha256};

/// An address that a page may show, open or send to our server: `http` or `https`, with a host.
/// `None` for all others (`javascript:`, `data:`, a relative one).
pub fn web_address(s: &str) -> Option<String> {
    let s = s.trim();
    if s.len() > 4096 {
        return None;
    }
    let url = url::Url::parse(s).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then(|| url.into())
}

fn hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        // The length first, so that no two lists of parts give the same bytes.
        h.update((p.len() as u64).to_be_bytes());
        h.update(p.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The name of a show in a member's lists (PODCASTS.md §6): its `podcast:guid` if it has a real one
/// (a UUID), else the SHA-256 of its address. A list keeps the name it first had.
pub fn show_id(guid: Option<&str>, address: &str) -> String {
    let uuid = |g: &&str| {
        g.len() == 36
            && g.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_hexdigit(),
            })
    };
    guid.map(str::trim).filter(uuid).map_or_else(
        || hash(&["n3xu5 show v1", address]),
        str::to_ascii_lowercase,
    )
}

/// The name of an episode in a member's lists: 16 characters from the name of its show and its
/// `guid`, or the address of its sound if it has none.
pub fn episode_id(show: &str, guid_or_sound: &str) -> String {
    let mut h = hash(&["n3xu5 episode v1", show, guid_or_sound]);
    h.truncate(16);
    h
}

/// Cuts a text at `max` bytes, never inside a character.
fn cut(s: &mut String, max: usize) {
    if s.len() > max {
        s.truncate(s.floor_char_boundary(max));
    }
}
