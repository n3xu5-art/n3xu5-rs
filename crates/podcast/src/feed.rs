//! One feed: RSS 2.0, with the names of Apple (`itunes:`), Podcasting 2.0 (`podcast:`) and
//! `content:encoded`. The parser reads a stream, so the file itself need not be in memory.

use std::collections::HashMap;
use std::io::BufRead;

use quick_xml::NsReader;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use serde::{Deserialize, Serialize};

use crate::notes::{clean, entity, harmless, plain, windows_1252};
use crate::{cut, dates, web_address};

/// Why a file is not a feed that we can use. The words go to the member.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Bad {
    #[error("this is not a podcast feed")]
    NotAFeed,
    #[error("the feed has a fault in its XML")]
    Xml,
    #[error("the feed uses letters in a way that we do not read (its encoding)")]
    Letters,
    #[error("the feed did not arrive in full")]
    Read,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Feed {
    pub title: String,
    pub author: String,
    /// Clean HTML ([`crate::notes::clean`]).
    pub notes: String,
    pub language: Option<String>,
    pub link: Option<String>,
    pub image: Option<String>,
    pub explicit: bool,
    /// `podcast:guid`.
    pub guid: Option<String>,
    /// Ways to give the show money.
    pub support: Vec<Support>,
    pub people: Vec<Person>,
    /// `itunes:new-feed-url`: the show moved there.
    pub moved: Option<String>,
    /// `podcast:block`: apps must not show it in public.
    pub block: bool,
    /// `itunes:type` serial: the first episode comes first.
    pub serial: bool,
    /// `<ttl>`: how many minutes a copy stays good.
    pub ttl: Option<u32>,
    /// The newest first. Episodes without a date keep their place in the file.
    pub episodes: Vec<Episode>,
    /// The feed was larger than [`MAX_RESULT`], and the rest of it is missing here.
    pub cut: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Full,
    Trailer,
    Bonus,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    /// `<guid>`, or the address of the sound if there is none: what [`crate::episode_id`] takes.
    pub guid: String,
    pub title: String,
    /// Seconds since 1970.
    pub published: Option<i64>,
    /// Seconds.
    pub duration: Option<u32>,
    /// Clean HTML.
    pub notes: String,
    pub link: Option<String>,
    pub image: Option<String>,
    pub explicit: bool,
    pub season: Option<u32>,
    pub number: Option<u32>,
    pub kind: Kind,
    pub sound: Sound,
    pub chapters: Option<String>,
    pub transcripts: Vec<Transcript>,
    pub people: Vec<Person>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub address: String,
    pub mime: String,
    pub bytes: Option<u64>,
}

