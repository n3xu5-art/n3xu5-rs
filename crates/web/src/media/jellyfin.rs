//! The calls n3xu5 makes to a member's Jellyfin, all with the public API of Jellyfin 10.10 and
//! later. The answers are the member's machine's, so they are bounded and checked, and nothing in
//! them is trusted to be what it says.

use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};

use super::Media;

/// The most of an answer that is read.
const MAX_ANSWER: usize = 8 * 1024 * 1024;
/// Wrong passwords in a row before Jellyfin locks an account made here.
const LOCK_AFTER: u32 = 10;
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum JfError {
    /// Nothing answered, or not in time: the computer is off or away.
    #[error("no answer")]
    Unreachable,
    #[error("answered {0}")]
    Refused(u16),
    /// It answered something Jellyfin wouldn't.
    #[error("answered oddly")]
    Odd,
}

/// One of a Jellyfin's accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub admin: bool,
}

/// A Jellyfin id: 32 lowercase hex digits, however it was written.
pub fn id(s: &str) -> Option<String> {
    let s: String = s
        .chars()
        .filter(|c| *c != '-')
        .collect::<String>()
        .to_ascii_lowercase();
    (s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())).then_some(s)
}

/// The `Authorization` header n3xu5 sends: who it is when it asks for a session, and only the
/// token when it has one. Jellyfin writes the names that come with a session onto its device, and
/// a viewer's television isn't called n3xu5.
fn authorization(token: Option<&str>) -> String {
    match token {
        Some(t) => format!(r#"MediaBrowser Token="{t}""#),
        None => {
            r#"MediaBrowser Client="n3xu5", Device="n3xu5", DeviceId="n3xu5-link", Version="1""#
                .into()
        }
    }
}

/// A session or API key as Jellyfin makes them. Anything else is refused before it can reach a
/// header or an address.
pub fn token(s: &str) -> Option<&str> {
    (s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())).then_some(s)
}

fn hex(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A Quick Connect code: six digits.
pub fn code(s: &str) -> Option<String> {
    let digits: String = s.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
    (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit())).then_some(digits)
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

/// Something playing now, not paused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playing {
    /// Whose, and on which of their devices.
    pub user: String,
    pub session: String,
}

/// What a child's account takes from its adult's: which libraries it sees, as the Jellyfin's owner
/// set them.
const FROM_THE_ADULT: [&str; 9] = [
    "EnableAllFolders",
    "EnabledFolders",
    "EnableAllChannels",
    "EnabledChannels",
    "BlockedMediaFolders",
    "BlockedChannels",
    "BlockedTags",
    "AllowedTags",
    "MaxParentalSubRating",
];

