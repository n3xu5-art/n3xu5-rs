# The weekly deploy (Wednesdays, about 01:00 US Eastern)

Production changes go out once a week, at Nova's usage reset, and only with her go. Between
windows nothing touches `n3xu5-box`, no Worker is deployed, and nothing that auto-deploys is pushed
to GitHub. Any model can walk through this with her; **every command that changes production is
run by Nova, or by the agent only after she says "go" for that step.**

The list under "This week" is rewritten after each deploy from `git log <live commit>..HEAD`.

## Before (the agent, any model; nothing here changes production)

1. `bash ~/DevOps/bin/devops-brief.sh`: the tree must be clean and level with `origin/main`.
2. `scripts/gate.sh laptop` in `~/DevOps/Native/n3xu5-rs`: must end in `GATE PASS`. GitHub must have passed the
   commit first; for a deploy branch, `gh workflow run check.yml --ref <branch>`. (`full` runs it all here.)
   Then have the image built: `gh workflow run image.yml --ref <branch>` (`docs/design/BUILD-AWAY.md`).
3. List what's going out: `git log --oneline <live commit>..HEAD` (the live commit is the last line
   of `docs/TEST-DEPLOY.md`'s deploy record, and in `~/DevOps/STATE.md`). Read the list to Nova
   in plain words, migrations first: each new file in `crates/db/migrations/` runs on live data.
   If the branch `canaries` has a signed canary that `main` does not have, merge it first (`static/canary/README.md`).
4. Ask Nova the open confirmations for this week (below). Don't deploy past an unanswered one.
5. **The weekly Craft bump** (CONNECTORS.md §1; queue row 33, first done 11-27 for 12-02), earlier in
   the week so the browser check isn't rushed:
   1. `scripts/office-drift.sh --behind` lists every pinned app with a newer release.
   2. `scripts/fetch-office.sh <app> <version>` for each. It refuses unless the zip matches the
      release's `SHA256SUMS.txt`, and it changes only `static/office/` (`MANIFEST.json` is the record).
   3. For each app with a Drive bridge (`EXTENSIONS` in `crates/web/static-pages/office.mjs`), compare
      the `<app>:ready` row and the contract `version` in old and new `HOSTING.md`. A new contract
      major isn't a bump: `office.mjs` opens it unlinked (row 34), so stop and tell C.
   4. Browser check (WORKFLOW.md §6, plus an office tenant on `127.0.0.1` with `parent = "localhost"`,
      `parent_origin` and `origin` set): open each new version from `/apps`, look for drawing and no
      console errors. An optional file's 404 (PhotoCraft's `fonts/manifest.txt`, EffectCraft's
      `effectcraft-config.json`) is expected. Apps needing a real GPU may not draw in the pane; say so.
   5. Commit `MANIFEST.json` with what was checked. `redeploy.sh` ships only the new version folders.

## The deploy (Nova runs these; about 20 minutes)

1. Deploy the server. It has the box fetch the image GitHub built, runs it as a canary on a copy of live data, takes a cold
   backup to B2, then swaps. If the canary or the backup fails, it stops and nothing has changed.

   ```bash
   cd ~/DevOps/Native/n3xu5-rs && deploy/redeploy.sh
   ```

2. Check it from outside:

   ```bash
   curl -s -o /dev/null -w "site %{http_code}\n" https://n3xu5.art/ && curl -s -o /dev/null -w "sso %{http_code}\n" https://sso.n3xu5.art/.well-known/openid-configuration
   ```

   Both must say 200. Then sign in as yourself and open mail, files and settings.

3. **Only after step 1 succeeds**, add any new config keys to `/opt/n3xu5d/config.toml` on the box
   and restart: an old build refuses keys it doesn't know (the 11-04 incident). This week's keys
   are listed below; all have defaults, so adding none is fine.

4. If it didn't come up: `redeploy.sh` prints the one rollback command. Run it, then stop and tell
   the agent what the output said. Don't try a second deploy the same night.

## After (the agent)

1. Record it in `docs/TEST-DEPLOY.md` (date, commit, image id, migrations applied, anything odd)
   and set the live commit in `~/DevOps/STATE.md`.
2. Empty "This week" below, moving anything not done to next week.
3. Commit and push both.

---

## When the server won't start: the sealing key

