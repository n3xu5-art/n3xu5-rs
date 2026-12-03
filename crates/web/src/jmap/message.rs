//! The RFC 5322 message JMAP serves for a stored n3xu5 message (`docs/design/JMAP.md` §5, "The
//! message the server builds"). Nothing here decrypts or encrypts. The stored body, a binary
//! OpenPGP message, goes out ASCII-armored as a `text/plain` part ("inline PGP"). Each
//! attachment, its own OpenPGP message, goes out as a base64 `application/octet-stream` part
//! named `part-<n>.pgp`.
//!
//! The same inputs always give the same bytes, and [`Layout::new`] knows every part's size
//! from the stored sizes alone, so a list reports exact sizes without reading an object.
//! `tests::layout_sizes_match_what_build_writes` holds the two together.
//!
//! The armor has no CRC line: RFC 9580 makes the checksum optional, and gpg and OpenPGP.js
//! read armor without it.

use axum::body::Bytes;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

const ARMOR_BEGIN: &str = "-----BEGIN PGP MESSAGE-----\r\n\r\n";
const ARMOR_END: &str = "-----END PGP MESSAGE-----\r\n";
/// Characters of base64 per armor line (RFC 9580 §6.2 allows up to 76; 64 is customary).
const ARMOR_LINE: usize = 64;
/// Characters of base64 per line in an attachment part (RFC 2045 §6.8).
const B64_LINE: usize = 76;

pub const SUBJECT: &str = "(encrypted)";
pub const FROM: &str = "Encrypted:;";

/// What the builder needs to know about one stored message.
#[derive(Debug, Clone)]
pub struct Meta<'a> {
    /// The JMAP email id (the UUID in the storage key).
    pub id: &'a str,
    pub domain: &'a str,
    pub received_at: i64,
    /// The stored body's size in bytes.
    pub body_len: usize,
    /// Each attachment's stored size in bytes, in row order.
    pub attachment_lens: Vec<usize>,
}

/// One leaf part, as JMAP's `EmailBodyPart` describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// `1` for the text, `2`, `3`, … for attachments.
    pub part_id: String,
    pub content_type: &'static str,
    pub charset: Option<&'static str>,
    pub name: Option<String>,
    pub disposition: Option<&'static str>,
    /// The part's decoded size: the armored text, or the attachment's own bytes.
    pub size: usize,
}

/// The parts and the size of the whole message.
#[derive(Debug, Clone)]
pub struct Layout {
    pub text: Part,
    pub attachments: Vec<Part>,
    pub size: usize,
}

/// Length of `n` bytes in base64 with `line` characters per CRLF-ended line.
fn b64_lines_len(n: usize, line: usize) -> usize {
    let chars = n.div_ceil(3) * 4;
    chars + chars.div_ceil(line) * 2
}

/// Length of `n` bytes as an armored OpenPGP message.
pub fn armored_len(n: usize) -> usize {
    ARMOR_BEGIN.len() + b64_lines_len(n, ARMOR_LINE) + ARMOR_END.len()
}

fn b64_lines(bytes: &[u8], line: usize, out: &mut String) {
    let s = STANDARD.encode(bytes);
    for chunk in s.as_bytes().chunks(line) {
        // base64 is ASCII, so any chunk is valid UTF-8.
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        out.push_str("\r\n");
    }
}

/// `body` (a binary OpenPGP message) as an armored one.
pub fn armor(body: &[u8]) -> String {
    let mut s = String::with_capacity(armored_len(body.len()));
    s.push_str(ARMOR_BEGIN);
    b64_lines(body, ARMOR_LINE, &mut s);
    s.push_str(ARMOR_END);
    s
}