fn account(v: &Value) -> Option<Account> {
    Some(Account {
        id: id(&text(v, "Id")?)?,
        name: text(v, "Name")?,
        admin: v
            .pointer("/Policy/IsAdministrator")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

impl Media {
    async fn call(
        &self,
        upstream: &str,
        method: Method,
        path: &str,
        key: Option<&str>,
        body: Option<Value>,
    ) -> Result<Value, JfError> {
        let has_body = body.is_some();
        let mut req = Request::builder()
            .method(method)
            .uri(format!("{upstream}{path}"))
            .header(header::AUTHORIZATION, authorization(key))
            .header(header::ACCEPT, "application/json");
        if has_body {
            req = req.header(header::CONTENT_TYPE, "application/json");
        }
        let req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .map_err(|_| JfError::Odd)?;
        let answer = async {
            let res = self
                .client
                .request(req)
                .await
                .map_err(|_| JfError::Unreachable)?;
            let status = res.status();
            let bytes = to_bytes(Body::new(res.into_body()), MAX_ANSWER)
                .await
                .map_err(|_| JfError::Odd)?;
            if !status.is_success() {
                return Err(JfError::Refused(status.as_u16()));
            }
            if status == StatusCode::NO_CONTENT || bytes.is_empty() {
                return Ok(Value::Null);
            }
            serde_json::from_slice(&bytes).map_err(|_| JfError::Odd)
        };
        tokio::time::timeout(TIMEOUT, answer)
            .await
            .map_err(|_| JfError::Unreachable)?
    }

    /// The server's id, name and version, which it tells anyone.
    pub async fn info(&self, upstream: &str) -> Result<(String, String, String), JfError> {
        let v = self
            .call(upstream, Method::GET, "/System/Info/Public", None, None)
            .await?;
        Ok((
            text(&v, "Id").and_then(|i| id(&i)).ok_or(JfError::Odd)?,
            text(&v, "ServerName").unwrap_or_default(),
            text(&v, "Version").ok_or(JfError::Odd)?,
        ))
    }

    /// Ask for a Quick Connect code as n3xu5: `(secret, code)`.
    pub async fn ask_code(&self, upstream: &str) -> Result<(String, String), JfError> {
        let v = self
            .call(upstream, Method::POST, "/QuickConnect/Initiate", None, None)
            .await?;
        let secret = text(&v, "Secret").filter(|s| hex(s)).ok_or(JfError::Odd)?;
        let code = text(&v, "Code")
            .and_then(|c| code(&c))
            .ok_or(JfError::Odd)?;
        Ok((secret, code))
    }

    /// Whether the code behind `secret` has been approved, and which code it is.
    pub async fn code_state(
        &self,
        upstream: &str,
        secret: &str,
    ) -> Result<(bool, String), JfError> {
        if !hex(secret) {
            return Err(JfError::Refused(404));
        }
        let v = self
            .call(
                upstream,
                Method::GET,
                &format!("/QuickConnect/Connect?secret={secret}"),
                None,
                None,
            )
            .await?;
        Ok((
            v.get("Authenticated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            text(&v, "Code")
                .and_then(|c| code(&c))
                .ok_or(JfError::Odd)?,
        ))
    }

    /// Trade an approved code's secret for a session: its token, and whose it is.
    pub async fn session_for(
        &self,
        upstream: &str,
        secret: &str,
    ) -> Result<(String, Account), JfError> {
        let v = self
            .call(
                upstream,
                Method::POST,
                "/Users/AuthenticateWithQuickConnect",
                None,
                Some(json!({ "Secret": secret })),
            )
            .await?;
        let t = text(&v, "AccessToken").ok_or(JfError::Odd)?;
        let t = token(&t).ok_or(JfError::Odd)?.to_string();
        let who = v.get("User").and_then(account).ok_or(JfError::Odd)?;
        Ok((t, who))
    }

    /// End a session n3xu5 opened for itself.
    pub async fn end_session(&self, upstream: &str, session: &str) -> Result<(), JfError> {
        self.call(
            upstream,
            Method::POST,
            "/Sessions/Logout",
            Some(session),
            None,
        )
        .await
        .map(drop)
    }

    /// Whose session `session` is; `None` when Jellyfin doesn't know it. An API key belongs to
    /// nobody, and Jellyfin answers it 400: also `None`.
    pub async fn whose(&self, upstream: &str, session: &str) -> Result<Option<String>, JfError> {
        match self
            .call(upstream, Method::GET, "/Users/Me", Some(session), None)
            .await
        {
            Ok(v) => Ok(Some(account(&v).ok_or(JfError::Odd)?.id)),
            Err(JfError::Refused(400 | 401 | 403 | 404)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Make an API key with an administrator's session. `app` names it in Jellyfin's dashboard
    /// and must be new, since that is how it is found again.
    pub async fn new_key(
        &self,
        upstream: &str,
        session: &str,
        app: &str,
    ) -> Result<String, JfError> {
        self.call(
            upstream,
            Method::POST,
            &format!("/Auth/Keys?app={app}"),
            Some(session),
            None,
        )
        .await?;
        let v = self
            .call(upstream, Method::GET, "/Auth/Keys", Some(session), None)
            .await?;
        v.get("Items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|k| k.get("AppName").and_then(Value::as_str) == Some(app))
            .and_then(|k| text(k, "AccessToken"))
            .and_then(|t| token(&t).map(str::to_string))
            .ok_or(JfError::Odd)
    }

    pub async fn drop_key(&self, upstream: &str, key: &str) -> Result<(), JfError> {
        self.call(
            upstream,
            Method::DELETE,
            &format!("/Auth/Keys/{key}"),
            Some(key),
            None,
        )
        .await
        .map(drop)
    }

    pub async fn accounts(&self, upstream: &str, key: &str) -> Result<Vec<Account>, JfError> {
        let v = self
            .call(upstream, Method::GET, "/Users", Some(key), None)
            .await?;
        Ok(v.as_array()
            .ok_or(JfError::Odd)?
            .iter()
            .filter_map(account)
            .collect())
    }

    /// Make an ordinary account with a password nobody knows: its owner signs in through n3xu5.
    pub async fn new_account(
        &self,
        upstream: &str,
        key: &str,
        name: &str,
    ) -> Result<Account, JfError> {
        let v = self
            .call(
                upstream,
                Method::POST,
                "/Users/New",
                Some(key),
                Some(json!({ "Name": name, "Password": crate::idp::new_token() })),
            )
            .await?;
        let made = account(&v).ok_or(JfError::Odd)?;
        // Not listed on the sign-in screen (12.0's default; older ones list a new account).
        if let Some(Value::Object(mut policy)) = v.get("Policy").cloned() {
            policy.insert("IsHidden".into(), json!(true));
            policy.insert("IsAdministrator".into(), json!(false));
            // Jellyfin's own default never locks an account. This one's password is 256 random
            // bits, but its owner can set another.
            policy.insert("LoginAttemptsBeforeLockout".into(), json!(LOCK_AFTER));
            let set = self
                .call(
                    upstream,
                    Method::POST,
                    &format!("/Users/{}/Policy", made.id),
                    Some(key),
                    Some(Value::Object(policy)),
                )
                .await;
            if let Err(e) = set {
                // Half made: its name would stand in the way of the next try.
                let _ = self.delete_account(upstream, key, &made.id).await;
                return Err(e);
            }
        }
        Ok(Account {
            admin: false,
            ..made
        })
    }

    /// Limit a child's account: what is rated up to `rating`, out of what its adult sees; nothing
    /// without a rating; and no way to take a film along, where nobody counts the minutes. The
    /// rating that it has now, which is never above the adult's own.
    pub async fn limit_child(
        &self,
        upstream: &str,
        key: &str,
        child: &str,
        adult: &str,
        rating: i64,
    ) -> Result<i64, JfError> {
        let policy = async |user: &str| {
            let at = format!("/Users/{user}");
            let v = self
                .call(upstream, Method::GET, &at, Some(key), None)
                .await?;
            match v.get("Policy") {
                Some(Value::Object(p)) => Ok(p.clone()),
                _ => Err(JfError::Odd),
            }
        };
        let (theirs, mut its) = (policy(adult).await?, policy(child).await?);
        let rating = match theirs.get("MaxParentalRating") {
            None | Some(Value::Null) => rating,
            Some(most) => most.as_i64().ok_or(JfError::Odd)?.clamp(0, rating),
        };
        // What isn't said mustn't pass for "everything".
        if !theirs
            .get("EnableAllFolders")
            .is_some_and(Value::is_boolean)
            || theirs.get("IsDisabled") == Some(&Value::Bool(true))
        {
            return Err(JfError::Odd);
        }
        for k in FROM_THE_ADULT {
            its.remove(k);
            its.extend(theirs.get(k).map(|v| (k.to_string(), v.clone())));
        }
        let Value::Object(limits) = json!({
            "IsAdministrator": false,
            "MaxParentalRating": rating,
            "BlockUnratedItems": ["Movie", "Trailer", "Series", "Music", "Book", "LiveTvChannel", "LiveTvProgram", "ChannelContent", "Other"],
            "EnableContentDownloading": false,
            "EnableLiveTvAccess": false,
            "EnablePublicSharing": false,
            "EnableSharedDeviceControl": false,
            "SyncPlayAccess": "None",
        }) else {
            return Err(JfError::Odd);
        };
        its.extend(limits);
        let at = format!("/Users/{child}/Policy");
        let its = Some(Value::Object(its));
        self.call(upstream, Method::POST, &at, Some(key), its)
            .await?;
        Ok(rating)
    }

    /// What is playing now, on every device that has said so in the last minute and a half. Apps
    /// say it every ten seconds or so while a film is open, and when it is paused.
    pub async fn playing(&self, upstream: &str, key: &str) -> Result<Vec<Playing>, JfError> {
        let path = "/Sessions?activeWithinSeconds=90";
        let v = self
            .call(upstream, Method::GET, path, Some(key), None)
            .await?;
        Ok(v.as_array()
            .ok_or(JfError::Odd)?
            .iter()
            .filter(|s| s.get("NowPlayingItem").is_some_and(|i| !i.is_null()))
            .filter(|s| s.pointer("/PlayState/IsPaused") != Some(&Value::Bool(true)))
            .filter_map(|s| {
                Some(Playing {
                    user: id(&text(s, "UserId")?)?,
                    session: text(s, "Id").filter(|i| hex(i))?,
                })
            })
            .collect())
    }

    /// Show words on a device's screen.
    pub async fn say(
        &self,
        upstream: &str,
        key: &str,
        session: &str,
        to: &str,
        words: &str,
    ) -> Result<(), JfError> {
        let body = json!({ "Header": to, "Text": words, "TimeoutMs": 15000 });
        let path = format!("/Sessions/{session}/Message");
        self.call(upstream, Method::POST, &path, Some(key), Some(body))
            .await
            .map(drop)
    }

    /// Stop what a device is playing.
    pub async fn stop(&self, upstream: &str, key: &str, session: &str) -> Result<(), JfError> {
        let path = format!("/Sessions/{session}/Playing/Stop");
        self.call(upstream, Method::POST, &path, Some(key), None)
            .await
            .map(drop)
    }

    pub async fn delete_account(
        &self,
        upstream: &str,
        key: &str,
        user: &str,
    ) -> Result<(), JfError> {
        match self
            .call(
                upstream,
                Method::DELETE,
                &format!("/Users/{user}"),
                Some(key),
                None,
            )
            .await
        {
            Err(JfError::Refused(404)) => Ok(()),
            r => r.map(drop),
        }
    }

    /// Let the device showing `code` in as `user`.
    pub async fn approve(
        &self,
        upstream: &str,
        key: &str,
        code: &str,
        user: &str,
    ) -> Result<(), JfError> {
        let v = self
            .call(
                upstream,
                Method::POST,
                &format!("/QuickConnect/Authorize?code={code}&userId={user}"),
                Some(key),
                None,
            )
            .await?;
        if v == Value::Bool(true) {
            Ok(())
        } else {
            Err(JfError::Refused(404))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_codes_and_tokens() {
        let want = "505e10d727c5464094abf9fdc6d69acb";
        assert_eq!(
            id("505E10D7-27C5-4640-94AB-F9FDC6D69ACB").as_deref(),
            Some(want)
        );
        assert_eq!(id(want).as_deref(), Some(want));
        assert_eq!(id("505e"), None);
        assert_eq!(code("123 456").as_deref(), Some("123456"));
        assert_eq!(code("12345"), None);
        assert_eq!(code("12345a"), None);
        assert_eq!(token(want), Some(want));
        assert_eq!(token("505e10d727c5464094abf9fdc6d69acb\r\nX: y"), None);
    }
}
