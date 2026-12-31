//! n3x — Operator CLI: migrate, import/export, smoke, stalwart sync, oidc client register, deploy.
//!
//! So far: `smoke` (RS-02), the bootstrap commands `user add`, `oidc client add`, `oidc client set` and
//! `oidc keygen` (`docs/TEST-DEPLOY.md`), `db snapshot` for backups (`deploy/n3xu5d-backup.sh`), and
//! `upstream orphans`, `seal prune`. The rest land with their tasks (`tasks/TASKS.md`).

mod admin;
mod import;
mod me;
mod smoke;
mod store;

use clap::{Parser, Subcommand};
use n3xu5_web::podcasts::index;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run HTTP parity scenarios (scenarios/README.md) against a running server.
    Smoke {
        /// Server under test, e.g. http://127.0.0.1:8787 (reference) or :8080 (n3xu5d).
        #[arg(long, default_value = "http://127.0.0.1:8787")]
        base: String,
        /// Which server that is: `reference` or `n3xu5d`. Scenarios can be limited to one
        /// with `servers = [...]`.
        #[arg(long, default_value = "reference", value_parser = ["reference", "n3xu5d"])]
        server: String,
        /// Only run scenario files whose path or name contains this.
        #[arg(long)]
        only: Option<String>,
        /// Scenario directory (holds seed.json).
        #[arg(default_value = "scenarios")]
        dir: PathBuf,
    },
    /// Members.
    User {
        #[command(subcommand)]
        cmd: UserCmd,
    },
    /// The OIDC provider.
    Oidc {
        #[command(subcommand)]
        cmd: OidcCmd,
    },
    /// Bring the reference's data into a fresh n3xu5d (RS-50, at the cutover).
    Import {
        #[command(subcommand)]
        cmd: ImportCmd,
    },
    /// The database.
    Db {
        #[command(subcommand)]
        cmd: DbCmd,
    },
    /// The hybrid mail bridge from `email-gate` (RS-41).
    MailBridge {
        #[command(subcommand)]
        cmd: MailBridgeCmd,
    },
    /// Who may read the mail to the reserved names (`docs/design/ROLE-MAILBOXES.md`).
    Inbox {
        #[command(subcommand)]
        cmd: InboxCmd,
    },
    /// Signing in through upstream providers (`docs/design/UPSTREAM-SIGNIN.md`).
    Upstream {
        #[command(subcommand)]
        cmd: UpstreamCmd,
    },
    /// Sealed secrets (D-44): `seal prune`.
    Seal {
        #[command(subcommand)]
        cmd: SealCmd,
    },
    /// Members' files in a bucket (`[files.remote]`, `docs/design/STORAGE.md`).
    Store {
        #[command(subcommand)]
        cmd: StoreCmd,
        /// The server's config file.
        #[arg(long, global = true, default_value = "/app/config.toml")]
        config: PathBuf,
    },
    /// The podcast page (`docs/design/PODCASTS.md`).
    Podcasts {
        #[command(subcommand)]
        cmd: PodcastsCmd,
    },
    /// A member's own client: sign in, unlock, list and fetch files, read mail (RS-92).
    Me {
        #[command(subcommand)]
        cmd: me::MeCmd,
        /// The co-op site (a domain, or a base URL for tests).
        #[arg(long, global = true, default_value = "n3xu5.art")]
        site: String,
        /// The IdP (a domain, or a base URL for tests).
        #[arg(long, global = true, default_value = "sso.n3xu5.art")]
        idp: String,
    },
}

#[derive(Subcommand)]
enum InboxCmd {
    /// Give a member the inbox of one group, or of all. The admins' log has each change.
    Hold {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        handle: String,
        /// general, safety, security, law, money, or all.
        #[arg(long)]
        group: String,
        /// Their connector (Claude) may read it for them too. Without this, a connector that could read it no longer can.
        #[arg(long)]
        connector: bool,
    },
    /// Take the inbox of one group, or of all, from a member.
    Drop {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        handle: String,
        /// general, safety, security, law, money, or all.
        #[arg(long)]
        group: String,
    },
}

#[derive(Subcommand)]
enum UpstreamCmd {
    /// List the accounts whose only way in is this provider (no password, no other link), one
    /// handle a line: the accounts that removing its `[[upstream]]` entry would lock out.
    Orphans {
        #[arg(long)]
        db: PathBuf,
        /// The provider's config id (`[[upstream]] id`).
        #[arg(long)]
        provider: String,
    },
}

