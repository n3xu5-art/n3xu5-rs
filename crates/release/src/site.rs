//! Our server, as a source of the list and of pieces.

use std::io::Read as _;
use std::path::Path;
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::blocking::{Client, ClientBuilder, RequestBuilder};

use crate::{File, LIST_MAX, List, Result, Trouble, failed};

/// Where `packaging/repo/publish.sh` puts the list and the files.
pub const SITE: &str = "https://packages.n3xu5.art";

/// A server that says nothing for this long is gone.
const SILENT: Duration = Duration::from_secs(30);
/// The longest time for one answer, also when a server sends one byte at a time.
const ANSWER: Duration = Duration::from_secs(300);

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
            .timeout(SILENT)
            .redirect(reqwest::redirect::Policy::none());
        Ok(Site {
            base: base.trim_end_matches('/').to_string(),
            http: change(http).build().map_err(failed)?,
        })
    }

    fn body(
        &self,
        ask: RequestBuilder,
        status: StatusCode,
        most: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>> {
        let end = Instant::now() + ANSWER;
        let mut answer = ask.send().map_err(|_| self.silent())?;
        if answer.status() != status {
            return Err(self.silent());
        }
        let (mut body, mut buf) = (Vec::new(), vec![0; 64 * 1024]);
        loop {
            let n = answer.read(&mut buf).map_err(|_| self.silent())?;
            if n == 0 {
                return Ok(body);
            }
            body.extend_from_slice(&buf[..n]);
            if body.len() > most {
                return Err(Trouble::Changed);
            }
            if stop() {
                return Err(Trouble::Stopped);
            }
            if Instant::now() > end {
                return Err(self.silent());
            }
        }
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
        let body = self.body(ask, StatusCode::OK, LIST_MAX, &|| false)?;
        String::from_utf8(body).map_err(|_| Trouble::Broken)
    }

    pub fn piece(
        &self,
        list: &List,
        file: &File,
        i: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>> {
        let (start, len) = file.span(i).ok_or(Trouble::Changed)?;
        let address = format!("{}/app/{}/{}", self.base, list.version, file.name);
        let range = format!("bytes={start}-{}", start + len as u64 - 1);
        let bytes = self.body(
            self.http.get(address).header("Range", range),
            StatusCode::PARTIAL_CONTENT,
            len,
            stop,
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
            let stop = || gone((i as u64 * crate::PIECE).min(file.size));
            if stop() {
                return Err(Trouble::Stopped);
            }
            if i == file.pieces.len() {
                return Ok(None);
            }
            let piece = (i, self.piece(list, file, i, &stop)?);
            i += 1;
            Ok(Some(piece))
        })
    }
}
