# Everything to Rust, and growing n3xu5 slimmer (plan, 2026-11-12)

Nova, 2026-11-12: *"make plans to get everything but [sensitive-archive] moved over to Rust and
proceed with growing and slimming n3xu5"*, then *"skip ticketer and nerve as well."*

This is **D-33** (`tasks/00-RESTACK.md` §7). It extends D-28 ("all Rust" for n3xu5 itself) to the
other repos under `~/DevOps`, and it answers the second open question in `SLIM.md` §8 for our own
tools: they are Rust. Whether a tool *someone else* builds must be Rust to call itself
n3xu5-compatible is still the standards question. It replaces `ALIGNMENT.md`'s LittleBrother row 4
("not worth a rewrite on principle").

Survey by Claude on 11-12 from `git ls-files`, READMEs and line counts; nothing was run.

## 1. What "moved to Rust" means

**Done** for a repo means: the code we write there is Rust; its `just check` builds and tests the
Rust; the old language's files are gone (`git rm`, so history keeps them); and what it did before
still works, shown the way n3xu5 showed it: the old version's tests or scenarios, run against the
new one, pass before the old one goes.

**Still not Rust, on purpose** (the restack's exception list, §6, plus what other repos add):

| What | Why | Where |
|---|---|---|
| HTML, CSS, Markdown, SQL, YAML | content and data, not code | everywhere |
| A few lines of browser JS to load WebAssembly | browsers need JS to start one | MythOS, the n3xu5 pages (PLAN 4.1) |
| Thin Kotlin / Swift shells | the OS APIs (radio scanning, permissions, keystore) are only reachable from there; the logic sits in Rust behind uniffi | LittleBrother, the Android member app |
| Shell hooks run inside a Debian chroot | live-build runs them in the image being built, where our binary isn't | forge `hooks/` |
| Cloudflare during the hybrid phase | restack §1: DNS, Email Routing, `email-gate` | n3xu5 |

**Not ported:** `Native/sensitive-archive`, `WebDev/ticketer`, `WebDev/NERVE` (Nova, 11-12);
`WebDev/n3xu5` (already ported: it's the frozen reference, being archived per `docs/ARCHIVE-JS.md`);
`WebDev/a11y-starter` (HTML and CSS only: nothing to port).

## 2. Four shared pieces come first

Each removes work from every port after it, and each is the "one way" (SLIM rule) for its job.
Claude writes S1; S2 to S4 are designed by Claude and built from briefs.

| # | Piece | What | Why first |
|---|---|---|---|
| **S1** ✅ 11-12 | `crates/oidc-rp` | "Sign in with n3xu5" for a Rust site: confidential client, PKCE, nonce, ES256 ID-token check; the Rust twin of `clients/web/oidc-rp.mjs`, tested against the same stand-in provider and failure cases. Then `crates/web/src/rp.rs` uses it, so n3xu5d and every ported site sign in one way | Every site in wave 2 signs in through it. Sign-in code: §3, the strongest model writes it |
| **S2** ✅ 11-12 | The site pattern (`crates/site`, `docs/design/SITES.md`) | One way to run a site: axum, askama, sqlx on SQLite, the shared headers, a `just check`; config by TOML like `n3xu5d.toml`. **Where a site runs:** as a module inside `n3xu5d` (a tenant or an app) when it's n3xu5's own surface; as its own binary and systemd unit when its own docs require separation (OpenCampus: "a bug here must not be able to reach the identity ledger") or someone else runs it (Forsyth Zines). Both build on the same crates | Without it, each port invents its own skeleton: seven ways again |
| **S3** | A Rust UI for rich browser apps | MythOS is a local-first app that has to run code in the browser, so askama alone won't do. **Recommendation: Leptos**, because D-30 already commits us to contributing to `lemmy-ui-leptos`, so it'd be the one Rust browser UI across the stack. Server-rendered where it can be (Tor at Safest still reads), WebAssembly where it must | Needs Nova's yes before MythOS starts |
| **S4** | Mobile shell | Rust core through uniffi, a thin Kotlin shell. The Android member app (CLIENT-AND-TOOLS step 6) proves it first, then LittleBrother uses it | One pattern for both phone apps |

## 3. Every repo, in waves

Lines are our code only (no vendored or minified files). **Who:** O = OpenCode, H = Haiku
subagent, S = Sonnet subagent, C = Claude, N = Nova.

### Wave 1: small tools, no dependencies (start now)

| Repo | Now | Becomes | Lines | Who | Notes |
|---|---|---|---|---|---|
| `Native/LicenseInjector` | Python CLI + Tk GUI | Rust CLI; the GUI on `iced` (the desktop toolkit) only if Nova wants it kept | 1.1k | O or H | **CLI done 11-12** (`6fb7233`), byte-for-byte fixtures. The Python (kept for the GUI) is broken as committed: four undefined constants |
| `WebDev/TelevisionTimeMachine` | design docs + 2 Python tools | 2 small Rust bins | 0.6k | H | **11-12:** its binding docs name the Rust stack; **tools done 11-12** (`21f8cc2`, byte-identical output) |
| `Native/forge` | Python `forge` CLI + bash | Rust `forge` CLI; `hooks/` stay shell (§1); `scripts/` move into the CLI where they don't run as root | 0.6k | O | **CLI done 11-12** (`aa5d9cc`); `build` and real `lb config` untested (root). `scripts/` still shell |
| `WebDev/n0v4-35C4P3` tools | `bin/*.py` (build, guard, a stub IdP) | Rust bins | small | C reviews | Holds legal-emergency material: read its own `AGENTS.md` first; its gate moves in wave 2 |
| `Native/change-jar` | Python paper trader | Rust | 0.7k | O | **Waits:** another session's uncommitted work is there. Paper trading only: no keys, no orders (the standing financial rules) |

### Wave 2: Cloudflare Workers sites onto the Rust site pattern (after S1, S2)

Each move to the box is a production change (the weekly window, Nova's go, DNS). All of them
together fit the 2 GB box: a small axum site is a few MB of memory, and as an `n3xu5d` module it's
none.

| Repo | Now | Becomes | Who | Notes |
|---|---|---|---|---|
| `WebDev/5dw-alpha-worker` | 30-line proxy Worker in front of the Rust game server | a Caddy route; the Worker goes | C, N deploys | No code at all, the slimmest port. Not a git repo: commit it once before retiring it |
| `WebDev/p0rkch0p-intake` | 56-line Worker | an `n3xu5d` app | O | |
| `WebDev/p0rkch0p` | draft site | an `n3xu5d` tenant | O | The non-technical tenant the restack names |
| `WebDev/SAVUG` | draft site + gate Worker | an `n3xu5d` tenant on the module system | O, C designs | Exactly D-9's plan: "the test of whether the modules are actually reusable" |
| `WebDev/opencampus` | Worker + D1 (2.6k) | its own binary, SQLite, S1 sign-in | O, C reviews | **Server done 11-12** (`c475392`); the Node content build and `src/graph.js` are next |
| `WebDev/n0v4-35C4P3` gate | Worker | its own binary | C | Sensitive; C does it |
| `WebDev/ForsythZines` | gate Worker + 11 Python tools | its own binary; tools as one Rust CLI | O; C does `seal_research.py` | Deploys itself from GitHub today: that stops. Encryption in `seal_research.py` is §3 work |
| `WebDev/teardown` | Bevy app (Rust) + a frozen web Worker | the Bevy app's own WebAssembly build, served as static files | O | Already mostly Rust |
| `WebDev/Clients/VIPLuxVac` | a client's site on Cloudflare Pages | **Nova decides:** it's a client's, so hosting is the client's question too | N | |

### Wave 3: the large ones

| Repo | Now | Becomes | Lines | Who | Waits on |
|---|---|---|---|---|---|
| `Native/s-ide` | Python graph parser, visualizer, web GUI | a parser crate + an axum app; the graph page stays HTML/JS until S3 | 10.4k | O, from briefs per module | Its 141 tests are the parity suite. `bin/relay-graph.py` (the DevOps loop uses it) moves with it |
| `Native/flowdoc` | an experiment grafting S-IDE's visualizer | folded into s-ide, then archived | 7.3k | C decides what's worth keeping | s-ide's port |
| `Native/n3xu5` C2-Panel | Go, no-JS operator cockpit over the old Workers | an axum + askama app on `crates/api` | ~3k | O, C reviews | The Workers it talked to are gone, so it's probably broken now (not checked). No-JS fits askama exactly. Stays Nova's operator tool, separate from the member app (CLIENT-AND-TOOLS decision 5) |
| `Native/n3xu5` node-agent | Go | Rust | small | O | |
| `Native/n3xu5` android | Kotlin | S4: the Android member app | | C designs | CLIENT-AND-TOOLS step 6 |
| `WebDev/mythos-os` | React + TypeScript (13k) + a Worker | Leptos (S3) + its own binary | 13k | O per round, C designs | S3; its licence (ALIGNMENT Q1); round 8's key design |
| `Native/littlebrother` | Flutter / Dart (14k) | Rust core + S4 shells for the radio | 14k | C designs, O builds | S4; who it's for (ALIGNMENT Q3). Largest and riskiest: last |

## 4. Growing and slimming n3xu5, in order

The ports are the biggest slimming there is: five runtimes (Workers, Python, Go, Node, Flutter) and
six languages become one, plus the shells in §1. SLIM.md §6 tracks it. Inside n3xu5 itself,
growth comes from `tasks/PLAN-2026-11.md` and **its order isn't changed here** (ArtCraft first,
Nova 11-04); every new piece must pass the SLIM rule (no second way without a written reason), and
`scripts/tree-check.sh` prints the dependency counts at each review so growth shows.

**Slim next** (from SLIM §7; RS-103 did most of item 1):

1. **C:** one `new_token()` on `getrandom` everywhere; one constant-time compare behind `subtle`.
2. **C designs, O builds:** one JSON reply and one `err()` across the six app modules.
3. **C:** `chacha20poly1305` → `aes-gcm` for authenticator secrets, with a re-encrypt migration
   (runs on live data: the weekly window).
4. **C:** S1, which also shrinks `rp.rs`.
5. **C, then O:** one Markdown renderer in `crates/core`; MythOS and the forum will need it too.
6. **C:** PLAN 4.1, the browser crypto as WebAssembly: removes `openpgp.min.mjs` (553 KB),
   `udk.mjs`, `argon2id.min.mjs`, `split.mjs` and `md.mjs`.

**Grow next** (PLAN-2026-11, unchanged): ArtCraft (0.x); sealed off-box storage on B2 (2.7, urgent
for disk); the parity P1s (3.x: folders, drafts, Matrix sign-in, time zones); the desktop client
(4.2); the forum (5.6).

**How the two tracks share the week:** OpenCode and Haiku carry the ports and the "O" rows (free or
cheap, in the background); Claude's time goes to S1, the slim items marked C, and reviews. Nothing
in a port touches `n3xu5d`'s live behaviour until its window.

## 5. Questions for Nova

**Decided 2026-11-12 (C, D-39 and D-40):** Leptos yes; LicenseInjector CLI only; VIPLuxVac stays on Pages until its client asks; OpenCampus settled by its decision 0009; MythOS GPL-3.0-or-later; LittleBrother is for people at risk.

1. **S3:** Leptos as the one Rust browser UI (MythOS, and our `lemmy-ui-leptos` work)?
2. **LicenseInjector:** keep a GUI (on `iced`), or CLI only?
3. **VIPLuxVac:** port it, leave it on Cloudflare Pages, or ask the client?
4. **OpenCampus:** settle the handle-keyed enrollments question (QUEUE, parked) before its port?
5. **MythOS licence** and **who LittleBrother is for** are still open (ALIGNMENT Q1, Q3); both block
   their ports.