#[derive(Subcommand)]
enum SealCmd {
    /// Count, and with --apply remove, the authenticator-app and email-code factors whose sealed
    /// secret no key opens (D-44). Refuses while the key looks wrong rather than lost. Counts and
    /// fingerprints only.
    Prune {
        #[arg(long)]
        db: PathBuf,
        /// The sealing key file the server uses (`secrets_key_file`).
        #[arg(long)]
        key_file: PathBuf,
        /// The key these rows were sealed with is lost for good: give its fingerprint on record
        /// (at least 8 hex characters), or `none` with --expect when none is recorded. Removes
        /// every row it sealed and clears the fingerprint.
        #[arg(long, value_name = "FINGERPRINT")]
        key_lost: Option<String>,
        /// With `--key-lost none`: the exact number of factors that would go.
        #[arg(long)]
        expect: Option<u64>,
        /// Remove them. Without it, only count.
        #[arg(long)]
        apply: bool,
    },
    /// Print a sealing key file's fingerprint (16 hex characters), to compare with the one on
    /// record. It's a one-way hash and opens nothing.
    Fingerprint {
        #[arg(long)]
        key_file: PathBuf,
    },
}

#[derive(Subcommand)]
enum ImportCmd {
    /// Load a `wrangler d1 export` dump into a fresh database (refuses one that has members).
    D1 {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        dump: PathBuf,
    },
    /// Load bucket dumps (folders `n3xu5-mail`, `n3xu5-pages`, `n3xu5-files`, as `rclone copy`
    /// writes them) into `<data-dir>/objects`.
    R2 {
        #[arg(long)]
        data_dir: PathBuf,
        #[arg(long)]
        from: PathBuf,
    },
    /// Check every object the database refers to is in the store.
    Check {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        data_dir: PathBuf,
    },
}

