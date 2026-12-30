# n3x-libs: the lineup's shared crates, for every size of machine (design, D-61, 2026-12-17)

*Written 2026-12-17 by C, from Nova's want of the same day: Sneakernet "is making a lot of advances in
the 'working with extremely variable hardware' area that'll be super helpful for open swarm. We
probably need a n3x-libs structure like artcraft has to a degree." The structure below is decided
here (house rule 16). Two things wait on Nova (§8): making the repository, which is public, and what
the Swarm is for.*

Read with: craft-libs' `README.md` (the model), `SNEAKERNET.md` §7 (why Sneakernet got its own
repository), `SNEAKERNET-DROPS.md` §6 (the handheld), Nova's Swarm stub
(`Vault/00-ecosystem/20-n3xu5/50-swarm/swarm.md`, 2026-09-02), and SLIM rule 5 (one way to do each
thing).

## 1. What's wrong today

- **Other repositories take crates out of the whole server.** OpenCampus pins `n3xu5-site` and
  `n3xu5-oidc-rp` as git dependencies on `n3xu5-rs` over ssh to Gitea, at a commit
  (`opencampus/server/Cargo.toml`). Every build fetches the server, and the private ssh URL means
  nobody outside can build it. That is the problem `SNEAKERNET.md` §7.1 gave for a repository of
  its own.
- **Code that runs on small machines has no home of its own.** Sneakernet's bundle and carry code
  is written to run on a Flipper (`no_std`), on a phone, in a tower and in n3xu5d. `n3xu5-core`,
  `n3xu5-client` and `n3xu5-pgp` must build for wasm32. Each repository checks its own targets in
  its own way, and nothing says which machines a crate is for.
- **The Swarm will need all of it.** A Swarm node is any machine running n3xu5 software that opts
  in (the stub): a phone, an OrangePi, a VPS, maybe a handheld. It needs a key to be known by, a
  way to carry messages when there is no network, a way to say what it can do, and the same
  domain types as the server. None of that should be written a second time for the Swarm.

## 2. Decided: one repository, `n3x-libs`, laid out like craft-libs

