//! The rules for member sites (`docs/design/MEMBER-SITES.md` §2, §6, §8), with no IO.
//!
//! These are the checks the server makes before it stores a draft or serves a file: a site's
//! name, each file's path and type, a version's manifest, how a request path is looked up, and
//! what a review-note body may contain. Everything here is pure, so the same rules can run in
//! the server, in WebCraft's provider and in a browser build.

use std::collections::HashSet;
use std::fmt;

use unicode_normalization::UnicodeNormalization;

/// Longest site path, in bytes (§6).
pub const MAX_PATH_BYTES: usize = 255;
/// Largest review-note body, in bytes: 256 KiB (§8).
pub const NOTE_MAX_BYTES: usize = 256 * 1024;

/// The site name reserved because D-41 gave a member `<handle>` a `media.` host (§2).
pub const RESERVED_SITE_NAME: &str = "media";

fn site_name_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
}

/// A site name, the same shape as a slug but with no underscore and no leading or trailing
/// hyphen: `^[a-z0-9](?:[a-z0-9-]{0,30}[a-z0-9])?$`, and never `media` (§2). Case-sensitive
/// and stored as typed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SiteName(String);

impl SiteName {
    pub fn parse(s: &str) -> Result<SiteName, SiteNameError> {
        if !(1..=32).contains(&s.len()) {
            return Err(SiteNameError);
        }
        if !s.bytes().all(site_name_byte) {
            return Err(SiteNameError);
        }
        if s.starts_with('-') || s.ends_with('-') {
            return Err(SiteNameError);
        }
        if s == RESERVED_SITE_NAME {
            return Err(SiteNameError);
        }
        Ok(SiteName(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SiteName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a string isn't a site name (§2). `Display` is one plain sentence, ready for a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteNameError;

impl fmt::Display for SiteNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "site name: 1-32 lowercase letters, digits or hyphens, not starting or ending with a \
             hyphen, and not \"media\"",
        )
    }
}

impl std::error::Error for SiteNameError {}

fn path_segment_ok(segment: &str) -> bool {
    !segment.is_empty() && segment != "." && segment != ".."
}

/// A file path inside a site, relative (no leading or trailing `/`), UTF-8 in NFC, at most
/// [`MAX_PATH_BYTES`] bytes, made of non-empty segments with no `.`, `..`, backslash or control
/// character, and nothing under the reserved `_n3xu5/` (§6). Case-sensitive.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SitePath(String);

impl SitePath {
    pub fn parse(s: &str) -> Result<SitePath, SitePathError> {
        if s.is_empty() || s.len() > MAX_PATH_BYTES {
            return Err(SitePathError);
        }
        if !s.nfc().eq(s.chars()) {
            return Err(SitePathError);
        }
        if s.chars().any(|c| c == '\\' || c.is_control()) {
            return Err(SitePathError);
        }
        let mut segments = s.split('/');
        let first = segments.next().unwrap_or("");
        if !path_segment_ok(first) || first == "_n3xu5" {
            return Err(SitePathError);
        }
        if !segments.all(path_segment_ok) {
            return Err(SitePathError);
        }
        Ok(SitePath(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The lowercase extension of the last segment, if it has one.
    fn extension(&self) -> Option<String> {
        let name = self.0.rsplit('/').next()?;
        let (_, extension) = name.rsplit_once('.')?;
        (!extension.is_empty()).then(|| extension.to_ascii_lowercase())
    }
}

impl AsRef<str> for SitePath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SitePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a string isn't a site path (§6). `Display` is one plain sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SitePathError;

impl fmt::Display for SitePathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "site path: relative, at most 255 bytes, NFC, no empty, \".\" or \"..\" segment, no \
             backslash or control character, and nothing under _n3xu5/",
        )
    }
}

impl std::error::Error for SitePathError {}

/// The content type of a site file, from its extension alone, never from its bytes (§6).
/// Extensions are matched case-insensitively; an extension outside the fixed list is `None`.
pub fn content_type(path: &SitePath) -> Option<&'static str> {
    let extension = path.extension()?;
    Some(match extension.as_str() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "xml" => "application/xml",
        "txt" => "text/plain",
        "md" => "text/markdown",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "pdf" => "application/pdf",
        "wasm" => "application/wasm",
        _ => return None,
    })
}

/// One file in a version's manifest. `path` is the as-sent string; [`Manifest::check`] proves it
/// is a [`SitePath`]. `sha256` is the blob's hash and `size` its length, in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestFile {
    pub path: String,
    pub sha256: [u8; 32],
    pub size: u64,
}

