//! A small S3 server on this machine that behaves as Backblaze B2 does where it matters to us:
//! every write makes a version, a delete by name only hides, and a key has only the rights it was
//! given. It keeps what it was sent, for a test to look at, and fails on request.
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use n3xu5_store::remote::{Bucket, Remote};

pub const BUCKET: &str = "members";
/// S3's smallest part, except for the last.
const LEAST_PART: usize = 5 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum Version {
    Data(Bytes),
    /// What a delete by name leaves.
    Hidden,
}

/// What goes wrong with the next request that matches.
#[derive(Debug, Clone)]
pub enum Fault {
    /// Answer with this status and do nothing.
    Status(u16),
    /// Do it, then answer with this status: an answer that got lost.
    DoneBut(u16),
    /// Send this many bytes of the object, then drop the connection.
    Cut(usize),
    /// Wait before answering.
    Slow(Duration),
    /// Say it went well, and store one bit wrong.
    Damage,
}

#[derive(Default)]
pub struct Bin {
    /// Each name's versions, the newest last.
    pub objects: BTreeMap<String, Vec<Version>>,
    /// Parts of uploads that nobody finished or aborted.
    pub unfinished: HashMap<String, BTreeMap<u32, Bytes>>,
    pub faults: VecDeque<(Method, Fault)>,
    /// Every request: its method, and its path with the query.
    pub asked: Vec<(Method, String)>,
    /// Everything about requests that a store could log: paths and headers.
    pub seen: String,
    /// A key without the right to write (B2's `writeFiles`).
    pub cannot_write: bool,
    /// A key that may delete versions (B2's `deleteFiles`), which ours must not be.
    pub can_destroy: bool,
    ids: u32,
}

#[derive(Clone)]
pub struct FakeB2 {
    pub bin: Arc<Mutex<Bin>>,
    pub endpoint: String,
}

impl FakeB2 {
    pub async fn start() -> FakeB2 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let b2 = FakeB2 {
            bin: Arc::default(),
            endpoint: format!("http://{}", listener.local_addr().unwrap()),
        };
        let app = Router::new()
            .fallback(answer)
            .layer(axum::extract::DefaultBodyLimit::disable())
            .with_state(b2.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        b2
    }

    pub fn bucket(&self) -> Bucket {
        Bucket {
            endpoint: self.endpoint.clone(),
            region: "test".into(),
            bucket: BUCKET.into(),
            key_id: "key-id".into(),
            key: "key-secret".into(),
            read_only: false,
            patience: n3xu5_store::remote::PATIENCE,
        }
    }

    pub fn remote(&self) -> Remote {
        Remote::new(&self.bucket()).unwrap()
    }

    pub fn fail(&self, method: Method, fault: Fault) {
        self.bin.lock().unwrap().faults.push_back((method, fault));
    }

    /// The newest version at `name`, unless it's hidden.
    pub fn at(&self, name: &str) -> Option<Bytes> {
        match self.bin.lock().unwrap().objects.get(name)?.last()? {
            Version::Data(b) => Some(b.clone()),
            Version::Hidden => None,
        }
    }

    /// Change what is stored, as a store that can't be trusted might.
    pub fn tamper(&self, name: &str, change: impl FnOnce(&mut Vec<u8>)) {
        let mut bytes = self.at(name).unwrap().to_vec();
        change(&mut bytes);
        let mut bin = self.bin.lock().unwrap();
        *bin.objects.get_mut(name).unwrap().last_mut().unwrap() = Version::Data(bytes.into());
    }

    pub fn count(&self, method: &Method) -> usize {
        let bin = self.bin.lock().unwrap();
        bin.asked.iter().filter(|(m, _)| m == method).count()
    }
}

fn refuse(status: StatusCode, code: &str) -> Response {
    (status, format!("<Error><Code>{code}</Code></Error>")).into_response()
}