#[derive(Subcommand)]
enum DbCmd {
    /// A consistent, integrity-checked copy of the live database, taken while n3xu5d runs
    /// (`VACUUM INTO`). Never migrates; refuses to overwrite `--out`. Prints the number of
    /// migrations the copy has, so a restore knows which build it needs.
    Snapshot {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum StoreCmd {
    /// Compare the bucket with the database, and open a few files taken at random. Fails if a file is
    /// missing or doesn't open. May run beside the server, and with a key that can only read.
    Check {
        /// How many files to open.
        #[arg(long, default_value_t = 5)]
        sample: u32,
        /// Hide the objects that no row names, if there are exactly this many. After a restore these
        /// are the files sent since that backup, and only a newer database can open them. Never use
        /// it with a copy of the database: beside an old one, members' new files have no row either.
        #[arg(long, value_name = "COUNT")]
        hide_strangers: Option<usize>,
    },
    /// Try the bucket and its key with an object of our own. No member's file is touched.
    Try,
}

#[derive(Subcommand)]
enum PodcastsCmd {
    /// Make the index for search from the public file of Podcast Index. The old index stays until the
    /// new one is complete, and stays for good if the new one has less than half of its shows.
    /// `deploy/podcasts-index.sh` runs this in a container with no network, no keys and no database.
    Index {
        /// Their file (`podcastindex_feeds.db`), unpacked.
        #[arg(long)]
        from: PathBuf,
        /// Our index.
        #[arg(long)]
        out: PathBuf,
        /// The size that our index may have. The shows that most people hear go in first, then the newest.
        #[arg(long, default_value_t = 1 << 30)]
        max_bytes: u64,
        /// What must stay free on the disk.
        #[arg(long, default_value_t = 2 << 30)]
        min_free: u64,
        /// Fewer shows than this are a mistake. The real file has some millions.
        #[arg(long, default_value_t = 100_000)]
        min_shows: i64,
    },
}

#[derive(Subcommand)]
enum MailBridgeCmd {
    /// Make `email-gate`'s signing key: the private JWK goes to `--out` (mode 600, for
    /// `wrangler secret put MAIL_BRIDGE_KEY`), the public key is printed for `[mail_bridge]`.
    Keygen {
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum UserCmd {
    /// List the members whose handle is on the list of reserved names (`crates/core/reserved-names.txt`), or looks
    /// like one. It changes nothing: they keep their handle.
    Reserved {
        #[arg(long)]
        db: PathBuf,
    },
    /// Add a member. The password is read from the terminal (not echoed), twice.
    Add {
        /// The n3xu5d database (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        handle: String,
        /// user, crew or admin.
        #[arg(long, default_value = "user")]
        role: String,
    },
}

#[derive(Subcommand)]
enum OidcCmd {
    /// Register or change a client (a site or app that signs in with n3xu5).
    Client {
        #[command(subcommand)]
        cmd: ClientCmd,
    },
    /// Write a new ID-token signing key (a private P-256 JWK) to a new file, mode 600.
    Keygen {
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum ClientCmd {
    /// Add a client. A confidential client's secret is printed once; a --public one has none.
    Add {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        id: String,
        /// Exact redirect URI (repeatable).
        #[arg(long = "redirect", required = true)]
        redirects: Vec<String>,
        /// Shown on the sign-in and consent pages.
        #[arg(long, default_value = "")]
        label: String,
        /// No secret (native apps, games, and n3xu5's own sites, which redeem in-process).
        #[arg(long)]
        public: bool,
        /// One of n3xu5's own sites: no consent page.
        #[arg(long)]
        first_party: bool,
        /// Only members holding this grant may sign in (e.g. crew:git).
        #[arg(long, default_value = "")]
        require_scope: String,
        /// May skip PKCE (a confidential client that sends none, e.g. Gitea). Not with --public.
        #[arg(long)]
        pkce_optional: bool,
        /// A scope beyond OIDC's this client may ask for (repeatable): `calendar` for the
        /// Claude calendar connector (docs/CONNECTOR-CALENDAR.md), `inbox` for the role inbox
        /// (docs/design/ROLE-MAILBOXES.md).
        #[arg(long = "scope")]
        extra_scopes: Vec<String>,
        /// Issue refresh tokens (30 days, single use), so a connector stays connected.
        #[arg(long)]
        refresh: bool,
    },
    /// Change an existing client. A rotated secret is printed once; the old one stops working.
    Set {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        id: String,
        /// true or false. A public client always uses PKCE, so only false is allowed for one.
        #[arg(long, value_name = "true|false")]
        pkce_optional: Option<bool>,
        /// Replace the secret with a new one (not for a public client, which has none).
        #[arg(long)]
        rotate_secret: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.cmd {
        Cmd::Smoke {
            base,
            server,
            only,
            dir,
        } => smoke::run(&base, &server, &dir, only.as_deref()),
        Cmd::User {
            cmd: UserCmd::Add { db, handle, role },
        } => admin::user_add(&db, &handle, &role).map(|()| true),
        Cmd::User {
            cmd: UserCmd::Reserved { db },
        } => admin::user_reserved(&db).map(|()| true),
        Cmd::Oidc {
            cmd: OidcCmd::Keygen { out },
        } => admin::keygen(&out).map(|()| true),
        Cmd::MailBridge {
            cmd: MailBridgeCmd::Keygen { out },
        } => admin::mail_bridge_keygen(&out).map(|()| true),
        Cmd::Me { cmd, site, idp } => me::run(&cmd, &site, &idp).map(|()| true),
        Cmd::Inbox { cmd } => match cmd {
            InboxCmd::Hold {
                db,
                handle,
                group,
                connector,
            } => admin::inbox(&db, &handle, &group, Some(connector)),
            InboxCmd::Drop { db, handle, group } => admin::inbox(&db, &handle, &group, None),
        }
        .map(|()| true),
        Cmd::Upstream {
            cmd: UpstreamCmd::Orphans { db, provider },
        } => admin::upstream_orphans(&db, &provider).map(|()| true),
        Cmd::Seal {
            cmd:
                SealCmd::Prune {
                    db,
                    key_file,
                    key_lost,
                    expect,
                    apply,
                },
        } => admin::seal_prune(&db, &key_file, key_lost, expect, apply).map(|()| true),
        Cmd::Seal {
            cmd: SealCmd::Fingerprint { key_file },
        } => admin::seal_fingerprint(&key_file).map(|()| true),
        Cmd::Store {
            cmd:
                StoreCmd::Check {
                    sample,
                    hide_strangers,
                },
            config,
        } => store::check(&config, sample, hide_strangers),
        Cmd::Store {
            cmd: StoreCmd::Try,
            config,
        } => store::try_out(&config).map(|()| true),
        Cmd::Podcasts {
            cmd:
                PodcastsCmd::Index {
                    from,
                    out,
                    max_bytes,
                    min_free,
                    min_shows,
                },
        } => admin::podcasts_index(
            &from,
            &out,
            index::Limits {
                max_bytes,
                min_free,
                min_shows,
            },
        )
        .map(|()| true),
        Cmd::Db {
            cmd: DbCmd::Snapshot { db, out },
        } => admin::db_snapshot(&db, &out).map(|()| true),
        Cmd::Import {
            cmd: ImportCmd::D1 { db, dump },
        } => import::d1(&db, &dump).map(|()| true),
        Cmd::Import {
            cmd: ImportCmd::R2 { data_dir, from },
        } => import::r2(&data_dir, &from),
        Cmd::Import {
            cmd: ImportCmd::Check { db, data_dir },
        } => import::check(&db, &data_dir),
        Cmd::Oidc {
            cmd:
                OidcCmd::Client {
                    cmd:
                        ClientCmd::Add {
                            db,
                            id,
                            redirects,
                            label,
                            public,
                            first_party,
                            require_scope,
                            pkce_optional,
                            extra_scopes,
                            refresh,
                        },
                },
        } => admin::client_add(
            &db,
            &n3xu5_web::admin::NewClient {
                id: &id,
                redirects: &redirects,
                label: &label,
                public,
                first_party,
                require_scope: &require_scope,
                pkce_optional,
                extra_scopes: &extra_scopes.join(" "),
                refresh,
            },
        )
        .map(|()| true),
        Cmd::Oidc {
            cmd:
                OidcCmd::Client {
                    cmd:
                        ClientCmd::Set {
                            db,
                            id,
                            pkce_optional,
                            rotate_secret,
                        },
                },
        } => admin::client_set(&db, &id, pkce_optional, rotate_secret).map(|()| true),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("n3x: {e:#}");
            ExitCode::from(2)
        }
    }
}