/// A version's files, as listed in a draft request (`POST /api/sites/{id}/drafts`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    pub files: Vec<ManifestFile>,
}

/// The machine bounds a manifest is checked against (§7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Files in one version.
    pub max_files: usize,
    /// Size of any one file, in bytes.
    pub max_file: u64,
}

/// What a checked manifest adds up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    pub files: usize,
    pub bytes: u64,
}

/// Why a manifest can't be accepted (§6, §7). Every `Display` is one plain sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// A path that isn't a valid [`SitePath`].
    BadPath(String),
    /// The same path twice in one manifest.
    Duplicate(String),
    /// More files than the limit allows.
    TooManyFiles(usize),
    /// One file larger than the limit allows.
    FileTooLarge(String),
    /// A file whose extension isn't in the fixed list.
    UnknownType(String),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::BadPath(path) => write!(f, "This path can't be used on a site: {path}"),
            ManifestError::Duplicate(path) => write!(f, "This path is listed twice: {path}"),
            ManifestError::TooManyFiles(max) => {
                write!(f, "A version can have at most {max} files.")
            }
            ManifestError::FileTooLarge(path) => {
                write!(f, "This file is larger than a site allows: {path}")
            }
            ManifestError::UnknownType(path) => {
                write!(f, "Sites can't hold this type of file: {path}")
            }
        }
    }
}

impl std::error::Error for ManifestError {}

impl Manifest {
    /// Check every path and type, the file and count limits, and duplicates, then return the
    /// totals the quota is measured against.
    pub fn check(&self, limits: Limits) -> Result<Totals, ManifestError> {
        if self.files.len() > limits.max_files {
            return Err(ManifestError::TooManyFiles(limits.max_files));
        }
        let mut seen: HashSet<&str> = HashSet::with_capacity(self.files.len());
        let mut bytes: u64 = 0;
        for file in &self.files {
            let path = SitePath::parse(&file.path)
                .map_err(|_| ManifestError::BadPath(file.path.clone()))?;
            if content_type(&path).is_none() {
                return Err(ManifestError::UnknownType(file.path.clone()));
            }
            if file.size > limits.max_file {
                return Err(ManifestError::FileTooLarge(file.path.clone()));
            }
            if !seen.insert(file.path.as_str()) {
                return Err(ManifestError::Duplicate(file.path.clone()));
            }
            bytes = bytes.saturating_add(file.size);
        }
        Ok(Totals {
            files: self.files.len(),
            bytes,
        })
    }
}

/// Which file a lookup found: an entry of the draft's review layer, or of the version's files
/// (§6, amended 11-30). The number indexes that manifest's `files`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    Review(usize),
    Files(usize),
}

/// What a request path resolves to (§6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// Serve this file.
    File(Found),
    /// A `308` redirect to this location.
    Redirect(String),
    /// Serve `404.html` with status 404, or a plain-text 404 when `None`.
    NotFound404(Option<Found>),
}

/// Find `path` in `review` first, then in `files` (§6, amended 11-30).
fn find(files: &Manifest, review: Option<&Manifest>, path: &str) -> Option<Found> {
    let at = |m: &Manifest| m.files.iter().position(|f| f.path == path);
    review
        .and_then(at)
        .map(Found::Review)
        .or_else(|| at(files).map(Found::Files))
}

fn not_found(files: &Manifest, review: Option<&Manifest>) -> Lookup {
    Lookup::NotFound404(find(files, review, "404.html"))
}

/// Resolve a request path against a version's files, with an optional review layer that wins for
/// any path it carries (§6). `request_path` is the URL path as received, already percent-decoded
/// by the caller; anything after `?` or `#` is ignored:
///
/// - `/a/` serves `a/index.html` (and `/` serves `index.html`);
/// - `/a` serves `a`, then `a.html`, then redirects `308` to `/a/` when `a/index.html` exists;
/// - anything else serves `404.html`, or a plain-text 404.
pub fn lookup(files: &Manifest, review: Option<&Manifest>, request_path: &str) -> Lookup {
    let path = request_path
        .split(['?', '#'])
        .next()
        .unwrap_or(request_path);
    let relative = path.trim_start_matches('/');

    if relative.is_empty() || relative.ends_with('/') {
        let candidate = if relative.is_empty() {
            "index.html".to_string()
        } else {
            format!("{relative}index.html")
        };
        return match find(files, review, &candidate) {
            Some(i) => Lookup::File(i),
            None => not_found(files, review),
        };
    }

    if let Some(i) = find(files, review, relative) {
        return Lookup::File(i);
    }
    if let Some(i) = find(files, review, &format!("{relative}.html")) {
        return Lookup::File(i);
    }
    if find(files, review, &format!("{relative}/index.html")).is_some() {
        return Lookup::Redirect(format!("/{relative}/"));
    }
    not_found(files, review)
}

