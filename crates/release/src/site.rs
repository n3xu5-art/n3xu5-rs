//! Our server, as a source of the list and of pieces.

use std::io::Read as _;
use std::path::Path;
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, ClientBuilder, RequestBuilder};

use crate::{File, LIST_MAX, List, Result, Trouble, failed};

/// Where `packaging/repo/publish.sh` puts the list and the files.
pub const SITE: &str = "https://packages.n3xu5.art";

#[derive(Clone)]
pub struct Site {
    base: String,
    http: Client,
}

impl Site {
    /// `change` can set more of the client, for example the connection that it uses.
    pub fn new(base: &str, change: impl FnOnce(ClientBuilder) -> ClientBuilder) -> Result<Site> {
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(300))
            .redirect(reqwest::redirect::Policy::none());
        Ok(Site {
            base: base.trim_end_matches('/').to_string(),
            http: change(http).build().map_err(failed)?,
        })
    }

    fn body(&self, ask: RequestBuilder, status: StatusCode, most: usize) -> Result<Vec<u8>> {
        let answer = ask.send().map_err(|_| self.silent())?;
        if answer.status() != status {
            return Err(self.silent());
        }
        let mut body = Vec::new();
        answer
            .take(most as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|_| self.silent())?;
        if body.len() > most {
            return Err(Trouble::Changed);
        }
        Ok(body)
    }

    fn silent(&self) -> Trouble {
        Trouble::Failed(format!(
            "The app cannot get the file from {}. Check your connection, then try again.",
            self.base
        ))
    }

    /// The signed list, not examined.
    pub fn list(&self) -> Result<String> {
        let ask = self.http.get(format!("{}/app/list.asc", self.base));
        let body = self.body(ask, StatusCode::OK, LIST_MAX)?;
        String::from_utf8(body).map_err(|_| Trouble::Broken)
    }

    pub fn piece(&self, list: &List, file: &File, i: usize) -> Result<Vec<u8>> {
        let (start, len) = file.span(i).ok_or(Trouble::Changed)?;
        let address = format!("{}/app/{}/{}", self.base, list.version, file.name);
        let range = format!("bytes={start}-{}", start + len as u64 - 1);
        let bytes = self.body(
            self.http.get(address).header("Range", range),
            StatusCode::PARTIAL_CONTENT,
            len,
        )?;
        match file.is_piece(i, &bytes) {
            true => Ok(bytes),
            false => Err(Trouble::Changed),
        }
    }

    /// The full file at `to`. `gone` hears how much came, and says if a person stopped it.
    pub fn save(
        &self,
        list: &List,
        file: &File,
        to: &Path,
        gone: impl Fn(u64) -> bool,
    ) -> Result<()> {
        let mut i = 0;
        file.assemble(to, || {
            if gone((i as u64 * crate::PIECE).min(file.size)) {
                return Err(Trouble::Stopped);
            }
            if i == file.pieces.len() {
                return Ok(None);
            }
            i += 1;
            Ok(Some((i - 1, self.piece(list, file, i - 1)?)))
        })
    }
}
