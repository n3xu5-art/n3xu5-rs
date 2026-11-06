# Runbook: moving from beta to n3xu5.art

**Who:** Nova, at the laptop. **When:** after the human test passes and these boxes are ticked.
**Time:** about an hour, mostly the export. **The script:** `deploy/cutover.sh`.

The live site at `n3xu5.art` is still the old JavaScript one on Cloudflare, so launching means bringing
its members across, not renaming beta.

## What happens to what

| | At the cutover |
|---|---|
| Live members, mail, files, pages | Imported from Cloudflare. They become the real data. |
| Beta accounts, Drive files, boards | **Don't move.** Kept in `/opt/n3xu5d/data.beta-<stamp>`, not served. |
| Keys in browsers | **Don't follow.** They belong to `beta.n3xu5.art`. |
| Forum | Stays. Accounts are relinked by matching handles; the script lists each one. |
| `beta.n3xu5.art` | Redirects to `n3xu5.art`. |
| Gitea, Matrix, IRC, RustDesk, Headscale | Untouched. |

## Before you start

- [ ] The human test is done: `docs/RUNBOOK-human-test.md`.
- [ ] Save anything you want from beta: download your Drive files, because they won't move.
- [ ] **The B2 restore:** decrypt one backup with your age key on your machine. It's unproven so far.
- [ ] **An R2 token** with read access, and an rclone remote named `r2:`. Cloudflare dashboard → R2 → API
      tokens. Then `rclone config` (S3, provider Cloudflare). It's only for the export.
- [ ] `wrangler login` works in `WebDev/n3xu5/workers/auth`.
- [ ] You've picked a quiet time, and warned members. Anything they send after the export is lost.
- [ ] Commit everything: the script stops on a dirty tree.

Then:

```bash
deploy/cutover.sh check
```

```bash
REAL=1 deploy/cutover.sh rehearse
```

The rehearsal exports the real data, builds it on the box, boots it, and lists each forum account's
match. **Read that list.** A handle match isn't proof it's the same person, and beta sign-up is open.
Nothing live changes. Then:

```bash
deploy/cutover.sh go
```

It runs `check`, asks you to type `CUT OVER`, exports again, builds, boot-tests, takes a backup, swaps,
then changes DNS. It stops at the first failure. Up to the swap, beta is untouched.

## Straight after

1. Sign in at `n3xu5.art` as yourself and read your mail.
2. Your account's keys: if you used your own key on the old site, check it still opens.
3. Sign in to the forum. **Expect:** your own forum account.
4. **Mail:** apply the `email-gate` patch and deploy it, so members' mail reaches n3xu5d
   (`docs/`, RS-41).
5. **Forsyth Zines:** repoint `IDP_BASE`.
6. **Member sites** at `*.n3xu5.art` need a wildcard certificate, which needs a Caddy build with
   the Cloudflare DNS plugin. Until then those sites stay down. Check how many there are in the
   rehearsal's `user_pages` count; if any matter, sort this out first.
7. Leave the Cloudflare workers dormant for your rollback window. Don't delete them.
8. Delete the export from `~/.local/share/n3xu5-cutover` and `/opt/n3xu5d/cutover` once you're happy:
   it's members' data in the clear.

## If it goes wrong

```bash
deploy/cutover.sh rollback
```

It restores DNS, beta's data and config, Caddy and the forum links. Anything members did on
`n3xu5.art` after the cutover stays in `/opt/n3xu5d/data.prod-failed-<stamp>`.

## What's been tested

- **Rehearsed on the box, 2026-11-06, with the test dump:** export shipping, import, the object check, client
  setup, config rewrite, the boot test and the forum matching. Live was untouched.
- **Not tested:** a real export, because Claude can't read the live site's data; the swap, Caddy, DNS and
  rollback steps, which only run for real. Rehearse with `REAL=1` before trusting any of it.