async fn answer(State(b2): State<FakeB2>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let fault = {
        let mut bin = b2.bin.lock().unwrap();
        bin.asked
            .push((parts.method.clone(), parts.uri.to_string()));
        bin.seen += &format!("{} {:?}\n", parts.uri, parts.headers);
        let at = bin.faults.iter().position(|(m, _)| *m == parts.method);
        at.and_then(|i| bin.faults.remove(i)).map(|(_, f)| f)
    };
    // Read it in any case, as a server behind a proxy does.
    let Ok(body) = axum::body::to_bytes(body, usize::MAX).await else {
        return refuse(StatusCode::BAD_REQUEST, "IncompleteBody");
    };
    match fault {
        Some(Fault::Status(s)) => {
            return refuse(StatusCode::from_u16(s).unwrap(), "InternalError");
        }
        Some(Fault::DoneBut(s)) => {
            b2.serve(&parts.method, &parts.uri, &parts.headers, body, None);
            return refuse(StatusCode::from_u16(s).unwrap(), "InternalError");
        }
        Some(Fault::Damage) => {
            let mut wrong = body.to_vec();
            wrong[0] ^= 1;
            return b2.serve(
                &parts.method,
                &parts.uri,
                &parts.headers,
                wrong.into(),
                None,
            );
        }
        Some(Fault::Slow(d)) => tokio::time::sleep(d).await,
        Some(Fault::Cut(n)) => {
            return b2.serve(&parts.method, &parts.uri, &parts.headers, body, Some(n));
        }
        None => {}
    }
    b2.serve(&parts.method, &parts.uri, &parts.headers, body, None)
}

impl FakeB2 {
    fn serve(
        &self,
        method: &Method,
        uri: &axum::http::Uri,
        headers: &HeaderMap,
        body: Bytes,
        cut: Option<usize>,
    ) -> Response {
        let auth = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        let in_address = (uri.query()).is_some_and(|q| q.contains("X-Amz-Credential=key-id%2F"));
        if !auth.starts_with("AWS4-HMAC-SHA256 Credential=key-id/") && !in_address {
            return refuse(StatusCode::FORBIDDEN, "AccessDenied");
        }
        let Some(name) = uri.path().strip_prefix(&format!("/{BUCKET}")) else {
            return refuse(StatusCode::NOT_FOUND, "NoSuchBucket");
        };
        let name = name.trim_start_matches('/').to_string();
        let query: HashMap<&str, &str> = uri
            .query()
            .unwrap_or_default()
            .split('&')
            .map(|kv| kv.split_once('=').unwrap_or((kv, "")))
            .collect();
        let mut bin = self.bin.lock().unwrap();
        if bin.cannot_write && *method != Method::GET && *method != Method::HEAD {
            return refuse(StatusCode::FORBIDDEN, "AccessDenied");
        }
        let upload = query.get("uploadId").map(ToString::to_string);
        match (method, upload) {
            (&Method::POST, None) if query.contains_key("uploads") => {
                bin.ids += 1;
                let id = format!("upload{}", bin.ids);
                bin.unfinished.insert(id.clone(), BTreeMap::new());
                format!(
                    "<InitiateMultipartUploadResult><Bucket>{BUCKET}</Bucket><Key>{name}</Key>\
                     <UploadId>{id}</UploadId></InitiateMultipartUploadResult>"
                )
                .into_response()
            }
            (&Method::PUT, Some(id)) => {
                let n: u32 = query["partNumber"].parse().unwrap();
                let Some(parts) = bin.unfinished.get_mut(&id) else {
                    return refuse(StatusCode::NOT_FOUND, "NoSuchUpload");
                };
                assert!((1..=10_000).contains(&n), "S3 takes parts 1 to 10,000");
                parts.insert(n, body);
                ([(header::ETAG, format!("\"part{n}\""))], "").into_response()
            }
            (&Method::POST, Some(id)) => {
                let Some(parts) = bin.unfinished.remove(&id) else {
                    return refuse(StatusCode::NOT_FOUND, "NoSuchUpload");
                };
                let listed = body.windows(12).filter(|w| w == b"<PartNumber>").count();
                assert_eq!(listed, parts.len(), "every part is named, once");
                let last = parts.len().saturating_sub(1);
                if parts.values().take(last).any(|p| p.len() < LEAST_PART) {
                    return refuse(StatusCode::BAD_REQUEST, "EntityTooSmall");
                }
                let all: Vec<u8> = parts.values().flat_map(|p| p.iter().copied()).collect();
                bin.objects
                    .entry(name.clone())
                    .or_default()
                    .push(Version::Data(all.into()));
                format!(
                    "<CompleteMultipartUploadResult><Bucket>{BUCKET}</Bucket><Key>{name}</Key>\
                     <ETag>\"whole\"</ETag></CompleteMultipartUploadResult>"
                )
                .into_response()
            }
            (&Method::DELETE, Some(id)) => {
                bin.unfinished.remove(&id);
                StatusCode::NO_CONTENT.into_response()
            }
            (&Method::PUT, None) => {
                bin.objects
                    .entry(name)
                    .or_default()
                    .push(Version::Data(body));
                ([(header::ETAG, "\"whole\"")], "").into_response()
            }
            // Deleting a version takes B2's `deleteFiles`, which our key is never given. The bulk
            // delete takes it too.
            (&Method::DELETE, None) if query.contains_key("versionId") => {
                if !bin.can_destroy {
                    return refuse(StatusCode::FORBIDDEN, "AccessDenied");
                }
                bin.objects.remove(&name);
                StatusCode::NO_CONTENT.into_response()
            }
            (&Method::GET, None) if query.contains_key("list-type") => {
                // Three to a page, so every list of more shows whether the pages are followed.
                let after = query.get("continuation-token").copied().unwrap_or_default();
                let shown: Vec<_> = (bin.objects.iter())
                    .filter_map(|(name, v)| match v.last() {
                        Some(Version::Data(d)) if name.as_str() > after => Some((name, d.len())),
                        _ => None,
                    })
                    .collect();
                let page = &shown[..shown.len().min(3)];
                let mut xml = format!(
                    "<ListBucketResult><IsTruncated>{}</IsTruncated>",
                    shown.len() > 3
                );
                if shown.len() > 3 {
                    xml += &format!(
                        "<NextContinuationToken>{}</NextContinuationToken>",
                        page[2].0
                    );
                }
                for (name, size) in page {
                    xml += &format!(
                        "<Contents><Key>{name}</Key><Size>{size}</Size><ETag>\"whole\"</ETag>\
                         <LastModified>2026-12-30T06:00:00.000Z</LastModified></Contents>"
                    );
                }
                (xml + "</ListBucketResult>").into_response()
            }
            (&Method::POST, None) => refuse(StatusCode::FORBIDDEN, "AccessDenied"),
            (&Method::DELETE, None) => {
                bin.objects.entry(name).or_default().push(Version::Hidden);
                StatusCode::NO_CONTENT.into_response()
            }
            (&Method::GET | &Method::HEAD, None) => {
                match bin.objects.get(&name).and_then(|v| v.last()) {
                    Some(Version::Data(b)) => send(b.clone(), headers, cut),
                    _ => refuse(StatusCode::NOT_FOUND, "NoSuchKey"),
                }
            }
            _ => refuse(StatusCode::METHOD_NOT_ALLOWED, "MethodNotAllowed"),
        }
    }
}

