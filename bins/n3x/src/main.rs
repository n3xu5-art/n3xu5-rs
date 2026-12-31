//! n3x, the command-line program for the operator, and for members (`n3x me`).
//!
//! It adds members and clients, makes keys, moves data in, copies the database, does checks, and runs the
//! scenarios. `n3x --help` gives the list. More commands can come with their tasks (`tasks/TASKS.md`).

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
    /// Run the HTTP scenarios against a running server (scenarios/README.md).
    Smoke {
        /// The server to test: http://127.0.0.1:8787 (reference) or :8080 (n3xu5d), for example.
        #[arg(long, default_value = "http://127.0.0.1:8787")]
        base: String,
        /// Which server that is: `reference` or `n3xu5d`. A scenario with `servers = [...]` runs only on
        /// those servers.
        #[arg(long, default_value = "reference", value_parser = ["reference", "n3xu5d"])]
        server: String,
        /// Run only the scenario files that have this text in their path or name.
        #[arg(long)]
        only: Option<String>,
        /// The folder with the scenarios and seed.json.
        #[arg(default_value = "scenarios")]
        dir: PathBuf,
    },
    /// Add members, and list reserved names.
    User {
        #[command(subcommand)]
        cmd: UserCmd,
    },
    /// Add and change the sites and apps that sign in with n3xu5, and make the key for ID tokens.
    Oidc {
        #[command(subcommand)]
        cmd: OidcCmd,
    },
    /// Move the data of the old site into a new n3xu5d (RS-50).
    Import {
        #[command(subcommand)]
        cmd: ImportCmd,
    },
    /// Copy the database.
    Db {
        #[command(subcommand)]
        cmd: DbCmd,
    },
    /// The bridge for mail from `email-gate` (RS-41).
    MailBridge {
        #[command(subcommand)]
        cmd: MailBridgeCmd,
    },
    /// Set who can read the mail to the reserved names (`docs/design/ROLE-MAILBOXES.md`).
    Inbox {
        #[command(subcommand)]
        cmd: InboxCmd,
    },
    /// Sign-in with an account from a different service (`docs/design/UPSTREAM-SIGNIN.md`).
    Upstream {
        #[command(subcommand)]
        cmd: UpstreamCmd,
    },
    /// Sealed secrets (D-44).
    Seal {
        #[command(subcommand)]
        cmd: SealCmd,
    },
    /// The files of members in a bucket (`[files.remote]`, `docs/design/STORAGE.md`).
    Store {
        #[command(subcommand)]
        cmd: StoreCmd,
        /// The configuration file of the server.
        #[arg(long, global = true, default_value = "/app/config.toml")]
        config: PathBuf,
    },
    /// The podcast page (`docs/design/PODCASTS.md`).
    Podcasts {
        #[command(subcommand)]
        cmd: PodcastsCmd,
    },
    /// For a member: sign in, unlock, list and get files, read mail (RS-92).
    Me {
        #[command(subcommand)]
        cmd: me::MeCmd,
        /// The site: a domain, or a full address for tests.
        #[arg(long, global = true, default_value = "n3xu5.art")]
        site: String,
        /// The site for sign-in: a domain, or a full address for tests.
        #[arg(long, global = true, default_value = "sso.n3xu5.art")]
        idp: String,
    },
}

#[derive(Subcommand)]
enum InboxCmd {
    /// Let a member read the inbox of one group, or of all groups. The admins' log shows each change.
    Hold {
        /// The database of n3xu5d (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
        /// The handle of the member.
        #[arg(long)]
        handle: String,
        /// general, safety, security, law, money, or all.
        #[arg(long)]
        group: String,
        /// Also let the member's connector (Claude) read it. Without this, a connector that could read it can do
        /// so no more.
        #[arg(long)]
        connector: bool,
    },
    /// Stop a member from reading the inbox of one group, or of all groups.
    Drop {
        /// The database of n3xu5d (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
        /// The handle of the member.
        #[arg(long)]
        handle: String,
        /// general, safety, security, law, money, or all.
        #[arg(long)]
        group: String,
    },
}

