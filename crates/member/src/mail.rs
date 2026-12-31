//! The member's letters: who wrote, what about, and what they say, opened on this computer.
//!
//! The server keeps `{from, subject, date}` of each letter sealed to the member's mail key, apart
//! from the letter itself, so a list costs no download of what it lists.

use crate::{ANSWER, Attachment, MemberError, Result, Unlocked, fail};

/// One line of the inbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Letter {
    pub id: i64,
    /// `Rosa <rosa@example.net>`, or empty when it can't be opened.
    pub from: String,
    pub subject: String,
    /// Seconds since 1970, UTC.
    pub received_at: i64,
    pub read: bool,
    /// Bytes stored, sealed.
    pub size: i64,
}

/// A letter opened.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Opened {
    pub from: String,
    pub subject: String,
    /// As the sender wrote it; may be empty.
    pub date: String,
    pub body: String,
}

/// The most letters that one answer has.
pub const PAGE: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MailFolder {
    #[default]
    Inbox,
    Trash,
}

/// What can be done to letters, several at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MailAct {
    Read,
    Unread,
    Trash,
    Restore,
}

impl MailAct {
    fn name(self) -> &'static str {
        match self {
            MailAct::Read => "read",
            MailAct::Unread => "unread",
            MailAct::Trash => "trash",
            MailAct::Restore => "restore",
        }
    }
}

/// The address in `Rosa <rosa@example.net>`, which is also a whole line when it's only an address.
pub fn address_of(from: &str) -> &str {
    from.rsplit_once('<')
        .and_then(|(_, rest)| rest.split_once('>'))
        .map_or(from, |(address, _)| address)
        .trim()
}

/// The name in `Rosa <rosa@example.net>`, else the address.
pub fn name_of(from: &str) -> &str {
    let name = from
        .rsplit_once('<')
        .map_or("", |(name, _)| name.trim().trim_matches('"').trim());
    if name.is_empty() {
        address_of(from)
    } else {
        name
    }
}