Either of two messages means the key file in `/opt/n3xu5d/keys` isn't this server's:
"secrets_key_file isn't the key this database was first started with" (its fingerprint, recorded
on the first good start, doesn't match) or "none of the N sealed secrets opens". No sealed secret
was changed in either case (a new build's migrations may have run before the check). Once the
fingerprint is recorded it is checked first, so a wrong key shows the first message even where
sealed factors exist.

**Fix the key, not the build.** Rolling back starts an image without the check, which comes up
with every authenticator-app and email-code member locked out. Put the right key file back and
`docker restart n3xu5d`.

**Before calling it lost, look for it.** Every snapshot holds a copy of `keys/`
(`/opt/n3xu5d/snapshots/*.tar` on the box, and the encrypted copy in B2). The fingerprint on record
is in the server's refusal ("isn't the one on record (…)") and in `n3x seal prune`'s refusal or
count (step 3 below). To try a snapshot's key, extract only `keys/seal.key` into a private
temporary folder (`mktemp -d`, mode 700), `chown 10001:10001` it, compare, and delete the folder
afterwards. Fingerprints are one-way hashes and safe to show:

```bash
ssh n3xu5-box 'docker run --rm --user 10001:10001 -v /path/to/candidate.key:/k:ro --entrypoint n3x "$(docker inspect -f "{{.Image}}" n3xu5d)" seal fingerprint --key-file /k'
```

A match is the key: put it back as `/opt/n3xu5d/keys/seal.key` and `docker start n3xu5d`.

**Only if no copy matches** (those factors can't then be opened by anyone), remove what the lost
key sealed with `n3x seal prune` (D-44, since 12-23), with the agent:

1. Stop the server and take a snapshot, so a mistake can be undone:
   `ssh n3xu5-box 'docker stop n3xu5d; /usr/local/sbin/n3xu5d-backup.sh --stopped'` (as root, as
   every command here).
2. Move the old key file aside (never overwrite it) and install a new one: 64 hex characters,
   mode 600, owned by 10001:10001, as `/opt/n3xu5d/keys/seal.key`, made on the box with
   `openssl rand -hex 32 | install -m 600 -o 10001 -g 10001 /dev/stdin /opt/n3xu5d/keys/seal.key`.
3. Count, which changes nothing. It runs in a throwaway container from the live container's exact
   image (by its ID), as the database's owner:

   ```bash
   ssh n3xu5-box 'docker run --rm --user 10001:10001 -v /opt/n3xu5d/data:/data -v /opt/n3xu5d/keys:/keys:ro --entrypoint n3x "$(docker inspect -f "{{.Image}}" n3xu5d)" seal prune --db /data/n3xu5.db --key-file /keys/seal.key'
   ```

   It refuses, and prints the fingerprint on record and the new key's. Declaring the old key lost
   means naming it: add `--key-lost <the fingerprint on record>`, or with none on record,
   `--key-lost none --expect <the count it gives>`. A key file grabbed by mistake can't pass for a
   lost one this way, and a key that opens anything or matches the record is refused.
4. If the count is what you expect, run the same with `--apply` at the end, then
   `docker start n3xu5d`. The next start records the new key.

Afterwards: members whose factors went fall back to their other ways in (password, passkey,
recovery codes). Crew and admins are then password-only until they enrol again, so confirm or
change their passwords and have them re-enrol at once. Members who lose an email-code factor lose
email recovery with it until they add it again. With nothing sealed, a lost key costs only the
upstream sign-in links (members relink).

Without `--key-lost`, `n3x seal prune` counts (and with `--apply` removes) only stray rows that no
key opens among ones that do, and refuses while the key looks wrong.

## This week: 12-30

Live is `0380c34` (12-23, late), with migrations to 0037, and 0041 and 0043; the sealing key's fingerprint is on record, so
another key file is refused at start (above). A rollback goes no further back than `9fa86c4`
(D-44 step 2 re-sealed every secret) and, past 0037, only by restoring the pre-deploy snapshot,
as the command `redeploy.sh` prints does.

The list is `docs/deploys/2026-12-30.md`, kept by the agents through the week and re-checked
against `main` on Tuesday 12-29; its first page has the risky changes and the order of the night. Ten migrations
ship with the build: 0038 to 0040, 0042 and 0044 to 0049. Before the window, run `PRAGMA foreign_key_check` on a
copy of production with 0038 applied. Earlier windows are recorded in `docs/TEST-DEPLOY.md`.

## Separate steps: sign in through other providers (RS-129), each its own go

The code is live since 12-16 (RS-125 to RS-128, in `9fa86c4` and every deploy since); nothing shows until a provider is
listed in the server's config. Design: `docs/design/UPSTREAM-SIGNIN.md` §11. One provider at a
time, in the order Nova likes: GitHub, GitLab, Google. Each is a row on Nova's Steps
(`n3xu5-upstream-github`, `-gitlab`, `-google`). Below, `<id>` is `github`, `gitlab` or
`google`.

1. **Register the app** at the provider, signed in as n3xu5's own account there. Callback (GitHub
   calls it "Authorization callback URL", the others "Redirect URI"):
   `https://sso.n3xu5.art/upstream/<id>/callback`. Scopes: none for GitHub; only `openid` for
   GitLab and Google.
   - GitHub: Settings › Developer settings › OAuth Apps › New OAuth App. Homepage
     `https://n3xu5.art`. Leave device flow off.
   - GitLab: Preferences › Applications › Add new application. Confidential on, scope `openid`
     only.
   - Google: Google Cloud console › APIs & Services. First the OAuth consent screen (External,
     app name n3xu5, support address, scope `openid` only, so no review by Google), then
     Credentials › Create credentials › OAuth client ID › Web application, with the redirect URI.
2. **Put the client secret on the box.** It is asked for without echo and never lands in shell
   history or a log; the service user in the container is uid 10001:

   ```bash
   ssh -t n3xu5-box 'bash -c '\''read -rsp "client secret: " s; echo; printf %s "$s" | install -m 600 -o 10001 -g 10001 /dev/stdin /opt/n3xu5d/keys/upstream-<id>.secret'\'''
   ```

3. **Add the entry** to `/opt/n3xu5d/config.toml` (the client id isn't secret), then restart:

   ```toml
   [[upstream]]
   id = "github"
   label = "GitHub"
   kind = "github"
   client_id = "<the client id GitHub shows>"
   client_secret_file = "/keys/upstream-github.secret"
   ```

   GitLab and Google are the same with `kind = "oidc"` and an issuer: `issuer =
   "https://gitlab.com"` (label "GitLab"), `issuer = "https://accounts.google.com"` (label
   "Google").

   ```bash
   ssh n3xu5-box 'docker restart n3xu5d && sleep 3 && docker logs --since 1m n3xu5d 2>&1 | tail -5'
   ```

   A bad entry stops the server with a message naming the entry (never the secret): take the
   entry out and restart, as in Undo.
4. **Check by hand** with a throwaway account at the provider: on `https://sso.n3xu5.art/login`
   the new button shows; make an account through it, sign out, sign in through it again, then
   unlink it on `https://sso.n3xu5.art/` (the signed-in home page) once the account has a
   password. Tell the agent what happened.

**Undo:** take the entry out of `config.toml` and `docker restart n3xu5d`. Links stay in the table,
unused. Accounts with no other way in:

```bash
ssh n3xu5-box 'docker exec n3xu5d n3x upstream orphans --db /data/n3xu5.db --provider <id>'
```

## Carried from 12-02: separate steps, each its own go

*Not re-checked on 12-17: Nova's Steps (`human/steps.json`) says which are still open.*


**Matrix's sign-in address** (Nova's Steps, "Point Matrix at the new sign-in address"): change
`issuer_url` in `/opt/tuwunel/tuwunel.toml` to `https://sso.n3xu5.art` and restart, with the backup
and undo lines on that row. Run it **after** the server deploy: if Matrix then fails on PKCE or the
secret, the fix is `n3x oidc client set` (step 1 below), which only the new image has.


**Member sites (RS-124).** Before step 1 of the deploy, then after it. Each needs its own go.

- **Before the deploy, read-only:** nobody holds the handle `drafts`, which this build reserves.
  It must print `0`.

  ```bash
  ssh n3xu5-box 'python3 -I -c "import sqlite3; print(sqlite3.connect(\"file:/opt/n3xu5d/data/n3xu5.db?mode=ro\", uri=True).execute(\"SELECT count(*) FROM users WHERE handle = \x27drafts\x27 COLLATE NOCASE\").fetchone()[0])"'
  ```

- **After the deploy, Caddy:** the drafts wildcard and on-demand certificates for live sites. It
  reloads gracefully, checks n3xu5.art, sso and headscale still answer, and puts the old
  Caddyfile back by itself if they don't. **Undo:** the old file is kept beside it as
  `/opt/caddy/Caddyfile.before-sites-<time>`; copy it back and
  `docker exec caddy caddy reload --config /etc/caddy/Caddyfile --adapter caddyfile`.

  ```bash
  cd ~/DevOps/Native/n3xu5-rs && deploy/member-sites.sh sites
  ```

  It should end with "drafts wildcard certificate in place". **DNS needs nothing:** the
  `*.n3xu5.art` record already answers for `<secret>.drafts.n3xu5.art` and
  `<name>.<handle>.n3xu5.art` (checked 12-01).

- **Check from outside:** an unknown draft is n3xu5d's own 404 over a valid certificate.

  ```bash
  curl -s -o /dev/null -w "draft host %{http_code}\n" https://aaaaaaaaaaaaaaaaaaaaaaaaaa.drafts.n3xu5.art/
  ```

  It must print `draft host 404`. A live site's own certificate is first fetched when its first
  version goes live, so the live check waits for the first real site.

- **Register WebCraft** as a public, first-party sign-in client. No secret is printed.
  **Undo:** `n3x oidc client remove` isn't built; until it is, an unused client does nothing.

  ```bash
  ssh n3xu5-box 'docker exec n3xu5d n3x oidc client add --db /data/n3xu5.db --id webcraft --label "WebCraft" --redirect http://127.0.0.1/callback --public --first-party'
  ```

1. **Register the two sign-in clients** (they can't sign anyone in until this is done; each prints a
   secret once, so have the Worker's secret prompt ready). On the box, with the live database path
   from `/opt/n3xu5d/config.toml`:

   ```bash
   n3x oidc client add --db <database> --id mythos --label "MythOS" --redirect https://<the MythOS host>/auth/callback
   ```

   ```bash
   n3x oidc client add --db <database> --id forsythzines --label "Forsyth Zines research" --redirect https://forsythzines.art/research/callback --require-scope zines:research
   ```

   A client carried over from the old site (Matrix's, as Gitea's was on 2026-11-20) may need a
   fresh secret, or `pkce_optional` if it sends no PKCE. Change it with `n3x`, never with SQL
   (after this deploy, the image's `n3x` has `client set`); a rotated secret prints once and the
   old one stops working at once:

   ```bash
   n3x oidc client set --db <database> --id <id> --pkce-optional true --rotate-secret
   ```

   Then the rest of each list: `~/DevOps/WebDev/mythos-os/worker/README.md` ("Moving to OIDC") and
   `~/DevOps/WebDev/ForsythZines/gate/README.md`. Forsyth Zines deploys when its `main` is pushed
   to GitHub, so that push is its deploy.
2. **Give `zines:research`** to the members who should get into the research section: grants didn't
   carry over from the old site.
3. **`email-gate`** needs no deploy for its own sake (same bytes, new home). One deploy from
   `workers/email-gate/` would prove Cloudflare runs exactly those bytes: its README has the line.
4. **The outside uptime check** (`deploy/outside-watch.*`) on a machine that isn't `n3xu5-box`. Since
   2026-11-27 it runs on the laptop as a systemd user timer, `n3xu5-outside-watch.timer` (`STATE.md`
   says where its files are). After a change to the script, `install -m 755 deploy/outside-watch.sh
   ~/.local/bin/n3xu5-outside-watch.sh`. On a root-run host such as the Pi later: copy the script to
   `/usr/local/sbin/n3xu5-outside-watch.sh`, the two unit files to `/etc/systemd/system/`, put
   `NTFY_URL=…` in `/etc/n3xu5-outside-watch.env`, then `systemctl enable --now outside-watch.timer`.

5. **Read-only, once (D-36):** does anything on the box still call the old `/auth/authorize` check?
   ```bash
   ssh n3xu5-box 'grep -rnE "forward_auth|auth_request|auth/authorize" /etc/caddy'
   ```
   No output is the expected answer; tell the agent either way. A hit becomes an OIDC client with
   `require_scope`, built before that service needs it.

6. **Read-only count (D-46):** how many accounts are still on the old password hash?
   ```bash
   ssh n3xu5-box 'python3 -I -c "import sqlite3; print(sqlite3.connect(\"file:/opt/n3xu5d/data/n3xu5.db?mode=ro\", uri=True).execute(\"SELECT count(*) FROM users WHERE auth_v = 0\").fetchone()[0])"'
   ```
   Tell the agent the number. At 0, the v0 branch of `/login/salt` and `split::verify` is deleted.

### Not this week

The desktop app has no release process yet. *(The Craft app updates had their browser test on 11-27
and go out with the next deploy: "Before" step 5.)*
