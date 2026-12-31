//! Outbound mail through the hybrid-phase relay (Resend or Brevo over HTTPS, D-6), with the
//! reference's request shapes (`sendViaResend` / `sendViaBrevo`). Stalwart replaces this at
//! RS-42.
//!
//! In test mode nothing ever leaves the process: messages land in an in-memory outbox that
//! tests read. The relay sees each recipient address, which is the cost recorded in
//! `tasks/00-RESTACK.md` § Second factors.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use std::sync::Mutex;

use serde_json::json;

use crate::config::{MailConfig, Relay};

/// A file sent with a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub filename: String,
    pub bytes: Vec<u8>,
}

/// A message as handed to the relay (or the test outbox).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    pub to: String,
    pub subject: String,
    pub text: String,
    /// The sender, when it isn't the configured `[mail] from` (webmail sends as the member).
    pub from: Option<String>,
    /// The display name, when it isn't the configured `from_name`.
    pub from_name: Option<String>,
    pub reply_to: Option<String>,
    /// Files sent with it: as typed, or each encrypted to the recipient when the text is.
    pub attachments: Vec<Attachment>,
    /// A styled HTML part alongside the text (webmail's Markdown, unencrypted mail only).
    pub html: Option<String>,
}

pub enum Mailer {
    /// No `[mail]` configured: nothing can be sent.
    Off,
    /// Test mode.
    Outbox(Mutex<Vec<Message>>),
    Relay {
        relay: Relay,
        key: String,
        from: String,
        from_name: String,
        endpoint: String,
        client: reqwest::Client,
    },
}

impl std::fmt::Debug for Mailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Mailer::Off => "Mailer::Off",
            Mailer::Outbox(_) => "Mailer::Outbox",
            Mailer::Relay { .. } => "Mailer::Relay(..)",
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error("no outbound mail configured")]
    Off,
    #[error("relay error {0}")]
    Relay(String),
}

impl Mailer {
    pub fn from_config(cfg: Option<&MailConfig>, test_mode: bool) -> Result<Mailer, String> {
        if test_mode {
            return Ok(Mailer::Outbox(Mutex::new(Vec::new())));
        }
        let Some(cfg) = cfg else {
            return Ok(Mailer::Off);
        };
        let key = std::fs::read_to_string(&cfg.api_key_file)
            .map_err(|e| format!("{}: {e}", cfg.api_key_file.display()))?
            .trim()
            .to_string();
        if key.is_empty() {
            return Err(format!("{}: empty", cfg.api_key_file.display()));
        }
        let endpoint = cfg.endpoint.clone().unwrap_or_else(|| {
            match cfg.relay {
                Relay::Resend => "https://api.resend.com/emails",
                Relay::Brevo => "https://api.brevo.com/v3/smtp/email",
            }
            .to_string()
        });
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(90))
            .build()
            .map_err(|e| format!("http client: {e}"))?;
        Ok(Mailer::Relay {
            relay: cfg.relay,
            key,
            from: cfg.from.clone(),
            from_name: cfg.from_name.clone(),
            endpoint,
            client,
        })
    }

    /// The domain members send as (`<handle>@<domain>`): the configured `[mail] from`'s.
    /// `None` when nothing is configured, and in test mode.
    pub fn sending_domain(&self) -> Option<&str> {
        match self {
            Mailer::Relay { from, .. } => from.split_once('@').map(|(_, d)| d),
            _ => None,
        }
    }

    /// Can anything be sent at all? (Email codes are offered only if so.)
    pub fn is_on(&self) -> bool {
        !matches!(self, Mailer::Off)
    }

    /// Test mode: everything "sent" so far.
    pub fn outbox(&self) -> Vec<Message> {
        match self {
            Mailer::Outbox(m) => m.lock().unwrap_or_else(|p| p.into_inner()).clone(),
            _ => Vec::new(),
        }
    }

    pub async fn send(&self, m: Message) -> Result<(), MailError> {
        let (relay, key, from, from_name, endpoint, client) = match self {
            Mailer::Off => return Err(MailError::Off),
            Mailer::Outbox(o) => {
                o.lock().unwrap_or_else(|p| p.into_inner()).push(m);
                return Ok(());
            }
            Mailer::Relay {
                relay,
                key,
                from,
                from_name,
                endpoint,
                client,
            } => (relay, key, from, from_name, endpoint, client),
        };
        let from = m.from.as_deref().unwrap_or(from);
        let from_name = m.from_name.as_deref().unwrap_or(from_name);
        let req = match relay {
            Relay::Resend => {
                let mut payload = json!({
                    "from": format!("\"{}\" <{from}>", from_name.replace('"', "'")),
                    "to": m.to, "subject": m.subject, "text": m.text,
                });
                if let Some(html) = &m.html {
                    payload["html"] = json!(html);
                }
                if let Some(r) = &m.reply_to {
                    payload["reply_to"] = json!(r);
                }
                if !m.attachments.is_empty() {
                    payload["attachments"] = m
                        .attachments
                        .iter()
                        .map(|a| json!({ "filename": a.filename, "content": STANDARD.encode(&a.bytes) }))
                        .collect();
                }
                client.post(endpoint).bearer_auth(key).json(&payload)
            }
            Relay::Brevo => {
                let mut payload = json!({
                    "sender": { "email": from, "name": from_name },
                    "to": [{ "email": m.to }], "subject": m.subject, "textContent": m.text,
                });
                if let Some(html) = &m.html {
                    payload["htmlContent"] = json!(html);
                }
                if let Some(r) = &m.reply_to {
                    payload["replyTo"] = json!({ "email": r });
                }
                if !m.attachments.is_empty() {
                    payload["attachment"] = m
                        .attachments
                        .iter()
                        .map(
                            |a| json!({ "name": a.filename, "content": STANDARD.encode(&a.bytes) }),
                        )
                        .collect();
                }
                client
                    .post(endpoint)
                    .header("api-key", key)
                    .header("accept", "application/json")
                    .json(&payload)
            }
        };
        let res = req
            .send()
            .await
            .map_err(|e| MailError::Relay(e.without_url().to_string()))?;
        if res.status().is_success() {
            return Ok(());
        }
        // Only the status: the relay's own words can name the recipient, and callers log this.
        Err(MailError::Relay(res.status().as_u16().to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_refusal_says_the_status_and_never_the_relays_words() {
        let app = axum::Router::new().fallback(|| async {
            (
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                "carol@example.org is not a valid address",
            )
        });
        let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/", at.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(at, app).await });
        let mailer = Mailer::Relay {
            relay: Relay::Resend,
            key: "k".into(),
            from: "webmaster@n3xu5.art".into(),
            from_name: "n3xu5".into(),
            endpoint,
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
        };
        let refused = mailer.send(Message::default()).await.unwrap_err();
        assert_eq!(refused.to_string(), "relay error 422");
        assert!(!format!("{refused:?}").contains("carol"));
    }
}
