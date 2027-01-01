//! `n3xu5d` configuration (TOML). Nothing here names a tenant domain by default: tenants are
//! data, so the binary can serve any instance (constraint 1, `tasks/00-RESTACK.md`).

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Where to listen, e.g. `127.0.0.1:8080` (Caddy terminates TLS in front).
    pub listen: SocketAddr,
    /// Holds `n3xu5.db` and `objects/`. Ignored in test mode (everything is in memory).
    #[serde(default = "default_data_dir")]
    pub data_dir: PathBuf,
    /// `static/` from this workspace: `js/`, `vendor/`, `MANIFEST.json`.
    #[serde(default = "default_static_dir")]
    pub static_dir: PathBuf,
    /// Take the client IP from the left-most `X-Forwarded-For` entry. Only true behind a
    /// proxy that sets it (Caddy); otherwise the peer address is used.
    #[serde(default)]
    pub trust_forwarded: bool,
    /// File holding the instance sealing key (64 hex characters = 32 bytes) that seals TOTP
    /// secrets at rest. Keep it **outside** `data_dir`, so a copy of the database alone doesn't
    /// reveal them. Required outside test mode; in test mode a random key is used when absent.
    pub secrets_key_file: Option<PathBuf>,
    /// The OIDC signing key: a private ES256 JWK (`{"kty":"EC","crv":"P-256","x","y","d"}`,
    /// optional `kid`), the format the reference's `scripts/oidc-keygen.mjs` writes. Generated
    /// offline by Nova, never by an assistant. Without it the OIDC endpoints answer 503 (test
    /// mode uses a random key instead).
    pub oidc_signing_key_file: Option<PathBuf>,
    /// The previous signing key's public JWK (with its `kid`), kept in the JWKS during a
    /// rotation so tokens it signed still verify.
    pub oidc_signing_key_prev_file: Option<PathBuf>,
    /// Test mode: in-memory DB and store loaded from `seed`, and `POST /__test/reset`.
    /// **Never** in production.
    #[serde(default)]
    pub test_mode: bool,
    /// The shared fixture (`scenarios/seed.json`); required in test mode.
    pub seed: Option<PathBuf>,
    /// Instance variables the handlers read (the reference's wrangler `[vars]`). In test mode
    /// the seed's `env` replaces these.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Requests per period, per client IP. In test mode the seed's `rate_limits` replace these.
    #[serde(default)]
    pub rate_limits: RateLimits,
    /// The password split (`docs/design/PASSWORD-SPLIT.md`). Past this switch accounts move at
    /// their next sign-in, and old code can't sign them in.
    #[serde(default)]
    pub password_split: bool,
    /// With the split on, an account still on its old hash (`auth_v = 0`) signs in with its
    /// password until this time (Unix seconds), and after it only through recovery, so
    /// `/login/salt` stops telling old accounts apart (Nova, 2026-11-18). End of 2026-12-31 UTC.
    #[serde(default = "password_v0_until")]
    pub password_v0_until: u64,
    #[serde(default, rename = "tenant")]
    pub tenants: Vec<TenantConfig>,
    /// Upstream sign-in providers (`docs/design/UPSTREAM-SIGNIN.md` §2). None unless listed.
    #[serde(default, rename = "upstream")]
    pub upstreams: Vec<UpstreamConfig>,
    /// The global security floor (D-22): projects may only tighten it.
    #[serde(default)]
    pub security: SecurityConfig,
    /// Outbound mail (email sign-in codes). Absent: nothing is sent and email codes aren't
    /// offered. Test mode never sends: everything goes to an in-memory outbox.
    pub mail: Option<MailConfig>,
    /// The hybrid mail bridge (RS-41): `email-gate` POSTs each stored ciphertext to
    /// `/internal/mail`, signed with the ed25519 key only it holds. Absent: the route is a 404.
    pub mail_bridge: Option<MailBridgeConfig>,
    /// Encrypted file storage (RS-27).
    #[serde(default)]
    pub files: FilesConfig,
    /// Members' public pages (RS-32).
    #[serde(default)]
    pub pages: PagesConfig,
    /// Who can make an account at the IdP's `/join`.
    #[serde(default)]
    pub join: JoinConfig,
    /// The warrant canary at `/canary` (D-29). Absent: no canary page.
    pub canary: Option<CanaryConfig>,
    /// Operator alerts (`crate::alerts`). Absent: none are sent.
    pub alerts: Option<AlertsConfig>,
    /// What the co-op is raising money for, shown on `/finances` (none: the reference's page).
    #[serde(default)]
    pub finances: FinancesConfig,
    /// Member sites published from WebCraft (MEMBER-SITES.md §7).
    #[serde(default)]
    pub sites: SitesConfig,
    /// Members' own Jellyfin servers at `media.<handle>.<co-op>` (MEDIA-LINKS.md). Absent: off,
    /// and `/watch` is a 404.
    pub media: Option<MediaConfig>,
    /// The page to find and play podcasts (PODCASTS.md). Absent: off, and `/podcasts` is a 404.
    pub podcasts: Option<PodcastsConfig>,
    /// Every other limit, by area (`limits.rs`). Each defaults to its old fixed value.
    #[serde(default)]
    pub limits: crate::limits::Limits,
}

