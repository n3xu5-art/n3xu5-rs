# The weekly deploy (Wednesdays, about 01:00 US Eastern)

Production changes go out once a week, at Nova's usage reset, and only with her go. Between
windows nothing touches `n3xu5-box`, no Worker is deployed, and nothing that auto-deploys is pushed
to GitHub. Any model can walk through this with her; **every command that changes production is
run by Nova, or by the agent only after she says "go" for that step.**

The list under "This week" is rewritten after each deploy from `git log <live commit>..HEAD`.

## Before (the agent, any model; nothing here changes production)

1. `bash ~/DevOps/bin/devops-brief.sh`: the tree must be clean and level with `origin/main`.
2. `scripts/gate.sh full` in `~/DevOps/Native/n3xu5-rs`: must end in `GATE PASS`.
3. List what's going out: `git log --oneline <live commit>..HEAD` (the live commit is the last line
   of `docs/TEST-DEPLOY.md`'s deploy record, and in `~/DevOps/STATE.md`). Read the list to Nova
   in plain words, migrations first: each new file in `crates/db/migrations/` runs on live data.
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

1. Deploy the server. It builds, runs the new build as a canary on a copy of live data, takes a cold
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

## 11-25: games only (Nova, 11-18) — didn't run

*Checked 12-02: `/games/collection` answers 404, so live is still `31d80fc`. Nothing below was
deployed; `main` carries the same games, so the next `main` deploy ships them and this branch is
retired.*

*"Deploy of games can go out this week… but I want to hold serious updates another week or two."*
So 11-25 ships **branch `release/games`**, not `main`: the live commit `31d80fc` plus the games.
Everything listed under "This week" below stays held on `main` until Nova releases it.

- **What's on it:** Collection Deck (`/games/collection`, listed on `/games`), cherry-picked from
  `dca70c6` `c943e12` `b183b1c`. The one change made in picking: `collection.rs` reads its `g`
  parameter with `url::form_urlencoded` directly, because `crate::util` (RS-103) isn't on the
  branch. Four-in-a-row and reversi (RS-116) join only if they're reviewed and gated before then.
- **No migrations, no config, no sign-in code.** Rollback is a plain `redeploy.sh` rollback.
- **Gate (11-18):** 409 of 411 tests pass. The two failures need the JS reference's
  `node_modules` (`WebDev/n3xu5`, cleaned off this disk): `mail_bridge`'s email-gate test and
  `parity`. Neither touches games. `main`'s current gate no longer needs them.
- **Elo:** `docs/design/GAME-RATINGS.md` is the first standard. It's a document only; ratings
  need a migration and wait for the serious updates.

The deploy, from the release worktree (Nova runs it, after her go):

```bash
cd ~/DevOps/Native/n3xu5-rs-release && git status --short && git log --oneline -5
```

```bash
cd ~/DevOps/Native/n3xu5-rs-release && deploy/redeploy.sh
```

```bash
curl -s -o /dev/null -w "%{http_code}\n" https://n3xu5.art/games/collection
```

The last should print `303` (a new game redirects to its link). Afterwards: record the release
commit in `docs/TEST-DEPLOY.md` and `~/DevOps/STATE.md`. The next `main` deploy goes out on top of
it, since `main` has the same game commits.

## Tonight, 12-02 evening: the held updates and member sites (prepared 12-01)

*Nova, 12-02 afternoon: "We're gonna deploy tonight, 12-02." Her go for the night, off the
01:00 slot; each production step still waits for her to run it. She answered every confirmation
below in the session the same afternoon.*

*The 12-02 window didn't run: checked 12-02 at noon, `/games/collection`, `/learn` and `/sites` all
answer 404 and live is still `31d80fc` (11-09). Neither the 11-25 games branch nor this list went
out. It was carried to 12-09, then brought back to tonight.*

Nova held the serious updates on 11-18 for "another week or two"; that is up at this window. One
`redeploy.sh` of `main` ships all of it, member sites (RS-118 to RS-123) and the games included, so
**everything under "Nova confirms first" needs an answer before step 1.** 313 commits since `31d80fc`
on 12-02;
`git log --oneline 31d80fc..HEAD` has the full list. If any answer is "not yet", the deploy waits:
there is no partial `main` deploy, only another branch like `release/games`.

### Nova confirms first

- [x] **The SQLite advisory** (RUSTSEC-2026-0459): Nova didn't OK ignoring it, so it's fixed
      instead (12-02): sqlx 0.9.1 (released 11-18) lifts the cap, `libsqlite3-sys` 0.37 → 0.40, and
      the ignore is gone from `deny.toml`. The canary runs the new SQLite on a copy of live data.
