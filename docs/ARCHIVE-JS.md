# Retiring the pre-Rust n3xu5 (`WebDev/n3xu5`): what still hangs on it, and the order to cut it

Nova, 2026-11-11: "abandon and archive the pre-Rust n3xu5 code." Checked the same day against the
repos. **N** = Nova, **C** = Claude, **O** = OpenCode.

**Status (2026-12-23):** steps 1 and 2 are done (11-11), step 3 is done (12-02: the old repo is
archived), and step 5's export to B2 is done (12-02). Still open: deleting the dormant Workers
(the 12-09 window didn't run; Nova's Steps `n3xu5-archive-js-cloudflare` is still open), and
steps 4 and 6, which no record marks done. (Was, 11-11: nothing done yet.) "What the old repo is
today" below is the 11-11 snapshot.

## What the old repo is today

- `~/DevOps/WebDev/n3xu5`, remotes `origin` = GitHub `n3xu5-art/homepage` (renamed from `N0V4P4X` 11-19) (**private**, not archived) and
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
| 2 | ~~**`node_modules` symlinks**~~ (cut 11-11, step 2) | `n3xu5-rs/.reference/2a85790/workers/{auth,email-gate}/node_modules` → the old repo | Page parity, the OpenPGP interop tests (`crates/pgp/tests/interop`) and the mail-bridge test all load openpgp.js through them: **the gate fails** |
| 3 | `just ref-sync` | `n3xu5-rs/justfile` (`ref_src`) | Only a fresh export fails; the existing export (3.1 MB, read-only, checksummed) keeps working |
| 4 | `deploy/mail-on.sh`, `deploy/cutover.sh`, `tasks/spike-pgp/harness/js.mjs` | `n3xu5-rs` | One-time scripts that already ran; they'd need the path changed to run again |
| 5 | Cloudflare leftovers | Workers `auth`, `n3xu5-home`, `n3xu5-pages`, `management-portal`; the D1 database, R2 and KV | Not checked from here. `auth` was kept dormant for a rollback window; the old members' data "stays on Cloudflare" (N, 11-06) |
| 6 | Docs that point at it | `n3xu5-rs` 13 files, `Native/n3xu5` 6, `s-ide` 5, `mythos-os` 5, `opencampus` 2, `ForsythZines` 1, and the DevOps root's `AGENTS.md`, `README.md`, `STANDARDS.md`, `SECRETS-MAP.md`, `STATUS.md` | Stale pointers only |
| 7 | Four `opencode.json` round repos | DevOps `AGENTS.md` lists `WebDev/n3xu5` as one | A stale line |

## Decisions that are Nova's

**Decided 2026-11-12 (C, under Nova's delegation): 2 to 4 as recommended, with dates. See D-37 in `tasks/00-RESTACK.md`.**

1. **Page parity: keep or retire?** ✅ **Decided 2026-11-11 (Nova): keep it, without page bodies.** Status, redirects, content type and every non-page body are still compared; the look is free. The original question, for the record: It compares n3xu5d's pages byte for byte with the old JS server.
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

1. ✅ **Done 11-11 (C):** `email-gate` is in `n3xu5-rs/workers/email-gate/`. Its `src/index.js` is byte
   for byte the old repo's working copy, which equals the pinned reference plus
   `deploy/email-gate-bridge.patch` (checked with `diff`). The mail-bridge test now runs this copy.
   **Still N:** one deploy from the new place to prove it (`workers/email-gate/README.md`). Not
   checked: that Cloudflare is running exactly these bytes, which only that deploy settles.
2. ✅ **Done 11-11 (C):** `just ref-modules` installs the reference's packages (openpgp 5.11.3,
   postal-mime 2.7.5) from the export's own lockfiles into `.reference/modules-2a85790/` and links
   them in; `just ref-sync` calls it. No link in `n3xu5-rs` resolves into the old repo any more, and
   `just check-full` passes that way. A *fresh* export (`ref-sync` on a machine without
   `.reference/`) still reads the old repo's git history, so keep the repo, archived, on disk or
   on Gitea.
3. ✅ **Done 12-02 (C, Nova's go):** `WebDev/n3xu5` committed as "state at archive" (`6bd0da2`) with
   `ARCHIVED.md`, tagged `final-js-2026-11`, pushed to `gitea` and GitHub; the GitHub repo
   `n3xu5-art/homepage` is archived (read-only, still private).
4. **O, from a brief:** the stale pointers in row 6, repo by repo, each line either repointed to
   `n3xu5-rs` or marked "archived". **C:** the DevOps root docs and the session map by hand.
5. **The Cloudflare leftovers (decision 3: export, then delete the Workers, not the data).**
   ✅ **Export done 12-02 (C, Nova's go):** both D1 databases (`n3xu5-auth`, `n3xu5-auth-staging`,
   `wrangler d1 export --remote`) and every object of the one non-empty R2 bucket, `n3xu5-mail`
   (230 objects, 942,684 bytes, already PGP-encrypted; keys from D1's `mail_objects`), copied to
   `b2crypt:js-archive-2026-12` and checked with `rclone cryptcheck` (233 files, 0 differences).
   Local copy: `~/.local/share/devops-backups/2026-12-02-js-archive` (mode 700). The other R2
   buckets of this site (`n3xu5-files`, `n3xu5-pages`, their `-staging` twins, `n3xu5-mail-staging`)
   were empty. `family-drafts`, `management-media` and `zines-media` belong to other projects:
   untouched. **Left for the 12-09 window (N deletes, a production change):** the dormant Workers
   that still exist (checked 12-02): `n3xu5-auth`, `n3xu5-auth-staging`, `management-portal`
   (`n3xu5-home` and `n3xu5-pages` are already gone). Not `n3xu5-email-gate`, which is live.
   The D1 databases and R2 buckets stay until Nova says otherwise.
6. **C:** drop `WebDev/n3xu5` from `bin/devops-doctor.sh`'s dirty-repo warnings once it's archived,
   and from the DevOps `AGENTS.md` list of OpenCode round repos.

Steps 1 and 2 are safe to do before any decision, since they only add things to `n3xu5-rs`.
