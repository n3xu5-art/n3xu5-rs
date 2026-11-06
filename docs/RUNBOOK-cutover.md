# Runbook: moving from beta to n3xu5.art

**Who:** Nova, at the laptop. **When:** after the human test passes and these boxes are ticked.
**Time:** about ten minutes. **The script:** `deploy/cutover.sh`.

The live site at `n3xu5.art` is still the old JavaScript one on Cloudflare. Nova decided on 2026-11-06
that nothing on it, or on beta, needs preserving, so the platform carries on from beta's database.
`START=old` still imports the old site instead; it needs wrangler and an rclone remote called `r2:`.

## What happens to what

| | At the cutover |
|---|---|
| Beta accounts, Drive files, boards | Copied to `n3xu5.art` as they are. Beta's own copy is kept in `/opt/n3xu5d/data.beta-<stamp>`. |
| Old site's members, mail, files, pages | **Left behind** on Cloudflare, untouched and no longer served. |
| Keys in browsers | **Don't follow.** They belong to `beta.n3xu5.art`; members unlock with a saved password or recovery phrase. |
| Forum | Stays. User ids don't change, so accounts stay linked; the script lists each one. |
| `beta.n3xu5.art` | Redirects to `n3xu5.art`. |
| Gitea, Matrix, IRC, RustDesk, Headscale | Untouched. |

## Before you start

- [ ] Make sure you can unlock your own keys away from beta: a saved recovery phrase, or your password
      added under `/mail/keys`.
- [ ] **The B2 restore:** decrypt one backup with your age key on your machine. It's unproven so far.
- [ ] Commit everything: the script stops on a dirty tree.

Then:

```bash
deploy/cutover.sh check
```

```bash
deploy/cutover.sh rehearse
```

The rehearsal copies beta's data, boots it as `n3xu5.art` and lists each forum account's match. Nothing
live changes. Then:

```bash
deploy/cutover.sh go
```

It runs `check`, asks you to type `CUT OVER`, builds, boot-tests, takes a backup, swaps, then changes DNS.
It stops at the first failure. Up to the swap, beta is untouched.

## Straight after

1. Sign in at `n3xu5.art` as yourself and unlock your keys.
2. Delete the test accounts if you don't want them on the live site.
3. Sign in to the forum. **Expect:** your own forum account.
4. **Mail:** apply the `email-gate` patch and deploy it, so members' mail reaches n3xu5d
   (`docs/`, RS-41).
5. **Forsyth Zines:** repoint `IDP_BASE`.
6. **Member sites** at `*.n3xu5.art` need a wildcard certificate, which needs a Caddy build with
   the Cloudflare DNS plugin. Until then those sites stay down. Grant pages at `/admin/upgrades`.
7. Leave the Cloudflare workers dormant for your rollback window. Don't delete them.
8. Delete `/opt/n3xu5d/cutover/<stamp>` once you're happy: it holds a copy of the database.

## If it goes wrong

```bash
deploy/cutover.sh rollback
```

It restores DNS, beta's data and config, Caddy and the forum links. Anything members did on
`n3xu5.art` after the cutover stays in `/opt/n3xu5d/data.prod-failed-<stamp>`.

## What's been tested

- **Rehearsed on the box, 2026-11-06:** building from beta's data, the object check, client setup, the
  config rewrite, the boot test and the forum matching. Live was untouched.
- **Not tested:** the swap, Caddy, DNS and rollback steps, which only run for real.