- [x] **Two new sentences on the privacy page:** what happens to mail you send (it passes through
      the server and Resend; attachments wait in memory up to an hour), and that the sign-in site
      remembers which look and text size you chose in a cookie (text size added with RS-106). Read them at `crates/web/static-pages/privacy.html`.
- [x] **Learn goes public** (`/learn`): six courses in `static/learn/` ("How n3xu5 works", "Your keys", "Sign in with n3xu5, and building a
      site on it", "The standards", "How the work gets done", "The forum and Lemmy") and the **OpenCampus charter draft** (`crates/web/static-pages/opencampus-charter.md`,
      a copy of `WebDev/opencampus/docs/CHARTER.md`). Read both; drop either from this deploy by removing its
      `COURSES.json` entry or the charter link.
- [x] **Suspected-CSAM reports (content policy CP-11)**: a report of that kind holds the page at
      once (451), alerts you with an event number only, and lists what n3xu5 holds at
      `/admin/safety` for the CyberTipline report you send by hand until n3xu5 is registered. Read
      the new privacy-page paragraph ("One exception we act on…"). Migrations `0030_safety` (two
      tables) and `0032_report_targets` add and rewrite nothing.
      **The choice is made (Nova, 12-01, option b; `7c14a22`):** a report holds at once only what it
      gives an address for (a member page, a member site or a draft). A member named only by handle
      or mail address is listed on `/admin/safety` with a hold button, and nothing is held, so
      nobody can freeze anyone. Nova said yes to all of CP-11 (12-02).
- [x] **D-40, D-41, D-46, D-47 confirmed by Nova (11-12).** RS-111 and RS-112 (upload limits,
      streamed downloads) may go out if they land, pass the gate and are reviewed before Wednesday.
- [x] **D-44 step 1 goes out; step 2 is next week.** This deploy only *reads* the new sealed format.
      Rollback stays a plain `redeploy.sh` rollback. Step 2 (12-16 at the earliest) writes it, and from then on a
      rollback needs step 1's image, which reads both.
- [x] **A new public game, Collection Deck** (`/games/collection`, listed on `/games`): our edition of
      the CIA's training card game, against the computer, no account. Its credit line names the CIA
      designer, the FOIA requesters and the two 2018 editions (`docs/design/COLLECTION-DECK.md` §6).
      Drop it by removing its line from `games.rs`'s `routes()`.
- [x] **The sign-in button changed:** dark text on violet, where it was white (white failed contrast).
- [x] **Member sites (D-53, `docs/design/MEMBER-SITES.md`):** a member who may publish pages may
      also make sites (`/sites`), several files and versions each, at `<name>.<handle>.n3xu5.art`
      (addresses decided 12-01), with private drafts at `<secret>.drafts.n3xu5.art` that take
      reviewers' notes and photos. Only an owner, freshly signed in, makes a version live, on
      `n3xu5.art/sites/…`. Pages by request (11-06) still decides who may publish. `/sites` says
      plainly that drafts and notes aren't end-to-end encrypted. Migrations `0033_sites` (nine new
      tables, two triggers) and `0034_session_amr` (one column on `sessions`).
- [x] **Sign in through another provider, the ground only (RS-125, D-49, added 12-02):** migration
      `0035_upstream` adds two empty tables and a `first_factor` column (default `'pwd'`) on
      `idp_sessions` and `oidc_codes`. There are no routes yet and no `[[upstream]]` entry in the
      server's config, so nothing a member can see changes, and every ID token still says `pwd`.
      It touches `idp.rs` and `oidc.rs` (sign-in code), written and read by C only
      (`Reviewed-by: C (author)`), so it's on your skim list. Design: `docs/design/UPSTREAM-SIGNIN.md`.
      If RS-126 to RS-128 land and pass review before 12-09, they join this list with their own line;
      otherwise they wait.
- [x] **The arena (RS-117):** any game, any players, many at once, with results as Elo
      (`docs/design/ARENA.md`, `GAME-RATINGS.md`).

### Going out with the server (one `redeploy.sh`)

