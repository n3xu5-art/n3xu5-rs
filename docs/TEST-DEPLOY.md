# Private test deployment: `sso.n3xu5.art` + `beta.n3xu5.art`

> **No longer test-only (2026-11-04).** Since open sign-up went live, real people can join here.
> The "private test, test accounts only" description below is the history of how it started;
> the current state is in the 2026-11-04 entries (backups, restore test, deploy canary).
> **Since the cutover on 2026-11-06** (`tasks/TASKS.md` RS-64), `n3xu5.art` itself serves n3xu5d,
> and this file is the production deploy record. The latest entry is 2026-12-23 (`887fe0c`).

*Plan written 2026-10-30 by Claude. **Decisions answered 2026-10-30 (Nova): the recommended
ones**: Podman on the laptop, `sso.` + `beta.` DNS-only, no email codes, Nova plus a user and a
crew test account. The pre-weekend work is done and rehearsed on the laptop (below). Nothing on
the VPS or in DNS has changed. Every step marked **N** still needs Nova.*

## ✅ Deployed 2026-10-30 (UTC 01:12–01:30)

- **Image:** `localhost/n3xu5d:test` (`e2a7131cb186`) on the VPS, the rehearsed image.
- **Container:** `n3xu5d` on `headscale-net`, no published port, production mode (no test reset
  endpoint).
- **Files:** `/opt/n3xu5d/` with `config.toml` (identical to `deploy/n3xu5d.test-deploy.toml`),
  `data/`, and `keys/`. Nova made the keys there.
- **Accounts** (passwords typed by Nova): `nova` (admin), `tester` (user), `crewtest` (crew).
  **Client:** `n3xu5-beta` (public, first-party).
- **DNS:** `sso` and `beta` A records → `78.17.70.128`, **proxied=false**. A fresh export of
  the zone was taken first: `~/DevOps/_backups/dns/n3xu5.art-20261029-212519-before-sso-beta.zone`.
- **Caddy:** two sites appended. The backup is `/opt/caddy/Caddyfile.bak-20261030-n3xu5d`; the
  config was validated, then reloaded.
- **TLS:** Let's Encrypt certificates for both names (until 2027-01-28). `beta`'s first
  TLS-ALPN attempt timed out once and the fallback succeeded, one failure against the 5/hour
  limit.
- **Checked from outside:**
  - discovery names `https://sso.n3xu5.art`;
  - `beta` offers sign-in at the IdP;
  - n3xu5d's own security headers are present;
  - Headscale, Gitea, Matrix and Element all answer 200, and the tailnet still lists the
    laptop and the stick.
- **Order change:** DNS went first, so Caddy's certificate requests succeeded at once (Nova,
  2026-10-30).
- **`scripts/deploy-check.py` against the live hostnames: 15/15** (run by Nova as `tester`,
  2026-10-30). It left a "deploy-check post" thread on the test board.
- **Browser test (Nova, 2026-10-30):**
  - Sign-in in a real browser works. So does setting up a second factor at first sign-in (the
    admin floor).
  - The board "works great".
  - **Then, the same day:** Tor Browser at Safest works, 2FA works, and handle change and
    password change work.
  - **Found:** signing out of `beta` landed on the unported `/mail`, and the IdP session
    outlived the site's. **Fixed** in `ed9a52f`: sign-out lands on `/sso` with a "sign out
    there too" link to the IdP. Support replies wait on the admin port (RS-31), since admins
    find tickets through `/admin`.
- **Redeployed 2026-10-30:** image `3b378c8b8892` (`ed9a52f`). The previous image is kept as
  `localhost/n3xu5d:prev` (`e2a7131cb186`). The container was recreated with the same mounts
  and stopped cleanly in 385 ms. Accounts, factors and board threads survived.
- **Redeployed 2026-10-30 again:** image `c44fb2414b43` (`4847227`: join at the IdP, admin).
  The container stopped in 407 ms. The IdP's `/join` and the co-op site's `/admin` answer, and
  the co-op site's `/join?code=` redirects to the IdP.
- **Redeployed 2026-10-30, third time:** image `1b78daa1c557` (`be1581f`: every area port, so
  projects, calendar, files, the account API, public pages, the portal, the mail bridge and
  webmail). `:prev` is now `c44fb2414b43`. Loaded compressed in 21 s.
  - **Checked signed out over HTTPS:** every app offers sign-in at the IdP; support and
    finances are public; `/` is the landing page; unknown paths get the text 404;
    `/api/mail/list` wants a session.
  - **Not configured here:** `/internal/mail` is off (no `[mail_bridge]`), `user_pages` isn't
    on for `beta`, and there's no portal tenant. The live database has no projects or mail
    yet.
- **Redeployed 2026-10-30, fourth time:** image `de16e9fe1cf5` (`a43a77e`). It carries the
  review round, member-chosen recovery, the admin directory, sandboxed member pages with
  `__Host-` cookies (every test account signs in once more), and **office documents** (RS-70).
  `:prev` is now `1b78daa1c557`. Migrations 0011 and 0012 applied.
  - **New host `office.n3xu5.art`:**
    - a DNS-only A record to `78.17.70.128`, created through the Cloudflare API;
    - a Caddy block with `encode zstd gzip`, validated before each reload (backups
      `Caddyfile.bak-20261030175712-office` and `…180209-office-encode`), after which every
      other Caddy host still answered;
    - an `[[tenant]] kind = "office"` block (parent `beta.n3xu5.art`) appended to
      `/opt/n3xu5d/config.toml` (backup `config.toml.bak-20261030175744-office`).
  - **Checked over HTTPS:**
    - WordCraft v0.12.0 starts under its CSP;
    - `.wasm` is served as `application/wasm`, cached immutably, and zstd-compressed (50 MB
      raw, 18 MB on the wire);
    - a repeat visit loads from cache in under a second;
    - the relay names `https://beta.n3xu5.art`;
    - anything else on the office host is a 404.
  - **Not checked yet:** a member editing a real file there, which needs a test account with a
    data key and JS switched on. `[files] default_quota` is still the default in the live
    config.
  - **To roll back:** `docker rm -f n3xu5d`, then the step-4 `docker run` with
    `localhost/n3xu5d:prev`.
  - **To redeploy:** `just image`, then tag the running image `:prev`, then
    `podman save localhost/n3xu5d:test | gzip | ssh n3xu5-box docker load`, then recreate the
    container as in step 4. **Compress it:** the first attempt this time sent the 108 MB
    uncompressed over a link with heavy packet loss and stalled at about 2 KB/s. Compressed,
    over a recovered link, it took 14 s.