#[derive(Subcommand)]
enum UpstreamCmd {
    /// List the members who can sign in only through this service. One handle is on each line.
    ///
    /// These members have no password and no other link. If you remove the `[[upstream]]` entry of the service,
    /// they cannot sign in.
    Orphans {
        /// The database of n3xu5d (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
        /// The id of the service in the configuration (`[[upstream]] id`).
        #[arg(long)]
        provider: String,
    },
}

#[derive(Subcommand)]
enum SealCmd {
    /// Count the sign-in factors that the key cannot open, and remove them with --apply (D-44).
    ///
    /// These factors are authenticator apps and codes by email. If you remove one, its member must set it up
    /// again. The command stops if the key looks like the wrong key, and not like a lost key. It shows only
    /// numbers and fingerprints.
    Prune {
        /// The database of n3xu5d (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
        /// The file with the sealing key that the server uses (`secrets_key_file`).
        #[arg(long)]
        key_file: PathBuf,
        /// Say that the key of these rows is lost for always. Give its recorded fingerprint (8 hex characters or
        /// more), or `none` with --expect if no fingerprint is recorded. With --apply, this removes each row that
        /// the key sealed, and the fingerprint.
        #[arg(long, value_name = "FINGERPRINT")]
        key_lost: Option<String>,
        /// With `--key-lost none`: the exact number of rows to remove.
        #[arg(long)]
        expect: Option<u64>,
        /// Remove them. Without this, the command only counts.
        #[arg(long)]
        apply: bool,
    },
    /// Show the fingerprint of a sealing key file (16 hex characters), to compare with the recorded one.
    ///
    /// The fingerprint is a one-way hash. It opens nothing.
    Fingerprint {
        /// The file with the sealing key.
        #[arg(long)]
        key_file: PathBuf,
    },
}

#[derive(Subcommand)]
enum ImportCmd {
    /// Load the output of `wrangler d1 export` into a new database. Stops if the database has members.
    D1 {
        /// The new database for n3xu5d.
        #[arg(long)]
        db: PathBuf,
        /// The file from `wrangler d1 export`.
        #[arg(long)]
        dump: PathBuf,
    },
    /// Load the copies of the buckets into `<data-dir>/objects`.
    ///
    /// The copies are the folders `n3xu5-mail`, `n3xu5-pages` and `n3xu5-files`, as `rclone copy` writes them.
    R2 {
        /// The data folder of n3xu5d.
        #[arg(long)]
        data_dir: PathBuf,
        /// The folder with the copies of the buckets.
        #[arg(long)]
        from: PathBuf,
    },
    /// Make sure that the store has each object that the database names.
    Check {
        /// The database of n3xu5d (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
        /// The data folder of n3xu5d.
        #[arg(long)]
        data_dir: PathBuf,
    },
}

