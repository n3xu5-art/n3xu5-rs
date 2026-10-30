# n3xu5-rs

The Rust rebuild of n3xu5: one self-hosted server and the reusable crates behind it.

## Status

**In progress (as of 2026-10-30).** Built and tested:
- **Shared crates:** `core`, `api`, `pgp`, `db`, `store`, password hashing.
- **The `n3xu5d` server.**
- **The identity provider at `sso.n3xu5.art`:** password login, authenticator and recovery
  codes, PGP challenge, passkeys, email codes, per-project security policies, OIDC, and joining
  by invite.
- **Every area of the JS site:** hub, board, support, finances, account (pages and JSON API),
  admin, projects, calendar and feeds, files, webmail, members' pages, the landing page and the
  management portal. Chat is dropped (D-8) in favour of Matrix and IRC.
- **The signed hybrid mail bridge from `email-gate`.**

Not yet done: data import/export, the remaining OIDC follow-ups, the module system, infra and
cutover.

Per-task status is in [`tasks/TASKS.md`](tasks/TASKS.md); open questions and next steps from the
latest review are in [`tasks/REVIEW-2026-10-30.md`](tasks/REVIEW-2026-10-30.md). A private test
deployment with test accounts only runs at `sso`/`beta.n3xu5.art`
([`docs/TEST-DEPLOY.md`](docs/TEST-DEPLOY.md)); no real users before about New Year 2027. The
live site is still the JS version in `WebDev/n3xu5`, which is this repo's frozen reference.

## What it is

n3xu5 is a set of federated homepages for hacker/punk/art personas: invite-only accounts with
PGP 2FA, end-to-end encrypted mail, groups and projects, calendar, files, SSO and OIDC for
relying-party sites. Today it runs on Cloudflare Workers. This workspace rebuilds it as
self-hosted Rust, with one language and crates that native clients (Android, the C2-Panel
operator app) can share, so it can test in practice how close the stack can get to
**operator-blind, zero-trust, unkillable, federated, p2p where possible**. The first tenants
are `n0v4-n3xu5.art`, the family draft sites, and later SAVUG. Why, constraints, design and
what's deliberately not Rust: [`tasks/00-RESTACK.md`](tasks/00-RESTACK.md).

## Quick start

```bash
just            # list recipes
just check      # the gate: fmt, clippy -D warnings, nextest, cargo-deny, typos, wasm build
just ref-sync   # pinned read-only export of WebDev/n3xu5 → ./reference
```

Needs the toolchain from `rust-toolchain.toml`, plus `just`, `cargo-nextest`, `cargo-deny` and
`typos` (`cargo install --locked just cargo-nextest cargo-deny typos-cli`).

## Architecture

```
crates/core    domain types — no IO, wasm/uniffi-buildable
crates/api     route contract (request/response types) — no IO, shared with native clients
crates/pgp     OpenPGP via rPGP — wasm-buildable
crates/db      SQLite via sqlx: pool setup and migrations
crates/store   object storage (mail, pages, files, media)
crates/auth    credentials (password hashing), authenticator and recovery codes, signed internal requests
crates/web     axum routers + askama templates per area; sessions, rate limits, the IdP, OIDC
bins/n3xu5d    the server: every tenant, every route
bins/n3x       operator CLI: migrate, import/export, smoke, deploy
scenarios/     HTTP parity scenarios, run against the JS reference and n3xu5d
tasks/         round spec, task list, spikes
reference/     (gitignored) pinned export of WebDev/n3xu5 the port is checked against
```

## Docs

- [`tasks/00-RESTACK.md`](tasks/00-RESTACK.md): the round spec (inventory of leaving Cloudflare,
  budget and anonymity, crate layout, exception list, decisions, sequence)
- [`tasks/TASKS.md`](tasks/TASKS.md): the work, as Claude/OpenCode/Nova-sized tasks
- [`tasks/spike-pgp/FINDINGS.md`](tasks/spike-pgp/FINDINGS.md): rPGP interop with openpgp.js and
  gpg (36/36)
- [`AGENTS.md`](AGENTS.md): rules for agents working here (OpenCode allowlist, guarded files)

## License

GPL-3.0-or-later. See [`LICENSE`](LICENSE).