- **Redeployed 2026-11-04 with `deploy/redeploy.sh`:** `18e94e7`, image `057aa9364d15`; `:prev` is
  `de16e9fe1cf5`. Migrations 0013–0016 applied. Ships D-27 (no pasted keys), the files trash,
  calendar display settings, `/settings`, open sign-up and `n3x db snapshot`.
  - **Live config:** `[join] open = true`, `[files] default_quota = 1073741824` (backup
    `config.toml.bak-20261104072001-signup`).
  - **Backups:** `/usr/local/sbin/n3xu5d-backup.sh`, nightly via `n3xu5d-backup.timer` (03:45 UTC),
    age-encrypted to the Gitea backup recipient, to B2 `daily/` (`weekly/`, `monthly/`), verified;
    failures alert through ntfy. Pre-deploy copies stay in `/opt/n3xu5d/snapshots/` for two weeks.
  - **Restore test passed** 2026-11-04 (`n3xu5d-restore.sh test` on the pre-deploy copy, upgraded
    from 12 to 16 migrations): `/opt/n3xu5d/.restore-test-pass`. A restore of a
    copy downloaded from B2 came later (next line).
  - **Restore from B2 passed** 2026-12-30, by Nova's report ("B2 restore passed"). Nova did the steps of
    `docs/RUNBOOK-b2-restore.md` with their own age key. The agent that wrote this line cannot reach the
    box, so it did not read `/opt/n3xu5d/.restore-test-pass`. The laptop session reads that file on the
    next deploy day and adds its date, archive and image here.
  - **Incident:** `[join]` was added to the config before the deploy; the first backup failed (B2
    401, missing credential exports), the old build restarted, refused the unknown key and
    crash-looped for about a minute until the config backup was restored. Both fixed in `18e94e7`
    (`redeploy.sh` now says config changes go in after the swap).
- **Launch prep, 2026-11-04 (`e3ea481`):** deployed through the canary.
  - **Live config** (backup `config.toml.bak-*-launchprep`): `[canary]` (Nova's signed canary;
    `/canary` shows "Current", next due 2026-12-04), `[alerts] ntfy_url` (the backups' topic;
    urgent abuse reports alert there), `[files] open_signup_quota = 268435456`.
  - **Watch:** `n3xu5d-watch.timer` every 5 minutes (sites, disk, backup age, canary); first
    run all healthy. The failure path hasn't fired for real. It can't see the whole VPS down.
  - **To redeploy now:** commit, then `deploy/redeploy.sh`. **To roll back:**
    `n3xu5d-restore.sh rollback <pre-deploy tar>` on the VPS.
- **Redeployed 2026-11-05 (UTC) with `deploy/redeploy.sh`:** `f932100`, image `5e250b259fa6`; `:prev`
  is `a5c33471e120`; pre-deploy backup `snapshots/pre-deploy-n3xu5d-20261105T032615Z.tar`. Ships
  Obel Mono as the default typeface, with everything since the launch prep: the terms text,
  members' export, RS-50 import and the OIDC rate limit (D-31). No new migrations or config.



A **private test**: n3xu5d running on the VPS with **test accounts only**, so we can check what
code alone can't prove.
- **Passkeys in a real browser,** with a phone and a security key (22d was only syntax-checked).
- **The full sign-in round trip over real HTTPS:** an app redirects to the IdP, the IdP sends
  the code back, and the app starts its session. Plus TOTP, the PGP challenge and recovery codes.
- **The ported apps on a real origin:** at first hub, board, support, finances and account; since
  the third redeploy (`be1581f`), every area.
- **A rehearsal** of the real provisioning (RS-61) and cutover (RS-64).

It is **not** the cutover:
- **The live site stays exactly as it is.** `n3xu5.art` (the Cloudflare JS worker), its users
  and its mail are untouched.