| What members will notice | Commit |
|---|---|
| A look: light, dark, high contrast, or follow my device, on every page and the sign-in pages | `7d942c7` `8d482f1` `e3be0dd` |
| Text size: small, normal, large or larger, on `/settings`, every page and the sign-in pages | `dd55942` |
| `/learn`: the stack as courses, and OpenCampus's charter; linked from the homepage and the app nav | `01f2023` |
| Homepage and member pages: muted text, nav and footer in a lighter bronze that passes 4.5:1 (was 3.70:1) | `982cba6` |
| Skip link, a main landmark, visible focus, labelled settings | `62568c2` |
| Attachments show in `n3x me` and the desktop app (the app is a separate build, not this deploy) | `5ab13f4` |
| `/sites`: your sites, invitations, versions, notes and people, and the page where an owner makes a version live | `11a4a68` |
| Sites and their drafts are served (after the Caddy step below); "Sign in with n3xu5" can pick or make a site for WebCraft | `66b1ac8` `eae9a0b` |
| The arena, and game results as Elo | `f95a4cd` |
| New accounts wait 24 hours before sending mail; a site-wide cap of 80 a day | `5d4205b` |

| What they won't | Commit |
|---|---|
| A password change ends site sessions and native tokens; the ntfy URL stays out of the log | `403f884` |
| Quote nesting capped; attachment stash bounded | `5d4205b` |
| Rate limits on `/<app>/login` and `/login/salt`; hourly purge of expired rows; guest-message limit; `test_mode` refused off loopback | `d670fae` |
| `rustix` 1.1.6 | `373ddd5` |
| Matrix clients can find the homeserver from `n3xu5.art` (`/.well-known/matrix/client`; 404 until `CHAT_MATRIX_HOMESERVER` is set, as before) | `af70cf2` |
| Sealed secrets can be read in AES-GCM as well (D-44 step 1; nothing is written in it yet, so a rollback stays safe) | `5a31c16` |
| Sites' sign-in checks the ID token through `crates/oidc-rp` (adds `iat`, `azp`, a string `sub`); one constant-time compare | `e1432f2` `f075b1b` |
| Uploads refused before they're read, one per member at a time; downloads streamed (D-47) | `f93bd0e` `bf743b2` |
| Members' mail isn't capped; the site-wide cap stays as a security limiter (D-52) | `a740b5e` |
| The 11-12 audit's small fixes and bounds; caps on groups and posts (D-48); one Markdown renderer and one JSON reply helper | `2c8696f` `b5eedd6` `f711520` `fb67aed` `413be6b` |
| Member sites' publishing API for WebCraft, behind a one-site token | `399e50f` `f3ca239` `2f232d0` |
| A session keeps how its sign-in was proven (`amr`), so an approval records it | `11a4a68` |
| A report of suspected abuse material holds only what its address names; a bare handle is listed, not held | `7c14a22` |
| The ground for signing in through another provider (tables and config only, off) | `90853f7` |
| SQLite with RUSTSEC-2026-0459 fixed (sqlx 0.9.1, `libsqlite3-sys` 0.40) | (tonight's commit) |

**Migrations that will run on live data:** `0035_upstream` (two new tables, one column each on
`idp_sessions` and `oidc_codes`, defaults only), `0034_session_amr` (one column on `sessions`, null for
existing rows), `0033_sites` (nine new tables and two triggers, all empty), `0032_report_targets`, `0031_author_indexes` (three indexes, D-48), `0030_safety` (two new tables), `0027_expiry_indexes` (six indexes), `0028_theme`
(one column, default `''`), `0029_text_size` (one column, default `''`; RS-106 landed in
`dd55942`). Every one only adds; none rewrites a row.

**Config keys available after the deploy** (all optional, defaults in brackets): under
`[rate_limits]`: `RL_SEND_SITE` (80 a day); `SEND_MIN_AGE` and `RL_SEND` are retired by D-52
(still accepted and ignored: delete them from the server's config at the next deploy); at the top level,
`password_v0_until` (1798761600, the end of 2026-12-31 UTC: after it, accounts not yet on the
password split sign in only through recovery; D-46); under `[sites]`: `max_file_bytes` (25 MiB),
`max_files` (10,000), `open_drafts` (5), `draft_link_days` (90), `tls_ask_hosts`
(`["n3xu5d:8080"]`); `[[upstream]]` entries (none: sign-in through another provider stays off
until RS-129, its own window). Leave them out to take the defaults.

**The Craft bump for this window** ("Before" step 5): on 12-02, `scripts/office-drift.sh --behind`
listed 12 pinned apps one release behind (pdfcraft three). Tonight the current pins go out
unchanged; the bump (queue row 49) goes out with the next deploy, after its browser check.

### Separate steps, same night, each its own go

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
