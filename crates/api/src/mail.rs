//! Webmail: the inbox index, read markers, and sending.

use serde::{Deserialize, Serialize};

use crate::endpoint::endpoint;
use crate::rows::MailItem;
use crate::wire::{Ack, lenient};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PreviewRequest {
    #[serde(default)]
    pub to: Option<String>,
}

/// What sending to `to` would do: who it's from, whether the recipient has a key (so it'll be
/// encrypted), and whether it's blocked (crew recipients without a key can't receive plaintext).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailPreview {
    pub from: String,
    #[serde(rename = "fromName")]
    pub from_name: Option<String>,
    #[serde(rename = "replyTo")]
    pub reply_to: Option<String>,
    pub to: String,
    #[serde(rename = "hasKey")]
    pub has_key: bool,
    #[serde(rename = "isCrew")]
    pub is_crew: bool,
    pub blocked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MailId {
    #[serde(default, deserialize_with = "lenient::int")]
    pub id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SendRequest {
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailSent {
    pub ok: bool,
    /// True when the recipient's key was found and the message went out PGP-encrypted.
    pub encrypted: bool,
    pub to: String,
}

endpoint!(
    /// Newest first, at most 200, trash excluded.
    ListMail: Get "/api/mail/list", () => Vec<MailItem>
);
endpoint!(Preview: Post "/api/mail/preview", PreviewRequest => MailPreview);
endpoint!(MarkRead: Post "/api/mail/read", MailId => Ack);
endpoint!(
    /// 409 if the recipient is crew without a key: crew mail must be encrypted.
    Send: Post "/api/mail/send", SendRequest => MailSent
);