/// `[podcasts]`: the podcast page. Being there turns it on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PodcastsConfig {
    /// The index for search that `deploy/podcasts-index.sh` makes. Default:
    /// `<data_dir>/podcasts/index.db`. Without the file, the page has no search.
    #[serde(default)]
    pub index: Option<PathBuf>,
    /// The most memory for the copies of feeds. Default: 128 MiB.
    #[serde(default = "default_podcasts_cache")]
    pub cache_bytes: usize,
    /// The most that the sealed podcast lists of one member take. Default: 4 MiB.
    #[serde(default = "default_podcasts_lists")]
    pub lists_max_bytes: usize,
    /// This server's own public addresses. A feed that leads to one is refused.
    #[serde(default)]
    pub own_addresses: Vec<std::net::IpAddr>,
}

fn default_podcasts_lists() -> usize {
    4 << 20
}

fn default_podcasts_cache() -> usize {
    128 << 20
}

/// `[media]`: links to members' own Jellyfin servers. Being there turns them on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaConfig {
    /// The addresses a member's Jellyfin may be at, as `<ip>/<bits>` (IPv4). Default: the
    /// tailnet, `100.64.0.0/10`. Nothing else on the server's networks can be reached.
    #[serde(default = "default_media_networks")]
    pub networks: Vec<String>,
    /// Addresses by name that may be used too, exactly as written here (`caddy:8097`): for one
    /// that something beside n3xu5d passes on, like a tunnel's end in the web server.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// Any member may put their own Jellyfin at a n3xu5 address, with no operator's help. Every
    /// film watched through one crosses this server (MEDIA-LINKS.md §1). Default: no.
    #[serde(default)]
    pub members: bool,
    /// Adults on a link may make profiles for children, with limits (MEDIA-LINKS.md §11). Off,
    /// profiles made before open nothing. Default: no.
    #[serde(default)]
    pub kids: bool,
    /// Where members get the `n3xu5-link` program.
    #[serde(default = "default_media_program")]
    pub program: String,
}

fn default_media_program() -> String {
    "https://github.com/n3xu5-art/n3xu5-rs/tree/main/bins/n3xu5-link".into()
}

fn default_media_networks() -> Vec<String> {
    vec!["100.64.0.0/10".into()]
}

/// The machine bounds on member sites (MEMBER-SITES.md §7; D-47, D-52).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SitesConfig {
    /// Bytes in any one file (default 25 MiB).
    #[serde(default = "default_site_file")]
    pub max_file_bytes: u64,
    /// Files in one version (default 10,000).
    #[serde(default = "default_site_files")]
    pub max_files: usize,
    /// Unfinished drafts one site may have open at once (default 5). Each is dropped a day
    /// after it was made if it still isn't finished.
    #[serde(default = "default_open_drafts")]
    pub open_drafts: i64,
    /// Days a draft's link works after `finish` or `link` (default 90).
    #[serde(default = "default_draft_link_days")]
    pub draft_link_days: i64,
    /// `Host` values, besides loopback, that `/tls/ask` answers: where Caddy reaches n3xu5d on
    /// the box's private container network (default `n3xu5d:8080`). Never a public name.
    #[serde(default = "default_tls_ask_hosts")]
    pub tls_ask_hosts: Vec<String>,
}

impl Default for SitesConfig {
    fn default() -> SitesConfig {
        SitesConfig {
            max_file_bytes: default_site_file(),
            max_files: default_site_files(),
            open_drafts: default_open_drafts(),
            draft_link_days: default_draft_link_days(),
            tls_ask_hosts: default_tls_ask_hosts(),
        }
    }
}