- **A Cargo workspace** (edition 2024, resolver 3) at `github.com/n3xu5-art/n3x-libs` and on Gitea,
  MIT OR Apache-2.0, public from its first commit like `sneakernet` (§8 asks Nova's go). Each
  library is `crates/<name>`, published as `n3x-<name>`, with version, edition, license and
  repository inherited from the workspace, `[lints] workspace = true`, and every crate registered
  in the root `[workspace.dependencies]`.
- **Releases are git tags** (`v0.1.0`), never moved. Consumers pin a tag or its full commit, the
  same for every `n3x-*` crate, as craft-libs asks. crates.io waits.
- **The same gate everywhere:** `just check` (fmt, clippy `-D warnings`, nextest, cargo-deny,
  typos), plus the machine classes of §3 built in CI.
- **Upstream first, as now.** Anything useful beyond the n3xu5 lineup is offered to craft-libs
  (house rule 16 in WebCraft; `SNEAKERNET.md` §7's `craft-openpgp` offer). n3x-libs holds what is
  ours: the n3xu5 domain, sign-in with n3xu5, our formats, and the small-machine code.

## 3. Decided: every crate names the smallest machine it runs on

Sneakernet's lesson, made a rule. A crate declares its **class** in its `Cargo.toml`
(`[package.metadata.n3x] class = "…"`), CI builds it for that class's target, and a crate may only
depend on crates of the same class or smaller.

| Class | Machines | What it may use | CI builds for |
|---|---|---|---|
| `mcu` | Flipper Zero (STM32WB55), ESP32-S3 handheld | `no_std`, `alloc` at most, no OS, no clock but one passed in | `thumbv7em-none-eabihf` |
| `wasm` | a browser tab, a sandboxed plugin | `std` without files, threads or sockets | `wasm32-unknown-unknown` |
| `device` | phone, OrangePi, laptop | the OS, files, no server runtime | `aarch64-unknown-linux-gnu` and the host |
| `server` | n3xu5d, a VPS, a tower | tokio, sqlx, axum | the host |

A crate that is `mcu` can be used by every class above it, which is what makes one piece of code
serve a Flipper and a server. Today's crates map as follows: Sneakernet's bundle and carry are
`mcu`; `n3xu5-core`, `n3xu5-api`, `n3xu5-pgp` and `n3xu5-client` are `wasm` (today's `just wasm`);
`n3xu5-board` should be `wasm` and is checked when it moves;
`n3xu5-oidc-rp` (with `http`) and `n3xu5-member` are `device`; `n3xu5-site` is `server`.

## 4. Decided: what moves, and what stays

| Crate | Moves to n3x-libs as | Why |
|---|---|---|
| `n3xu5-core`, `n3xu5-api` | `n3x-core`, `n3x-api` | domain types and the wire contract every client and node shares |
| `n3xu5-oidc-rp` | `n3x-oidc-rp` | "Sign in with n3xu5" for other people's Rust sites (D-59 §3) |
| `n3xu5-site` | `n3x-site` | OpenCampus and every site beside n3xu5 (D-33) |
| `n3xu5-client`, `n3xu5-member` | `n3x-client`, `n3x-member` | what a member's own device does; the desktop app and Swarm nodes |
| `n3xu5-board` | `n3x-board` | the games run on members' devices, not only the server |
| `n3xu5-pgp` | stays until `craft-openpgp` takes sealing (`SNEAKERNET.md` §7), then joins it | one way to encrypt |
| `n3xu5-db`, `-store`, `-auth`, `-web` | stay in n3xu5-rs | the server's own; nobody else should build them |

**Sneakernet stays its own repository.** It is a format for others to implement, with its own
`SPEC.md`, versions and issues (`SNEAKERNET.md` §7.2), and n3x-libs depends on it like any
consumer. Its class rule (§3) is the same rule, so the two read as one family. If the format ever
stops needing a home of its own, its crates move in as `n3x-bundle`, `n3x-carry` and so on.

**The move keeps one copy at every step:** a crate is copied with its history
(`git filter-repo --subdirectory-filter`), n3xu5-rs switches to the tagged n3x-libs crate in the
same pull request that deletes its own copy, and the gate and parity scenarios pass on both sides
before it merges. OpenCampus moves its pins in its own pull request. Nothing is moved before §8.1.

## 5. What it gives the Swarm, and what it leaves open

**Gives:** a node's identity as one OpenPGP key (Sneakernet's one key kind, §5.1); carrying messages
across gaps (bundles and bearers, any class); the store-and-forward sync and its ranking (`carry`,
`mcu`); a way for a node to say what it can do (§6); the domain types and sign-in it shares with the
server.

**Leaves open, as the stub does:** trust in a node's telemetry or compute, allocation, reputation,
compensation, and opt-in and exit. Those are wants and the real world first (§8.2), then a design
of their own. n3x-libs only makes sure that design starts from shared code. *2026-12-30: that design is `SWARM.md`.*

## 6. Decided: a node says what it can do (`n3x-node`, class `mcu`)

A small crate, written once the repository exists: a signed, versioned description of a machine,
**its class, its bearers, its storage, whether it runs on battery, and what it offers**, with
offers off until the owner turns them on (charter: authority over your own device). It is CBOR in
a Sneakernet bundle, so it travels the same way as everything else, and a Flipper can read one.
It describes what a node can do, not what it is doing: no telemetry, no location, no owner. What a
Swarm does with these descriptions is §5's open design.

## 7. What it costs

- **Running it:** nothing. It is a git repository with CI on GitHub's free runners, as `sneakernet`
  is.
- **Building it:** one repository and its gate (S), the class check (C), then each move in §4 as its
  own pull request (S writes, C reviews), `n3x-node` last (C). About a week of agent work, spread
  out, and no deploy step: n3xu5d's code doesn't change, only where it comes from.
- **The risk:** the move. A crate in two places, or n3xu5d built from an untagged commit, is the
  failure to prevent. §4's rule (one copy at every step) and pinned tags are the guard.

## 8. Questions for Nova

1. **May C make `n3x-libs` as a public repository** on GitHub (`n3xu5-art`) and Gitea, as
   `sneakernet` was made (MIT OR Apache-2.0)?
2. **What is the Swarm for, first?** The stub lists compute, bandwidth and telemetry. Which one
   should the first Swarm node give, and to whom: the co-op's own services, members, or the public?
   (This shapes only `n3x-node`'s first "offers"; the library work in §2 to §4 starts either way.)
   **Answered in part, 2026-12-30 (Nova: "Bandwidth first").** The design is `SWARM.md`: first our own signed files, for
   members. The node is in the native app, off until its owner turns it on. "To whom" is the question in `SWARM.md` §14.

## 9. Work, in order (briefs after §8.1)

| # | What | Who |
|---|---|---|
| NL-1 | The repository: workspace, licences, `just check`, CI with the four classes, `README.md` and `AGENTS.md` in craft-libs' shape | S, C reviews |
| NL-2 | The class rule: `[package.metadata.n3x] class`, a check that a crate builds for its class and depends only on its class or smaller | C |
| NL-3 | Move `n3x-core` and `n3x-api` (n3xu5-rs switches in the same PR) | S, C reviews |
| NL-4 | Move `n3x-oidc-rp` and `n3x-site`; OpenCampus moves its pins | S, C reviews |
| NL-5 | Move `n3x-client`, `n3x-member`, `n3x-board` | S, C reviews |
| NL-6 | `n3x-node`, after §8.2 | C |
