# n3xu5-rs

The Rust rebuild of n3xu5: one self-hosted server and the reusable crates behind it.

## Status

**In progress (as of 2026-11-04).** Built and tested:
- **Shared crates:** `core`, `api`, `pgp`, `db`, `store`, password hashing.
- **The `n3xu5d` server.**
- **The identity provider at `sso.n3xu5.art`:** password login, authenticator and recovery
  codes, PGP challenge, passkeys, email codes, per-project security policies, OIDC, and joining
  (open, or by invite).
- **Every area of the JS site:** hub, board, support, finances, account (pages and JSON API),
  admin, projects, calendar and feeds, files, webmail, members' pages, the landing page and the
  management portal. Chat is dropped (D-8) in favour of Matrix and IRC.
- **The signed hybrid mail bridge from `email-gate`.**

- **No pasted private keys (D-27):** passphrase and recovery phrase, unlock once per session.
- **Backups and safe deploys:** `deploy/` (nightly to B2, restore test, deploy canary).

Not yet done: data import/export, the remaining OIDC follow-ups, the module system, infra and
cutover.

Per-task status is in [`tasks/TASKS.md`](tasks/TASKS.md); open questions and next steps from the
latest review are in [`tasks/REVIEW-2026-10-30.md`](tasks/REVIEW-2026-10-30.md).

**Since 2026-11-04 the deployment at `sso`/`beta.n3xu5.art` takes real sign-ups** (open for
members, invite-only for crew and admin), with nightly encrypted backups, a tested restore, a
canary run of every build on a copy of live data, and a warrant canary
([`docs/TEST-DEPLOY.md`](docs/TEST-DEPLOY.md)). `n3xu5.art` itself is still the JS version in
`WebDev/n3xu5`, this repo's frozen reference, until the cutover (RS-64).

## What it is

n3xu5 is a set of federated homepages for hacker/punk/art personas: open member accounts (crew by invite) with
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

Free to copy, for any use, forever; nobody can copy it and then own n3xu5 (Nova, 2026-12-14).

- **Code** (crates, bins, clients, workers, scripts, deploy, static/js): MIT OR Apache-2.0, at
  your option. See [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE).
  Apache-2.0's patent grant ends for anyone who sues over the code.
- **Specifications and documentation** (docs, upstream, tasks, static/learn): CC0 1.0, public
  domain. See [`LICENSE-CC0`](LICENSE-CC0). Published openly as prior art.
- **Third-party files keep their own licences:** `static/vendor/openpgp.min.mjs` (OpenPGP.js,
  LGPL-3.0), the other files in `static/vendor/`, and the Obel Mono fonts in `static/fonts/`
  (SIL OFL 1.1, see `static/fonts/OFL.txt`).
- The n3xu5 name and any "n3xu5 validated" mark are not licensed by any of the above.

Until 2026-12-14 the workspace was GPL-3.0-or-later; copies taken before then keep that licence.