/// `Date:`'s value, always the same length: `Thu, 05 Nov 2026 03:04:05 +0000`.
fn date(t: i64) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let p = crate::apps::jsdate::parts(t);
    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} +0000",
        DAYS[p.weekday.clamp(0, 6) as usize],
        p.day,
        MONTHS[p.month0.clamp(0, 11) as usize],
        p.year.clamp(0, 9999),
        p.hour,
        p.minute,
        p.second
    )
}

fn boundary(id: &str) -> String {
    format!("n3xu5-{id}")
}

fn headers(m: &Meta, multipart: bool) -> String {
    let mut h = format!(
        "Date: {}\r\nFrom: {FROM}\r\nSubject: {SUBJECT}\r\nMessage-ID: <{}@{}>\r\nMIME-Version: 1.0\r\n",
        date(m.received_at),
        m.id,
        m.domain
    );
    if multipart {
        h.push_str(&format!(
            "Content-Type: multipart/mixed; boundary=\"{}\"\r\n\r\n",
            boundary(m.id)
        ));
    } else {
        h.push_str(TEXT_HEADERS);
        h.push_str("\r\n");
    }
    h
}

const TEXT_HEADERS: &str =
    "Content-Type: text/plain; charset=us-ascii\r\nContent-Transfer-Encoding: 7bit\r\n";

fn attachment_name(n: usize) -> String {
    format!("part-{n}.pgp")
}

fn attachment_headers(n: usize) -> String {
    let name = attachment_name(n);
    format!(
        "Content-Type: application/octet-stream; name=\"{name}\"\r\n\
         Content-Disposition: attachment; filename=\"{name}\"\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n"
    )
}

impl Layout {
    pub fn new(m: &Meta) -> Layout {
        let text = Part {
            part_id: "1".into(),
            content_type: "text/plain",
            charset: Some("us-ascii"),
            name: None,
            disposition: None,
            size: armored_len(m.body_len),
        };
        let attachments: Vec<Part> = m
            .attachment_lens
            .iter()
            .enumerate()
            .map(|(i, &len)| Part {
                part_id: (i + 2).to_string(),
                content_type: "application/octet-stream",
                charset: None,
                name: Some(attachment_name(i + 1)),
                disposition: Some("attachment"),
                size: len,
            })
            .collect();
        let multipart = !attachments.is_empty();
        let mut size = headers(m, multipart).len();
        if multipart {
            let delim = 2 + boundary(m.id).len() + 2; // "--b\r\n"
            size += delim + TEXT_HEADERS.len() + 2 + text.size;
            for (i, a) in attachments.iter().enumerate() {
                size += delim + attachment_headers(i + 1).len() + b64_lines_len(a.size, B64_LINE);
            }
            size += 2 + boundary(m.id).len() + 4; // "--b--\r\n"
        } else {
            size += text.size;
        }
        Layout {
            text,
            attachments,
            size,
        }
    }
}

/// Everything before the text part's armor: the headers, and for a multipart message the first
/// delimiter and the text part's own headers.
fn text_prefix(m: &Meta, multipart: bool) -> String {
    let mut s = headers(m, multipart);
    if multipart {
        s.push_str(&format!("--{}\r\n{TEXT_HEADERS}\r\n", boundary(m.id)));
    }
    s
}

/// The delimiter and headers of attachment number `n` (1-based).
fn attachment_prefix(m: &Meta, n: usize) -> String {
    format!("--{}\r\n{}", boundary(m.id), attachment_headers(n))
}

/// The closing delimiter of a multipart message.
fn closing(m: &Meta) -> String {
    format!("--{}--\r\n", boundary(m.id))
}

/// The whole message. `attachments` are the stored attachment objects, in row order; their
/// lengths should be `m.attachment_lens`.
pub fn build(m: &Meta, body: &[u8], attachments: &[&[u8]]) -> Vec<u8> {
    let multipart = !attachments.is_empty();
    let mut s = text_prefix(m, multipart);
    s.push_str(&armor(body));
    for (i, a) in attachments.iter().enumerate() {
        s.push_str(&attachment_prefix(m, i + 1));
        b64_lines(a, B64_LINE, &mut s);
    }
    if multipart {
        s.push_str(&closing(m));
    }
    s.into_bytes()
}

