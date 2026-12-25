# n3xu5-rs

**Vibeware infra for the punk/DIY internet.** One self-hosted Rust server, the crates behind it,
and the standards that keep a fast-moving stack honest. Free forever.

> *"For now this is hobby vibeware made with drunken love."* (Nova)
>
> Vibeware means AI agents write most of the code, and a human holds the keys, the reviews and
> the deploy button. It moves fast and it's checked hard (the gate, the cycle and `spec/`, below),
> but read the code before you trust it with anything that matters.

## What n3xu5 is

n3xu5 is a home base for hacker, punk and art people: an account with real keys, encrypted mail,
files, a calendar, groups and projects, games, your own site, and "Sign in with n3xu5" for other
people's sites. It aims to be a **standards authority and staples provider**: the boring, solid
pieces everyone needs, done in the open, under rules a machine can check.

When we notice a gap, we make the thing and give it away. We never own it and hide it. Projects
grow here and then leave home, still related: **WebCraft** (a site builder in the ArtCraft
ecosystem) and **Sneakernet** (sealed messages by stick, paper, QR code and radio) both started
as n3xu5 work and have their own repositories now. When a free project already does the job
(Matrix, Lemmy, ArtCraft's apps, Caddy), we bridge to it and send our fixes upstream instead of
rebuilding it.

The long game: get as close as the stack can to **operator-blind, zero-trust, unkillable,
federated, peer-to-peer where possible**, and run on everything from sneakernet to LoRa to the
ordinary internet. Why and how: [`tasks/00-RESTACK.md`](tasks/00-RESTACK.md).

## What's live

`n3xu5.art` runs `n3xu5d` from this repo, since the cutover on 2026-11-06. It's one server on one
box, deployed once a week. Live as of 2026-12-23: `887fe0c`.

- **Identity** at `sso.n3xu5.art`: passwords, authenticator and recovery codes, a PGP challenge,
  passkeys, email codes, per-project security policies, and OIDC for other sites. Members sign up
  openly; crew join by invite.
- **Your keys stay yours:** no pasted private keys. You unlock with a passphrase or recovery
  phrase, once per session. Server secrets are sealed at rest (AES-256-GCM).
- **Mail:** inbound mail comes through Cloudflare Email Routing and the `email-gate` worker, which
  hands it to `n3xu5d` over a signed bridge to be stored encrypted. Stalwart replaces that later.
- **The rest of the house:** hub, board, support, finances, account, admin, projects and groups,
  a calendar with private feeds, files and Drive, members' pages and sites, ArtCraft's office
  apps, and a calendar connector for Claude.
- **Games:** one board engine with the rules as data, Conquest with a map (against friends too), and more. No account
  and no JavaScript needed.
- **Sneakernet:** a guide at `/sneakernet`, and n3xu5 as an online drop for sealed bundles it
  can't open.
- **Learn:** short courses at `/learn` (how n3xu5 works, your keys, building a site on it, the
  standards, how the work gets done, the forum).
- **Not in the site:** chat lives on Matrix and IRC.
- **Ops:** nightly encrypted backups to B2, a tested restore, every build run as a canary on a
  copy of live data first, and a warrant canary.

What's next is in [`tasks/QUEUE.md`](tasks/QUEUE.md). The next window's list is in
[`docs/deploys/`](docs/deploys/).

## How it gets made

- **Agents type, humans decide.** OpenCode and Claude models do most of the work from the queue,
  each task reviewed one step up. Crypto and sign-in code always get the strongest model, line by
  line. Rules for agents: [`AGENTS.md`](AGENTS.md).
- **The gate:** `just check` (fmt, clippy `-D warnings`, nextest, cargo-deny, typos, the wasm
  build). Nothing merges until every check on the pull request's head commit is green.
- **Rolling release, one window.** Work merges to `main` all week. Production changes go out
  once a week, Wednesdays about 01:00 US Eastern, and only with Nova's go. Merged isn't shipped:
  deploy day picks what's worthy ([`docs/RUNBOOK-weekly-deploy.md`](docs/RUNBOOK-weekly-deploy.md)).
- **The weekly cycle:** Nigredo (make it exist), Albedo (critique it in writing), Rubedo (hand it
  to someone else and record their friction), then exit once it's boring. Each stage ends with
  evidence, never a feeling ([`docs/CYCLE.md`](docs/CYCLE.md), checked by `just cycle`).
- **Standards you can check:** `spec/` writes n3xu5's rules as JSON Schemas and state machines,
  and `just spec` fails when one breaks. A rule with no check is a convention, and says so.
- **Upstream first:** when a partner project is missing something, we fix it there, by their
  rules ([`upstream/README.md`](upstream/README.md)).
- **Nova's steps:** [`human/`](human/README.md) lists the work only a human can do (decisions,
  reviews, deploys, posts in Nova's name).

## Quick start

```bash
just            # list recipes
just check      # the gate: fmt, clippy -D warnings, nextest, cargo-deny, typos, wasm build
just spec       # the standards in spec/
just cycle      # the weekly cycle's ledger and week records
```

Needs the toolchain from `rust-toolchain.toml`, plus `just`, `cargo-nextest`, `cargo-deny` and
`typos` (`cargo install --locked just cargo-nextest cargo-deny typos-cli`). `just spec` also needs
Python 3.11+ and `jsonschema` (see [`spec/README.md`](spec/README.md)).

## Layout

```
crates/core      domain types: no IO, builds for wasm and uniffi
crates/api       the route contract (request and response types): no IO, shared with native clients
crates/pgp       OpenPGP via rPGP: builds for wasm
crates/client    what a member's own device does: unlock keys, open data. No IO, builds for wasm
crates/member    a member's session on native clients, shared by n3x and the desktop app
crates/auth      password hashing, authenticator and recovery codes, signed internal requests
crates/db        SQLite via sqlx: pool and migrations
crates/store     object storage (mail, pages, files, media)
crates/web       axum routers and askama templates, one module per area; the IdP, OIDC, JMAP
crates/board     one board engine: dimensions, pieces and rules as data
crates/site      one way to run a site beside n3xu5, with "Sign in with n3xu5"
crates/oidc-rp   "Sign in with n3xu5" for Rust sites
bins/n3xu5d      the server: every tenant, every route, one binary
bins/n3x         operator CLI: migrate, import and export, smoke, deploy
bins/n3xu5-app   the desktop app: files, mail, calendar and the forum, decrypted on your machine
bins/cycle       the weekly cycle's checks
clients/web      "Sign in with n3xu5" for JavaScript sites
workers/         email-gate, the inbound mail worker on the bridge
deploy/          backups, restore, the watch timers, redeploy and cutover scripts
scenarios/       HTTP parity scenarios
spec/            the standards in logical notation
human/           Nova's steps portal
static/          fonts, the browser JS, vendored libraries, the Learn courses, the office apps
docs/            runbooks, design notes, audits, deploy lists, the cycle's records
tasks/           the round spec, the task list and the queue
upstream/        what we've sent to other projects, and how
```

## Docs

- [`tasks/00-RESTACK.md`](tasks/00-RESTACK.md): why, constraints, design and every decision (D-n)
- [`tasks/QUEUE.md`](tasks/QUEUE.md): what's ready to run, cheapest hands first
- [`docs/design/`](docs/design/): design notes, one per area (Sneakernet, sharing, keys, games…)
- [`docs/CYCLE.md`](docs/CYCLE.md) and [`docs/RUNBOOK-weekly-deploy.md`](docs/RUNBOOK-weekly-deploy.md):
  how work moves from a branch to the live site
- [`docs/TEST-DEPLOY.md`](docs/TEST-DEPLOY.md): the deployment's history, from the first test to now
- [`AGENTS.md`](AGENTS.md) and [`CONTRIBUTING.md`](CONTRIBUTING.md): for agents and for people

## Contributing

People and AI agents are both welcome, under the same rules. Small fixes as pull requests, bigger
changes as a short proposal first. Say if an AI helped. Details: [`CONTRIBUTING.md`](CONTRIBUTING.md).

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
