//! Loads `scenarios/seed.json`, the fixture both the JS reference and `n3xu5d` start from in
//! test mode. Mirrors what `scripts/ref-server.mjs` inserts, so both servers hold the same
//! state.

use std::collections::BTreeMap;

use serde::Deserialize;
use sqlx::SqlitePool;

use crate::config::RateLimits;
use crate::session::sha256_hex;

#[derive(Debug, Clone, Deserialize)]
pub struct Seed {
    pub session_cookie: String,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub rate_limits: RateLimits,
    pub users: Vec<SeedUser>,
    #[serde(default)]
    pub crew_emails: Vec<SeedEmail>,
    /// OIDC clients (n3xu5d only; the reference's seed loader ignores this key).
    #[serde(default)]
    pub oidc_clients: Vec<SeedClient>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SeedClient {
    pub client_id: String,
    /// Absent for a public client.
    pub secret: Option<String>,
    pub redirects: Vec<String>,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub require_scope: String,
    #[serde(default)]
    pub first_party: bool,
    #[serde(default)]
    pub pkce_optional: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SeedUser {
    pub handle: String,
    pub role: String,
    pub session: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SeedEmail {
    pub address: String,
    pub handle: String,
    pub forward_to: String,
}

impl Seed {
    pub fn from_json(text: &str) -> serde_json::Result<Seed> {
        serde_json::from_str(text)
    }

    /// Insert the seed's users, sessions and crew addresses. Users without a password get
    /// the same unusable placeholder hash as the reference seed (`x`), which `verify` rejects.
    pub async fn apply(&self, db: &SqlitePool) -> sqlx::Result<()> {
        let mut ids = BTreeMap::new();
        for u in &self.users {
            let pass_hash = u
                .password
                .as_deref()
                .map_or_else(|| "x".to_string(), n3xu5_auth::password::hash);
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO users (handle, pass_hash, role) VALUES (?, ?, ?) RETURNING id",
            )
            .bind(&u.handle)
            .bind(pass_hash)
            .bind(&u.role)
            .fetch_one(db)
            .await?;
            ids.insert(u.handle.clone(), id);
            if let Some(token) = &u.session {
                sqlx::query(
                    "INSERT INTO sessions (token_hash, user_id, stage, expires_at) VALUES (?, ?, 'full', 9999999999)",
                )
                .bind(sha256_hex(token))
                .bind(id)
                .execute(db)
                .await?;
            }
        }
        for e in &self.crew_emails {
            sqlx::query("INSERT INTO crew_emails (address, user_id, forward_to) VALUES (?, ?, ?)")
                .bind(&e.address)
                .bind(ids.get(&e.handle).copied())
                .bind(&e.forward_to)
                .execute(db)
                .await?;
        }
        for c in &self.oidc_clients {
            sqlx::query(
                "INSERT INTO sso_clients (rp_id, secret_hash, redirects, require_scope, label,
                                          oidc, pkce_optional, first_party, public)
                 VALUES (?, ?, ?, ?, ?, 1, ?, ?, ?)",
            )
            .bind(&c.client_id)
            .bind(c.secret.as_deref().map(sha256_hex).unwrap_or_default())
            .bind(serde_json::to_string(&c.redirects).expect("strings"))
            .bind(&c.require_scope)
            .bind(&c.label)
            .bind(c.pkce_optional)
            .bind(c.first_party)
            .bind(c.secret.is_none())
            .execute(db)
            .await?;
        }
        // Rows the reference's harness gets from seed migrations the baseline leaves out
        // (0003_savug_seed, 0014_agent_credentials), so pages listing groups and projects match.
        sqlx::query("INSERT OR IGNORE INTO projects (id, name) VALUES ('savannah-underground', 'Savannah Underground Tours')")
            .execute(db)
            .await?;
        sqlx::query("INSERT OR IGNORE INTO mail_groups (name) VALUES ('agents')")
            .execute(db)
            .await?;
        Ok(())
    }
}