/// A stream of an object's bytes (`n3xu5_store::ChunkStream`), as the download handler holds it.
pub type Chunks = n3xu5_store::ChunkStream;

/// `inner` as base64 with `line` characters per CRLF-ended line, one chunk at a time: only
/// whole lines' worth of input is encoded as it arrives, so memory stays at a chunk or two.
/// Gives the same bytes as `b64_lines` over the whole input.
fn b64_stream(inner: Chunks, line: usize) -> Chunks {
    let step = line / 4 * 3;
    let state = (inner, Vec::<u8>::new(), false);
    Box::pin(futures_util::stream::try_unfold(
        state,
        move |(mut inner, mut carry, mut done)| async move {
            use futures_util::StreamExt as _;
            loop {
                if done {
                    return Ok(None);
                }
                match inner.next().await {
                    Some(Err(e)) => return Err(e),
                    Some(Ok(c)) => {
                        carry.extend_from_slice(&c);
                        let n = carry.len() / step * step;
                        if n > 0 {
                            let mut out = String::with_capacity(n / 3 * 4 + n / step * 2 + 2);
                            b64_lines(&carry[..n], line, &mut out);
                            carry.drain(..n);
                            return Ok(Some((Bytes::from(out), (inner, carry, done))));
                        }
                    }
                    None => {
                        done = true;
                        if !carry.is_empty() {
                            let mut out = String::new();
                            b64_lines(&carry, line, &mut out);
                            carry.clear();
                            return Ok(Some((Bytes::from(out), (inner, carry, done))));
                        }
                    }
                }
            }
        },
    ))
}

fn text_chunk(s: String) -> Chunks {
    Box::pin(futures_util::stream::once(async move {
        Ok(Bytes::from(s.into_bytes()))
    }))
}

/// The armored message `body` (a stream of the stored bytes) as a stream: the same bytes as
/// `armor`, without holding the body.
pub fn armor_stream(body: Chunks) -> Chunks {
    use futures_util::StreamExt as _;
    text_chunk(ARMOR_BEGIN.to_string())
        .chain(b64_stream(body, ARMOR_LINE))
        .chain(text_chunk(ARMOR_END.to_string()))
        .boxed()
}

