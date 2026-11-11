# Retiring the pre-Rust n3xu5 (`WebDev/n3xu5`): what still hangs on it, and the order to cut it

Nova, 2026-11-11: "abandon and archive the pre-Rust n3xu5 code." Checked the same day against the
repos. Nothing here has been done yet. **N** = Nova, **C** = Claude, **O** = OpenCode.

## What the old repo is today

- `~/DevOps/WebDev/n3xu5`, remotes `origin` = GitHub `N0V4P4X/homepage` (**private**, not archived) and
  `gitea` = `n0v4p4x/homepage`. Both remotes are at `2a85790` (10-13). The local `main` is **3 commits
  ahead and unpushed**, with **11 files uncommitted**.
- The uncommitted work is: the `email-gate` patch (64 lines, **deployed and live**), docs from other
  sessions, and three lockfiles.
- Tracked files worth knowing before anything is made public: `workers/auth/reset-bobby-khoshekh-pw.sql`,
  `set-bobby-pgp-key.sql` and the `seed-bobby-khoshekh.*` scripts name a real member. Keep the repo
  private.

## What still depends on it

| # | Dependency | Where | What breaks if the repo moves or goes |
|---|---|---|---|
| 1 | **`email-gate` Worker receives all members' mail** | Cloudflare, source in `workers/email-gate/` | Nothing at once (it's deployed), but its only source would be an archived repo with the patch uncommitted |
| 2 | **`node_modules` symlinks** | `n3xu5-rs/.reference/2a85790/workers/{auth,email-gate}/node_modules` → the old repo | Page parity, the OpenPGP interop tests (`crates/pgp/tests/interop`) and the mail-bridge test all load openpgp.js through them: **the gate fails** |
| 3 | `just ref-sync` | `n3xu5-rs/justfile` (`ref_src`) | Only a fresh export fails; the existing export (3.1 MB, read-only, checksummed) keeps working |
| 4 | `deploy/mail-on.sh`, `deploy/cutover.sh`, `tasks/spike-pgp/harness/js.mjs` | `n3xu5-rs` | One-time scripts that already ran; they'd need the path changed to run again |
| 5 | Cloudflare leftovers | Workers `auth`, `n3xu5-home`, `n3xu5-pages`, `management-portal`; the D1 database, R2 and KV | Not checked from here. `auth` was kept dormant for a rollback window; the old members' data "stays on Cloudflare" (N, 11-06) |
| 6 | Docs that point at it | `n3xu5-rs` 13 files, `Native/n3xu5` 6, `s-ide` 5, `mythos-os` 5, `opencampus` 2, `ForsythZines` 1, and the DevOps root's `AGENTS.md`, `README.md`, `STANDARDS.md`, `SECRETS-MAP.md`, `STATUS.md` | Stale pointers only |
| 7 | Four `opencode.json` round repos | DevOps `AGENTS.md` lists `WebDev/n3xu5` as one | A stale line |

## Decisions that are Nova's

1. **Page parity: keep or retire?** It compares n3xu5d's pages byte for byte with the old JS server.
   It caught real porting bugs, but the site has moved on and new pages have no JS twin.
   *Recommended:* keep it for now. It costs nothing day to day since `just check` skips it unless a
   page can change, and step 2 below makes it independent of the old repo. Retire it when the first
   deliberate redesign of a ported page lands (goal 4, the UX work, will force this).
2. **Where `email-gate` lives.** *Recommended:* `n3xu5-rs/workers/email-gate/`, with its own
   `package.json` and `wrangler.toml`, the patch committed, and the deploy line from the DevOps
   `AGENTS.md` updated. It's the one piece of the old repo still in production, and Stalwart (RS-42)
   retires it later.
3. **The Cloudflare leftovers.** Delete the dormant Workers now, or keep them until a date? And the
   old members' data in D1 and R2: export a copy to B2 before anything is deleted, or leave it there
   untouched? *Recommended:* export once to the encrypted archive bucket, then delete the Workers
   (not the data) once you say the rollback window is over.
4. **The local repo and GitHub.** *Recommended:* one last commit of what's uncommitted, tag
   `final-js-2026-11`, push to both remotes, set the GitHub repo to archived (read-only, still
   private), and leave the folder where it is with an `ARCHIVED.md` at the top, so the many relative
   links to it keep working. Moving the folder would break those links for no gain.

## The order

1. **C:** copy `email-gate` into `n3xu5-rs/workers/email-gate/` (decision 2) and check it's the same
   bytes as what's deployed, by building both and comparing. **N:** one deploy from the new place to
   prove it, with the line C gives.
2. **C:** make the reference self-contained: an `npm ci` for openpgp.js into an `n3xu5-rs`-owned
   folder (pinned by the lockfiles already in the export), repoint the two symlinks, run
   `just check-full`. After this the gate no longer needs the old repo on disk.
3. **C, with N's OK to commit there:** in `WebDev/n3xu5`, commit the remaining docs and lockfiles as
   "state at archive", add `ARCHIVED.md` (what replaced it, where each piece went), tag it.
   **N:** push both remotes, then archive the GitHub repo in its settings.
4. **O, from a brief:** the stale pointers in row 6, repo by repo, each line either repointed to
   `n3xu5-rs` or marked "archived". **C:** the DevOps root docs and the session map by hand.
5. **N + C:** the Cloudflare leftovers, per decision 3. C lists what exists with read-only `wrangler`
   commands that N runs; N deletes.
6. **C:** drop `WebDev/n3xu5` from `bin/devops-doctor.sh`'s dirty-repo warnings once it's archived,
   and from the DevOps `AGENTS.md` list of OpenCode round repos.

Steps 1 and 2 are safe to do before any decision, since they only add things to `n3xu5-rs`.