#[derive(Subcommand)]
enum DbCmd {
    /// Make a full copy of the database while n3xu5d runs, and check the copy (`VACUUM INTO`).
    ///
    /// The command runs no migration, and stops if the file for the copy is there already. It shows the number
    /// of migrations in the copy. That number tells which build a restore needs.
    Snapshot {
        /// The database of n3xu5d (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
        /// The file for the copy.
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum StoreCmd {
    /// Compare the bucket with the database, and open some files, taken at random.
    ///
    /// The command fails if a file is missing or does not open. It can run while the server runs, and with a key
    /// that can only read.
    Check {
        /// How many files to open.
        #[arg(long, default_value_t = 5)]
        sample: u32,
        /// Hide the objects that no row names, if there are exactly this many.
        ///
        /// After a restore, these are the files that members sent after that backup. Only a newer database can open
        /// them. Never use this with a copy of the database: an old copy has no rows for the new files of members.
        #[arg(long, value_name = "COUNT")]
        hide_strangers: Option<usize>,
    },
    /// Test the bucket and its key with a test object. The command does not touch a file of a member.
    Try,
}

#[derive(Subcommand)]
enum PodcastsCmd {
    /// Make the search index from the public file of Podcast Index.
    ///
    /// The old index stays until the new one is complete. It also stays if the new one has less than half of its
    /// shows. `deploy/podcasts-index.sh` runs this in a container with no network, no keys and no database.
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
        /// The space that must stay free on the disk.
        #[arg(long, default_value_t = 2 << 30)]
        min_free: u64,
        /// The smallest number of shows for the new index. With fewer, the command stops, and the old index stays.
        /// The real file has some millions.
        #[arg(long, default_value_t = 100_000)]
        min_shows: i64,
    },
}

#[derive(Subcommand)]
enum MailBridgeCmd {
    /// Make the signing key for `email-gate`.
    ///
    /// The private JWK goes to `--out` (mode 600, for `wrangler secret put MAIL_BRIDGE_KEY`). The command shows the
    /// public key for `[mail_bridge]`.
    Keygen {
        /// The new file for the key.
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum UserCmd {
    /// List the members whose handle is a reserved name, or looks like one.
    ///
    /// The names are in `crates/core/reserved-names.txt`. The command changes nothing: members keep their handle.
    Reserved {
        /// The database of n3xu5d (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
    },
    /// Add a member. The command asks for the password two times, and does not show it.
    Add {
        /// The n3xu5d database (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
        /// The handle of the new member.
        #[arg(long)]
        handle: String,
        /// user, crew or admin.
        #[arg(long, default_value = "user")]
        role: String,
    },
}

#[derive(Subcommand)]
enum OidcCmd {
    /// Add or change a client (a site or app that signs in with n3xu5).
    Client {
        #[command(subcommand)]
        cmd: ClientCmd,
    },
    /// Write a new key that signs ID tokens (a private P-256 JWK) to a new file, mode 600.
    Keygen {
        /// The new file for the key.
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum ClientCmd {
    /// Add a client. The command shows the secret one time. A client with --public has no secret.
    Add {
        /// The database of n3xu5d (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
        /// The id of the client. The site or app sends it as `client_id`.
        #[arg(long)]
        id: String,
        /// The exact redirect URI. You can give this more than one time.
        #[arg(long = "redirect", required = true)]
        redirects: Vec<String>,
        /// The name on the pages for sign-in and consent.
        #[arg(long, default_value = "")]
        label: String,
        /// The client has no secret: apps on a computer or phone, games, and n3xu5's own sites, which get their
        /// tokens in the server.
        #[arg(long)]
        public: bool,
        /// This is one of n3xu5's own sites: it shows no consent page.
        #[arg(long)]
        first_party: bool,
        /// Only members with this grant can sign in (crew:git, for example).
        #[arg(long, default_value = "")]
        require_scope: String,
        /// The client can sign in without PKCE. Use this for a client that has a secret and does not send
        /// PKCE (Gitea, for example). Not with --public.
        #[arg(long)]
        pkce_optional: bool,
        /// One more scope that this client can ask for, apart from those of OIDC. You can give this more than one
        /// time. `calendar` is for the Claude calendar connector (docs/CONNECTOR-CALENDAR.md), and `inbox` is for the
        /// inbox of the reserved names (docs/design/ROLE-MAILBOXES.md).
        #[arg(long = "scope")]
        extra_scopes: Vec<String>,
        /// Give refresh tokens (30 days, one use each), so that a connector stays connected.
        #[arg(long)]
        refresh: bool,
    },
    /// Change a client. With --rotate-secret, it gets a new secret, and the old secret stops.
    Set {
        /// The database of n3xu5d (`<data_dir>/n3xu5.db`).
        #[arg(long)]
        db: PathBuf,
        /// The id of the client. The site or app sends it as `client_id`.
        #[arg(long)]
        id: String,
        /// true or false. A public client always uses PKCE, so it permits only false.
        #[arg(long, value_name = "true|false")]
        pkce_optional: Option<bool>,
        /// Make a new secret in place of the old one. The command shows it one time. Not for a public client,
        /// which has none.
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