impl Sound {
    pub fn is_video(&self) -> bool {
        self.mime.starts_with("video/")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    pub address: String,
    pub mime: String,
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    pub role: String,
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Support {
    pub address: String,
    pub text: String,
}

/// The most that one feed becomes here, in bytes of text. The rest of a larger one is not read.
pub const MAX_RESULT: usize = 16 << 20;
/// Real feeds have a depth of about 5.
const MAX_DEPTH: usize = 32;
const MAX_TITLE: usize = 500;
/// The notes of one episode, before they are cleaned.
const MAX_NOTES: usize = 128 << 10;
/// People, transcripts and ways to give, for one show or one episode.
const MAX_LIST: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ns {
    None,
    Itunes,
    Podcast,
    Content,
    Other,
}

/// By the address of the namespace, whatever its prefix. By the prefix if the feed forgot to say
/// what it stands for.
fn namespace(r: &ResolveResult<'_>, prefixed: bool) -> Ns {
    // Some feeds put all of RSS in a namespace.
    if !prefixed {
        return Ns::None;
    }
    let by = |name: &[u8]| {
        let n = String::from_utf8_lossy(name).to_ascii_lowercase();
        if n == "itunes" || n.contains("www.itunes.com/dtds/podcast") {
            Ns::Itunes
        } else if n == "podcast"
            || n.contains("podcastindex.org/namespace")
            || n.contains("podcast-namespace")
        {
            Ns::Podcast
        } else if n == "content" || n.contains("purl.org/rss/1.0/modules/content") {
            Ns::Content
        } else {
            Ns::Other
        }
    };
    match r {
        ResolveResult::Unbound => Ns::None,
        ResolveResult::Bound(n) => by(n.0),
        ResolveResult::Unknown(prefix) => by(prefix),
    }
}

/// How the bytes of the file are letters. All three agree on ASCII, which is what markup is made of.
#[derive(Clone, Copy)]
enum Letters {
    Utf8,
    Windows1252,
}

impl Letters {
    fn named(name: &[u8]) -> Result<Self, Bad> {
        match name.to_ascii_lowercase().as_slice() {
            b"utf-8" | b"utf8" | b"us-ascii" | b"ascii" => Ok(Self::Utf8),
            b"iso-8859-1" | b"latin1" | b"windows-1252" | b"cp1252" => Ok(Self::Windows1252),
            _ => Err(Bad::Letters),
        }
    }

    fn read(self, b: &[u8]) -> String {
        match self {
            Self::Utf8 => String::from_utf8_lossy(b).into_owned(),
            Self::Windows1252 => b.iter().map(|b| windows_1252(*b)).collect(),
        }
    }
}

/// Adds to the text of an element, up to the most that anything here keeps.
fn add(text: &mut String, letters: Letters, b: &[u8]) {
    if text.len() < MAX_NOTES {
        text.push_str(&letters.read(&b[..b.len().min(MAX_NOTES)]));
    }
}

/// The attributes of one element that we know, decoded.
struct Attrs(Vec<(Vec<u8>, String)>);

impl Attrs {
    fn read(e: &BytesStart<'_>, letters: Letters) -> Self {
        // Without its search for doubles, which takes the square of their number.
        let mut all = e.attributes();
        let all = all.with_checks(false).flatten().take(20);
        Self(
            all.map(|a| {
                let v = crate::notes::unescape(&letters.read(&a.value));
                (a.key.local_name().as_ref().to_vec(), v)
            })
            .collect(),
        )
    }
    fn get(&self, name: &str) -> Option<&str> {
        let found = self.0.iter().find(|(n, _)| n == name.as_bytes())?;
        Some(found.1.trim()).filter(|v| !v.is_empty())
    }
    fn address(&self, name: &str) -> Option<String> {
        web_address(self.get(name)?)
    }
}

fn yes(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "yes" | "true" | "explicit"
    )
}

/// An element that comes again and is empty doesn't take the value away.
fn set(at: &mut String, new: String) {
    if !new.is_empty() {
        *at = new;
    }
}

/// `managingEditor` is an e-mail address, often with a name: `ada@a.example (Ada)`. Only the name.
fn editor(s: &str) -> String {
    match s.split_once('(') {
        Some((_, name)) => name.trim_end().trim_end_matches(')').trim().to_string(),
        None if s.contains('@') => String::new(),
        None => s.to_string(),
    }
}

fn some(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

/// The kind of a sound file: what the feed says if that is sound or video, else what its name says.
fn mime(said: Option<&str>, address: &str) -> Option<String> {
    let said = said
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let token = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/.+-".contains(&b))
    };
    if (said.starts_with("audio/") || said.starts_with("video/")) && said.len() < 60 && token(&said)
    {
        return Some(said);
    }
    let path = address.split(['?', '#']).next()?;
    let by_name = match path.rsplit('.').next()?.to_ascii_lowercase().as_str() {
        "mp3" => "audio/mpeg",
        "m4a" | "m4b" | "aac" => "audio/mp4",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        _ => return None,
    };
    Some(by_name.to_string())
}

/// What has arrived of one `<item>`, until it is known which notes are the best.
#[derive(Default)]
struct Item {
    ep: Episode,
    encoded: String,
    description: String,
    summary: String,
    apple_title: String,
}

/// `content:encoded` is the full text. Without it, the longer of the two others.
fn best_notes(encoded: String, description: String, summary: String) -> String {
    let mut n = match (
        encoded.trim().is_empty(),
        description.len() >= summary.len(),
    ) {
        (false, _) => encoded,
        (true, true) => description,
        (true, false) => summary,
    };
    cut(&mut n, MAX_NOTES);
    clean(&n)
}

impl Item {
    /// The element, or `None` without a sound that we can play: a post of a blog, a PDF.
    fn finish(self) -> Option<Episode> {
        let mut ep = self.ep;
        if ep.sound.address.is_empty() {
            return None;
        }
        ep.notes = best_notes(self.encoded, self.description, self.summary);
        if ep.title.is_empty() {
            ep.title = self.apple_title;
        }
        if ep.title.is_empty() {
            ep.title = "(no title)".into();
        }
        if ep.guid.is_empty() {
            ep.guid.clone_from(&ep.sound.address);
        }
        Some(ep)
    }
}

/// About how much memory an episode takes.
fn weight(e: &Episode) -> usize {
    let o = |s: &Option<String>| s.as_ref().map_or(0, String::len);
    std::mem::size_of::<Episode>()
        + e.guid.len()
        + e.title.len()
        + e.notes.len()
        + e.sound.address.len()
        + o(&e.link)
        + o(&e.image)
        + o(&e.chapters)
        + e.transcripts
            .iter()
            .map(|t| 120 + t.address.len())
            .sum::<usize>()
        + e.people
            .iter()
            .map(|p| 120 + p.name.len() + o(&p.link))
            .sum::<usize>()
}

/// What the parser holds while it reads.
struct Reading {
    feed: Feed,
    item: Option<Item>,
    description: String,
    summary: String,
    encoded: String,
    owner: String,
    channel: bool,
    spent: usize,
}

impl Reading {
    /// Elements that say what they say in their attributes.
    fn start(&mut self, ns: Ns, name: &[u8], a: &Attrs) {
        match (&mut self.item, ns, name) {
            (Some(i), Ns::None, b"enclosure") if i.ep.sound.address.is_empty() => {
                if let Some(address) = a.address("url")
                    && let Some(mime) = mime(a.get("type"), &address)
                {
                    let bytes = a
                        .get("length")
                        .and_then(|l| l.parse().ok())
                        .filter(|l| *l > 0);
                    i.ep.sound = Sound {
                        address,
                        mime,
                        bytes,
                    };
                }
            }
            (Some(i), Ns::Itunes, b"image") => {
                i.ep.image = a.address("href").or(i.ep.image.take());
            }
            (Some(i), Ns::Podcast, b"chapters") => i.ep.chapters = a.address("url"),
            (Some(i), Ns::Podcast, b"transcript") if i.ep.transcripts.len() < MAX_LIST => {
                if let Some(address) = a.address("url") {
                    i.ep.transcripts.push(Transcript {
                        address,
                        mime: plain(a.get("type").unwrap_or(""), 60).to_ascii_lowercase(),
                        language: a.get("language").map(|l| plain(l, 35)),
                    });
                }
            }
            (None, Ns::Itunes, b"image") => {
                self.feed.image = a.address("href").or(self.feed.image.take())
            }
            _ => {}
        }
    }