/// The whole message as a stream: the same bytes as `build`, with the body and each attachment
/// read from its stream instead of held. `m` must carry the streams' real sizes.
pub fn build_stream(m: &Meta, body: Chunks, attachments: Vec<Chunks>) -> Chunks {
    use futures_util::StreamExt as _;
    let multipart = !attachments.is_empty();
    let mut parts: Vec<Chunks> = vec![text_chunk(text_prefix(m, multipart)), armor_stream(body)];
    for (i, a) in attachments.into_iter().enumerate() {
        parts.push(text_chunk(attachment_prefix(m, i + 1)));
        parts.push(b64_stream(a, B64_LINE));
    }
    if multipart {
        parts.push(text_chunk(closing(m)));
    }
    futures_util::stream::iter(parts).flatten().boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(body_len: usize, attachment_lens: Vec<usize>) -> Meta<'static> {
        Meta {
            id: "0b6e4c1e-6f1a-4b8e-9d3c-2a1f5e7d9c00",
            domain: "n3xu5.art",
            received_at: 1_795_000_000,
            body_len,
            attachment_lens,
        }
    }

    #[test]
    fn layout_sizes_match_what_build_writes() {
        for body in [0, 1, 2, 3, 47, 48, 49, 63, 64, 65, 1000, 4097] {
            for atts in [vec![], vec![1], vec![57, 58], vec![0, 3, 1024]] {
                let m = meta(body, atts.clone());
                let b = vec![0x85u8; body];
                let a: Vec<Vec<u8>> = atts.iter().map(|&n| vec![0xc1u8; n]).collect();
                let refs: Vec<&[u8]> = a.iter().map(Vec::as_slice).collect();
                let built = build(&m, &b, &refs);
                let l = Layout::new(&m);
                assert_eq!(l.size, built.len(), "body {body}, attachments {atts:?}");
                assert_eq!(l.text.size, armor(&b).len());
            }
        }
    }

    #[test]
    fn the_date_is_fixed_width_rfc_5322() {
        assert_eq!(date(0), "Thu, 01 Jan 1970 00:00:00 +0000");
        assert_eq!(date(1_795_000_000).len(), date(0).len());
    }

    #[test]
    fn a_plain_message_is_inline_pgp_with_crlf_and_placeholders() {
        let m = meta(5, vec![]);
        let s = String::from_utf8(build(&m, b"\x85hello", &[])).unwrap();
        assert!(s.starts_with("Date: "));
        assert!(s.contains("\r\nFrom: Encrypted:;\r\nSubject: (encrypted)\r\n"));
        assert!(s.contains("Message-ID: <0b6e4c1e-6f1a-4b8e-9d3c-2a1f5e7d9c00@n3xu5.art>\r\n"));
        assert!(s.contains("\r\n\r\n-----BEGIN PGP MESSAGE-----\r\n\r\n"));
        assert!(s.ends_with("-----END PGP MESSAGE-----\r\n"));
        assert!(!s.replace("\r\n", "").contains('\n'), "CRLF only");
        let armored = armor(b"\x85hello");
        let b64: String = armored
            .lines()
            .filter(|l| !l.starts_with("-----") && !l.is_empty())
            .collect();
        assert_eq!(STANDARD.decode(b64).unwrap(), b"\x85hello");
    }

    #[test]
    fn attachments_make_it_multipart_with_named_encrypted_parts() {
        let m = meta(3, vec![4]);
        let s = String::from_utf8(build(&m, b"abc", &[b"wxyz"])).unwrap();
        assert!(s.contains("multipart/mixed; boundary=\"n3xu5-0b6e4c1e"));
        assert!(s.contains("name=\"part-1.pgp\""));
        assert!(s.contains("d3h5eg==\r\n")); // base64 of "wxyz"
        assert!(s.ends_with("--\r\n"));
        let l = Layout::new(&m);
        assert_eq!(l.attachments[0].part_id, "2");
        assert_eq!(l.attachments[0].size, 4);
    }

    #[tokio::test]
    async fn the_streamed_message_is_the_built_one_byte_for_byte() {
        use futures_util::TryStreamExt as _;
        // Odd chunk sizes, so lines straddle chunk boundaries.
        fn chunks(b: &[u8]) -> Chunks {
            let v: Vec<Result<Bytes, n3xu5_store::StoreError>> =
                b.chunks(7).map(|c| Ok(Bytes::copy_from_slice(c))).collect();
            Box::pin(futures_util::stream::iter(v))
        }
        for body in [0usize, 1, 47, 48, 49, 200] {
            for atts in [vec![], vec![0], vec![56, 57, 58], vec![1000]] {
                let m = meta(body, atts.clone());
                let b: Vec<u8> = (0..body).map(|i| i as u8).collect();
                let a: Vec<Vec<u8>> = atts
                    .iter()
                    .map(|&n| (0..n).map(|i| (i * 3) as u8).collect())
                    .collect();
                let refs: Vec<&[u8]> = a.iter().map(Vec::as_slice).collect();
                let streamed: Vec<Bytes> =
                    build_stream(&m, chunks(&b), a.iter().map(|x| chunks(x)).collect())
                        .try_collect()
                        .await
                        .unwrap();
                assert_eq!(
                    streamed.concat(),
                    build(&m, &b, &refs),
                    "body {body}, attachments {atts:?}"
                );
            }
        }
    }
}
