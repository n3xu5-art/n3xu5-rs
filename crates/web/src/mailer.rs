//! Outbound mail through the hybrid-phase relay (Resend or Brevo over HTTPS, D-6), with the
//! reference's request shapes (`sendViaResend` / `sendViaBrevo`). Stalwart replaces this at
//! RS-42.
//!
//! In test mode nothing ever leaves the process: messages land in an in-memory outbox that
//! tests read. The relay sees each recipient address, which is the cost recorded in
//! `tasks/00-RESTACK.md` § Second factors.

use std::sync::Mutex;

use serde_json::json;

use crate::config::{MailConfig, Relay};

/// A message as handed to the relay (or the test outbox).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub to: String,
    pub subject: String,
    pub text: String,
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
            .timeout(std::time::Duration::from_secs(15))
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
        let req = match relay {
            Relay::Resend => client.post(endpoint).bearer_auth(key).json(&json!({
                "from": format!("\"{}\" <{from}>", from_name.replace('"', "'")),
                "to": m.to, "subject": m.subject, "text": m.text,
            })),
            Relay::Brevo => client
                .post(endpoint)
                .header("api-key", key)
                .header("accept", "application/json")
                .json(&json!({
                    "sender": { "email": from, "name": from_name },
                    "to": [{ "email": m.to }], "subject": m.subject, "textContent": m.text,
                })),
        };
        let res = req
            .send()
            .await
            .map_err(|e| MailError::Relay(e.without_url().to_string()))?;
        if res.status().is_success() {
            return Ok(());
        }
        let status = res.status().as_u16();
        let body: String = res
            .text()
            .await
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect();
        Err(MailError::Relay(format!("{status}: {body}")))
    }
}
