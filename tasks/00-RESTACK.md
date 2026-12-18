# Rust restack — round spec

**Status: SPEC (2026-10-23). Nothing built except the PGP spike (`spike-pgp/`, 36/36).**
Decisions marked **D-n** need Nova's answer before the tasks that depend on them; each one
carries a recommendation. Tasks are in `TASKS.md`.

**Paths:** this file lives in `Native/n3xu5-rs/tasks/` (moved from `WebDev/n3xu5/tasks/` on
10-23). Bare paths like `ARCHITECTURE-DECISIONS.md`, `workers/…` or `tasks/2026-10-chat-infra/` mean
the **reference repo** `WebDev/n3xu5`; inside this workspace that's `reference/…`.

## Goal

Rebuild n3xu5 as **self-hosted Rust**: one language, reusable crates that other projects
(C2-Panel, node-agent, Android, MythOS) can consume directly. Leave Cloudflare.

## Constraints (Nova, 2026-10-23)

1. **Rust wherever it's not physically impossible or actively worse.** Every non-Rust piece is
   on the exception list below, with a reason.
2. **Self-hosted, ≤ ~$50/mo all-in, as anonymous as possible.**
3. **Nothing deploys, and no real users, until about New Year 2027.** This is a rebuild window,
   not a live migration, which buys two big simplifications:
   - **no strangler pattern** — build the whole thing beside the JS version, then cut over once;
   - **no data-compat contortions** — import once, after D1/R2 are frozen.
4. Compute available: the VPS and the laptop. **The laptop is dev, build and backup target only,
   never production.** It has a residential IP, it's RustDesk-driven, and uptime isn't
   guaranteed.

5. **Cloudflare stays wherever it's safer or smarter** until the budget grows or a more
   respectable provider takes over (Nova, 2026-10-23). "Leave Cloudflare" means it stops being
   the *platform*. It can stay a *utility* (DNS, inbound mail) where self-hosting would be worse
   today. See §1 "Hybrid phase".

Standing rules still apply: no commit, push or deploy without being asked. Escalate on any
crypto failure. Every OpenCode result gets re-verified before its status changes.

## North star, and the tenants that test it

**What this is for** (Nova, 2026-10-23): find out in practice how close n3xu5 can get to
**operator-blind, zero-trust, unkillable, federated, peer-to-peer where possible**, using a
handful of real sites as test cases for both the stack and the workflow:

