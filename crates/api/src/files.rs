//! UDK-encrypted file storage. The server only ever sees ciphertext: names and bodies are
//! encrypted in the browser.

use serde::{Deserialize, Serialize};

use crate::endpoint::endpoint;
use crate::wire::{Ack, lenient};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub id: i64,
    /// base64url `IV || ciphertext` of the file name.
    pub name_ct: String,
    pub size: i64,
    pub uploaded_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilesList {
    /// Bytes allowed (per-user override, else the default).
    pub quota: i64,
    pub used: i64,
    pub files: Vec<FileEntry>,
}

/// `POST /api/files?name=<base64url IV||ciphertext>`. The body is the raw encrypted bytes
/// (16 bytes to 100 MB), so this struct is the **query string**, not a JSON body.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UploadQuery {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uploaded {
    pub ok: bool,
    pub id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FileId {
    #[serde(default, deserialize_with = "lenient::int")]
    pub id: Option<i64>,
}

endpoint!(ListFiles: Get "/api/files", () => FilesList);
endpoint!(
    /// 413 when over quota.
    Upload: Post "/api/files", UploadQuery => Uploaded
);
endpoint!(DeleteFile: Post "/api/files/del", FileId => Ack);
