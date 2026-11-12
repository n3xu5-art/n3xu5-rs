# One way to run a site (RUST-ALL.md S2, 2026-11-12)

Every site moved to Rust (D-33) runs one of two ways, on the same crates. A porting brief names
which, and this file is what it points at.

## 1. Which way

| | **A module inside `n3xu5d`** | **Its own binary** (`crates/site`) |
|---|---|---|
| When | n3xu5's own surface, holding nothing that must stay apart from member data: a tenant site, a small app, a form | its own docs require separation (OpenCampus: "a bug here must not be able to reach the identity ledger"), or someone else runs it (Forsyth Zines), or it has its own release rhythm |
| Code | `crates/web/src/apps/<name>.rs` with `routes()`, like the apps already there; sign-in and sessions are n3xu5d's own | a separate repo with a `Cargo.toml` that depends on `n3xu5-site` |
| Data | n3xu5d's database, migrations in `crates/db/migrations/` (§3 of WORKFLOW: the strongest model reviews them) | the site's own SQLite file and migrations |
| Deploy | with n3xu5d, in its weekly window | its own systemd unit and Caddy route (§5), in the same weekly window |
| Wave 2 (RUST-ALL §3) | p0rkch0p, p0rkch0p-intake, SAVUG | OpenCampus, 35C4P3's gate, Forsyth Zines |

When unsure, a module: one process less to run, back up and watch.

## 2. What `n3xu5-site` gives a site

- **`Config`**: one TOML file (`listen`, `origin`, `database`, `session_hours`, `[sign_in]`).
  Unknown keys are refused, and the client secret is never in it: `secret_env` names the
  environment variable that holds it.
- **The house headers** (`headers`, the same module n3xu5d uses): the four on every response,
  plus `page_headers()` (type, referrer policy, CSP) for HTML pages.
- **SQLite** through `n3xu5-db` (`open_file_with`), with foreign keys and WAL, running the site's
  own migrations.
- **"Sign in with n3xu5"** through `n3xu5-oidc-rp`, with sessions kept server-side the way n3xu5d
  keeps them (the browser holds a random token, the database only its SHA-256):
  - `GET /auth/login?next=/path`, `GET /auth/callback`, `POST /auth/logout`;
  - the `Member` extractor (a page without a session goes to sign in and back; any other method
    gets `403`), `MaybeMember` for pages that work either way, and `member.require_group("crew")`
    for a gated area;
  - the failure rules of `clients/web/PORTING.md`: bad or replayed state `400`, any other failure
    `403` with fixed text (the reason goes to the log), no secret configured `503` (gated pages
    too, public pages still work), provider unreachable at start `503`, and `next` stays on the
    site;
  - `__Host-` cookies (`Secure`, `Path=/`, no `Domain`) with `SameSite=Lax`. Browsers treat
    `http://localhost` as secure, so development works without TLS.
- **`serve`**: bind, log, stop cleanly on SIGINT or SIGTERM, close the database (which removes the
  WAL file).

`crates/site/examples/hello.rs` is a whole site in about a hundred lines: a public page, a
members' page that stores a note per member, and a crew-only page. Start a port by copying it.

## 3. What the site does itself

- **Key everything on `member.sub`**, never the handle: handles can change.
- **Pages through askama** (it escapes by default), with `page_headers()`.
- **Anything that changes data is a POST** behind `Member`. The session cookie is `SameSite=Lax`,
  so another site can't make that POST as the member; that's the CSRF defence, so a GET must
  never change anything.
- **Never log a token, a cookie, a secret or a member's content.** The crate logs refusal codes
  only.
- Its tests use `Site::for_tests` with a stand-in provider: copy the one in
  `crates/site/tests/site.rs`.

## 4. A ported site's repository

```
Cargo.toml        n3xu5-site = { git = "ssh://git@git.n3xu5.art/n0v4p4x/n3xu5-rs.git", rev = "<commit>" }
src/main.rs       Config::load, Site::open, the routes, serve
src/…             pages and their handlers
templates/        askama templates
migrations/       the site's schema, keyed on `sub`
tests/            the old site's behaviour, as tests (the parity suite for the port)
justfile          check: cargo fmt --check, clippy -D warnings, cargo test
site.example.toml the config with placeholder values
```

Pin `rev` to a commit and move it on purpose, in its own commit, after reading what changed in
`crates/site` and `crates/oidc-rp`. The pinned versions of every other crate follow n3xu5-rs's
`[workspace.dependencies]`.

## 5. Running it (production: the weekly window, Nova's go)

1. Register the client on the server: `n3x oidc client add --db <the live database> --id <id>
   --label "<label>" --redirect <origin>/auth/callback` (add `--require-scope <grant>` for a gate).
   It prints the secret once.
2. Build a static binary on the laptop: `cargo build --release --target x86_64-unknown-linux-musl`.
3. On the box: a user of its own, `/etc/<site>/site.toml`, the secret in
   `/etc/<site>/secret.env` (mode 600, `<SECRET_ENV>=…`), and a systemd unit with
   `EnvironmentFile=`, `StateDirectory=<site>` (the database goes there) and the usual hardening
   (`NoNewPrivileges`, `ProtectSystem=strict`, `PrivateTmp`).
4. Caddy: `<host> { reverse_proxy 127.0.0.1:<port> }`. DNS-only, never the Cloudflare proxy
   (restack §1).
5. Backups: the database file goes into the nightly backup beside n3xu5d's.

Each of these is written into that site's own runbook when its port lands; none runs before.

## 6. A porting brief, in short

Read the old site's sign-in and routes; write its behaviour as tests first; copy
`examples/hello.rs`; move one route at a time until the tests pass; `just check`; the report says
which old behaviours aren't covered. Sign-in, sessions, migrations and anything under WORKFLOW §3
are reviewed line by line by the strongest model.
