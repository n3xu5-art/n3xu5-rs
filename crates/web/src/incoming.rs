//! Request bodies read a piece at a time, so what a request holds in memory doesn't grow with what
//! it sends: [`Incoming`] is the body with its limits, [`Form`] a `multipart/form-data` one.

use std::time::{Duration, Instant};

use axum::body::{Body, BodyDataStream, Bytes};
use axum::http::{HeaderMap, StatusCode, header};
use bytes::{Buf as _, BytesMut};
use futures_util::StreamExt as _;

use crate::error::AppError;

/// Why a body stopped before its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// More came than may.
    TooLong,
    /// The connection went, or sent nothing for `limits.files.upload_idle_secs`,
    /// or too little.
    Cut,
    /// It isn't the form it says it is.
    Malformed,
}

impl From<Stop> for AppError {
    fn from(s: Stop) -> AppError {
        match s {
            Stop::TooLong => AppError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "that's more than one request may send",
            ),
            Stop::Cut => AppError::new(
                StatusCode::BAD_REQUEST,
                "the upload stopped before its end, so nothing was kept; please send it again",
            ),
            Stop::Malformed => AppError::new(StatusCode::BAD_REQUEST, "that form can't be read"),
        }
    }
}

/// A request's body.
pub struct Incoming {
    pieces: BodyDataStream,
    left: u64,
    came: u64,
    since: Instant,
    idle: Duration,
    least: u64,
}

impl Incoming {
    /// At most `limit` bytes of `body`, which may pause for `idle` at a time and, past the first
    /// `idle`, comes at `least` bytes a second on average or faster.
    pub fn new(body: Body, limit: u64, idle: Duration, least: u64) -> Incoming {
        Incoming {
            pieces: body.into_data_stream(),
            left: limit,
            came: 0,
            since: Instant::now(),
            idle,
            least,
        }
    }

    /// What came next; `None` at the end.
    pub async fn next(&mut self) -> Result<Option<Bytes>, Stop> {
        let piece = match tokio::time::timeout(self.idle, self.pieces.next()).await {
            Ok(None) => return Ok(None),
            Ok(Some(Ok(piece))) => piece,
            Ok(Some(Err(_))) | Err(_) => return Err(Stop::Cut),
        };
        self.left = (self.left)
            .checked_sub(piece.len() as u64)
            .ok_or(Stop::TooLong)?;
        self.came += piece.len() as u64;
        let ran = self.since.elapsed();
        if ran > self.idle && self.came < self.least.saturating_mul(ran.as_secs()) {
            return Err(Stop::Cut);
        }
        Ok(Some(piece))
    }

    /// The whole body, if it's `most` bytes or fewer.
    pub async fn all(mut self, most: usize) -> Result<Vec<u8>, Stop> {
        self.left = self.left.min(most as u64);
        let mut all = Vec::new();
        while let Some(piece) = self.next().await? {
            all.extend_from_slice(&piece);
        }
        Ok(all)
    }
}

/// A form's part, as its headers name it.
#[derive(Debug, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    /// Present for a file input, and empty when nothing was chosen in it.
    pub filename: Option<String>,
}

/// One part's headers, in bytes. Browsers send about 200.
const HEAD_MAX: usize = 16 * 1024;

/// A `multipart/form-data` body: [`Form::part`], then [`Form::piece`] or [`Form::take`] for what's
/// in it. Holds one piece of the body at a time.
pub struct Form {
    body: Incoming,
    buf: BytesMut,
    /// `\r\n--<boundary>`: what ends every part.
    delimiter: Vec<u8>,
    /// Between a part's headers and its end.
    inside: bool,
}

impl Form {
    /// The body back, unread, if `headers` don't declare such a form.
    pub fn new(headers: &HeaderMap, body: Incoming) -> Result<Form, Incoming> {
        let Some(boundary) = boundary(headers) else {
            return Err(body);
        };
        Ok(Form {
            body,
            // The first delimiter has no line before it; with one, it reads like the others, and
            // anything ahead of it like a part to skip.
            buf: BytesMut::from(&b"\r\n"[..]),
            delimiter: format!("\r\n--{boundary}").into_bytes(),
            inside: true,
        })
    }

    /// The next part, past whatever is left of this one; `None` after the last.
    pub async fn part(&mut self) -> Result<Option<Part>, Stop> {
        while self.piece().await?.is_some() {}
        self.at_least(2).await?;
        if self.buf.starts_with(b"--") {
            return Ok(None);
        }
        // From the line break after the delimiter, so a part with no headers at all ends here too.
        let end = loop {
            if let Some(i) = find(&self.buf, b"\r\n\r\n") {
                break i;
            }
            if self.buf.len() > HEAD_MAX {
                return Err(Stop::Malformed);
            }
            self.more().await?;
        };
        let part = std::str::from_utf8(&self.buf[..end])
            .ok()
            .and_then(part_of)
            .ok_or(Stop::Malformed)?;
        self.buf.advance(end + 4);
        self.inside = true;
        Ok(Some(part))
    }