    /// Elements with text, at their end. `parent` is the name of the element around it.
    fn end(&mut self, ns: Ns, name: &[u8], parent: &[u8], a: &Attrs, text: &str) {
        let title = |t: &str| plain(t, MAX_TITLE);
        let person = || Person {
            name: title(text),
            role: plain(a.get("role").unwrap_or("host"), 60),
            link: a.address("href"),
        };
        let feed = &mut self.feed;
        if let Some(i) = &mut self.item {
            if parent != b"item" {
                return;
            }
            let ep = &mut i.ep;
            match (ns, name) {
                (Ns::None, b"title") => set(&mut ep.title, title(text)),
                (Ns::Itunes, b"title") => set(&mut i.apple_title, title(text)),
                (Ns::None, b"guid") => {
                    ep.guid = text.trim().chars().filter(|c| harmless(*c)).collect();
                    cut(&mut ep.guid, 2000);
                }
                (Ns::None, b"pubDate") => ep.published = dates::published(text),
                (Ns::None, b"link") => ep.link = web_address(text),
                (Ns::None, b"description") => set(&mut i.description, text.to_string()),
                (Ns::Itunes, b"summary") => set(&mut i.summary, text.to_string()),
                (Ns::Content, b"encoded") => set(&mut i.encoded, text.to_string()),
                (Ns::Itunes, b"duration") => ep.duration = dates::duration(text),
                (Ns::Itunes, b"explicit") => ep.explicit = yes(text),
                (Ns::Itunes | Ns::Podcast, b"season") => {
                    ep.season = text.trim().parse().ok().or(ep.season)
                }
                (Ns::Itunes | Ns::Podcast, b"episode") => {
                    ep.number = text.trim().parse().ok().or(ep.number)
                }
                (Ns::Itunes, b"episodeType") => {
                    ep.kind = match text.trim().to_ascii_lowercase().as_str() {
                        "trailer" => Kind::Trailer,
                        "bonus" => Kind::Bonus,
                        _ => Kind::Full,
                    }
                }
                (Ns::Podcast, b"person")
                    if ep.people.len() < MAX_LIST && !text.trim().is_empty() =>
                {
                    ep.people.push(person());
                }
                _ => {}
            }
            return;
        }
        match (ns, parent, name) {
            (Ns::None, b"image", b"url") => {
                feed.image = feed.image.take().or_else(|| web_address(text))
            }
            (_, b"channel", _) => match (ns, name) {
                (Ns::None, b"title") => set(&mut feed.title, title(text)),
                (Ns::Itunes, b"author") => set(&mut feed.author, title(text)),
                (Ns::None, b"managingEditor") => self.owner = editor(&title(text)),
                (Ns::None, b"link") => feed.link = web_address(text).or(feed.link.take()),
                (Ns::None, b"language") => feed.language = some(plain(text, 35)),
                (Ns::None, b"description") => set(&mut self.description, text.to_string()),
                (Ns::Itunes, b"summary") => set(&mut self.summary, text.to_string()),
                (Ns::Content, b"encoded") => set(&mut self.encoded, text.to_string()),
                (Ns::None, b"ttl") => feed.ttl = text.trim().parse().ok(),
                (Ns::Itunes, b"explicit") => feed.explicit = yes(text),
                (Ns::Itunes, b"type") => feed.serial = text.trim().eq_ignore_ascii_case("serial"),
                (Ns::Itunes, b"new-feed-url") => feed.moved = web_address(text),
                (Ns::Podcast, b"guid") => feed.guid = some(plain(text, 100)),
                // `id` names one app. Without it, all are meant.
                (Ns::Podcast, b"block") if a.get("id").is_none_or(|i| i == "n3xu5") => {
                    feed.block = yes(text)
                }
                (Ns::Podcast, b"funding") if feed.support.len() < MAX_LIST => {
                    if let Some(address) = a.address("url") {
                        feed.support.push(Support {
                            address,
                            text: title(text),
                        });
                    }
                }
                (Ns::Podcast, b"person")
                    if feed.people.len() < MAX_LIST && !text.trim().is_empty() =>
                {
                    feed.people.push(person());
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn finish(mut self) -> Result<Feed, Bad> {
        if !self.channel {
            return Err(Bad::NotAFeed);
        }
        let mut feed = self.feed;
        feed.notes = best_notes(self.encoded, self.description, self.summary);
        if feed.author.is_empty() {
            feed.author = std::mem::take(&mut self.owner);
        }
        if feed.title.is_empty() {
            feed.title = "(no title)".into();
        }
        // One `guid` for many episodes names none of them. Then the sound does, for all of them, so
        // that a new episode doesn't take the name of an old one.
        let mut seen: HashMap<String, usize> = HashMap::new();
        for e in &feed.episodes {
            *seen.entry(e.guid.clone()).or_default() += 1;
        }
        for e in &mut feed.episodes {
            if seen[&e.guid] > 1 {
                e.guid.clone_from(&e.sound.address);
            }
        }
        // A stable order: those without a date stay behind the one they came after.
        let mut last = i64::MAX;
        let mut keyed: Vec<(i64, Episode)> = Vec::with_capacity(feed.episodes.len());
        for e in feed.episodes {
            last = e.published.unwrap_or(last);
            keyed.push((last, e));
        }
        keyed.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        feed.episodes = keyed.into_iter().map(|(_, e)| e).collect();
        Ok(feed)
    }
}

/// One element that is open.
struct Open {
    ns: Ns,
    name: Vec<u8>,
}

/// Reads a feed to its end, or until it is [`MAX_RESULT`] large.
pub fn parse(input: impl BufRead) -> Result<Feed, Bad> {
    let mut xml = NsReader::from_reader(input);
    let config = xml.config_mut();
    config.expand_empty_elements = true;
    config.allow_dangling_amp = true;
    xml.resolver_mut().set_max_declarations_per_element(64);
    let mut letters = Letters::Utf8;
    let mut open: Vec<Open> = Vec::new();
    // The element whose text we collect: its depth, its attributes, its text.
    let mut leaf: Option<(usize, Attrs)> = None;
    let mut text = String::new();
    let mut r = Reading {
        feed: Feed::default(),
        item: None,
        description: String::new(),
        summary: String::new(),
        encoded: String::new(),
        owner: String::new(),
        channel: false,
        spent: 0,
    };
    let mut buf = Vec::new();
    loop {
        // One very long text doesn't hold its room until the end.
        if buf.capacity() > 1 << 20 {
            buf = Vec::new();
        }
        buf.clear();
        let event = xml.read_event_into(&mut buf).map_err(|e| match e {
            quick_xml::Error::Io(_) => Bad::Read,
            _ if open.is_empty() => Bad::NotAFeed,
            _ => Bad::Xml,
        })?;
        match event {
            Event::Decl(d) => {
                if let Some(Ok(name)) = d.encoding() {
                    letters = Letters::named(&name)?;
                }
            }
            // A feed has no document type. A page has one, and so has a file that wants to open others.
            Event::DocType(_) => return Err(Bad::NotAFeed),
            Event::Start(e) => {
                let name = e.local_name().as_ref().to_vec();
                // What an element inside a text stands for doesn't matter, and to find out costs
                // time for each name that the elements around it declare.
                let ns = match leaf {
                    Some(_) => Ns::Other,
                    None => namespace(
                        &xml.resolver().resolve_element(e.name()).0,
                        e.name().prefix().is_some(),
                    ),
                };
                if open.is_empty() && !name.eq_ignore_ascii_case(b"rss") {
                    return Err(Bad::NotAFeed);
                }
                if open.len() >= MAX_DEPTH {
                    return Err(Bad::Xml);
                }
                if leaf.is_some() {
                    // HTML that nobody escaped, inside a description: only its words count.
                    add(&mut text, letters, b" ");
                } else {
                    match (ns, name.as_slice(), open.len()) {
                        (Ns::None, b"channel", 1) => r.channel = true,
                        (Ns::None, b"item", 2) => r.item = Some(Item::default()),
                        // `<image>` of RSS has children. All others below the channel are leaves.
                        (Ns::None, b"image", 2) => {}
                        (_, _, 2..) => {
                            let a = Attrs::read(&e, letters);
                            r.start(ns, &name, &a);
                            text.clear();
                            leaf = Some((open.len(), a));
                        }
                        _ => {}
                    }
                }
                open.push(Open { ns, name });
            }
            Event::End(_) => {
                let Some(o) = open.pop() else {
                    return Err(Bad::Xml);
                };
                if let Some((_, a)) = leaf.take_if(|(depth, _)| *depth == open.len()) {
                    let parent = open.last().map_or(&b""[..], |p| &p.name);
                    r.end(o.ns, &o.name, parent, &a, &text);
                } else if leaf.is_none() && o.name == b"item" && open.len() == 2 {
                    let done = r.item.take().and_then(Item::finish);
                    if let Some(ep) = done {
                        r.spent += weight(&ep);
                        if r.spent > MAX_RESULT {
                            r.feed.cut = true;
                            return r.finish();
                        }
                        r.feed.episodes.push(ep);
                    }
                } else if open.is_empty() {
                    // Some hosts add a script or an error of PHP after the feed.
                    return r.finish();
                }
            }
            Event::Text(t) if leaf.is_some() => add(&mut text, letters, &t),
            Event::CData(t) if leaf.is_some() => add(&mut text, letters, &t),
            Event::GeneralRef(t) if leaf.is_some() && text.len() < MAX_NOTES => {
                let name = letters.read(&t);
                match entity(&name) {
                    Some(c) => text.push(c),
                    None => text.extend(["&", &name, ";"]),
                }
            }
            Event::Eof if open.is_empty() => return Err(Bad::NotAFeed),
            Event::Eof => return Err(Bad::Read),
            _ => {}
        }
    }
}