| Tenant | What it tests | State |
|---|---|---|
| `n0v4-n3xu5.art` | the operator's own persona: homepage, webmail, admin | live on Cloudflare (reference) |
| `p0rkch0p.` / `brilliant-travelers.n0v4-n3xu5.art` | **non-technical tenants** (Nova's parents): sites someone else edits, with a feedback layer | mid-development, `WebDev/p0rkch0p` (local only), Worker `p0rkch0p-drafts` |
| `savug.n3xu5.art` | an **org tenant** with a crew-only area that logs in through n3xu5 SSO (relying party) | draft only; not live outside the site draft and a group chat |
| Forsyth Zines | an existing outside relying party | points at `n3xu5.art/sso/*` |

**How far each property actually gets.** These are design constraints for this round, not
features of it:

| Property | Achievable now | The hard limit | What moves the limit (later rounds) |
|---|---|---|---|
| **Operator-blind** | content: mail, files, board and UDK data are already encrypted client-side | **(1) the server sees passwords at login.** (2) Metadata: who, when, sizes. (3) **Served code:** whoever runs the server can ship malicious JS, the fundamental limit of web-delivered end-to-end crypto | (1) **OPAQUE** (`opaque-ke`, Rust): the server never sees the password. (2) Minimise, padding, retention limits; it can't hit zero. (3) **Native clients** sharing the Rust crates (Android via uniffi, C2-Panel, desktop) plus signed, reproducible static bundles. The browser stays the convenience tier |
| **Zero-trust** | sessions on every request; admin seed-only | service-to-service calls today trust the network | every internal call signed (ed25519); admin plane (SSH, management) over the Headscale tailnet only |
| **Unkillable** | — | one box, one registrar, one domain per tenant = three kill switches | identity anchored to the **PGP fingerprint**, with domains as aliases (WKD already publishes them); `n3x export` / `import` as a first-class, rehearsed "restore onto a fresh box in under an hour"; more than one instance |
| **Federated** | SSO/OIDC for relying parties; WKD; Matrix (federation currently **off**) | n3xu5 is one instance | each persona domain could run its own `n3xu5d`; instance↔instance trust via signed requests and key fingerprints |
| **P2P where possible** | — | browsers can't hold a peer connection reliably | **iroh** (Rust, QUIC, hole-punching with relays) for node↔node replication, backups and device sync. It fits node-agent's media node |

**Constraints this puts on the crates now** (cheap to honour today, expensive to retrofit):

1. **Multi-tenant from day one.** `n3xu5d` resolves a tenant from `Host`. No hardcoded
   `n3xu5.art`; the reference defaults to it in places, so check every one.
2. **Password checking sits behind a trait** in `n3xu5-auth`, so OPAQUE can replace PBKDF2/Argon2id
   without touching routes or templates.
3. **Every internal call is signed** (the first is the mail bridge, RS-41).
4. **`n3x export` / `n3x import` are product features**, not migration scripts. They round-trip
   a whole tenant.
5. **`core` and `api` stay IO-free and wasm/uniffi-buildable**, because they're what native
   clients will share.

## Correction found while writing this

`DevOps/AGENTS.md` and `tasks/2026-10-chat-infra/RUNBOOK.md` both say **Mynymbox**. The VPS is
actually **Servers.guru `NL1-1`** (1 vCPU / 2 GB / 20 GB, Amsterdam, €4.99/mo, crypto, no
KYC). Mynymbox was sold out on order night; see `ARCHITECTURE-DECISIONS.md` § "VPS provider",
final outcome. Fix those docs when this round is committed.

---

## Identity lives at `sso.n3xu5.art` (Nova, 2026-10-25)

**Decision:** every login, everywhere, happens at **`sso.n3xu5.art`**: in a full-page redirect,
or in a popup window the way Google and Microsoft sign-in work. No other origin ever shows a
password field. That includes the co-op's own apps on `n3xu5.art`, the persona sites, the
user pages on `*.n3xu5.art`, and outside relying parties (Forsyth Zines, SAVUG). All of them
become **OIDC relying parties** of one identity provider.

**What the reference does today, and what goes:** nine separate login surfaces (`/mail/login`,
`/board/login`, `/cal/login`, `/chat/login`, `/files/login`, `/project/login`, `/account/login`,
`/admin/login`, plus the JSON `/auth/login` + `/auth/verify`), a login form embedded in
`/oidc/authorize`, the `/sso` hub, and the older ticket scheme (`/sso/authorize` +
`/sso/verify`), all on `n3xu5.art`, with the OIDC issuer taken from the request origin. In
the port, each `…/login` on an app becomes a redirect into the IdP. That's a **deliberate
divergence from the reference**, so those scenarios run against `n3xu5d` only (see
"Parity" below).

**Consequences that follow directly (recommended, not open questions):**

1. **One place to type a password.** The phishing advice gets simple ("only ever on
   `sso.n3xu5.art`"), and when OPAQUE lands (north star) it lands in exactly one place.
2. **The IdP session cookie is host-only on `sso.n3xu5.art`, never `Domain=.n3xu5.art`.**
   `*.n3xu5.art` serves *member-controlled* user pages; a parent-domain cookie would hand every
   page author everyone's session. Each app origin gets its **own** session through the OIDC code
   flow (PKCE, S256 only, as the reference already enforces).
3. **The issuer becomes `https://sso.n3xu5.art`.** The JWKS, discovery and every RP
   registration move with it; the `{handle}@n3xu5.art` email fallback reads from tenant config.
   With no users and nothing deployed (constraint 3), that costs nothing now and would cost
   real migrations later.
4. **The redirect flow is the baseline, the popup an enhancement.** A popup needs JavaScript on
   the RP (`window.open` + `postMessage` back to the opener), and the house rule says every
   surface works in Tor Browser at Safest with no JS. So: a full redirect always works; with JS,
   the RP may open the same `/authorize` URL in a popup, and the callback page posts the
   result to its opener and closes. **No iframes, ever** (`frame-ancestors 'none'` stays;
   browsers block third-party cookies in frames anyway).
5. **PGP 2FA moves to the IdP**, because it's part of proving who you are: the IdP is the
   only origin that ever sees a password or a PGP challenge. The **passphrase** is different. In
   the reference it doesn't authenticate; it unlocks the User Data Key in the browser so mail
   and files can be decrypted. Where that happens is D-15.
6. **Logout is everywhere-at-once.** Signing out at the IdP ends every RP session, via OIDC
   Back-Channel Logout to each registered client (first-party apps included). An RP's own
   logout clears its session and offers "sign out everywhere".
7. **A new tenant kind, `idp`**, in `n3xu5d`'s tenant table, so the IdP is a tenant like any
   other (no hardcoded host). `n3xu5d` serves it from the same binary, but under its own
   origin and cookie.

**Answered by Nova, 2026-10-25 (all as recommended):** D-15, the passphrase unlock happens **at each app** and the key never crosses origins; D-16, **redirect is the baseline, popup when JS is on**; D-17, the ticket SSO is **retired, OIDC only**.

**Parity:** the reference has no separate IdP, so login, SSO and OIDC scenarios get a
`servers = ["n3xu5d"]` field (the runner skips them against the reference). Every *non-login*
behaviour of those areas (session lookup, role checks, PKCE rules, token single-use, claims)
is still checked against both servers, by signing in through each server's own mechanism first.

## Second factors at `sso.n3xu5.art` (Nova, 2026-10-25)

**Why:** members like Nova's parents will see a PGP key and think they've been hacked. PGP
can't be the only second factor.

**Decided (D-18 to D-20):**
- **Offered:** **passkeys** (WebAuthn: face, fingerprint, phone or security key; phishing-proof;
  needs JavaScript, so never the *only* option), **authenticator-app codes** (TOTP; works with
  no JS and offline), **recovery codes** (one-time, shown once at setup, stored hashed; required
  alongside any other method), **email codes**, and the existing **PGP challenge** (still
  available, no longer the default).
- **Crew and admins:** must have *some* second factor, any of them. A PGP key stays required
  for **encrypted crew mail**, but signing in no longer means decrypting a challenge with gpg.
  Mail encryption and 2FA are separate concerns now.
- **Plain members:** 2FA is **optional and encouraged** (offered at signup and in settings,
  never forced).

**The cost of email codes, accepted with this decision:** the reference deliberately stores
**no email address** ("accounts collect zero PII", `users` schema), and a member's own n3xu5
mailbox can't receive the code because it sits behind the login. So email codes mean
storing an **outside address, opt-in, only for members who choose this method**. It's also
the weakest factor (whoever controls the mailbox controls the account). **D-21 (Nova): email codes
**do** count toward the crew/admin requirement** (C had recommended against it). Sending uses the
hybrid-phase outbound relay (Resend/Brevo), which then sees the address.

**Crates (added when RS-22 is built):** `webauthn-rs` (MPL-2.0, already allowed by `deny.toml`)
and `totp-rs` (MIT). TOTP secrets are server-side secrets (the server must verify codes), so
they're stored encrypted with an instance key, not in plaintext.

## Security requirements per project (Nova's direction, 2026-10-25; design by C, D-22)

**Direction (Nova):** group/project admins set security requirements, on top of global
requirements, with basic context suggestions.

**Design (C, can be overruled):**
- **Who:** a project's managers (holders of a `crew:<project>` grant at level `manage`, which in
  the reference *is* the ownership record) and instance admins. Mail groups stay admin-only, so
  their policy is the global one.
- **What a requirement says:** second factor (`optional` · `required` · `phishing_resistant`,
  where only **passkeys** count as phishing-resistant: a PGP challenge or a code can be relayed
  by a phishing page); **allowed methods** (a project may exclude, say, email codes, but
  **passkeys can never be excluded**, so any combination stays satisfiable); **maximum session
  length**; and optionally **"signed in within the last N minutes"** for sensitive access.
- **Global floor:** set by instance admins in config (starts as D-19: crew/admins need a
  second factor; sessions 24 h, the reference's `SESSION_TTL_H`). **Projects can only
  tighten it.** Saving a weaker policy is refused, with the reasons shown.
- **Combining:** a member under several policies gets the **strictest value of each field**
  (second factor: strongest; allowed methods: intersection, always containing passkeys;
  session length and re-auth window: shortest).
- **Enforcement:** at the IdP, when someone reaches a project's resources or one of its OIDC
  clients. If the session doesn't satisfy the project's requirements, they're asked to **step
  up** (enrol or use a factor, or sign in again) rather than being refused. Login itself only
  enforces the global floor, plus a nudge if any membership will require more.
- **Suggestions (advice, never enforced):** derived from facts about the project, each with
  its reason: many members → require 2FA; managers can add members → passkeys for managers;
  a public mail alias → exclude email codes (whoever controls that mail could take accounts);
  a linked external app (OIDC client) → require 2FA; and so on. Pure logic in `n3xu5-core`.
- **Storage:** a new table (`security_policies`, keyed by scope) in the workspace's first
  migration after the baseline, when RS-22 wires it in.

## 1. What leaving Cloudflare actually means

Everything n3xu5 gets from Cloudflare today, from the five `wrangler.*` configs plus
`homepage/`:

| Cloudflare piece | What uses it | Replacement | Kind |
|---|---|---|---|
| **Workers** (6: `n3xu5-auth`, `email-gate`, `n3xu5-pages`, `n3xu5-home`, `management-portal`, `homepage`) | everything | **`n3xu5d`**: one axum binary under systemd | REPLACE (Rust) |
| **D1** `n3xu5-auth` (+ `-staging`), 38 tables, 20 migrations (live is one behind: `0014` is staging-only) | auth, email-gate, pages | **SQLite** file via `sqlx`. D1 *is* SQLite, so the schema carries over close to verbatim | REPLACE (Rust driver) |
| **R2** `n3xu5-mail`, `-pages`, `-files`, `management-media` (+ staging) | ciphertext mail, user pages, UDK-encrypted files, media | **local disk** behind the `object_store` crate (same key layout). Garage (Rust, S3-compatible) only if this ever goes multi-node | REPLACE (Rust) |
| **Durable Objects** `ChatRoom` | in-site chat | **dropped.** M1 already moved chat to Matrix, and continuwuity is Rust | DELETE |
| **Rate-limit bindings** `RL_AUTH` 5/min, `RL_MSG` 3/min | login, guest messages | `governor` / `tower_governor` in-process | REPLACE (Rust) |
| **Static assets** (`homepage/`, `vendor/`, `management-portal/public`) | site, vendored browser JS | `tower-http` `ServeDir` inside `n3xu5d` | REPLACE (Rust) |
| **Email Routing** (inbound MX → `email-gate`) | all incoming mail | **Stalwart** (Rust) with per-user OpenPGP encryption at rest (**D-2**) | REPLACE (adopted Rust) |
| **Outbound** via Resend + Brevo (HTTP API) | notifications, crew mail | Stalwart direct, *if* the box allows outbound :25; otherwise a relay (**D-6**) | REPLACE / exception |
| **Edge TLS + proxy + DDoS absorption** | every hostname | Caddy (existing) on the VPS. **DDoS absorption is lost, with no replacement at this budget.** Accepted pre-users; revisit at launch | EXCEPTION (Caddy) |
| **DNS** for the `n3xu5.art` zone (registrar Porkbun) | everything | registrar DNS (**D-4/D-5**) | not code |
| **Custom domains / routes** (`*.n3xu5.art`, `management.n0v4-n3xu5.art`, persona domains) | pages, portal | Caddy host matching → `n3xu5d` dispatches on `Host` | REPLACE |
| **`[env.staging]`** | staging | a second `n3xu5d` instance (own DB + data dir) on the same box | REPLACE |
| **Cloudflare account** | identity-linked | gone once cut over, which is a privacy gain | — |

### Hybrid phase — what stays on Cloudflare, and why

| Stays on Cloudflare | Why that's the smarter call today | Leaves when |
|---|---|---|
| **DNS** for the zones (Porkbun stays the registrar) | free, solid, already working; moving registrar and DNS adds risk and gains no Rust | budget allows Njalla, or a more respectable provider (D-4/D-5) |
| **Inbound mail: Email Routing → `email-gate`**, then **bridged** to `n3xu5d` (RS-41) | removes the hardest self-host dependency, inbound :25 plus deliverability, from the box choice. Any MX sees plaintext in transit, so this is no worse than today | Stalwart on a box that allows :25 (RS-42) |
| **Outbound: Resend / Brevo** | outbound :25 plus IP reputation is the expensive part of self-hosted mail | same as above |
| `email-gate` stays **JS** | 215 lines that work, on the bridge for a limited time. Porting it twice (now, and again for Stalwart) is waste | replaced by Stalwart, not rewritten |

**Not kept: the orange-cloud proxy in front of `n3xu5d`.** Cloudflare's proxy terminates TLS, so
it would see login passwords, session cookies and every page in plaintext (everything except
the client-side-encrypted blobs). That cuts directly against operator-blind. Default is
**DNS-only (grey cloud)**; turning on the proxy is an emergency switch under attack, not the
normal state. Once OPAQUE lands, passwords stop being part of that tradeoff.

**Things this rewrite does *not* change:** the browser-side crypto design (UDK, keyless
passphrase unlock, client-side decrypt), the no-JS server-rendered pages, the CSP, GPLv3, the
offline PGP hierarchy, and the OIDC/SSO contract that Forsyth Zines and SAVUG depend on
(`/sso/*`, `/oidc/*`).

**Cross-repo dependencies to carry along:** Forsyth Zines and SAVUG point their login at
n3xu5.art (`IDP_BASE`, `docs/decisions/0002`). The `savug_*` tables (bookings, tours, gallery,
crew profiles, calendar categories) live **in n3xu5's database** (**D-9**).

## 2. Target shape

```
                       ┌─────────────── Box M: member data (new, D-3) ───────────────┐
 internet ──▶ Caddy ──▶│ n3xu5d (axum) ──▶ SQLite ──▶ local object store              │
   :443      (exc.)    │   tenants by Host: n3xu5.art · n0v4-n3xu5.art (+ p0rkch0p,   │
   DNS-only,           │   brilliant-travelers) · savug · *.n3xu5.art pages           │
   no CF proxy         │   /api · /sso · /oidc · /internal/mail (signed, RS-41)       │
                       │ rustic ──▶ offsite repo (D-14)                               │
                       └──────────────────────────────────────────────────────────────┘
 Cloudflare (hybrid):  DNS · Email Routing → email-gate (JS) ──signed POST of ciphertext──▶ n3xu5d
                       outbound: Resend / Brevo.   Later: Stalwart on Box M replaces all of it.
                       ┌─────────────── Box I: infra (existing Servers.guru) ─────────┐
                       │ Caddy · Headscale · Gitea (origin for n3xu5-rs) · RustDesk · │
                       │ continuwuity · Element · ngircd                              │
                       └──────────────────────────────────────────────────────────────┘
 laptop: dev, `cargo build --release --target x86_64-unknown-linux-musl`, reference
         server, rustic second copy. Never prod.
```

**Why two boxes (D-3):** the original VPS decision says to keep that box isolated from member
data, so an abuse-policy suspension is "an inconvenience, not a breach". It also currently
exposes Gitea :3000/:2222 to the internet through Docker, bypassing ufw. Putting member data
next to that undoes the reasoning. Box M runs only Rust services plus Caddy.

**Deploy shape:** static musl binaries built on the laptop, copied over, run as `systemd` units
under their own users. No containers for our own code. `n3x deploy` wraps the copy and restart,
gated by Nova and only after New Year. cargo-dist / cargo-release are **not** adopted this round:
with one deploy target and no published releases they'd be ceremony. Revisit when there are
downstream users of the crates.

## 3. Crate layout

One Cargo workspace, a **new repo `Native/n3xu5-rs`** whose **origin is Gitea on the VPS**
(`git.n3xu5.art/n0v4p4x/n3xu5-rs`), with no GitHub (**D-1, answered**). It's the first repo with
Gitea as origin rather than a mirror. A Rust forge (adopted or built) is an orbit item; until
then Gitea is exception 5. `WebDev/n3xu5` stays untouched as the **reference implementation**
until cutover, then gets archived. C2-Panel and node-agent
move into the workspace when they're ported.

```
n3xu5-rs/
├── Cargo.toml            workspace; shared [workspace.dependencies] pins (rand = "0.8" for rPGP)
├── justfile              just check = fmt --check · clippy -D warnings · nextest · cargo deny · typos
├── deny.toml             licence allowlist must be GPLv3-compatible; no duplicate crypto stacks
├── opencode.json         allowlist pattern from DevOps/AGENTS.md
├── AGENTS.md
├── crates/
│   ├── core/       n3xu5-core   ids, Handle, Role (user<crew<admin), domain errors. No IO, no async.
│   ├── api/        n3xu5-api    request/response types (serde) for every route = the A1 contract,
│   │                            consumed by n3xu5d, C2-Panel, node-agent, Android (uniffi)
│   ├── pgp/        n3xu5-pgp    rPGP wrapper: encrypt_to(keys), recipients(msg), fingerprint,
│   │                            encryption-subkey selection, text-literal CRLF handling (spike §)
│   ├── db/         n3xu5-db     sqlx + SQLite, baseline migration, one repo module per area
│   ├── store/      n3xu5-store  object_store wrapper: mail / pages / files / media namespaces
│   ├── auth/       n3xu5-auth   passwords (PBKDF2 verify → Argon2id), sessions, PGP challenge 2FA,
│   │                            rate limits, SSO tickets, OIDC provider
│   └── web/        n3xu5-web    axum routers + askama templates per area (library)
├── bins/
│   ├── n3xu5d/     the server: config, state, wiring, systemd-friendly logging (tracing)
│   └── n3x/        operator CLI: migrate, import (D1 export + R2 dump), smoke, stalwart sync,
│                   oidc client register (replaces scripts/oidc-client.mjs), deploy
├── static/         homepage/, vendor/*.mjs, extracted browser scripts (exception: browser JS)
├── scenarios/      HTTP parity scenarios (shared by reference + Rust runs)
└── tests/          workspace integration tests (incl. the PGP interop matrix, feature-gated)
```

Rules: `core` and `api` never depend on IO crates, which is what makes them reusable on Android
and in wasm. `pgp` must build for `wasm32-unknown-unknown` (CI-less: `just check` builds it), so
browser crypto can move to it in a later round. Dependencies get added only by Claude (`cargo add`
is gated for OpenCode).

**Library picks (decided here, not up for re-litigation per task):** axum + tower-http, askama,
sqlx (sqlite, offline mode), object_store (local), `pgp` (rPGP) 0.21, `argon2`, `pbkdf2`,
`governor`, `tracing` + `tracing-subscriber` (journald-friendly), `mail-parser` only if mail
parsing survives D-2, `uniffi` later for Android.

## 4. Verification model

1. **Reference server.** `WebDev/n3xu5/workers/auth/scripts/web-smoke.mjs` already runs the
   *real* worker against in-memory SQLite with a Durable-Object shim, so no Cloudflare is
   involved. RS-02 turns that into `scripts/ref-server.mjs`: the JS worker served over localhost
   HTTP with a seeded DB.
2. **Scenarios.** `scenarios/*.toml`: request sequences (method, path, form, cookies carried)
   plus expectations (status, redirect target, required substrings, set-cookie names). These
   are language-neutral and authored first.
3. **`n3x smoke --base <url> scenarios/`** runs the same files against the reference (`:8787`)
   and `n3xu5d` (`:8080`). **A port task is done when its scenarios pass on both.**
4. Crypto gets its own gate: the spike's interop matrix becomes a workspace test (rPGP ⇄
   openpgp.js ⇄ gpg). Any failure there stops the round (escalate, don't work around).

This is what makes OpenCode handoffs checkable: Claude writes the scenarios and signatures,
OpenCode makes them pass, and Claude re-runs `just check` + `n3x smoke` before anything is
marked done.

## 5. Budget and anonymity

**Monthly envelope.** Figures marked ≈ are ranges to confirm at order time; only the current
VPS price is a known fact.

| Item | Cost/mo | Notes |
|---|---|---|
| Box I (existing Servers.guru NL1-1) | €4.99 | known. 2 GB is tight for Gitea + continuwuity + Headscale; maybe upgrade later, ≈ €8–10 |
| Box M (new: 2 vCPU / 4 GB / 60–80 GB, no-KYC, XMR) | ≈ €10–20 | n3xu5d + data during the hybrid phase; Stalwart later. :25 not required now, but ask (D-6) |
| Offsite backup repo | ≈ €0–6 | €0 if the laptop or parents' node holds the rustic copy; small no-KYC storage box otherwise |
| Domains via Njalla, if D-4 | ≈ $3 each | `.art` lists at about $34.70/yr there (third-party price data, Aug 2026). Two domains ≈ $6 |
| Outbound relay, only if :25 is blocked | ≈ €0–5 | |
| **Total** | **≈ $25–45** | under $50 with headroom; no card anywhere |

**Identity ledger.** Everything tied to Nova's identity today, and what replaces it:

| Tied to identity | Used for | Restack answer |
|---|---|---|
| Cloudflare account | the whole platform | gone at cutover |
| Porkbun (registrar) | `n3xu5.art` + persona domains | Njalla (D-4), which legally holds the domain for you. That's the anonymity price: you're trusting them not to lose or take it |
| Resend, Brevo | outbound mail | Stalwart direct (D-6) |
| Backblaze B2 (restic, Freelance ops) | backups | an anon target for n3xu5 data (D-14); Freelance backups are out of scope |
| GitHub (`origin` for every repo) | code hosting | Gitea mirror already exists → Gitea as origin is an orbit-round item, not this round |
| VPS IP is now public (no Cloudflare proxy) | — | already true for irc/matrix/element. Optional Tor onion for n3xu5d (D-12) |

## 6. Exception list (non-Rust, kept on purpose)

Each entry: why → what would replace it → stuck or lazy.

1. **Linux, systemd.** No alternative. Stuck.
2. **Browser JS** (vendored openpgp.js, argon2id, the inline `*_SCRIPT` modules). Browsers
   need JS to start, and rewriting the client crypto mid-restack doubles the risk → `n3xu5-pgp` +
   `argon2` to wasm behind a ~50-line loader → **lazy, by plan**: next round, once the server
   port is proven. The wasm size is already measured: 101 KB gzip vs openpgp.js at 168 KB.
3. **Caddy** (Go). It already fronts Box I with working ACME and the IRC cert-sync hook → rpxy
   or pingora + `rustls-acme` → **lazy**. A cosmetic swap that risks every hostname's TLS. Last.
4. **Headscale** (Go). No Rust Tailscale control server exists → none credible → **stuck**.
5. **Gitea** (Go). Forgejo is Go too; Radicle is Rust but a different model → **stuck**.
6. **ngircd** (C). No credible Rust IRCd → **shrinking**: chat is moving to Matrix (M1).
7. **Docker on Box I** for third-party services. podman/youki change nothing that matters →
   **lazy, harmless**. Box M runs no containers.
8. **C tor**, only if D-12. Arti (Rust) onion services aren't production-grade as far as I know
   → **stuck for now**; re-check before adopting.
9. **The SQL schema.** It's data, not code; stays SQL.
10. **Cloudflare, during the hybrid phase:** DNS, Email Routing, the JS `email-gate` bridge, plus
    Resend/Brevo outbound → Stalwart on a box with :25, and registrar DNS → **lazy by budget,
    on purpose** (constraint 5). The proxy is *not* kept (see §1).
11. **Registrar / DNS provider.** It's a service, not software. hickory-dns as self-hosted
    authoritative DNS is possible but cosmetic.

**Rejected from the original DeepSeek list, with reasons:** kanidm (n3xu5 *is* the IdP),
vector/openobserve/quickwit/greptimedb (one binary → journald + `tracing`; no observability
stack for zero users), sops (rage covers the at-rest bundles; nothing needs sops), youki,
pingora-as-proxy (see 3), lettre (Stalwart sends), shuttle/spin/cargo-lambda (not serverless
anymore), leptos/dioxus for n3xu5 (no-JS/Tor-Safest pages are the house rule; askama fits it).

## 7. Decisions pending

| # | Question | Recommendation |
|---|---|---|
| **D-1** | Where does the workspace live? | ✅ **Answered 10-23:** `Native/n3xu5-rs`, origin Gitea on the VPS, no GitHub. Rust forge later |
| **D-2** | Mail: Stalwart or a custom ingest crate? | **Hybrid first (answered 10-23: Cloudflare where smarter):** keep Email Routing + `email-gate`, bridge ciphertext to `n3xu5d` (RS-41). **The end state is still Stalwart, pending spike RS-03.** It already does per-user OpenPGP encryption at rest without holding private keys, the same model as `email-gate`, plus queueing, DKIM and JMAP. Verify: AGPL community edition covers what we need, its directory can authenticate against n3xu5 (OIDC or SQL), and it encrypts to `users.data_pubkey`. A custom ingest crate (~500 lines on `mail-parser`) is the fallback |
| **D-3** | Separate member-data box? | **Yes**, per the VPS ADR's own isolation reasoning |
| **D-4** | Registrar | **Deferred (hybrid):** Porkbun stays. Njalla later for anonymity, accepting that they hold title; persona domains first, `n3xu5.art` last |
| **D-5** | Authoritative DNS | **Deferred (hybrid):** Cloudflare DNS stays; hickory-dns is cosmetic |
| **D-6** | Outbound mail | ✅ **No longer blocking:** Resend/Brevo stay during the hybrid phase. Box M no longer needs :25; ask about it anyway, since it decides when Stalwart can land |
| **D-7** | Reverse proxy | keep Caddy (exception 3) |
| **D-8** | In-site chat | ✅ **Answered 10-30 (Nova): dropped.** The DO and `chat_*` tables aren't ported; Matrix covers it per M1. The nav's `chat` link leads to `/chat`, a page pointing at the co-op's IRC and Matrix (set by the `CHAT_*` settings; until they're set it says chat isn't set up yet) |
| **D-9** | `savug_*` tables | ✅ **Answered 10-23:** SAVUG is a draft, so **its tables aren't ported**. SAVUG comes back later as a tenant built on the module system, which is the test of whether the modules are actually reusable |
| **D-10** | Browser crypto | keep the vendored JS this round (exception 2); wasm next round |
| **D-11** | Session map | mark **P1** (Cloudflare prod/beta split) **superseded**; fold **A1** into RS-15. F1 (UDK browser QA) still applies, just against `n3xu5d` |
| **D-12** | Tor onion service for n3xu5d | optional; recommend yes at launch, not now |
| **D-13** ✅ (12-14, Nova) | OSS licence of the workspace | Was GPLv3. **Nova, 12-14: free to copy for any use, but nobody can copy it and then own n3xu5.** Code MIT OR Apache-2.0 (Apache's patent grant and retaliation), specifications and documentation CC0 1.0 as prior art, third-party files keep theirs, the nonprofit holds the name and the validated mark. README "License" |
| **D-14** | Offsite backup target | rustic → the laptop now; the parents' node or a no-KYC storage box before launch |
| **D-15** ✅ | Where does the **passphrase unlock** (the UDK key that decrypts mail and files in the browser) happen, now that login is on another origin? | **At each app, after SSO.** The IdP proves identity; the key that decrypts your data is derived in the origin that holds the data, and never crosses origins. Costs a second prompt ("unlock") per app origin per session. The alternative, deriving it at the IdP and `postMessage`-ing it to the app, moves key material between origins, which the operator-blind design exists to avoid |
| **D-16** ✅ | Default sign-in UX | **Redirect as the baseline, popup when JS is on** (consequence 4). Alternative: popup-first, which breaks for no-JS/Tor users unless they're redirected anyway |
| **D-17** ✅ | The old **ticket SSO** (`/sso/authorize` + `/sso/verify`) that Forsyth Zines uses | **Retire it; OIDC only.** Forsyth Zines moves to OIDC at cutover (its repo, its own change). Keeping both doubles the attack surface of the most security-critical code |
| **D-18** ✅ | Which second factors | **Passkeys, authenticator-app codes, recovery codes, email codes**, plus the existing PGP challenge (Nova, 10-25) |
| **D-19** ✅ | Crew/admin requirement | **Any second factor**; a PGP key stays required for encrypted crew mail only (Nova, 10-25) |
| **D-20** ✅ | Plain members | **2FA optional, encouraged** (Nova, 10-25) |
| **D-21** ✅ | Do email codes count toward the crew/admin requirement? | **Yes** (Nova, 10-25; C had recommended no). Any of the five methods satisfies the crew/admin requirement |
| **D-22** | Per-project security requirements: shape and combination rules | **C's design** (§ Security requirements): global floor, projects can only tighten, strictest field wins, passkeys never excludable, step-up at access. Overrule any part |
| **D-23** ✅ | Online office / collab suite | ✅ **Answered 10-30 (Nova): ArtCraft's office apps, not Nextcloud + Collabora**, and we contribute upstream. WordCraft, GridCraft and DeckCraft (plus PdfCraft) from [`storytold`](https://github.com/storytold): pure Rust, MIT/Apache-2.0, DOCX/XLSX/PPTX, with a WebAssembly build that n3xu5d serves as static files. They edit **in the browser**, so documents stay UDK/group-key ciphertext on the server: operator-blind office docs, no server-readable "collab" data class (the Vault files-explorer spec §4 problem goes away) and no rendering server (the VPS-upgrade gate goes away). **Gap:** no live co-editing yet (comments and tracked changes only), so **our upstream commitment is end-to-end-encrypted co-editing**: synced command ops, encrypted with a group key, relayed by n3xu5 as ciphertext, proposed first as an RFC in `storytold/craft-contrib`. **Risks:** the apps are alpha and fast-moving (pin versions, keep standard file formats so nothing is locked in). Work: RS-70 |
| **D-24** ✅ | Upstream first | ✅ **Answered 10-30 (Nova):** n3xu5 **bridges** free projects instead of building new ones; n3xu5 versions are polish and freedom on top of upstream, never forks. Two answers to one problem are fine: **LibreOffice** (desktop, download-edit-upload) is offered beside ArtCraft (in-browser), and we carry insights between **Krita and ArtCraft**. Make duplicated effort less attractive (survey, contribute upstream first, credit visibly), never disparage. Details: `docs/design/UPSTREAM.md` |
| **D-25** | Protection modes | **Direction answered 10-30 (Nova):** each space (instance, project, persona, page, mailbox) picks how exposed it is, from **shielded** (darknet-level protections: onion/I2P, no identity, no JS needed) to **public and compliant** (named, indexed, tax records), on one platform; every mode is lawful. **Design by C, for review:** three presets over the D-22 strictest-wins policies, `docs/design/PROTECTION-MODES.md`. Darknet protections, never darknet markets (ethics charter §3) |
| **D-26** | Domains and DNS for hosted projects; a registrar that doesn't require ID | **Design by C, for review** (`docs/design/DOMAINS.md`): four tiers: (1) a free subdomain on a separate projects domain with a wildcard certificate; (2) bring your own domain, verified by TXT, certificates through Caddy on-demand TLS gated by n3xu5d; (3) managed DNS, first on a zone-scoped Cloudflare token, later our own authoritative DNS (D-5); (4) the co-op registers for a project, with guaranteed transfer-out. Registrars: persona and shielded domains move to a proxy registrar (Njalla-style) first, `n3xu5.art` stays named (D-4) |
| **D-27** ✅ | No pasted private keys | **Answered 10-30 (Nova): never paste a private key; old accounts don't matter. Built 11-04** (`docs/design/KEYS.md`): passphrase-first setup with no PGP key (the UDK and data keypair are made in the browser, as `enrollKeyless` already half does); unlock once per session via a server-held session key plus a browser-held wrapped UDK (Proton's persisted session); a recovery phrase or file instead of the PGP key; legacy accounts open their old UDK once (a key file, or outside the browser). Reopens D-10 for this piece only |
| **D-28** | All Rust, and Tor Browser at Safest | **Direction (Nova, 11-04): aim for all Rust; careful users run Tor at Safest.** Safest turns off JavaScript, and with it WebAssembly, so no in-page decryption can run there in any language. **Plan:** (1) move the browser crypto (`udk.mjs`, OpenPGP.js, Argon2) into Rust compiled to WebAssembly on `n3xu5-pgp`, leaving a few lines of JS to load it (this supersedes D-10's "next round"); (2) a native Rust client (`n3x` or desktop) as the full path for Safest users, decrypting locally while the site stays usable without JS |
| **D-29** ✅ | Canaries | **Answered 11-04 (Nova): both.** **Warrant canary:** `/canary` verifies the operator's clearsigned statement (`scripts/canary-sign.sh`, signed on the operator's machine) against the configured key on every view, dates it by the signature, and says plainly when it's overdue, tampered with or missing. Statements: no gagged orders, no forced changes, no known seizure, no data handed over on legal demand. Legally untested; not legal advice. **Deploy canary:** `redeploy.sh` runs each new build on a fresh copy of the live data first (`n3xu5d-restore.sh canary`) and stops before touching live if it fails |
| **D-30** ✅ | The forum | **Answered 11-04 (Nova): Lemmy's Rust core plus our own no-JavaScript front end.** The spike (`docs/design/FORUM-SPIKE-LEMMY.md`) found Lemmy has the Reddit/Dread features and, in 1.0 (beta), OIDC sign-in and private communities, but is read-only without JavaScript. So: Lemmy 1.0 once stable as the back end, and **for the front end, contribute to lemmy-ui-leptos** (LemmyNet's own Rust UI, whose stated goal is full use without JS or WASM) rather than write our own: port it to the 1.0 API, add sign-up, posting, replies, OIDC from a plain link, moderation pages, no IP logs. Encrypted spaces later as a layer (D-28). Through `upstream/lemmy/0001`, maintainers first |
| **D-31** ✅ (11-04, proposed by C, confirmed by Nova) | Rate-limiting the OIDC token endpoint | **Per authenticated confidential client, not per IP.** The reference counts `/oidc/token` against `RL_AUTH` (5 a minute per IP), and n3xu5d did too. A relying party redeems codes from its own server, so every member signing in through one site (the forum, the mail client, Forsyth Zines) shared that one IP's five a minute: a launch-day bottleneck. Now: an authenticated confidential client has its own bucket (`RL_TOKEN`, default 120 a minute, optional in the config so the live one needs no change); failed client authentication and public clients still count against the caller's IP, so guessing a secret stays slow and nobody can drain a public client's budget. The apex redeems in-process and was never limited. A deliberate divergence from the reference (`docs/ROUTES.md` still lists the reference's `RL_AUTH` for that route). Tested in `crates/web/tests/oidc.rs` |
| **D-32** ✅ (11-05, Nova) | Encryption with nothing to set up | **Silent keys now, one password later.** Proton-level ease, Signal-level privacy: the default stays operator-blind, so keys are made in the browser without asking and kept on the device; a recovery phrase is a standing offer, never a gate; stronger choices stay opt-in. Next, the sign-in password also unlocks the keys, so a new device needs only the password. `docs/design/KEYS.md` §6 |
| **D-33** ✅ (11-12, Nova) | Everything else to Rust | **Every repo under `~/DevOps` moves to Rust except `sensitive-archive`, `ticketer` and `NERVE`.** Extends D-28 to our other tools; answers SLIM §8's second question for our own tools (others' tools: still the standards question); replaces ALIGNMENT's LittleBrother row 4. Exceptions, shared pieces first (Rust sign-in crate, one site pattern, one browser UI, one mobile shell) and the three waves: `docs/design/RUST-ALL.md` |
| **D-34** ✅ (11-12, C under Nova's delegation) | Opus I | Nova, 11-12: "make as many decisions as possible yourself, based on and in improvement of the standards, until the whole philosophic and software stack has gone through one magnum opus cycle, starting with the cybersecurity Black October that prompted the everything-Rust switch." So the strongest model decides what a doc or standard can settle, and records each one here. **Still Nova's:** money, law, what members are promised, every production step (AGENTS.md rule 3), anything on her accounts, and facts only she knows. The cycle and its evidence: `~/DevOps/docs/OPUS-1.md`. **Limits (added 11-12 on the core critique's rulings 22 and 23):** the delegation ends when Opus I closes (OPUS-1's last promotion) or when Nova says so; every delegated row is marked "C, delegated" and listed in OPUS-1 for Nova's skim, since its author also reviewed the work; a delegated decision that touches licence terms, member-facing names or member limits is **⏸ provisional** until Nova confirms it (D-40, D-41, D-46, D-47), and nothing built on it deploys before she does |
| **D-35** ✅ (11-12, C, delegated) | `/api/messages` | **Retired, not ported.** `/support` tickets cover the public contact form and its admin list (audit 2026-11-11, routes sorted 11-12). One way to do each thing (AGENTS.md rule 5) |
| **D-36** ✅ (11-12, C, delegated) | The old `/auth/authorize` check | **Not built.** Nothing in `~/DevOps` calls it; the weekly-deploy runbook gains one read-only check of `n3xu5-box`'s Caddy config for `forward_auth`/`auth_request`, and a hit there becomes an OIDC client with `require_scope` |
| **D-37** ✅ (11-12, C, delegated) | Archiving the JS site (`docs/ARCHIVE-JS.md` decisions 2–4) | 2: done 11-11. 3: export D1 and R2 once to the encrypted archive bucket, then delete the dormant Workers (never the data) in the **2026-11-25** window, with Nova's go for each step; the rollback window ends there. 4: as recommended (last commit, tag `final-js-2026-11`, GitHub archived read-only and private, folder stays with `ARCHIVED.md`) |
| **D-38** ✅ (11-12, C, delegated) | SLIM §8 | **No fixed ceiling on the server's dependency tree; growth must be explained.** `scripts/tree-check.sh` compares against a recorded count, and the gate fails if it grows without the record and a `SLIM.md` line saying why. "n3xu5-compatible" for others' tools means the interfaces (OIDC, OpenPGP, Matrix, the sealed-file format), not the language; our own tools are Rust (D-33) |
| **D-39** ✅ (11-12, C, delegated) | RUST-ALL §5 | 1: **Leptos is the one Rust browser UI.** 2: **LicenseInjector is CLI only** until a user asks for a GUI. 3: **VIPLuxVac stays on Cloudflare Pages, not ported**, until its client asks (it's theirs). 4: settled by OpenCampus decision 0009 (enrollments keyed on `sub`) |
| **D-40** ✅ (11-12, C, delegated; confirmed by Nova 11-12) | MythOS licence; who LittleBrother is for (ALIGNMENT Q1, Q3) | **MythOS: GPL-3.0-or-later**, the house licence (reversible until first publication). **LittleBrother is for people at risk of surveillance:** its database is encrypted at rest under a key the user holds (C designs), and the crowdsource server is offered to no one else until it signs in through the n3xu5 IdP and has a logging and retention statement |
| **D-41** ✅ (11-12, C, delegated; confirmed by Nova 11-12) | MEDIA §4, the design questions | Q4: members get **`media.<handle>.n3xu5.art`**, never their page's own name. Q6: the file-size leak is **accepted** for a personal library and said so in the doc; padding is opt-in later. Q1–Q3 and Q5 are facts only Nova knows |
| **D-42** ✅ (11-12, C, delegated) | One Markdown renderer (SLIM §4) | **The mail renderer's behaviour wins** (quote depth limit, `\r` handling), with the page renderer's link allowlist, as one function in `crates/core` (it must build for WebAssembly). Page bodies aren't compared any more (ARCHIVE-JS decision 1), so pages may change |
| **D-43** ✅ (11-12, C, delegated) | JSON replies (SLIM §4) | **One shape:** `n3xu5_api::wire::ApiError` (`{"error": …}` with the status, through `AppError`) for every failure, and one `util::json(status, body)` for a body already serialised (most are, to match the reference byte for byte); `axum::Json` only where a typed value is serialised. Refined 11-12 on reading the code: the eight local builders were all the same three lines, so this merges them without changing a byte |
| **D-44** ✅ (11-12, C, delegated) | Sealed secrets: `chacha20poly1305` → `aes-gcm` (SLIM §2) | **AES-256-GCM with a random 96-bit nonce and a version prefix, under a key derived for it alone**, over three deploys so each can be rolled back (an old binary that can't open new values would lock members with an authenticator app or email code out): 1 (11-18) reads both formats and still writes the old one; 2 (11-25) sets `sealed::WRITE_V2`, writes the new one and re-seals every row at startup (counts logged, no values); 3 (12-02) drops `chacha20poly1305`. C writes it (WORKFLOW §3) |
| **D-47** ✅ (11-12, C, delegated; confirmed by Nova 11-12) | Uploads and downloads (audit top ten 9; 3.4, 3.5, 7.4) | **Bounded now, streamed where it's cheap.** Refuse on the declared `Content-Length` (size, quota, disk) before reading a body; one upload at a time per quota owner (closes the quota race, since quota is per member and a group's files count against its owner); at most four bodies buffering server-wide (memory bound, about 400 MiB); at most 10,000 live files per member. Downloads, mail objects and portal media **stream** from the store. **Deferred, explicitly:** streaming uploads into the store (the caps bound them) and a paged drive list (UI work; the file cap bounds the list). Briefs RS-111, RS-112 |
| **D-46** ✅ (11-12, C, delegated; confirmed by Nova 11-12) | `/login/salt` and old accounts (audit top ten 8, second half; 6.2) | **Deferred with a trigger:** a v0 account's hash is over the plain password, so hiding it would lock it out. The limiter already covers the endpoint; the runbook counts v0 accounts each window; at 0 the v0 branch goes and the answer is uniform. `PASSWORD-SPLIT.md` says so at the top **Nova, 11-18: and a date.** Four v0 accounts on live; from the end of 2026-12-31 UTC (`password_v0_until`) a v0 password no longer opens its account and `/login/salt` answers for it as for nobody, so the answer is uniform without waiting for 0; recovery is the way back in. The v0 branch still goes at 0 |
| **D-45** ✅ (11-12, C, delegated) | p0rkch0p-intake | **Retired, not ported:** its page never called the Worker. The Worker is deleted with the Cloudflare leftovers (D-37, Nova's go); the page stays in its repo |
| **D-48** ✅ (11-18, C, delegated; confirmed by Nova 11-18) | Caps on groups and posts per member (audit 11-12, 6) | **Count caps, the disk guard on every write that grows the database.** A member owns at most **50 groups**; writes at most **200 posts a rolling day** across group posts and forum posts, a new thread counting once by its opening post (the board is crew-only and stays as it is). Each of those writes also passes `disk::refuse` with its size, as uploads do. Sizes per item are already capped (group post 256 KiB, forum 20,000 characters), so a member's day is bounded. Indexes in migration 0031. Brief RS-115 |
| **D-49** ✅ (11-20, Nova) | Which sign-in methods n3xu5 accepts | **Most verifiable ones, beside its own.** Nova: "n3xu5 should accept most verifiable sign in methods. We're one solution, not the cops." `sso.n3xu5.art` stays the one identity provider its relying parties talk OpenID Connect to, and lets a person sign in there with their n3xu5 password or passkey, or through an upstream provider that can be verified: any OpenID Connect provider (Google, Microsoft, Apple, GitLab, another n3xu5-style instance) and GitHub's OAuth sign-in; each linked to a n3xu5 account the person controls, none required, n3xu5's own methods always offered, so anonymous use stays possible. The design (account linking, what an upstream provider learns, recovery, which providers first) is C's (WORKFLOW §3: sign-in); turning it on is a production change in a Wednesday window with Nova's go. **Designed 12-02 by C: `docs/design/UPSTREAM-SIGNIN.md`** (briefs RS-125 to RS-129) |
| **D-50** ✅ (11-25, Nova) | When a second way is allowed (refines AGENTS.md rule 5, SLIM §8) | **When it helps an upstream we like, or when it adds support for another standard.** Nova: "We can also run a second way of doing things if it helps an upstream we like. We want to make the most marketable standard while supporting as close to literally every standard as possible." Read with D-38 and D-49: inside our own code, one way per job stays the default (one HTTP client, one renderer, one error shape). At the edges (file formats, protocols, sign-in methods, the tools an upstream works with) the aim is the reverse: one default we lead with and market, and support for as many other standards as we can. Each second way still gets a SLIM.md line naming its reason ("upstream: X" or "standard: Y"), and growth of the server's tree is still explained (D-38). First case: running ArtCraft's AutoCraft beside our own tooling is allowed (WEBCRAFT.md §7) |
| **D-51** ✅ (11-26, Nova) | ArtCraft and its community are the user-facing apps; n3xu5 is the backend and the bridges | Nova: ArtCraft "has really become very close to what I wanted n3xu5 to be ... so we can focus on things like decentralized backend. ... we just need to adopt mailcraft and start contributing upstream." So: (1) **n3xu5 stops building its own front-end apps where a Craft app covers the job, starting with mail:** MailCraft (`UCSLabs/mailcraft`, MIT OR Apache-2.0, pure Rust, IMAP/SMTP on the desktop, JMAP in its browser build, OpenPGP signature checks) replaces n3xu5's mail client, and the pinned web build is hosted like the other Craft apps. (2) **Our work moves to the server and the bridges:** speaking the standards those apps already speak (JMAP first, so MailCraft's web build reads n3xu5 mail; then CalDAV/CardDAV), the web gateway, the federated, decentralized backend. (3) **What only we have goes upstream:** OpenPGP encrypt and decrypt for MailCraft (its issue #30; we've proven rPGP interop). Read with D-23, D-24, D-50 and `docs/design/CONNECTORS.md`. *Agent's default, not Nova's words:* the old client is retired only once MailCraft can read n3xu5's encrypted mail; until then both stay. Work: queue rows of 11-26 |
| **D-52** ✅ (11-27, Nova) | Limits protect security, not usage; abuse reports drive the rest | Nova: "Stop rate limiting email but keep rate limiting signins obv. My intent is to not arbitrarily limit users, we can keep *security* limiters." So the per-member daily send cap (`RL_SEND`) and the new-account wait (`SEND_MIN_AGE`) are gone, and JMAP gets no per-account limit. Kept, as security limiters: sign-in attempts (`RL_AUTH`), code redemption per client (`RL_TOKEN`), anonymous messages per IP (`RL_MSG`), the cap on live JMAP tokens, and the site-wide outbound cap (`RL_SEND_SITE`), which keeps the relay's daily quota from running out under sign-in codes. Abuse reports replace usage caps: after reports about a member from several different members, that member's sending and API use slow down (not stop) until an admin upholds or clears them (Nova chose this over pausing or nothing automatic). *Agent's reading, not Nova's words:* `RL_MSG` and `RL_SEND_SITE` count as security limiters. |
| **D-53** ✅ (11-28, C, delegated; addresses confirmed by Nova 12-01, `79d7d96`) | Member sites WebCraft publishes to | **Sites with drafts, versions and review notes beside member pages, and going live only by a person.** WebCraft's n3xu5 `Host` (its design §14.5, brief WC-16g) calls an API on the co-op origin with a token for one site (`site:<id>`, public native client `webcraft`, the ordinary one-hour OIDC access token). That token uploads drafts (manifest, then only missing blobs), lists versions, reads notes and *asks* to go live. Making a version live, or putting an old one back, happens only on an owner's approval page on `n3xu5.art`, with the session cookie and a sign-in under 10 minutes old; no bearer token reaches it. Drafts are served at `<secret>.drafts.n3xu5.art` (128-bit secret, noindex, no-store), live sites at `<name>.<handle>.n3xu5.art`. Both addresses are member-facing, so ⏸ until Nova confirms. Publishing stays by request (11-06), storage counts against the host's one quota (D-47), only machine and anonymous-input limits apply (D-52), CP-11 holds cover sites. Spec: `docs/design/MEMBER-SITES.md`; briefs RS-118 to RS-124; production (RS-124) in a Wednesday window with Nova's go |
| **D-54** ✅ (12-02, Nova) | The shared mail budget (audit 12-02 #7) | **A fair share only when mail is short; a bigger relay plan once we regularly get close.** Nova: "Start with (a) but keep (b) as a plan for once we're regularly approaching limits." While more than half the day's site-wide budget (`RL_SEND_SITE`, 80) is left, no member is limited (D-52 holds). Past half, each member may send at most 10 more that day; admins still never blocked. A site's notes doorbell gets its own budget, 20 a day per site, outside the members' 80. **Trigger for (b), a paid relay plan:** the fair share comes into force on 3 or more days in any 7, which raises an operator alert; Nova then decides the plan (money). Brief RS-138; `docs/design/PROPOSAL-2026-12-02-holds-and-mail.md` §2 |
| **D-55** ✅ (12-02, Nova: "Holds as recommended") | CP-11 holds on addresses (audit 12-02 #2) | **An address holds exactly what it serves; at most 5 automatic holds per report; no auto-lift.** A page's address holds that page, a site's (any path on it) that site, a draft's that draft; a path that serves nothing holds nothing and is listed for the operator, as a bare handle is (12-01's option (b) stands). "Hold everything of theirs" stays an operator's button. A report naming more than 5 things holds none at once and is listed. A second report of something held adds to its record, not a new hold. Account deletion while something is held stays blocked (preservation). Brief RS-139; `docs/design/PROPOSAL-2026-12-02-holds-and-mail.md` §1 |
| **D-56** ✅ (12-02, Nova) | NCMEC registration (CP-11's automatic reports) | **No electronic-service-provider registration with NCMEC.** Nova: "I disagree with needing to break my privacy to make my site safer. We'll find or develop a better way, relying on user reports for now. Dread manages to stay CP-free and anonymous, we can learn a lot from dread." CP-11 keeps working on members' and visitors' reports (hold at once, D-55). **Open, flagged by C 12-02:** the privacy page (`privacy.html:65`) promises a report to NCMEC "as US law requires of providers" (18 U.S.C. §2258A). Until something better exists, C's recommendation is that the operator files each confirmed case by hand through the public CyberTipline form, which needs no registration, so the page stays true; whether that meets a provider's duty is a question for a lawyer, not settled here. Research row: what Dread and similar anonymous forums do to stay clean (queue) |
| **D-57** ✅ (12-16, C, delegated) | One sharing model for every member-owned object (Nova's want, 12-16) | **Private by default; sharing is one `shares` table of grants.** Grantees: `anyone` (public), `members`, a group, a person (shared, managed), a `link` (shared by link); roles `read`, `comment`, `write`, `manage`; links read or comment only, hashed, always expiring (90 days default). Containers pass shares down. One access function decides everywhere; no operator bypass on member-owned objects. Encrypted things share by group key as built, links carry their key in the fragment. Spec: `docs/design/SHARING.md`; brief RS-145 |
| **D-58** ✅ (12-16, C, delegated; confirmed by Nova 12-16, with her go for the public repo and upstream PRs, virtual testing first) | Sneakernet: n3xu5 over sticks, paper, radios and links that come and go (Nova's want, 12-16: "from sneakernet to neonets like LoRa to the internet and overlays") | **One bundle, one envelope, many bearers.** A bundle is a Bundle Protocol v7 bundle (RFC 9171) with no source, an opaque per-contact mailbox (or a blind drop address), a coarse date and a lifetime; its one payload is an OpenPGP envelope, signed inside, encrypted to hidden recipients, padded. Bearers: folder first, then QR and paper (Uniform Resources), TCPCLv4 over the internet and overlays, Reticulum and Meshtastic. `ciborium` is the one CBOR crate (`bp7` forked off unmaintained `serde_cbor`, fix offered upstream). Not post-quantum by default, flagged; v6 ML-KEM + X25519 keys opt-in. Code in a new `sneakernet` repo; WebCraft's `seal` moves there as a stopgap, then to `craft-openpgp`. Spec: `docs/design/SNEAKERNET.md`; queue rows 71–79 |
| **D-59** ✅ (12-17, C, delegated) | Identity and cryptography as services for anyone's site (Nova's want, 12-11; queue row 68) | **Offered beside other providers, never required, and never a way to identify people to sites.** Sites that aren't first-party get a pairwise `sub` and only the claims the member ticks; registration stays the operator's. Members may publish their data key by WKD (both methods, off until they turn it on; `openpgpkey` reserved). A form can seal to a member's key and arrive as encrypted mail in their inbox, sealed where it is taken (WebCraft §27's rules), failing closed. Spec: `docs/design/IDENTITY-SERVICES.md`; work IS-0 to IS-4 after Nova's three answers on what is offered to whom (§8) |
| **D-60** ✅ (12-17, C, delegated) | Sneakernet drops, towers and couriers: when walking is the network (Nova's want, 12-17: dead drops, towers you plug sticks into, a handheld/Flipper app that reads what you may and carries the rest) | **One sync at every stop: look, forget the dead, take yours, leave what is missing, carry the rarest.** Drops are dumb folders marked shared by `DROP.txt`; towers are n3xu5d's node in kiosk form (storage-only USB, radio between towers); couriers carry with no keys by default. Three tiers in the one envelope (public signed, circle, private). Two optional visible blocks: postage (SHA-256 proof of work, cheap to check) and a delivery tag (released late, elsewhere). Towers pay couriers in charge for novel stamped bundles, because the simulation shows free riders get their mail as well as carriers. Spec and simulation: `docs/design/SNEAKERNET-DROPS.md`, `docs/design/sneakernet-drops/`; queue rows 80–85 |
| **D-61** ⏸ (12-17, C, delegated) | The lineup's shared crates (Nova's want, 12-17: "we probably need a n3x-libs structure like artcraft has") | **One public repository, `n3x-libs`, laid out like craft-libs** (crates `n3x-<name>`, git tags, one gate). **Every crate names the smallest machine it runs on** (`mcu`, `wasm`, `device`, `server`), checked in CI, and depends only on its class or smaller: Sneakernet's lesson made a rule. Core, API, sign-in for others' sites, `site`, the member's client and the board engine move there one PR at a time, one copy at every step; the server's own crates stay; Sneakernet stays its own format repository. Then `n3x-node`, a signed description of what a machine can do, for the Swarm. Spec: `docs/design/N3X-LIBS.md`; waits on Nova's go to make the public repository (§8.1) |

## 8. Sequence

| Phase | What | Gate to leave it |
|---|---|---|
| **0 — scaffold** | decisions, workspace, reference server, Stalwart spike | `just check` green on an empty workspace; ref-server answers the first 10 scenarios |
| **1 — foundations** | core, api (route inventory = A1), pgp, db, store, passwords | crates green; interop matrix green as a workspace test |
| **2 — server** | n3xu5d skeleton, then one area per task | each area's scenarios pass on reference **and** n3xu5d |
| **3 — mail** | hybrid bridge `email-gate` → `n3xu5d` (RS-41); Stalwart later (RS-42) | mail to a test user lands encrypted; webmail decrypts in browser |
| **4 — data** | `n3x import` from frozen D1 export + R2 dump | imported DB passes scenarios; Nova's own account works |
| **5 — infra** | order Box M, provision (runbook Nova runs), backups, DNS | restore test passes (the F5 lesson: unproven backups don't count) |
| **6 — cutover** | after New Year, Nova-gated; RPs repointed | Forsyth Zines + SAVUG logins work against n3xu5d |
| **next rounds (north star)** | OPAQUE login; browser crypto → wasm (`n3xu5-pgp`); signed reproducible static bundles; native client on the shared crates; iroh node↔node replication; instance↔instance federation; SAVUG rebuilt as a module tenant | each one moves a row of the north-star table |
| **orbit** | C2-Panel → Rust on `n3xu5-api`; node-agent; Android via uniffi (replaces the gomobile D2 plan); MythOS (its Rust decision isn't recorded anywhere yet); s-ide; a Rust forge to replace Gitea | separate rounds, same doctrine |

Traps, said out loud:
- **Don't port chat** (D-8).
- **Don't touch the browser crypto in this round** (D-10).
- **Don't turn on Cloudflare's proxy for `n3xu5d` as a convenience.** It sees every login password (§1).
- **Don't rewrite `email-gate`.** It gets replaced by Stalwart, not ported (§1).
- **Don't treat a green `cargo test` as parity.** Parity is `n3x smoke` on both servers.
