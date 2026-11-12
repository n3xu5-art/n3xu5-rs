# Bringing the other tools into line with n3xu5 (plan, 2026-11-11)

Nova: "make plans for other tools like myth-os and littlebrother to get into alignment." From a
read-only survey of both repos on 11-11; nothing was built or run, and neither was checked live.
"In line" here means the rules `n3xu5-rs` already follows: sign-in through the identity provider
(`docs/SSO.md`), a named gate, a licence, an `AGENTS.md`, no deploy outside the weekly window, and
the logging stance in `docs/LOGGING.md`. What "n3xu5-compatible" means formally is the standards
work (Nova's goal 5); this plan only covers what's already decided.

## MythOS (`WebDev/mythos-os`)

A local-first life-OS game: React, TypeScript, a small Cloudflare Worker for sign-in. Rounds 1 to 7
are done; rounds 8 (encrypted sync) and 9 (crew) were waiting on n3xu5.

| # | Gap | Fix | Owner |
|---|---|---|---|
| 1 ✅ code done 11-11, not deployed (`mythos-os` `aeb868e`, ForsythZines `210c616`, both on Gitea only; each Worker's README has Nova's steps) | **Sign-in uses the retired ticket scheme** (`worker/src/index.js` calls `/sso/authorize` and `/sso/verify` on `n3xu5.art` with a shared secret). `docs/SSO.md` retires it (D-17), and I found no such route in `crates/web/src`, so sign-in is probably broken since the 11-06 cutover (not tested) | Move the Worker to OIDC with PKCE against `sso.n3xu5.art`, as a registered client. ForsythZines needs the same move (`docs/decisions/0002` there), so do them as one piece of work with one shared, tested snippet | C designs once; O ports both from a brief |
| 2 | **No licence** (`private: true`, no LICENSE) | N decides. *Suggested:* GPL-3.0-or-later like `n3xu5-rs`, unless MythOS is meant to stay closed | N |
| 3 | **Docs point at the old repo** (`README.md:141`, `ROADMAP.md:142`, `tasks/round-8/*` audit against `WebDev/n3xu5`) | Repoint to `n3xu5-rs`; part of `docs/ARCHIVE-JS.md` step 4 | O |
| 4 | **Round 8 was blocked on a key that now exists.** Its sync design encrypts under n3xu5's User Data Key; `docs/design/KEYS.md` and `crates/client` now provide it | Re-plan round 8 against the live key design: the browser gets the key through `crates/client` built for WebAssembly (PLAN 4.1) or the files API, never a copy of the crypto | C |
| 5 | **Deploys directly** (`npm run deploy`) | Same rule as everything else: the weekly window, Nova's go | already in the DevOps `AGENTS.md` |
| 6 | No CONTRIBUTING, no CI, hostname still listed as an open question | Small; with item 3 | O |

Order: 1 (sign-in is the only part that may be broken for users), then 3 and 6 together, then 2
when N decides, then 4 as its own design.

## LittleBrother (`Native/littlebrother`)

A passive radio survey and counter-surveillance app: Flutter and Dart, three packages, GPL-3.0.
Last commit 2026-07-18, tree clean. It has no n3xu5 sign-in and stores its data in local SQLite,
unencrypted.

It doesn't need to become part of n3xu5 to be in line. The gaps are about how it's worked on, and
about its one networked piece:

| # | Gap | Fix | Owner |
|---|---|---|---|
| 1 | **No `AGENTS.md`, no gate, one test file** | An `AGENTS.md` and a `just check` (`dart format --set-exit-if-changed`, `flutter analyze`, `flutter test`); an `opencode.json` only when work is first delegated there, as the DevOps rules say | O, from a brief |
| 2 | **The crowdsource server** takes uploads over HTTPS with its own JWT or API-key auth (per its docs; the code wasn't read) | Decide whether it should ever run for other people. If yes: sign-in through the n3xu5 IdP, and a logging and retention statement, because location-tagged radio observations are sensitive. If no: say so in its README and leave it local | N decides; C designs if yes |
| 3 | **Data at rest is plain SQLite** | If the app is for people at risk, encrypt the database with a key the user holds. A design question, not a quick fix | C, after N says who it's for |
| 4 | **It's Flutter, and n3xu5's rule is all Rust (D-28)** | ~~Not worth a rewrite on principle.~~ **Superseded by D-33 (11-12):** it moves to a Rust core with thin radio shells, last, in `RUST-ALL.md` wave 3 | N |

Order: 1 now (cheap, makes later work safe), 2 and 3 after Nova answers the questions below.

## Questions for Nova

**Decided 2026-11-12, D-40:** 1, GPL-3.0-or-later; 3, people at risk of surveillance (encrypted at rest, the crowdsource server for no one else until it signs in through the IdP). 2 and 4 stay open.

1. MythOS: open source under GPL-3.0-or-later, or closed?
2. MythOS: is anyone using sign-in there today? If so, item 1 jumps the queue.
3. LittleBrother: who is it for, and should the crowdsource server ever be offered to others?
4. Are there other tools you want on this list (S-IDE, OpenCampus, ForsythZines, Teardown)?