    /// The next bytes of this part; `None` at its end.
    pub async fn piece(&mut self) -> Result<Option<Bytes>, Stop> {
        while self.inside {
            let ready = match find(&self.buf, &self.delimiter) {
                Some(0) => {
                    self.buf.advance(self.delimiter.len());
                    self.inside = false;
                    break;
                }
                Some(i) => i,
                // All but what could be the start of a delimiter.
                None => (self.buf.len() + 1).saturating_sub(self.delimiter.len()),
            };
            if ready > 0 {
                return Ok(Some(self.buf.split_to(ready).freeze()));
            }
            self.more().await?;
        }
        Ok(None)
    }

    /// All of this part, or its first `most` bytes and one more if it's longer than that.
    pub async fn take(&mut self, most: usize) -> Result<Vec<u8>, Stop> {
        let mut all = Vec::new();
        while all.len() <= most
            && let Some(piece) = self.piece().await?
        {
            all.extend_from_slice(&piece);
        }
        all.truncate(most.saturating_add(1));
        Ok(all)
    }

    async fn at_least(&mut self, n: usize) -> Result<(), Stop> {
        while self.buf.len() < n {
            self.more().await?;
        }
        Ok(())
    }

    /// A form says where it ends, so a body that runs out first isn't whole.
    async fn more(&mut self) -> Result<(), Stop> {
        let piece = self.body.next().await?.ok_or(Stop::Malformed)?;
        self.buf.extend_from_slice(&piece);
        Ok(())
    }
}

fn boundary(headers: &HeaderMap) -> Option<&str> {
    let ct = headers.get(header::CONTENT_TYPE)?.to_str().ok()?;
    if !ct.to_ascii_lowercase().starts_with("multipart/form-data") {
        return None;
    }
    let boundary = ct.split("boundary=").nth(1)?.split(';').next()?;
    Some(boundary.trim().trim_matches('"')).filter(|b| !b.is_empty())
}