/// The mail gate writes `Subject:`, `From:` and `Date:` lines, a blank line, then the body.
fn parse(text: &str) -> Opened {
    let mut out = Opened::default();
    let mut rest = text;
    while let Some((line, after)) = rest.split_once('\n') {
        let line = line.trim_end_matches('\r');
        if let Some(v) = line.strip_prefix("Subject:") {
            out.subject = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("From:") {
            out.from = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("Date:") {
            out.date = v.trim().to_string();
        } else if line.trim().is_empty() {
            out.body = after.to_string();
            return out;
        }
        rest = after;
    }
    // No headers and no blank line: all of it is the letter.
    Opened {
        body: text.to_string(),
        ..Opened::default()
    }
}

impl Unlocked {
    /// Letters, newest first, at most [`PAGE`] of them: the newest, or those that come after one.
    pub fn letters(&self, folder: MailFolder, before: Option<i64>) -> Result<Vec<Letter>> {
        let trash = folder == MailFolder::Trash;
        let mut path = "/api/mail/list?".to_string();
        if trash {
            path.push_str("view=trash&");
        }
        if let Some(id) = before {
            path.push_str(&format!("before={id}"));
        }
        let list = self.member.get_json(&path)?;
        let key = self.mail_key()?;
        let rows = list.as_array().map(Vec::as_slice).unwrap_or(&[]);
        // An older server answers with the inbox whatever it's asked.
        if trash && rows.iter().any(|m| m["deleted_at"].is_null()) {
            return Err(fail(
                "This server does not show the trash here. Open your mail in the browser to see it.",
            ));
        }
        // A key opens a letter's outside only once: the next refresh finds it here.
        let mut known = self.outsides.lock().unwrap_or_else(|e| e.into_inner());
        Ok(rows
            .iter()
            .map(|m| {
                let id = m["id"].as_i64().unwrap_or_default();
                let (from, subject) = known
                    .entry(id)
                    .or_insert_with(|| {
                        let meta = m["enc_meta"]
                            .as_str()
                            .and_then(|m| n3xu5_pgp::decrypt_text(m.as_bytes(), &key, "").ok())
                            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                            .unwrap_or_default();
                        let text = |k: &str| meta[k].as_str().unwrap_or_default().to_string();
                        (text("from"), text("subject"))
                    })
                    .clone();
                Letter {
                    id,
                    from,
                    subject,
                    received_at: m["received_at"].as_i64().unwrap_or_default(),
                    read: m["read"].as_i64().unwrap_or_default() != 0,
                    size: m["size"].as_i64().unwrap_or_default(),
                }
            })
            .collect())
    }

    /// Open one letter.
    pub fn letter(&self, id: i64) -> Result<Opened> {
        let blob = self.member.get_bytes(&format!("/api/mail/obj?id={id}"))?;
        let key = self.mail_key()?;
        n3xu5_pgp::decrypt_text(&blob, &key, "")
            .map(|text| parse(&text))
            .map_err(|_| fail("This letter does not open with your key."))
    }

    /// Mark letters read or unread, or move them to the trash and back. The server takes at most
    /// 200 at once, so more go in turns.
    pub fn mark(&self, ids: &[i64], act: MailAct) -> Result<()> {
        for some in ids.chunks(200) {
            let mut form = vec![("action", act.name().to_string())];
            form.extend(some.iter().map(|id| ("id", id.to_string())));
            let request = self
                .member
                .http
                .post(self.member.url("/mail/act"))
                .timeout(ANSWER)
                .form(&form);
            // The page's own form: it answers with a redirect to the inbox, or with a sign-in page.
            let response = self.member.answer(request)?;
            let done = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|to| to.starts_with("/mail?"));
            if response.status().is_success() {
                self.member.forget();
                return Err(MemberError::SignedOut);
            }
            if !done {
                return Err(fail(format!(
                    "n3xu5 answered {} to /mail/act",
                    response.status()
                )));
            }
        }
        Ok(())
    }

    /// A letter's attachments, each with its name opened. One whose name doesn't open is still
    /// listed, as `attachment`.
    pub fn attachments(&self, letter: i64) -> Result<Vec<Attachment>> {
        let list = self
            .member
            .get_json(&format!("/api/mail/attachments?id={letter}"))?;
        let key = self.mail_key()?;
        Ok(list
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .map(|a| {
                let meta = a["enc_meta"]
                    .as_str()
                    .and_then(|m| n3xu5_pgp::decrypt_text(m.as_bytes(), &key, "").ok())
                    .and_then(|plain| serde_json::from_str::<serde_json::Value>(&plain).ok())
                    .unwrap_or_default();
                Attachment {
                    id: a["id"].as_i64().unwrap_or_default(),
                    name: meta["name"]
                        .as_str()
                        .filter(|name| !name.is_empty())
                        .unwrap_or("attachment")
                        .to_string(),
                    kind: meta["type"].as_str().unwrap_or("").to_string(),
                    size: a["size"].as_i64().unwrap_or_default(),
                }
            })
            .collect())
    }

    /// Download and open one attachment.
    pub fn attachment(&self, id: i64) -> Result<Vec<u8>> {
        let blob = self.member.get_bytes(&format!("/api/mail/obj?id={id}"))?;
        let key = self.mail_key()?;
        n3xu5_pgp::decrypt_binary(&blob, &key, "")
            .map_err(|_| fail("This attachment does not open with your key."))
    }

    pub(crate) fn mail_key(&self) -> Result<n3xu5_pgp::SecretCert> {
        let armored = n3xu5_client::data_private_key(&self.udk, &self.info)?;
        n3xu5_pgp::SecretCert::from_armored(&armored)
            .map_err(|_| fail("The app cannot read your mail key."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_senders_name_and_address() {
        for (from, name, address) in [
            ("Rosa <rosa@example.net>", "Rosa", "rosa@example.net"),
            (
                "\"Diaz, Rosa\" <rosa@example.net>",
                "Diaz, Rosa",
                "rosa@example.net",
            ),
            ("rosa@example.net", "rosa@example.net", "rosa@example.net"),
            ("<rosa@example.net>", "rosa@example.net", "rosa@example.net"),
            // Only the last pair is the address: the rest is whatever the sender typed.
            ("a <b@c> <rosa@example.net>", "a <b@c>", "rosa@example.net"),
            ("", "", ""),
        ] {
            assert_eq!((name_of(from), address_of(from)), (name, address), "{from}");
        }
    }

    #[test]
    fn a_letter_is_its_headers_and_its_body() {
        let o =
            parse("Subject: Hi\r\nFrom: Rosa <r@x>\nDate: Mon\n\nSubject: not a header\n\nbye\n");
        assert_eq!(
            (o.subject.as_str(), o.from.as_str(), o.date.as_str()),
            ("Hi", "Rosa <r@x>", "Mon")
        );
        assert_eq!(o.body, "Subject: not a header\n\nbye\n");
        // Something that isn't one of the gate's letters is shown whole.
        assert_eq!(parse("only words").body, "only words");
        assert_eq!(parse("").body, "");
    }
}