fn send(object: Bytes, headers: &HeaderMap, cut: Option<usize>) -> Response {
    let whole = object.len();
    // `bytes=<from>-` or `bytes=<from>-<to>`, all the client asks for.
    let from_to = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok()?.strip_prefix("bytes=")?.split_once('-'))
        .map(|(a, b)| {
            let to = b.parse::<usize>().map_or(whole, |b| (b + 1).min(whole));
            (a.parse::<usize>().unwrap(), to)
        });
    let (from, to) = from_to.unwrap_or((0, whole));
    let part = object.slice(from..to);
    let mut r = Response::builder()
        .header(header::ETAG, "\"whole\"")
        .header("x-amz-version-id", "v1")
        .header(header::LAST_MODIFIED, "Wed, 30 Dec 2026 06:00:00 GMT")
        .header(header::CONTENT_LENGTH, part.len());
    if from_to.is_some() {
        r = r.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {from}-{}/{whole}", to.saturating_sub(1)),
        );
    }
    let body = match cut {
        None => Body::from(part),
        Some(n) => {
            let some = part.slice(..n.min(part.len()));
            Body::from_stream(futures_util::stream::iter([
                Ok(some),
                Err(std::io::Error::other("cut")),
            ]))
        }
    };
    r.body(body).unwrap()
}