fn default_site_file() -> u64 {
    25 * 1024 * 1024
}

fn default_site_files() -> usize {
    10_000
}

fn default_open_drafts() -> i64 {
    5
}

fn default_draft_link_days() -> i64 {
    90
}

fn default_tls_ask_hosts() -> Vec<String> {
    vec!["n3xu5d:8080".into()]
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinancesConfig {
    #[serde(default)]
    pub goal: Vec<GoalConfig>,
}

/// One funding goal: e.g. moving the core instance to a privacy-respecting host.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalConfig {
    pub title: String,
    /// US dollars a month (the ledger's unit).
    pub monthly_usd: f64,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlertsConfig {
    /// A full ntfy topic URL, e.g. `https://ntfy.example/<topic>`. Treat it as a secret.
    pub ntfy_url: String,
}

/// A clearsigned statement the operator re-signs on a schedule (`scripts/canary-sign.sh`). The
/// page verifies it against `signer` on every view and says plainly when it's overdue or doesn't
/// verify: silence or staleness is the signal.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanaryConfig {
    /// The clearsigned canary (`gpg --clearsign` output), uploaded by the operator.
    pub signed: PathBuf,
    /// The only public key whose signature counts (armored).
    pub signer: PathBuf,
    /// The canary is due again this many days after it was signed.
    #[serde(default = "default_canary_days")]
    pub every_days: i64,
}

fn default_canary_days() -> i64 {
    30
}

/// Sign-up (Nova, 2026-11-04): anyone may join as a member when `open`; crew and admin
/// accounts, grants and group memberships still come only from invites.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinConfig {
    /// `false` (the reference's behaviour): an invite is required.
    #[serde(default)]
    pub open: bool,
    /// Accounts made without an invite, across the whole instance, per rolling hour. A flood of
    /// sign-ups stops here (each also spends the client's sign-in rate limit).
    #[serde(default = "default_open_per_hour")]
    pub open_per_hour: i64,
}

impl Default for JoinConfig {
    fn default() -> JoinConfig {
        JoinConfig {
            open: false,
            open_per_hour: default_open_per_hour(),
        }
    }
}