/// The `format` every review-notes snapshot carries (WebCraft's
/// `docs/schema/review-notes.schema.json`).
pub const NOTES_FORMAT: &str = "webcraft-review-notes";

/// Why a review-note body can't be accepted (§8). Every `Display` is one plain sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteError {
    /// More than [`NOTE_MAX_BYTES`].
    TooLarge,
    /// Not valid JSON.
    Invalid,
    /// Valid JSON, but not an object.
    NotObject,
    /// No `format` of [`NOTES_FORMAT`].
    WrongFormat,
    /// A `version` the caller doesn't know, or none.
    UnknownVersion,
    /// `uploads` isn't a list of objects, or an upload's `key` isn't text.
    BadUploads,
}

impl fmt::Display for NoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NoteError::TooLarge => "The notes are too large (256 KiB at most).",
            NoteError::Invalid => "The notes aren't valid JSON.",
            NoteError::NotObject => "The notes must be a JSON object.",
            NoteError::WrongFormat => "These aren't WebCraft review notes.",
            NoteError::UnknownVersion => "The notes are in a version this server doesn't know.",
            NoteError::BadUploads => "The notes' list of uploads isn't in the expected shape.",
        })
    }
}

impl std::error::Error for NoteError {}

/// Check a review-note body against §8's rules that need no database: a JSON object of at most
/// 256 KiB, with `format` [`NOTES_FORMAT`] and a `version` in `known_versions`. Returns the
/// upload `key`s its `uploads` list names (an upload carried inline as `data` has none),
/// deduplicated in first-seen order, for the caller to check they belong to the draft and to no
/// other note. The rest of WebCraft's schema is WebCraft's to check when it reads the notes.
pub fn check_note(bytes: &[u8], known_versions: &[u64]) -> Result<Vec<String>, NoteError> {
    if bytes.len() > NOTE_MAX_BYTES {
        return Err(NoteError::TooLarge);
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| NoteError::Invalid)?;
    let object = value.as_object().ok_or(NoteError::NotObject)?;
    if object.get("format").and_then(|f| f.as_str()) != Some(NOTES_FORMAT) {
        return Err(NoteError::WrongFormat);
    }
    let version = object.get("version").and_then(|v| v.as_u64());
    if !version.is_some_and(|v| known_versions.contains(&v)) {
        return Err(NoteError::UnknownVersion);
    }
    let mut keys: Vec<String> = Vec::new();
    match object.get("uploads") {
        None => {}
        Some(serde_json::Value::Array(uploads)) => {
            for upload in uploads {
                let upload = upload.as_object().ok_or(NoteError::BadUploads)?;
                match upload.get("key") {
                    None => {}
                    Some(serde_json::Value::String(key)) => {
                        if !keys.contains(key) {
                            keys.push(key.clone());
                        }
                    }
                    Some(_) => return Err(NoteError::BadUploads),
                }
            }
        }
        Some(_) => return Err(NoteError::BadUploads),
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, size: u64) -> ManifestFile {
        ManifestFile {
            path: path.to_string(),
            sha256: [0u8; 32],
            size,
        }
    }

    fn manifest(paths: &[&str]) -> Manifest {
        Manifest {
            files: paths.iter().map(|p| file(p, 1)).collect(),
        }
    }

    #[test]
    fn site_names_accept_the_rules_and_refuse_the_edges() {
        for good in ["a", "doug", "my-site-2", &"a".repeat(32)] {
            assert!(SiteName::parse(good).is_ok(), "{good:?} should be valid");
        }
        assert_eq!(SiteName::parse("my-site-2").unwrap().as_str(), "my-site-2");
        for bad in [
            "",
            "Media",
            "media",
            "-a",
            "a-",
            "a_b",
            "a.b",
            "A",
            "-",
            &"a".repeat(33),
        ] {
            assert!(SiteName::parse(bad).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn site_paths_accept_nfc_and_refuse_the_rest() {
        for good in [
            "index.html",
            "a/b.css",
            "café.css",
            "x+y.bin",
            "A/b",
            &"a".repeat(255),
        ] {
            assert!(SitePath::parse(good).is_ok(), "{good:?} should be valid");
        }
        for bad in [
            "",
            "/a",
            "a/",
            "a//b",
            ".",
            "a/./b",
            "..",
            "a/../b",
            "a\\b",
            "a\u{0}b",
            "a\u{1}b",
            "_n3xu5/x",
            "_n3xu5",
            "e\u{301}.css",
            &"a".repeat(256),
        ] {
            assert!(SitePath::parse(bad).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn content_types_come_from_the_extension() {
        let cases = [
            ("index.html", "text/html"),
            ("a.htm", "text/html"),
            ("a.css", "text/css"),
            ("a.js", "text/javascript"),
            ("a.mjs", "text/javascript"),
            ("a.json", "application/json"),
            ("a.xml", "application/xml"),
            ("a.txt", "text/plain"),
            ("a.md", "text/markdown"),
            ("a.webmanifest", "application/manifest+json"),
            ("a.svg", "image/svg+xml"),
            ("a.png", "image/png"),
            ("a.jpg", "image/jpeg"),
            ("a.jpeg", "image/jpeg"),
            ("a.gif", "image/gif"),
            ("a.webp", "image/webp"),
            ("a.avif", "image/avif"),
            ("a.ico", "image/x-icon"),
            ("a.woff2", "font/woff2"),
            ("a.woff", "font/woff"),
            ("a.ttf", "font/ttf"),
            ("a.otf", "font/otf"),
            ("a.mp4", "video/mp4"),
            ("a.webm", "video/webm"),
            ("a.mp3", "audio/mpeg"),
            ("a.ogg", "audio/ogg"),
            ("a.oga", "audio/ogg"),
            ("a.wav", "audio/wav"),
            ("a.flac", "audio/flac"),
            ("a.pdf", "application/pdf"),
            ("a.wasm", "application/wasm"),
            ("a.HTML", "text/html"),
        ];
        for (path, expected) in cases {
            let path = SitePath::parse(path).unwrap();
            assert_eq!(content_type(&path), Some(expected), "{path}");
        }
        for unknown in ["README", ".env", "a.exe", "a."] {
            let path = SitePath::parse(unknown).unwrap();
            assert_eq!(content_type(&path), None, "{unknown}");
        }
    }

    #[test]
    fn manifest_check_reports_each_refusal() {
        let limits = Limits {
            max_files: 3,
            max_file: 10,
        };
        let good = Manifest {
            files: vec![file("a.html", 4), file("b.css", 6)],
        };
        assert_eq!(
            good.check(limits).unwrap(),
            Totals {
                files: 2,
                bytes: 10
            }
        );

        let duplicate = Manifest {
            files: vec![file("a.html", 1), file("a.html", 1)],
        };
        assert_eq!(
            duplicate.check(limits),
            Err(ManifestError::Duplicate("a.html".into()))
        );

        let too_many = manifest(&["a.html", "b.css", "c.js", "d.png"]);
        assert_eq!(too_many.check(limits), Err(ManifestError::TooManyFiles(3)));

        let too_big = Manifest {
            files: vec![file("a.html", 11)],
        };
        assert_eq!(
            too_big.check(limits),
            Err(ManifestError::FileTooLarge("a.html".into()))
        );

        let unknown = manifest(&["a.exe"]);
        assert_eq!(
            unknown.check(limits),
            Err(ManifestError::UnknownType("a.exe".into()))
        );

        let bad_path = manifest(&["../a.html"]);
        assert_eq!(
            bad_path.check(limits),
            Err(ManifestError::BadPath("../a.html".into()))
        );
    }

    fn index_of(list: &Manifest, path: &str) -> usize {
        list.files
            .iter()
            .position(|f| f.path == path)
            .unwrap_or_else(|| panic!("{path} not in manifest"))
    }

    #[test]
    fn lookup_serves_extensions_indexes_and_redirects() {
        let files = manifest(&[
            "index.html",
            "a.html",
            "a/index.html",
            "b/index.html",
            "c/d.css",
            "pain",
            "pain.html",
            "404.html",
        ]);
        let i = |p: &str| Lookup::File(Found::Files(index_of(&files, p)));

        assert_eq!(lookup(&files, None, "/"), i("index.html"));
        assert_eq!(lookup(&files, None, "/a/"), i("a/index.html"));
        assert_eq!(lookup(&files, None, "/a"), i("a.html"), "/a -> a.html");
        assert_eq!(
            lookup(&files, None, "/b"),
            Lookup::Redirect("/b/".into()),
            "an existing b/index.html redirects 308"
        );
        assert_eq!(lookup(&files, None, "/b/"), i("b/index.html"));
        assert_eq!(lookup(&files, None, "/c/d.css"), i("c/d.css"));
        assert_eq!(
            lookup(&files, None, "/pain"),
            i("pain"),
            "an exact file wins over the .html"
        );
        assert_eq!(
            lookup(&files, None, "/missing"),
            Lookup::NotFound404(Some(Found::Files(index_of(&files, "404.html"))))
        );
        assert_eq!(lookup(&files, None, "/a/?x=1#y"), i("a/index.html"));
    }

    #[test]
    fn lookup_without_a_404_file_says_none() {
        let files = manifest(&["index.html"]);
        assert_eq!(lookup(&files, None, "/missing"), Lookup::NotFound404(None));
    }

    #[test]
    fn review_layer_is_looked_in_first() {
        let files = manifest(&["index.html", "a.html", "404.html"]);
        let review = manifest(&["review.html", "a.html", "404.html"]);

        assert_eq!(
            lookup(&files, Some(&review), "/review.html"),
            Lookup::File(Found::Review(index_of(&review, "review.html")))
        );
        assert_eq!(
            lookup(&files, Some(&review), "/a"),
            Lookup::File(Found::Review(index_of(&review, "a.html"))),
            "the review build's a.html wins over the live one"
        );
        assert_eq!(
            lookup(&files, Some(&review), "/"),
            Lookup::File(Found::Files(index_of(&files, "index.html"))),
            "a path the review layer lacks comes from the files"
        );
        assert_eq!(
            lookup(&files, Some(&review), "/missing"),
            Lookup::NotFound404(Some(Found::Review(index_of(&review, "404.html")))),
            "the review layer's 404 wins too"
        );
    }

    #[test]
    fn note_checks_the_rules_and_returns_upload_keys() {
        // The shape WebCraft writes (`docs/schema/review-notes.schema.json`, version 1).
        let note = br#"{
            "format": "webcraft-review-notes",
            "version": 1,
            "site": "Chair Co.", "page": "index.html", "sentAt": "2026-11-30T12:00:00Z",
            "name": "Sam", "general": "looks good", "fills": [], "answers": [], "notes": [],
            "uploads": [
                {"key": "abc", "name": "a.jpg", "slot": "hero"},
                {"data": "data:image/png;base64,AA==", "name": "b.png"},
                {"key": "def", "name": "c.jpg"},
                {"key": "abc", "name": "a-again.jpg"}
            ]
        }"#;
        assert_eq!(
            check_note(note, &[1]).unwrap(),
            vec!["abc".to_string(), "def".to_string()],
            "keys come from uploads, deduplicated in first-seen order; inline data has none"
        );
        assert_eq!(check_note(note, &[2]), Err(NoteError::UnknownVersion));

        let bare = br#"{"format": "webcraft-review-notes", "version": 1}"#;
        assert_eq!(check_note(bare, &[1]).unwrap(), Vec::<String>::new());

        let cases: [(&[u8], NoteError); 8] = [
            (br#"["not", "an", "object"]"#, NoteError::NotObject),
            (b"not json", NoteError::Invalid),
            (br#"{"version": 1}"#, NoteError::WrongFormat),
            (
                br#"{"format": "other", "version": 1}"#,
                NoteError::WrongFormat,
            ),
            (
                br#"{"format": "webcraft-review-notes"}"#,
                NoteError::UnknownVersion,
            ),
            (
                br#"{"format": "webcraft-review-notes", "version": "1"}"#,
                NoteError::UnknownVersion,
            ),
            (
                br#"{"format": "webcraft-review-notes", "version": 1, "uploads": {"key": "x"}}"#,
                NoteError::BadUploads,
            ),
            (
                br#"{"format": "webcraft-review-notes", "version": 1, "uploads": [{"key": 5}]}"#,
                NoteError::BadUploads,
            ),
        ];
        for (body, want) in cases {
            assert_eq!(check_note(body, &[1]), Err(want));
        }

        let big = vec![b' '; NOTE_MAX_BYTES + 1];
        assert_eq!(check_note(&big, &[1]), Err(NoteError::TooLarge));
        let at_limit = vec![b' '; NOTE_MAX_BYTES];
        assert_eq!(check_note(&at_limit, &[1]), Err(NoteError::Invalid));
    }
}