- **No real accounts are imported** (RS-50 isn't run).
- **Everything in it is disposable,** wiped at the real cutover. Nothing here goes public
  beyond the two hostnames.

## Facts this plan rests on (checked 2026-10-29/30, read-only)

| | |
|---|---|
| **VPS** | `78.17.70.128`. Debian 12 bookworm, glibc 2.36, `libssl3` 3.0.22. 2 GB RAM (about 1.1 GB available), **no swap**, 14 GB disk free. No Rust installed. |
| **Laptop** | Debian 13 trixie, glibc 2.41, OpenSSL 3.5. No Docker or Podman. |
| **Web front** | One Caddy container (`headscale-caddy`, `caddy:2-alpine`) owns ports 80/443. Its config is `/opt/caddy/Caddyfile` (bind-mounted). It proxies by container name on the Docker network `headscale-net` (Gitea, Matrix, Element, Headscale, 5dw). |
| **Firewall** | ufw allows SSH, RustDesk 21115–21119, 2222 and IRC. 80/443 are published by Docker, so ufw doesn't apply to them. |
| **DNS** | No `sso` or `beta` records. A **proxied wildcard** `*.n3xu5.art → 192.0.2.1` makes both names answer 522 today; an explicit record overrides it for that name only. Backups of both zones: `~/DevOps/_backups/dns/` (2026-10-29). |
| **Lifeline** | RustDesk (hbbs/hbbr) has its own ports and **isn't behind Caddy**. Headscale **is**, so a broken Caddy reload would hit the mesh, not RustDesk. Nothing in this plan restarts Docker or the VPS. |

**A laptop build won't run on the VPS:** built against glibc 2.41 and OpenSSL 3.5, it needs
newer symbols than Debian 12 has. So the binary is built **in a Debian 12 container**, and runs
as a container like everything else there.

## Decisions for Nova

1. **Where to build the Debian 12 binary** (recommended: **a**).
   - **a.** Install Podman on the laptop (`sudo apt install podman`) and build in the official
     `rust:bookworm` image. It keeps the VPS untouched, it's fast, and it's repeatable for the
     real cutover.
   - **b.** Build on the VPS in a `rust:bookworm` container. That needs a temporary 2–4 GB
     swapfile first (2 GB RAM, no swap: the build would likely be killed), takes 30–60 min, and
     competes with Matrix and Gitea for memory while it runs.
2. **Hostnames** (recommended as written).
   - `sso.n3xu5.art` is the IdP. It's the real issuer name; the test signing key is thrown away
     at cutover and a fresh one generated.
   - `beta.n3xu5.art` is the test co-op site, since `n3xu5.art` itself is the live worker.
   - Both are **DNS-only** (grey cloud): a Cloudflare proxy would see passwords, which the spec
     rules out.
3. **Email codes** (recommended: **skip** for this test). They need a Resend key in a file.
   Without `[mail]` the option simply isn't offered, and everything else works.
4. **Who gets accounts** (recommended): you as `admin`, plus two throwaway test accounts (a
   `user` and a `crew`) for checking roles. Passwords are typed by you at the prompt, never
   chosen by or shown to an assistant.

## Work before the weekend: ✅ done 2026-10-30 (Claude, in the repo; nothing deployed)

**Status:**
- **The three `n3x` commands** below are built and tested. Passwords are read without echo and
  asked for twice. `keygen` writes mode 600 and never overwrites a file.
- **The image:** `deploy/Dockerfile`, `.dockerignore` and `just image`. **Built and verified
  2026-10-30** (Podman installed by Nova).
  - It's 108 MB, Debian 12, and runs as uid 10001.
  - The binaries need at most **GLIBC_2.34** and **OPENSSL_3.0.0**; the VPS has 2.36 and
    3.0.22.
  - **Rehearsed as a container, VPS-style:** fresh `data/` and `keys/` owned by 10001, the key
    made with `n3x oidc keygen` through the container, an account and the client added with
    `exec`, the checked-in config. `deploy-check.py` passed 15/15.
  - Podman tags it **`localhost/n3xu5d:test`**, and Docker keeps that name after `docker load`,
    so the commands below use it.
  - **Found and fixed in the rehearsal:** n3xu5d only shut down on Ctrl-C. As a container's
    PID 1 it ignored the SIGTERM that `docker stop` sends, and was killed after 10 s. It now
    stops cleanly on SIGTERM (container stop: 234 ms).
- **`deploy/n3xu5d.test-deploy.toml`** is checked in.
- **The rehearsal passed.** n3xu5d ran in production mode on the laptop with keys and a database
  made by those commands. It refuses to start without its key file, `/__test/reset` is a 404,
  and `scripts/deploy-check.py` passed all 15 checks: the sign-in round trip through the IdP,
  the hub, a board post and a guest ticket. The data and signing key survived a restart.
- **`scripts/deploy-check.py`** is the same check for the weekend, run against the real
  hostnames (`DEPLOY_CHECK_PASSWORD=… scripts/deploy-check.py --handle <a plain member>`).
- **Found in the rehearsal (expected, not a bug):** an `admin` or `crew` account without a
  second factor lands in enrol-only first (the D-19 floor). Set up your factor in a browser on
  the first sign-in; the script checks a plain member.

Production mode currently has **no way to create the first account or register the site as an
OIDC client.** Test mode does both from the seed, but the seed is in-memory and test mode must
never face the internet (`/__test/reset`). So, three small `n3x` commands that work on the
database directly:

- `n3x user add --db <path> --handle <h> --role user|crew|admin`. It reads the password from the
  terminal without echo, twice, and refuses under 12 characters.
- `n3x oidc client add --db <path> --id n3xu5-beta --redirect https://beta.n3xu5.art/auth/callback --public --first-party`
  (the `n3x oidc client register` RS-35 left open).
- `n3x oidc keygen --out <file>`. It writes a private P-256 JWK in the reference's
  `oidc-keygen.mjs` format, mode 600. **You** run it, on the VPS, so the key never leaves there
  or passes through an assistant.

Plus:
- **The image:** a `Dockerfile` (`debian:bookworm-slim` with `ca-certificates`, `libssl3`, the
  binary and `static/`) and a `just image` recipe for decision 1.
- **A rehearsal on the laptop:** n3xu5d in **production mode** with a temp data dir and keys,
  created with those commands, then a scripted sign-in, board post and passkey test against it.
  This proves the production path before anything touches the VPS.
- **`deploy/n3xu5d.test-deploy.toml`:** the production config below, checked in.

## The deploy, step by step (each **N** step is yours, or done only with your go-ahead)

All paths on the VPS are under `/opt/n3xu5d/` (`700`, root). The container runs as uid
**10001**, so `data/` must be owned by it (`chown 10001 /opt/n3xu5d/data`), and the two key
files must be readable by it (`chown 10001` + `600`).

0. **N:** `sudo apt install podman` on the laptop (once).
1. **Build:** `just image` builds the `localhost/n3xu5d:test` image, which goes to the VPS with
   `podman save localhost/n3xu5d:test | ssh n3xu5-box docker load`.
2. **N: keys, on the VPS,** never copied anywhere:
   - `openssl rand -hex 32 > /opt/n3xu5d/keys/seal.key` (the sealing key for TOTP seeds and
     email addresses);
   - `n3x oidc keygen --out /opt/n3xu5d/keys/oidc.jwk` (the ID-token signing key);
   - both `chmod 600`.
3. **Config** `/opt/n3xu5d/config.toml`:
   ```toml
   listen = "0.0.0.0:8080"          # inside the container; only Caddy reaches it (no published port)
   data_dir = "/data"
   static_dir = "/app/static"
   trust_forwarded = true           # Caddy sets X-Forwarded-For
   secrets_key_file = "/keys/seal.key"
   oidc_signing_key_file = "/keys/oidc.jwk"
   [env]
   SESSION_TTL_H = "24"
   PGP_CHALLENGE_TTL_M = "10"
   [[tenant]]
   domain = "sso.n3xu5.art"
   kind = "idp"
   email_domain = "n3xu5.art"
   [[tenant]]
   domain = "beta.n3xu5.art"
   kind = "coop"
   idp = "sso.n3xu5.art"
   sso_client = "n3xu5-beta"
   ```
4. **Start** the container on `headscale-net`, with **no published port**:
   `docker run -d --name n3xu5d --restart unless-stopped --network headscale-net -v /opt/n3xu5d/data:/data -v /opt/n3xu5d/keys:/keys:ro -v /opt/n3xu5d/config.toml:/app/config.toml:ro localhost/n3xu5d:test`.
   Then the database, run **inside the container** (it has `n3x` too):
   - **N:** `docker exec -it n3xu5d n3x user add --db /data/n3xu5.db --handle <you> --role admin`,
     and the same for a `user` and a `crew` test account (you type each password);
   - `docker exec n3xu5d n3x oidc client add --db /data/n3xu5.db --id n3xu5-beta --redirect https://beta.n3xu5.art/auth/callback --label n3xu5 --public --first-party`.
   The key commands in step 2 are also run through the container, so they need no install on
   the host: `docker run --rm --entrypoint n3x -v /opt/n3xu5d/keys:/keys localhost/n3xu5d:test oidc keygen --out /keys/oidc.jwk` (the `keys/` directory must be owned by uid 10001 first).
5. **Caddy.** Back up the config (`cp /opt/caddy/Caddyfile /opt/caddy/Caddyfile.bak-<date>`),
   then append:
   ```
   sso.n3xu5.art {
   	reverse_proxy n3xu5d:8080
   }
   beta.n3xu5.art {
   	reverse_proxy n3xu5d:8080
   }
   ```
   (No `import secure`: n3xu5d sends its own security headers, and doubling them would be
   wrong.) Then `docker exec headscale-caddy caddy validate --config /etc/caddy/Caddyfile`, and
   **only if that passes**, `caddy reload`. A reload with a bad file keeps the old config, so
   Headscale keeps working either way.
6. **N: DNS.** Two A records, `sso` and `beta`, pointing at `78.17.70.128`, **DNS-only**, using
   the DNS-edit token. Exports of the zones are already saved. Caddy gets the TLS certificates on
   the first request.
7. **Check, from outside:**
   - `https://sso.n3xu5.art/.well-known/openid-configuration` answers with the issuer;
   - `https://beta.n3xu5.art/sso` shows "sign in";
   - then the full sign-in.

## The weekend test list

- [ ] Sign in at `beta.n3xu5.art` → `sso.n3xu5.art` → back, **with JavaScript off** (Tor
      Browser Safest) and on.
- [ ] Add a **passkey** with a phone, then a **security key**; sign in with each. Check the
      "look-alike origin" story by eye: passkeys only appear on `sso.n3xu5.art`.
- [ ] TOTP and recovery codes; the PGP challenge with your real key.
- [ ] Crew enrol-only (the `crew` test account has no factor at first).
- [ ] Board: post, reply, quote, edit, delete, pin and lock as admin; the crew board as `crew`.
- [ ] Support: open a ticket signed out, then reply as admin.
- [ ] Account: change the handle (it should ask you to sign in again), and the password change
      at `sso.n3xu5.art/password`.
- [ ] A project security policy that requires a passkey, checked through a test OIDC client
      (optional).

Anything that fails gets written up in `tasks/TASKS.md` and fixed in the repo, then rebuilt.
Nothing is hot-patched on the VPS.

## Rollback (any step, any time)

1. Remove the two Caddy blocks (or restore the `.bak`), then validate and reload.
2. `docker rm -f n3xu5d`.
3. Delete the `sso` and `beta` DNS records (both names fall back to the old wildcard 522).
4. `/opt/n3xu5d/` can stay (it's inert) or go. **Nothing else on the VPS changes**, so nothing
   else needs undoing.

## Not in this test

- **Mail:** RS-41 and RS-33 aren't built, so `/mail` is a 404.
- **The other apps:** calendar, files, chat, projects, admin and join.
- **Members' public pages** (`*.n3xu5.art`).
- **Back-channel logout:** signing out at the IdP doesn't sign you out of `beta`.
- **Backups:** RS-62; test data is disposable.

## 2026-11-05: moved to the new box

n3xu5d left the old VPS (`n3xu5-vps`, 78.17.70.128, expires 2026-11-27) for `n3xu5-box`
(9.247.136.78; Servers.guru NL, 4 vCPU, 8 GB, 80 GB, Debian 12). Same layout: `/opt/n3xu5d`,
Docker network `headscale-net`, `/usr/local/sbin/n3xu5d-{backup,restore,watch}.sh`,
`/etc/gitea-backup` (age recipient, B2, ntfy). Caddy runs as container `caddy`, with
`/opt/caddy/Caddyfile` holding only n3xu5d's sites so far; its certificates came across from the
old box. `deploy/redeploy.sh` now defaults to `n3xu5-box`.

Cutover: old n3xu5d stopped at 04:50:32 UTC, cold backup to B2 (`daily/n3xu5d-20261105T045037Z.tar.age`),
data copied with n3xu5d stopped and hash-checked identical, DNS for `sso`, `beta` and `office`
changed at 04:51:02. First backup from the new box uploaded and verified at 04:51:19.

**Rollback while the old box lives:** the old container `n3xu5d` is stopped, its data frozen at
the cutover, and its backup and watch timers disabled. Point the three records back and
`docker start n3xu5d` there; anything changed on the new box since then stays behind.

**2026-11-27: the old box is gone.** Nova disabled `n3xu5-vps` (78.17.70.128) and won't renew it, so the
rollback copies described in this file no longer exist and every mention of that address here is history.
Nothing live was left on it: everything below had moved to `n3xu5-box` by the evening of 11-05.

**Still on the old box until 11-27 (as of 11-05 morning):** Gitea, Matrix (tuwunel) and Element, ngircd, the Five Dollar
Wrench lobby and static site, Headscale, the RustDesk relay. Headscale and RustDesk move last,
with Nova present.

## 2026-11-05: the forum

`forum.n3xu5.art` is Lemmy 1.0.0-beta.2 with the no-JS `lemmy-ui-leptos` port, on `n3xu5-box`.

- **Stack:** `/opt/lemmy` (copy of its compose file: `deploy/forum-compose.yml`). Postgres, Lemmy and
  the UI publish no ports; Caddy reaches only the UI. Lemmy's API isn't public.
- **The UI image** is the `lemmy-1.0-api` port plus the S1 and S3 fixes (upstream MAP), the session
  key from config, and three local text changes (tab title, description, closed sign-up message),
  built in `OSS/forks/wt/forum-build`. Styles are built, the wasm isn't (no-JS only, upstream MAP S8).
- **Sign-in:** only through n3xu5 (client `lemmy-forum`, first-party). Registration mode is closed
  with OAuth sign-up on, so a member's first sign-in creates their forum account. The password form
  remains for the local admin `forumadmin`; its password is in `/opt/lemmy/secrets/`.
- **Checked live by Nova, 2026-11-05:** signing in with n3xu5 creates the forum account and works.
- **Federation is off** (`federation_enabled: false`; the startup log no longer announces it).
- **Logs:** `RUST_LOG=warn` for Lemmy and the UI, no Caddy access log.
- **Rate limits are raised on purpose.** The UI doesn't pass visitors' addresses to Lemmy, so all of
  them share one bucket, and Lemmy's defaults (6 comments per 10 minutes) would apply to the whole
  forum. Sign-up is behind n3xu5, which is where abuse is limited.
- **Images are off:** no pict-rs yet.
- **Backups:** `lemmy-backup.timer`, 04:15 UTC, age-encrypted to B2 like `n3xu5d-backup.sh`. First run
  uploaded and verified 11-05. No restore tested yet. A failure alert uses the n3xu5d failure
  unit, so its text says n3xu5d: see `/var/log/lemmy-backup.log` too.

## 2026-11-05: everything moved to the new box

`n3xu5-box` now runs Gitea, Matrix (tuwunel) and Element, IRC (ngircd), Headscale and RustDesk as well as
n3xu5d and the forum. Each kept its data and keys, and each hostname stayed the same.

| Service | Where on the box | How it runs |
|---|---|---|
| Gitea | `/root/gitea-data` | `gitea/gitea:28.2.0`, SSH on 2222, Caddy `git.n3xu5.art`; `gitea-backup.timer` moved too |
| Matrix | `/opt/tuwunel` | `tuwunel-local:1.9.4`, federation off, Caddy `matrix.n3xu5.art` |
| Element | `/opt/element` | Caddy `element.n3xu5.art` |
| IRC | `/etc/ngircd` | host service on 6697 |
| Headscale | `/opt/headscale` | v0.29.4, Caddy `headscale.n3xu5.art` |
| RustDesk | `/root/rustdesk-data` | `hbbs` and `hbbr` on host networking, ports 21115-21119 |

- **Backups:** `services-backup.timer` (04:30 UTC) covers Matrix, Element, IRC, Headscale, RustDesk and the
  Caddy config, encrypted to B2. Before this, none of them except Gitea were backed up. No restore yet.
- **Rollback:** the old box's copies are stopped but intact, with their restart policy off. Start them and
  point DNS back.
- **Five Dollar Wrench** moved too: `/var/lib/5dw-lobby`, `/srv/5dw`, Caddy `5dw.9-247-136-78.sslip.io`. The
  `5dw-alpha` worker's `ORIGIN` points there, deployed the same day. Its `games.jsonl` and `bugs.jsonl`
  aren't in any backup yet.
- **RustDesk checked by Nova:** closing the session and connecting afresh worked, on the new box.
- **Open:** the laptop's Tailscale client didn't rejoin after Headscale moved. Headscale itself is healthy;
  `sudo systemctl restart tailscaled` on the laptop is the next thing to try.

## Operator limits (2026-12-23)

Every limit that exists to stop abuse or to fit the hardware is the operator's to set (Nova,
2026-12-23: "the only limits should be hardware capacity"; "abuse limits are by operator"). Each one
is optional: leave a key out and today's value stands, so an older config starts unchanged. A
misspelt key stops the server at start, as every other config key does. Limits that are part of a
format, a protocol or the cryptography stay fixed in the code (`docs/limits-n3xu5-rs-2026-12-23.md`
in DevOps lists both kinds).

Rate limits stay under `[rate_limits]` as `RL_*` keys (`{ limit = N, period = seconds }`). New
on 12-23:

| Key | Default | What it does |
|---|---|---|
| `RL_DROP_LEAVE` | 30 per 3600 s | Sneakernet bundles one client may leave. |
| `RL_DROP_KIB` | 65536 per 3600 s | KiB one client may leave in drops (64 MiB an hour). |
| `RL_DROP_TAKE` | 6 per 3600 s | Bundles one client may take. |
| `RL_MEDIA_SIGN_IN` | 20 per 60 s | Sign-ins one address may start at members' Jellyfin links (MEDIA-LINKS.md). |
| `RL_PODCASTS` | 60 per 60 s | Podcast pages one member may open, searches too, and apart from that saves of their lists (PODCASTS.md). |
| `RL_PODCAST_FEEDS` | 600 per 60 s | Shows that the page "My podcasts" can ask for, for each IP address. It asks for each followed show at each visit (PODCASTS.md §8). |
| `RL_SLOWED` | 1 per 60 s | Sends for a member slowed by abuse reports; the note they see quotes this. |

The podcast page is off until this table is there (PODCASTS.md; not before its deploy day, P-9):

```toml
[podcasts]
index = "data/podcasts/index.db"  # what deploy/podcasts-index.sh makes; this is the default
cache_bytes = 134217728           # 128 MiB of feeds in memory
lists_max_bytes = 4194304         # 4 MiB of sealed lists for each member
own_addresses = ["203.0.113.7"]   # this server's public addresses, IPv4 and IPv6: no feed may lead here
```

Everything else is under `[limits.<part>]`. The meaning of each key is its doc comment in
`crates/web/src/limits.rs`; the defaults:

```toml
[limits.sneakernet]
drop_cap_bytes = 536870912        # 512 MiB held in drops in all
drop_stay_days = 30
max_post_bytes = 67108864         # 64 MiB per bundle
max_files_per_post = 64
inbox_cap_bytes = 134217728       # 128 MiB held in one member's inbox
max_mailboxes = 256               # registered by one member

[limits.media]                    # members' Jellyfin links, with [media] on
mbit_per_link = 0                 # megabits a second one link may send; 0 is no cap
mbit_total = 0                    # and all of them together
people_per_link = 0               # 0 is no cap
requests_per_link = 1000          # open at once, streams included; 0 is no cap
invite_days = 14
guest_days = 365                  # a browser stays signed in with an unfinished account

[limits.board]
posts_per_day = 200
max_title_chars = 120
max_post_chars = 20000

[limits.groups]
owned_max = 50
max_message_bytes = 262144

[limits.sites]
max_versions = 200
golive_cooldown_secs = 600
notes_per_draft = 500
upload_bytes_per_draft = 1073741824
max_upload_note_chars = 300
max_manifest_bytes = 8388608
cache_files = 250000
cache_entries = 256
golive_expires_days = 14          # also how long a publishing request can be approved
open_draft_hours = 24

[limits.shares]                   # links that work at the same time
links_per_object = 20
links_per_member = 500

[limits.mail]
stash_per_member = 2
stash_total_bytes = 268435456     # waiting attachments of all members, on disk
max_attachment_bytes = 20971520   # Resend takes 40 MB with base64; stay under it
max_subject_chars = 300
guest_message_max_chars = 10000   # support, reports, event descriptions
bridge_max_body_bytes = 41943040
share_per_member = 10             # the D-54 fair share
short_alert_days = 3
short_alert_window_days = 7

[limits.abuse]                    # review on deploy day before changing
reporters = 3
window_days = 30
reporter_min_age_days = 7
max_auto_holds = 5
max_hidden_waiting = 20           # hidden after reports of intimate images, with no decision yet

[limits.sign_in]                  # review on deploy day before changing
email_code_tries = 5
email_code_resend_secs = 60
recover_attempts = 5
second_factor_attempts = 5

[limits.jmap]                     # advertised in the JMAP session object
max_concurrent_uploads = 1
max_concurrent_requests = 4
max_size_request = 1000000
max_calls_in_request = 16
max_objects_in_get = 500
max_objects_in_set = 500
max_body_values_bytes = 16777216
max_live_tokens = 20

[limits.files]
max_upload_bytes = 104857600      # 100 MiB; the n3x and app clients check this default first
max_files = 10000
max_folders = 20000
uploads_at_once = 64              # maximum for the full server, all types
upload_idle_secs = 60             # stop an upload that sends nothing for this time
upload_min_bytes_per_sec = 1024   # stop an upload with a lower average, after that time

[limits.games]
computer_depth = 6
computer_budget = 40000
max_replay_chars = 24000
max_collection_chars = 600
max_place_chars = 300
friend_games = 50                 # games with friends one member may be in at once
friend_moves = 20000              # moves one of them may hold; every page plays them all again
turn_hours = 72                   # then the others may let the computer play for them
open_days = 7                     # kept: never started,
idle_days = 30                    # after the last move,
kept_days = 7                     # and once it's over

[limits.retention]
unclaimed_upload_hours = 24
site_blob_grace_secs = 3600
group_trash_days = 30
role_mail_days = 30               # mail to abuse@ and the rest,
role_mail_opened_days = 7         # and once somebody has opened it
closed_ticket_days = 30
used_invite_days = 30

[limits.calendar]
max_range_days = 366
max_occurrences = 500
max_event_text_chars = 200

[limits.store]
parts_in_flight = 2               # parts of one upload to write at a time, 1 MiB each

[limits.security]
suggest_second_factor_at = 10     # members at which the policy page suggests a second factor
```

The server writes each upload to the disk while the upload arrives (row 89). Thus, you can set
`max_upload_bytes` and `max_post_bytes` as high as the disk permits:

- **Memory.** In the test, one upload of 2 GiB held a maximum of 16 MiB
  (`crates/web/tests/upload_memory.rs` measures it). A Sneakernet post can also hold one bundle
  (16 MiB). To find the maximum for all uploads, multiply by `uploads_at_once`. When the server sends
  a letter, it holds the full letter in memory, because the relay accepts it only as one piece. Keep
  `max_attachment_bytes` below the limit of the relay.
- **Disk.** The server refuses an upload if the full upload does not fit above
  `[files] min_free_bytes`. This calculation includes the data that other uploads must still send. If
  other data fills the disk during the upload, the server stops the upload.
- **Uploads that stop.** The server deletes the data of an upload that disconnects. It also deletes
  the data of an upload that sends nothing for `upload_idle_secs`. If the server is killed during an
  upload, the next start deletes the unfinished file and writes the number of files in the log. There
  is one exception: a kill in the few milliseconds between the full object and its row. That object
  stays on the disk, and no person can open it.
- **One upload at a time.** A member can do one upload of each type at a time. The types are files,
  the attachments of a letter, and Sneakernet posts. An upload through a draft link uses the file
  upload of the host, because it also uses the quota of the host. Thus, a slow reviewer can make the
  host wait.
- **Limits in the clients.** The Drive page gets `max_upload_bytes` from the server. But the browser
  encrypts a file as one piece in its own memory. `n3x` and the desktop app stop at 100 MB, and this
  setting does not change that.

## Members' files in a bucket (2026-12-30)

Without `[files.remote]`, all files stay on the disk. With it, the server moves Drive and group files to an
S3 bucket. `docs/design/STORAGE.md` gives the full design. Use `docs/RUNBOOK-b2-files.md` to turn it on.

```toml
[files.remote]
key_file = "/b2/key.toml"   # outside /data and /keys, so that no backup and no test start has it
home = "remote"             # "server" brings all files back, as far as the disk has room
after_secs = 3600           # a file waits this long before it moves
most_bytes = 0              # the most bytes of files in the bucket; 0 is no limit
```

The key file:

```toml
endpoint = "https://s3.REGION.backblazeb2.com"
region = "REGION"
bucket = "THE-BUCKET"
key_id = "THE-KEY-ID"
key = "THE-KEY"
read_only = false           # true for each copy of the server: the canary and the restore test
```

- **A copy of the server must have `read_only = true`,** and a key that can only read. A copy has the names
  of the live files. With the live key, it can hide them.
- **The server does not start** if files are in a bucket and `[files.remote]` is not there. To leave the
  bucket, set `home = "server"` and wait until the table `remote_objects` is empty.
- **Before you go back to a build without this code,** bring all files back first. An older build cannot find
  them.

## Outbound mail limits (2026-11-11)

Webmail and `/api/mail/send` are limited three ways. All three live under `[rate_limits]` in the
config and are optional (an older config keeps the defaults). Counts are in memory, so a restart
resets them.

| Key | Default | What it does |
|---|---|---|
| `RL_SEND` | (retired) | D-52: members' mail isn't capped. Still accepted and ignored so an older config starts; remove it. |
| `SEND_MIN_AGE` | (retired) | D-52: new accounts send at once. Accepted and ignored, like `RL_SEND`; remove it. |
| `RL_SEND_SITE` | 80 per 86400 s | Site-wide, kept under Resend's 100 a day. Every member send counts, crew and admins included. Once it's full, members and crew are refused; **admins are never blocked**. Sign-in codes and recovery mail don't go through this path, so they aren't counted or blocked. |
| `RL_DOORBELL` | 20 per 86400 s | D-54. The notes doorbell on member sites: one budget **per site**. It is outside `RL_SEND_SITE` and the members' shares. When it can't send, the notes still save; the mail just isn't sent. |
| `RL_SITE_READ` | 600 per 60 s | RS-136. Requests to live member sites (`<name>.<handle>.<tenant>`), per client IP (IPv6 by /64). Generous, since one page load fetches many files; over it, a plain 429. Draft hosts have their own intake limit. Counts are in memory. |

**The fair share (D-54).** While more than half of `RL_SEND_SITE` is left for the day (UTC), nobody is limited. Past half, each member may send 10 more that day and is then told to try again tomorrow; admins are never limited. If that share comes into force on 3 of any 7 days, the operator gets one alert (at most once a week) to look at the relay plan. The day's counts are in memory, so a restart forgets them.

Example: `RL_SEND_SITE = { limit = 80, period = 86400 }`. The limiter refills steadily (one send
every `period/limit` seconds) rather than resetting at midnight. The site cap stays under D-52 as a
security limiter: it keeps the relay's daily quota from running out, which would stop sign-in codes
too. Abuse reports, not caps, slow a member who sends badly (queue row 39).

## 2026-12-02: `main` at `a624eb8` (the held updates, member sites, the games)

- **Commit:** `a624eb8`, from the main checkout. The Steps page had pinned `f6087c7` in a separate
  folder; `a624eb8` adds `c388cf3` (test-mode tenant origins; outside test mode the setting stops
  the server) and a clippy fix. Full gate passed on `dce7885`; the later commits change only docs
  and `scripts/gate.sh`. **Image:** `sha256:e66d02146225`. Replaces `31d80fc` (11-09).
- **Migrations applied:** `0027` to `0035`, all additive.
- **Checked from outside:** site and sso 200; `/learn` 200, `/sites` and `/games/collection` 303;
  the issuer and every discovery endpoint still `https://sso.n3xu5.art`. Nova signed in and opened
  mail, files and settings.
- **Member sites:** `deploy/member-sites.sh sites` failed twice on its own precondition check (no
  `wget` in n3xu5d's image, then busybox `wget`'s exit code under `pipefail`); fixed in `a3694d7`
  and `d3db6d0`, then it ran. An unknown draft is a 404 on a valid `*.drafts.n3xu5.art` certificate.
  WebCraft registered as a public, first-party client.
- **Matrix:** `issuer_url` moved to `https://sso.n3xu5.art`. Its client had never been carried over
  from the old site ("Unknown Client"), so `matrix` was registered with its callback and the secret
  written into `tuwunel.toml` without being shown (backups `.bak-1202`, `.bak-1202b`). It sends PKCE.
  Matrix's redirect reaches the sign-in page from outside.
- **Counts:** `drafts` handle held by 0 accounts. 4 accounts on the old password hash (D-46), all
  disposable test accounts (Nova): nothing to do before 12-31. No old sign-in check (D-36) in
  `/opt/caddy/Caddyfile`: no `forward_auth`, `auth_request` or `auth/authorize`.
- **Not done tonight:** the MythOS and Forsyth Zines clients and the `zines:research` grants; no
  config keys added (all take defaults).

## 2026-12-16: `main` at `9fa86c4` (RS-126 to RS-128, the calendar connector, streamed uploads)

- **Commit:** `9fa86c4` (#48), in place of the `42d9023` pinned first: the laptop's gate on
  `42d9023` failed page parity on `GET /api/cal/events` (the test's pattern, not the server).
  `scripts/gate.sh full` passed on `9fa86c4` at about 17:25 US Eastern: 892 tests, page parity,
  scenarios 30/30 on the reference and 67/67 on `n3xu5d`, review marks ok. Run from the laptop at
  about 17:33 US Eastern on Nova's go, off the 01:00 slot. **Image:** `sha256:35e52ba07c4b`.
  Replaces `a624eb8` (12-02).
- **Canary:** passed on a copy of live data (sso 303, site 200, `/terms` 200, `/api/files` 401,
  `/join` 200). **Backup:** cold, `pre-deploy-n3xu5d-20261216T223342Z.tar` kept on the box (the
  rollback copy), uploaded to B2 and verified as `daily/n3xu5d-20261216T223342Z.tar.age`.
  Twelve new Craft app versions shipped to `/opt/n3xu5d/office`.
- **Migrations applied:** `0036_oidc_refresh` (checked read-only afterwards: recorded as
  successful, `sso_clients` has `extra_scopes` and `refresh`, `oidc_refresh` is empty).
- **Checked from outside:** site and sso 200; the connector's metadata `resource 200`, `as 200`,
  and `POST /mcp` 401, as `docs/CONNECTOR-CALENDAR.md` step 2 expects. No error or panic in the new
  container's log in its first minutes.
- **Counts:** unclaimed uploads for RS-137's first sweep: 0 (counted before the window).
- **Not done by the agent:** registering `claude-calendar` (`CONNECTOR-CALENDAR.md` step 3). It
  prints a client secret once that only Nova may see, so she ran it herself the same evening and
  connected it in Claude. Through the connector: `list_calendars`, `list_events`, then a private
  test event created, listed and deleted (hand test 9 passed). One small mismatch: the create reply
  names the visibility `crew` where the list says `private`. Hand tests 3 to 8 of
  `docs/deploys/2026-12-16.md` are Nova's. No config keys added (all take defaults).

## 2026-12-23: `main` at `887fe0c` (sealed secrets step 2, Sneakernet on n3xu5, member pages private)

- **Commit:** `887fe0c` (#88). `scripts/gate.sh full` passed on it at about 01:55 US Eastern: 927
  tests, page parity, scenarios 30/30 on the reference and 67/67 on `n3xu5d`, review marks ok once
  #84 (`498866e`) had its review note (read for the deploy; two low points recorded there, neither
  blocking). Run from the laptop at about 02:12 US Eastern on Nova's go ("Ok if things look good
  get started on this week's deploy and development", then for migration 0037: "Go ahead, no
  stop"). Held an hour first while a registrar alert was checked: the read-only audit of
  `n3xu5-box` found no sign of entry. Replaces `9fa86c4` (12-16).
- **Before:** the reserved-handles count for #71 printed 0.
- **Canary:** passed on a copy of live data (sso 303, site 200, `/terms` 200, `/api/files` 401,
  `/join` 200). **Backup:** cold, `pre-deploy-n3xu5d-20261223T071240Z.tar` kept on the box (the
  rollback copy; it predates 0037), uploaded to B2 and verified as
  `daily/n3xu5d-20261223T071240Z.tar.age`.
- **Migrations applied:** `0037_instance_keys`. Checked read-only afterwards: highest recorded
  migration 37, `instance_keys` has 1 row.
- **At start:** `sealed secrets moved to the current format rewritten=1 current=0 unopenable=0`
  (#67) and `calendar feed links now stored hashed hashed=2` (#58). No warning or error in the log.
- **Checked from outside:** site 200, `/sneakernet` 200, `/sneakernet/drop` 200 (the sign-in page
  when signed out), sso 303, `/games/conquest` 303 signed out, Gitea 200.
- **Rollback:** the command `redeploy.sh` prints restores the snapshot above and goes back to
  `9fa86c4`, never older. Every member's calendar feed link would then need remaking (#58).
- **Not done by the agent:** hand tests 3 to 10 of `docs/deploys/2026-12-23.md` are Nova's; the
  `sn` `v0.1.0` tag and making the Gitea `sneakernet` repository public are her steps too.

## 2026-12-30: `main` at `448ab11` (the 12-30 window, main build only)

- **Nova's go:** the deploy of only the main build, and the permanent deletions at the first start
  (#131), approved in the DevOps session on 12-30. Not done tonight, as `docs/deploys/2026-12-30.md`
  says: role mail, the security contact page, the tailnet and Gitea, "On the box, once", the onion
  address, new config keys, the spare key.
- **Image:** GitHub's, `ghcr.io/n3xu5-art/n3xu5d@sha256:8e993734cb33…f380` (image.yml run 52695609769;
  the first run failed because it was started before `check` had passed). Checks `check`, `spec`
  and `Cycle` green on the commit.
- **Gate:** `scripts/gate.sh laptop` passed at 02:13 ET. Before it, `gate.sh full` failed on two
  things. (1) `scripts/media-perf-test.py`'s `test_the_server_fetches_what_github_built` fails
  under the gate's own `nice -n 19` (it records `docker 19 pull` where it expects `docker 0`) and
  passes at normal priority: a test bug, to be repaired. (2) `review-check.sh`: `360f552` (#128)
  had no review mark; it was read in full and marked with a `Reviewed-by: C` note (refs/notes/review,
  pushed to GitHub and Gitea).
- **Read-only count before:** broken links 0; tickets 0, invites 0, deleted posts with words 2,
  deleted thread titles 1, who invited whom 0, last sign-ins 4.
- **Canary** (07:14 UTC, copy of live): sso 303, site 200, `/terms` 200, `/api/files` 401,
  sso `/join` 200, PASS. The swap then waited for a film to end (`scripts/watching.py`) and began
  at 08:41 UTC (03:41 ET).
- **Backup:** cold, `/opt/n3xu5d/snapshots/pre-deploy-n3xu5d-20261230T084142Z.tar` (39 migrations,
  old image f74660affd14), uploaded and verified as `daily/n3xu5d-20261230T084142Z.tar.age`.
- **Migrations applied:** 0038, 0039, 0040, 0042, 0044 to 0049; `_sqlx_migrations` now holds 49.
  `PRAGMA foreign_key_check` on live afterwards: 0. Deleted posts with words 0, deleted thread
  titles 0 (#131 ran at start).
- **Checked from outside:** site 200, sso openid-configuration 200, `/terms` 200, `/privacy` 200,
  `/learn` 200, `/api/files` 401, the front page's line "2026-12-30: we changed our terms and our
  privacy page", the media link 200. No error in the log.
- **Rollback:** only the command `redeploy.sh` prints (restore the snapshot above): no older build
  starts on a database with these migrations.
- **Not done by the agent:** steps 4 to 7 of tonight's list (sign in, the sharing look as Nova and
  signed out, joining each project, the spare key) are Nova's.