fn part_of(head: &str) -> Option<Part> {
    let disposition = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("content-disposition:"))?;
    let param = |key: &str| {
        // `name=` is also the end of `filename=`, so the character before it counts.
        let (i, pat) = [format!(" {key}=\""), format!(";{key}=\"")]
            .into_iter()
            .find_map(|pat| Some((disposition.find(&pat)?, pat)))?;
        let value = &disposition[i + pat.len()..];
        Some(value[..value.find('"')?].to_string())
    };
    Some(Part {
        name: param("name")?,
        filename: param("filename"),
    })
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDLE: Duration = Duration::from_secs(5);

    fn body(bytes: &[u8], piece: usize) -> Body {
        let pieces: Vec<Result<Bytes, std::io::Error>> = bytes
            .chunks(piece)
            .map(|p| Ok(Bytes::copy_from_slice(p)))
            .collect();
        Body::from_stream(futures_util::stream::iter(pieces))
    }

    fn form(bytes: &[u8], piece: usize, limit: u64) -> Form {
        let mut h = HeaderMap::new();
        h.insert(
            header::CONTENT_TYPE,
            "multipart/form-data; boundary=\"XyZ\"".parse().unwrap(),
        );
        Form::new(&h, Incoming::new(body(bytes, piece), limit, IDLE, 0))
            .ok()
            .unwrap()
    }

    type Read = Vec<(String, Option<String>, Vec<u8>)>;

    async fn all(mut f: Form) -> (Read, Result<(), Stop>) {
        let mut out = Vec::new();
        loop {
            match f.part().await {
                Ok(Some(p)) => match f.take(usize::MAX - 1).await {
                    Ok(b) => out.push((p.name, p.filename, b)),
                    Err(e) => return (out, Err(e)),
                },
                Ok(None) => return (out, Ok(())),
                Err(e) => return (out, Err(e)),
            }
        }
    }

    /// Contents picked to look like the delimiter without being it.
    const TRICKY: &[u8] = b"\r\n--Xy\r\n--XyY\r\n\r\n--\r\r\n--X";

    fn sample() -> Vec<u8> {
        let mut b = b"--XyZ\r\nContent-Disposition: form-data; name=\"to\"\r\n\r\na@b\r\n--XyZ\r\ncontent-disposition: form-data; filename=\"n=1.bin\"; name=\"f\"\r\nContent-Type: x/y\r\n\r\n".to_vec();
        b.extend_from_slice(TRICKY);
        b.extend_from_slice(b"\r\n--XyZ\r\nContent-Disposition: form-data; name=\"g\"; filename=\"\"\r\n\r\n\r\n--XyZ--\r\n");
        b
    }

    #[tokio::test]
    async fn a_form_reads_the_same_however_it_is_cut_into_pieces() {
        let bytes = sample();
        for piece in 1..=bytes.len() {
            let (parts, end) = all(form(&bytes, piece, u64::MAX)).await;
            assert_eq!(end, Ok(()), "pieces of {piece}");
            assert_eq!(
                parts,
                [
                    ("to".into(), None, b"a@b".to_vec()),
                    ("f".into(), Some("n=1.bin".into()), TRICKY.to_vec()),
                    ("g".into(), Some(String::new()), Vec::new()),
                ],
                "pieces of {piece}"
            );
        }
    }

    #[tokio::test]
    async fn a_form_cut_anywhere_before_its_end_is_never_read_as_whole() {
        let bytes = sample();
        let end = bytes.len() - 2; // the last line break isn't part of the form
        for cut in 0..end {
            let (parts, r) = all(form(&bytes[..cut], 7, u64::MAX)).await;
            assert_eq!(r, Err(Stop::Malformed), "cut at {cut}");
            // Only parts whose own end came are handed over.
            assert!(parts.len() < 3 || cut >= end - 2, "cut at {cut}");
            assert!(parts.get(1).is_none_or(|p| p.2 == TRICKY), "cut at {cut}");
        }
    }

    #[tokio::test]
    async fn a_part_left_unread_is_passed_over_and_take_says_when_there_is_more() {
        let bytes = sample();
        let mut f = form(&bytes, 5, u64::MAX);
        f.part().await.unwrap();
        assert_eq!(f.part().await.unwrap().unwrap().name, "f");
        assert_eq!(f.take(4).await.unwrap(), &TRICKY[..5]);
        assert_eq!(f.part().await.unwrap().unwrap().name, "g");
        assert_eq!(f.take(4).await.unwrap(), b"");
        assert_eq!(f.part().await, Ok(None));
    }

    #[tokio::test]
    async fn the_limit_is_on_the_bytes_that_come() {
        let bytes = sample();
        let (_, r) = all(form(&bytes, 3, bytes.len() as u64)).await;
        assert_eq!(r, Ok(()));
        let (parts, r) = all(form(&bytes, 3, 70)).await;
        assert_eq!((parts.len(), r), (1, Err(Stop::TooLong)));
    }

    #[tokio::test]
    async fn headers_without_end_or_name_are_refused() {
        for head in [
            "Content-Disposition: form-data".to_string(),
            "Content-Type: a/b".to_string(),
            format!("X: {}", "x".repeat(2 * HEAD_MAX)),
        ] {
            let b = format!("--XyZ\r\n{head}\r\n\r\nx\r\n--XyZ--");
            let (parts, r) = all(form(b.as_bytes(), 1000, u64::MAX)).await;
            assert_eq!((parts.len(), r), (0, Err(Stop::Malformed)));
        }
        for ct in [
            "text/plain; boundary=x",
            "multipart/form-data",
            "multipart/form-data; boundary=",
        ] {
            let mut h = HeaderMap::new();
            h.insert(header::CONTENT_TYPE, ct.parse().unwrap());
            let body = Incoming::new(Body::from("as it was"), 9, IDLE, 0);
            let body = Form::new(&h, body).err().unwrap();
            assert_eq!(body.all(9).await.unwrap(), b"as it was", "{ct}");
        }
        let body = Incoming::new(Body::from("longer"), 9, IDLE, 0);
        assert_eq!(body.all(5).await, Err(Stop::TooLong));
    }

    #[tokio::test]
    async fn a_body_that_goes_quiet_is_cut_and_one_that_is_only_slow_is_not() {
        let pieces = |gaps: Vec<u64>| {
            Body::from_stream(futures_util::stream::unfold(
                gaps.into_iter(),
                |mut gaps| async move {
                    let gap = gaps.next()?;
                    tokio::time::sleep(Duration::from_millis(gap)).await;
                    Some((Ok::<_, std::io::Error>(Bytes::from_static(b"x")), gaps))
                },
            ))
        };
        let idle = Duration::from_millis(500);
        let mut slow = Incoming::new(pieces(vec![30; 20]), 20, idle, 0);
        for _ in 0..20 {
            assert!(slow.next().await.unwrap().is_some());
        }
        assert_eq!(slow.next().await, Ok(None));
        let mut quiet = Incoming::new(pieces(vec![1, 5000]), 10, idle, 0);
        assert!(quiet.next().await.unwrap().is_some());
        assert_eq!(quiet.next().await, Err(Stop::Cut));
        // Never quiet for long, and yet it would take forever: 30 bytes a second at most.
        let mut trickle = Incoming::new(pieces(vec![30; 100]), 100, idle, 200);
        let mut came = 0;
        while let Ok(Some(_)) = trickle.next().await {
            came += 1;
        }
        assert!((5..60).contains(&came), "{came}");
    }
}
