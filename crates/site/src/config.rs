//! A site's one config file. No secrets in it: the client secret comes from the environment
//! variable it names (systemd `EnvironmentFile=` or `LoadCredential=`).
//!
//! ```toml
//! listen = "127.0.0.1:8090"
//! origin = "https://campus.n3xu5.art"
//! database = "/var/lib/opencampus/site.db"
//! session_hours = 12
//!
//! [sign_in]
//! issuer = "https://sso.n3xu5.art"
//! client_id = "campus"
//! secret_env = "OC_OIDC_SECRET"
//! scope = "openid profile groups"
//! ```

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub listen: SocketAddr,
    /// The public origin, `https://host` with no path: the callback is `<origin>/auth/callback`.
    pub origin: String,
    pub database: PathBuf,
    #[serde(default = "default_session_hours")]
    pub session_hours: i64,
    pub sign_in: SignIn,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignIn {
    #[serde(default = "default_issuer")]
    pub issuer: String,
    pub client_id: String,
    /// The environment variable holding the client secret (never the secret itself).
    pub secret_env: String,
    #[serde(default = "default_scope")]
    pub scope: String,
}

fn default_session_hours() -> i64 {
    12
}

fn default_issuer() -> String {
    "https://sso.n3xu5.art".into()
}

fn default_scope() -> String {
    "openid profile".into()
}

impl Config {
    pub fn load(path: impl AsRef<Path>) -> anyhow::Result<Config> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("reading {}: {e}", path.display()))?;
        Config::parse(&text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
    }

    pub fn parse(text: &str) -> anyhow::Result<Config> {
        let c: Config = toml::from_str(text)?;
        let origin = url::Url::parse(&c.origin)?;
        let bare = origin.path() == "/" && origin.query().is_none() && origin.fragment().is_none();
        if !bare || c.origin.ends_with('/') {
            anyhow::bail!(
                "origin must be scheme://host[:port] with no path: {}",
                c.origin
            );
        }
        if origin.scheme() != "https" && origin.host_str() != Some("localhost") {
            anyhow::bail!("origin must be https (or http://localhost for development)");
        }
        if !(1..=24 * 30).contains(&c.session_hours) {
            anyhow::bail!("session_hours must be 1 to 720");
        }
        Ok(c)
    }

    pub fn redirect_uri(&self) -> String {
        format!("{}/auth/callback", self.origin)
    }

    pub(crate) fn client_secret(&self) -> Option<String> {
        std::env::var(&self.sign_in.secret_env).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
listen = "127.0.0.1:8090"
origin = "https://campus.example"
database = "/tmp/x.db"
[sign_in]
client_id = "campus"
secret_env = "X_SECRET"
"#;

    #[test]
    fn defaults_fill_in() {
        let c = Config::parse(GOOD).unwrap();
        assert_eq!(c.session_hours, 12);
        assert_eq!(c.sign_in.issuer, "https://sso.n3xu5.art");
        assert_eq!(c.sign_in.scope, "openid profile");
        assert_eq!(c.redirect_uri(), "https://campus.example/auth/callback");
    }

    #[test]
    fn bad_origins_unknown_keys_and_a_secret_in_the_file_are_refused() {
        for origin in [
            "https://a.example/",
            "https://a.example/x",
            "http://a.example",
            "a.example",
        ] {
            assert!(
                Config::parse(&GOOD.replace("https://campus.example", origin)).is_err(),
                "{origin}"
            );
        }
        assert!(
            Config::parse(&GOOD.replace("https://campus.example", "http://localhost:8090")).is_ok()
        );
        let with_secret = GOOD.replace(
            "secret_env = \"X_SECRET\"",
            "secret_env = \"X\"\nsecret = \"oops\"",
        );
        assert!(Config::parse(&with_secret).is_err());
    }
}