fn default_open_per_hour() -> i64 {
    60
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PagesConfig {
    /// Members' HTML pages may run scripts (games, toys, art), inside the sandbox described in
    /// `crate::user_pages`. `false` adds `script-src 'none'` to every member page.
    #[serde(default = "yes")]
    pub scripts: bool,
    /// Bytes per page (the reference: 200 KiB).
    #[serde(default = "default_page_bytes")]
    pub max_bytes: usize,
    /// Project pages per member, besides the homepage (the reference: 3).
    #[serde(default = "default_project_pages")]
    pub max_project_pages: i64,
    /// Whether members who joined without an invite (`[join] open`) may publish pages. Off by
    /// default: the content policy's "duties before live" asks for automated abuse-image
    /// matching before strangers' uploads are served publicly, and that isn't built yet.
    #[serde(default)]
    pub open_signup_publish: bool,
}

impl Default for PagesConfig {
    fn default() -> PagesConfig {
        PagesConfig {
            scripts: true,
            max_bytes: default_page_bytes(),
            max_project_pages: default_project_pages(),
            open_signup_publish: false,
        }
    }
}

fn yes() -> bool {
    true
}

fn default_page_bytes() -> usize {
    200 * 1024
}

fn default_project_pages() -> i64 {
    3
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilesConfig {
    /// Bytes each member may store unless their account sets its own quota (`users.files_quota`).
    /// The reference's 10 GiB matched R2's free tier; on a VPS, size it to the disk.
    #[serde(default = "default_files_quota")]
    pub default_quota: i64,
    /// Quota for accounts made by open sign-up (`[join] open`), written onto the account when
    /// it's made. Absent: they get `default_quota` like everyone else.
    pub open_signup_quota: Option<i64>,
    /// Uploads (files, pages, incoming mail) are refused while the data directory's disk has
    /// less free space than this, so a full disk can't take the database down with it. 0 turns
    /// the guard off.
    #[serde(default = "default_min_free")]
    pub min_free_bytes: u64,
    /// A bucket for Drive and group files, sealed (STORAGE.md). Absent: they stay in `data_dir`.
    pub remote: Option<crate::remote_files::RemoteConfig>,
}

fn default_min_free() -> u64 {
    2 * 1024 * 1024 * 1024
}

impl Default for FilesConfig {
    fn default() -> FilesConfig {
        FilesConfig {
            default_quota: default_files_quota(),
            open_signup_quota: None,
            min_free_bytes: default_min_free(),
            remote: None,
        }
    }
}

fn default_files_quota() -> i64 {
    10_737_418_240
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailBridgeConfig {
    /// `email-gate`'s ed25519 public key: 32 bytes, base64 (`n3x mail-bridge keygen` prints it).
    pub public_key: String,
    /// How far a request's timestamp may be from now, in seconds.
    #[serde(default = "default_bridge_skew")]
    pub max_skew: i64,
    /// Role addresses on the email domain whose mail n3xu5d keeps for admins, as local parts
    /// (`["abuse", "security", "webmaster", "postmaster"]`). Empty (the default): none, and
    /// those addresses bounce as before (docs/design/ROLE-MAILBOXES.md). `["*"]`: each name under
    /// `[inbox …]` in `crates/core/reserved-names.txt` that no member has.
    #[serde(default)]
    pub role_addresses: Vec<String>,
}

fn default_bridge_skew() -> i64 {
    300
}

/// `[mail]`: the hybrid-phase relay (`tasks/00-RESTACK.md`, D-6), as the reference uses it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailConfig {
    pub relay: Relay,
    /// The relay API key, alone in a file (never in this config).
    pub api_key_file: PathBuf,
    /// The sending address; must be verified at the relay (the reference: `@n3xu5.art`).
    pub from: String,
    #[serde(default = "default_from_name")]
    pub from_name: String,
    /// Override the relay's API URL (tests point it at a local server).
    #[serde(default)]
    pub endpoint: Option<String>,
}

fn default_from_name() -> String {
    "n3xu5".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Relay {
    Resend,
    Brevo,
}

/// `[security.members]` and `[security.crew]` (crew and admins). Defaults: D-19 (crew and
/// admins need a second factor, members don't) with the reference's 24 h sessions.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityConfig {
    #[serde(default = "FloorConfig::members")]
    pub members: FloorConfig,
    #[serde(default = "FloorConfig::crew")]
    pub crew: FloorConfig,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        SecurityConfig {
            members: FloorConfig::members(),
            crew: FloorConfig::crew(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorConfig {
    /// `optional` · `required` · `phishing_resistant`.
    pub second_factor: String,
    /// Methods allowed at all; passkeys are always added. Default: every method.
    #[serde(default)]
    pub allowed: Option<Vec<String>>,
    #[serde(default = "default_session_hours")]
    pub max_session_hours: u32,
    /// Sensitive access needs a sign-in at most this old. Default: none.
    #[serde(default)]
    pub reauth_within_minutes: Option<u32>,
}

fn default_session_hours() -> u32 {
    24
}

impl FloorConfig {
    fn members() -> FloorConfig {
        FloorConfig {
            second_factor: "optional".into(),
            allowed: None,
            max_session_hours: 24,
            reauth_within_minutes: None,
        }
    }

    fn crew() -> FloorConfig {
        FloorConfig {
            second_factor: "required".into(),
            ..FloorConfig::members()
        }
    }

    /// The floor as [`n3xu5_core::security::Requirements`], or why it's invalid.
    pub fn requirements(&self) -> Result<n3xu5_core::security::Requirements, String> {
        use n3xu5_core::security::{Method, Methods, Requirements};
        let level = self
            .second_factor
            .parse()
            .map_err(|e| format!("second_factor: {e}"))?;
        let allowed = match &self.allowed {
            None => Methods::all(),
            Some(list) => {
                let mut m = Methods::NONE;
                for name in list {
                    m = m.with(
                        name.parse::<Method>()
                            .map_err(|e| format!("allowed: {e}"))?,
                    );
                }
                m
            }
        };
        if self.max_session_hours == 0 {
            return Err("max_session_hours must be at least 1".into());
        }
        Ok(Requirements::new(
            level,
            allowed,
            self.max_session_hours * 3600,
            self.reauth_within_minutes.map(|m| m * 60),
        ))
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TenantConfig {
    /// The `Host` this tenant answers on, e.g. `n3xu5.art`.
    pub domain: String,
    pub kind: TenantKind,
    /// **Test mode only:** the origin browsers and clients reach this tenant at locally, e.g.
    /// `http://sso.n3xu5.localhost:8080`, used wherever the server writes its own address (the
    /// issuer, links, redirects). Its host must be `domain`. Default `https://<domain>`; refused
    /// outside test mode.
    #[serde(default)]
    pub origin: Option<String>,
    /// `idp` only: the domain of members' derived addresses (`{handle}@…`) for the OIDC
    /// `email` claim when they have no mailbox. Unset: no derived address is claimed.
    #[serde(default)]
    pub email_domain: Option<String>,
    /// `coop`/`persona`: the IdP tenant (a `kind = "idp"` domain in this config) whose sign-in
    /// this site uses. Every `/<app>/login` here redirects there (RS-22g).
    #[serde(default)]
    pub idp: Option<String>,
    /// This site's OIDC `client_id` at that IdP: a public, first-party client whose redirect is
    /// `https://<domain>/auth/callback`.
    #[serde(default)]
    pub sso_client: Option<String>,
    /// This site's native client's OIDC `client_id`: a public client with a loopback redirect,
    /// which `POST /auth/native` trades an ID token for an API session. Absent: that's a 404.
    #[serde(default)]
    pub native_client: Option<String>,
    /// `coop` only: this site's forum, linked from the home page and the bar. Absent: no link.
    #[serde(default)]
    pub forum: Option<String>,
    /// `coop` only: serve members' public pages at `<handle>.<domain>` (the reference's
    /// `n3xu5-pages` worker on `*.n3xu5.art`). Exact tenants (`sso.…`, `beta.…`) still win.
    #[serde(default)]
    pub user_pages: bool,
    /// `persona` with `idp` only: this host is a private portal (RS-32, the reference's
    /// `management-portal`): static pages plus `/media/*`, for members holding a grant.
    #[serde(default)]
    pub portal: Option<PortalConfig>,
    /// `office` only: which co-op site may use these apps, and where they are.
    #[serde(default)]
    pub office: Option<OfficeConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfficeConfig {
    /// The co-op tenant (its domain) whose pages may frame the apps.
    pub parent: String,
    /// What `scripts/fetch-office.sh` unpacked (`MANIFEST.json` plus `<app>/<version>/`).
    #[serde(default = "default_office_assets")]
    pub assets: PathBuf,
    /// Local testing over `http://*.localhost` only: the origins browsers see for the co-op
    /// site and this host (default `https://<domain>`).
    #[serde(default)]
    pub parent_origin: Option<String>,
    #[serde(default)]
    pub origin: Option<String>,
}

fn default_office_assets() -> PathBuf {
    PathBuf::from("static/office")
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalConfig {
    /// The portal's static pages (the reference's `public/`).
    pub assets: PathBuf,
    /// The grant scope that opens it (issued from `/admin`); admins always can.
    #[serde(default = "default_portal_scope")]
    pub scope: String,
}

fn default_portal_scope() -> String {
    "portal:management".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TenantKind {
    /// The co-op apex: accounts, mail, calendar, board, SSO/OIDC (the reference's auth worker).
    Coop,
    /// A persona homepage (e.g. `n0v4-n3xu5.art`); static sites and enabled modules (RS-36).
    Persona,
    /// The identity provider (`sso.n3xu5.art`): the only origin that shows a password field
    /// (`tasks/00-RESTACK.md` § Identity).
    Idp,
    /// The office origin (RS-70): ArtCraft's pinned web apps and our relay, nothing else
    /// (`crate::office`). Needs `[tenant.office]`.
    Office,
    /// A member's public site, `<handle>.<coop domain>` (RS-32). Not configured directly: a
    /// `coop` tenant with `user_pages = true` makes every host one label under it one of these.
    #[serde(skip)]
    UserPages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub limit: u32,
    pub period: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateLimits {
    /// Login / verify / register / OIDC token (the reference's `RL_AUTH`).
    #[serde(rename = "RL_AUTH")]
    pub auth: Limit,
    /// Guest contact messages (`RL_MSG`).
    #[serde(rename = "RL_MSG")]
    pub msg: Limit,
    /// OIDC code redemption per authenticated confidential client (D-31). Not in the
    /// reference, which counts `/oidc/token` against `RL_AUTH` per IP: a relying party redeems
    /// from its own server, so that made every member signing in through one site share one
    /// IP's five a minute. Absent from older configs, hence the default.
    #[serde(rename = "RL_TOKEN", default = "default_token_limit")]
    pub token: Limit,
    /// Retired by D-52 (members' mail isn't capped; abuse reports slow a sender instead). Read
    /// and ignored so a config that still sets it starts; drop it from the server's config,
    /// then from here.
    #[serde(rename = "RL_SEND", default)]
    pub retired_send: Option<Limit>,
    /// Site-wide cap on outbound member mail, below the relay's own daily limit (Resend's free
    /// tier is 100 a day) so one abuser can't stop everyone's mail. Counts every member send,
    /// crew and admins included, since they use the same relay quota; blocks members and crew
    /// once reached, but never admins, so the operator can always send. System mail (sign-in
    /// codes, recovery) doesn't go through this path: it isn't counted and isn't blocked. Kept
    /// in memory like the other limits, so a restart resets the count. Absent from older
    /// configs, hence the default.
    #[serde(rename = "RL_SEND_SITE", default = "default_send_site_limit")]
    pub send_site: Limit,
    /// Retired by D-52, like `RL_SEND`: new accounts send at once.
    #[serde(rename = "SEND_MIN_AGE", default)]
    pub retired_send_min_age: Option<u64>,
    /// The notes doorbell (D-54, RS-138): mail to a site's people that notes came. One budget
    /// per site, outside `RL_SEND_SITE`, so a busy site can't use up the members' share.
    #[serde(rename = "RL_DOORBELL", default = "default_doorbell_limit")]
    pub doorbell: Limit,
    /// Requests to live member sites, per client IP (IPv6 by /64) (RS-136). Generous: a page
    /// load fetches many files; this only stops one client making the server work for ever.
    #[serde(rename = "RL_SITE_READ", default = "default_site_read_limit")]
    pub site_read: Limit,
    /// Game pages that replay a link or run a computer's move, per client IP (IPv6 by /64)
    /// (audit 2026-12-23 §3.2). A person playing clicks a move every few seconds; this only
    /// stops one client keeping the server's CPU busy.
    #[serde(rename = "RL_GAME", default = "default_game_limit")]
    pub game: Limit,
    /// Sneakernet posts one member may leave at the drop (audit 2026-12-23 §3.1).
    #[serde(rename = "RL_DROP_LEAVE", default = "default_drop_leave_limit")]
    pub drop_leave: Limit,
    /// KiB one member may leave at the drop, whatever the number of posts.
    #[serde(rename = "RL_DROP_KIB", default = "default_drop_kib_limit")]
    pub drop_kib: Limit,
    /// Whole-drop downloads (`/sneakernet/drop.tar`) per member (audit §3.3).
    #[serde(rename = "RL_DROP_TAKE", default = "default_drop_take_limit")]
    pub drop_take: Limit,
    /// Sign-ins started at a member's Jellyfin link, per client IP (MEDIA-LINKS.md §4).
    #[serde(rename = "RL_MEDIA_SIGN_IN", default = "default_media_sign_in_limit")]
    pub media_sign_in: Limit,
    /// Searches and shows opened on the podcast page, per member (PODCASTS.md).
    #[serde(rename = "RL_PODCASTS", default = "default_podcasts_limit")]
    pub podcasts: Limit,
    /// Shows that "My podcasts" asks for, per client IP: it asks for each show at each visit.
    #[serde(rename = "RL_PODCAST_FEEDS", default = "default_podcast_feeds_limit")]
    pub podcast_feeds: Limit,
    /// MiB that go out through one link to a file (SHARING.md §4.3). At least the largest upload.
    #[serde(rename = "RL_LINK_MIB", default = "default_link_mib_limit")]
    pub link_mib: Limit,
    /// MiB that go out through all links to files together.
    #[serde(rename = "RL_LINKS_MIB", default = "default_links_mib_limit")]
    pub links_mib: Limit,
    /// Outbound mail from a member slowed by abuse reports (`abuse`).
    #[serde(rename = "RL_SLOWED", default = "default_slowed_limit")]
    pub slowed: Limit,
}

/// 20 GiB a day.
fn default_link_mib_limit() -> Limit {
    Limit {
        limit: 20 * 1024,
        period: 86_400,
    }
}

/// 200 GiB a day.
fn default_links_mib_limit() -> Limit {
    Limit {
        limit: 200 * 1024,
        period: 86_400,
    }
}

/// 30 posts an hour.
fn default_drop_leave_limit() -> Limit {
    Limit {
        limit: 30,
        period: 3600,
    }
}

/// 64 MiB an hour.
fn default_drop_kib_limit() -> Limit {
    Limit {
        limit: 64 * 1024,
        period: 3600,
    }
}

/// 6 an hour.
fn default_drop_take_limit() -> Limit {
    Limit {
        limit: 6,
        period: 3600,
    }
}

/// 20 a minute per client: a household's TVs and phones share one address.
fn default_media_sign_in_limit() -> Limit {
    Limit {
        limit: 20,
        period: 60,
    }
}

/// 600 a minute per client: some people follow hundreds of shows, and look twice.
fn default_podcast_feeds_limit() -> Limit {
    Limit {
        limit: 600,
        period: 60,
    }
}

/// 60 a minute per member.
fn default_podcasts_limit() -> Limit {
    Limit {
        limit: 60,
        period: 60,
    }
}

/// One message a minute.
fn default_slowed_limit() -> Limit {
    Limit {
        limit: 1,
        period: 60,
    }
}

/// 120 game pages a minute per client.
fn default_game_limit() -> Limit {
    Limit {
        limit: 120,
        period: 60,
    }
}

/// 600 a minute per client.
fn default_site_read_limit() -> Limit {
    Limit {
        limit: 600,
        period: 60,
    }
}

/// 20 doorbell mails a day per site.
fn default_doorbell_limit() -> Limit {
    Limit {
        limit: 20,
        period: 86_400,
    }
}

/// 80 a day, leaving the relay's 100 a day some headroom for system mail.
fn default_send_site_limit() -> Limit {
    Limit {
        limit: 80,
        period: 86_400,
    }
}

/// 120 redemptions a minute per client: room for a busy site, still a cap on a leaked secret.
fn default_token_limit() -> Limit {
    Limit {
        limit: 120,
        period: 60,
    }
}

impl Default for RateLimits {
    /// The reference's `wrangler.toml` values.
    fn default() -> Self {
        RateLimits {
            auth: Limit {
                limit: 5,
                period: 60,
            },
            msg: Limit {
                limit: 3,
                period: 60,
            },
            token: default_token_limit(),
            retired_send: None,
            send_site: default_send_site_limit(),
            retired_send_min_age: None,
            doorbell: default_doorbell_limit(),
            site_read: default_site_read_limit(),
            game: default_game_limit(),
            drop_leave: default_drop_leave_limit(),
            drop_kib: default_drop_kib_limit(),
            drop_take: default_drop_take_limit(),
            media_sign_in: default_media_sign_in_limit(),
            podcasts: default_podcasts_limit(),
            podcast_feeds: default_podcast_feeds_limit(),
            link_mib: default_link_mib_limit(),
            links_mib: default_links_mib_limit(),
            slowed: default_slowed_limit(),
        }
    }
}

/// What kind of provider an `[[upstream]]` entry is (UPSTREAM-SIGNIN §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpstreamKind {
    /// Any OpenID Connect provider with a discovery document.
    Oidc,
    /// GitHub's OAuth 2 sign-in, which isn't OpenID Connect.
    Github,
}

/// One `[[upstream]]` entry. `crate::upstream::load` checks it at start.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpstreamConfig {
    /// A short slug, used in `/upstream/{id}/…` addresses.
    pub id: String,
    /// What the button says ("GitHub").
    pub label: String,
    pub kind: UpstreamKind,
    /// The OIDC issuer (`kind = "oidc"` only).
    #[serde(default)]
    pub issuer: Option<String>,
    pub client_id: String,
    /// A file holding the client secret, outside `data_dir`, readable by the service only.
    pub client_secret_file: PathBuf,
    /// Space-separated. Default `openid` for `oidc`, none for `github`.
    #[serde(default)]
    pub scopes: Option<String>,
}

fn default_data_dir() -> PathBuf {
    PathBuf::from("data")
}
fn default_static_dir() -> PathBuf {
    PathBuf::from("static")
}

impl Config {
    pub fn from_toml(text: &str) -> Result<Config, toml::de::Error> {
        toml::from_str(text)
    }
}

fn password_v0_until() -> u64 {
    1_798_761_600
}
