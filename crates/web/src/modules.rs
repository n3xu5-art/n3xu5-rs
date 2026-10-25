//! The browser modules (`/mail.mjs`, `/openpgp.min.mjs`, …), served byte for byte with the
//! content type the reference sent, both taken from `static/MANIFEST.json` (RS-21). The
//! manifest is the single source: there's no hardcoded list here.

use std::collections::BTreeMap;
use std::path::Path;

use axum::http::HeaderValue;
use bytes::Bytes;
use serde::Deserialize;

#[derive(Deserialize)]
struct Manifest {
    files: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    file: String,
    content_type: String,
}

/// Served path → (content type, body). Loaded once at startup.
pub struct Modules(BTreeMap<String, (HeaderValue, Bytes)>);

impl Modules {
    pub fn load(static_dir: &Path) -> std::io::Result<Modules> {
        let manifest: Manifest =
            serde_json::from_slice(&std::fs::read(static_dir.join("MANIFEST.json"))?)
                .map_err(std::io::Error::other)?;
        let mut out = BTreeMap::new();
        for (path, e) in manifest.files {
            let body = std::fs::read(static_dir.join(&e.file))?;
            let ct = HeaderValue::from_str(&e.content_type).map_err(std::io::Error::other)?;
            out.insert(path, (ct, Bytes::from(body)));
        }
        Ok(Modules(out))
    }

    pub fn get(&self, path: &str) -> Option<&(HeaderValue, Bytes)> {
        self.0.get(path)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
