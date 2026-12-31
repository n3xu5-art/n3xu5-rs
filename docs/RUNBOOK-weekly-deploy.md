# The weekly deploy

The live server changes one time each week: on Wednesday, at about 1 AM US Eastern, and only with Nova's yes. Between these
hours, nothing changes on `n3xu5-box`, nobody deploys a Worker, and nobody pushes to a GitHub repository that deploys by itself.

Nova runs each command that changes the live server. An agent runs one only after Nova says "go" for that step.

This page is for n3xu5.art. [`guide/operate.md`](guide/operate.md), sections 2 and 3, tells what `redeploy.sh` does and how to go
back. The changes of this week are in the newest list in `docs/deploys/`. The deploys of the past are in
[`TEST-DEPLOY.md`](TEST-DEPLOY.md).

On the laptop, the repository is in `~/DevOps/Native/n3xu5-rs`, and `~/DevOps/STATE.md` has notes about the server.

## Before the day

These steps do not change the live server.

1. Run `bash ~/DevOps/bin/devops-brief.sh`. The working tree must be clean and the same as `main` on GitHub.
2. Look at the branch `canaries`. If it has a signed canary that `main` does not have, merge that first
   (`static/canary/README.md`). The steps below are for one exact commit, so a later merge needs all of them again.
3. Wait until GitHub's checks pass on the commit. For a branch with no pull request, start them with
   `gh workflow run check.yml --ref <branch>`.
4. Run `scripts/gate.sh laptop`. The last line must say `GATE PASS`. (`scripts/gate.sh full` runs all checks on the laptop.)
5. Tell GitHub to build the image: `gh workflow run image.yml --ref <branch>`. Wait until it is green.
6. Compare the list in `docs/deploys/` with `git log --oneline <the live commit>..HEAD`. The live commit is in the line "Live now"
   of the list. Tell Nova the changes in simple words. Start with the new files in `crates/db/migrations/`, because they
   run on the data of members.
7. Ask Nova each question that the list still has. **If one has no answer, do not deploy.**

### New versions of the Craft apps

Do this earlier in the week, because it needs a person at a browser.

1. `scripts/office-drift.sh --behind` shows each app that has a newer release.
2. `scripts/fetch-office.sh <app> <version>` gets one. It refuses a file that does not match the checksum of the release. It
   changes only `static/office/`.
3. Some apps open files from Drive. They are in `EXTENSIONS` in `crates/web/static-pages/office.mjs`. For these, compare the old and
   the new `HOSTING.md` of the app: the line `<app>:ready`, and the `version` of the contract. If the first number of that version
   is new, **stop**. The code of n3xu5 needs a change first, because it opens such an app with no link to Drive.
4. Open each new version from `/apps` in a browser. On a test server, add an office tenant on `127.0.0.1` with
   `parent = "localhost"`, `parent_origin` and `origin`. The app must draw, with no error in the console. Two errors are normal: 404
   for `fonts/manifest.txt` in PhotoCraft, and 404 for `effectcraft-config.json` in EffectCraft. If an app cannot draw because
   the computer has no real GPU, write that down.
5. Commit `static/office/MANIFEST.json`, and say in the commit what you looked at. `redeploy.sh` sends only the new versions.

## The deploy

Nova does these steps. They take about 20 minutes.

1. Deploy:

   ```bash
   cd ~/DevOps/Native/n3xu5-rs && deploy/redeploy.sh
   ```

   The server gets the image from GitHub, tries it on a copy of the live data, and makes a cold backup. Then it changes to the new
   version. If the try or the backup fails, the script stops, and the old version runs as before.

   If a film plays from Nova's Jellyfin, the script waits until it ends. After 4 hours it stops, and nothing changed.
   `WATCHING=ignore deploy/redeploy.sh` does not wait.

2. Look at the site from outside. Both lines must say 200:

   ```bash
   curl -s -o /dev/null -w "site %{http_code}\n" https://n3xu5.art/ && curl -s -o /dev/null -w "sso %{http_code}\n" https://sso.n3xu5.art/.well-known/openid-configuration
   ```

   Then sign in, and open mail, files and settings. Do the "Steps by hand" of the list, and its other checks.

3. **Only after step 1 works,** add new keys to `/opt/n3xu5d/config.toml` on the server and restart. The list has the keys. You
   can also add none, because each new key has a default. An old version does not start with a key that it does not know.

   ```bash
   ssh n3xu5-box 'docker restart n3xu5d'
   ```

If the new version does not start, read the log that `redeploy.sh` shows:

- If it has a message about `secrets_key_file`, do not go back. Go to "the sealing key" below.
- If not, `redeploy.sh` shows one command to go back. If you added new keys to `config.toml`, take them out first. Run the command,
  save what it shows, and then stop. Use only this command. Never start the old image with the new data.

**Do not try a second deploy in the same night.**

## After the deploy

1. Write it in `docs/TEST-DEPLOY.md`: the date, the commit, the image, the migrations, and all that was not normal.
2. Write the live commit in `~/DevOps/STATE.md`, and in the line "Live now" of a new list in `docs/deploys/`. Move all that was not done
   to that list.
3. Commit both repositories. Push n3xu5-rs to `github`.

---

## When the server won't start: the sealing key

The server locks some secrets with a key: the authenticator apps and the addresses for codes by email. The key is the file
`/opt/n3xu5d/keys/seal.key`. If the log has one of these two messages, this file is the wrong one:

- `secrets_key_file isn't the key this database was first started with`: the fingerprint of the file is not the recorded one.
- `none of the … sealed secrets opens with secrets_key_file`: no secret opens with this key.

If the log says `expected 64 hex characters`, or that the file is not there, the file is damaged or gone. Then get it from the
newest cold backup, as below.

The server changed no secret. The migrations of a new version can be complete already.

**Correct the key. Do not go back to an old version.** A very old version does not check the key. It starts, and then no member with
an authenticator app or codes by email can sign in.

### Find the correct key

Each cold backup has a copy of the folder `keys/`: `/opt/n3xu5d/snapshots/*.tar` on the server, and the encrypted copies in B2. To open
a copy from B2, you need the private backup key ([`guide/operate.md`](guide/operate.md), section 4.1).

The database has the fingerprint of the correct key. A fingerprint is a one-way hash, so it is not a secret.

1. Show the recorded fingerprint. This command changes nothing. It refuses, and says `isn't the one on record`, with the
   fingerprint:

   ```bash
   ssh n3xu5-box 'docker run --rm --user 10001:10001 -v /opt/n3xu5d/data:/data -v /opt/n3xu5d/keys:/keys:ro --entrypoint n3x "$(docker inspect -f "{{.Image}}" n3xu5d)" seal prune --db /data/n3xu5.db --key-file /keys/seal.key'
   ```

   The message also names `--key-lost`. **Do not use that before you compared the key of each backup.** If the command shows no
   recorded fingerprint, try each key that you find: put it in place, and restart the server.
2. On the server, take only the key out of a backup, into a private folder. The last line shows where the key is:

   ```bash
   d=$(mktemp -d); tar -C "$d" -xf /opt/n3xu5d/snapshots/<backup>.tar n3xu5d/keys/seal.key
   chown -R 10001:10001 "$d"; echo "$d/n3xu5d/keys/seal.key"
   ```

3. Show the fingerprint of this file:

   ```bash
   ssh n3xu5-box 'docker run --rm --user 10001:10001 -v /path/to/candidate.key:/k:ro --entrypoint n3x "$(docker inspect -f "{{.Image}}" n3xu5d)" seal fingerprint --key-file /k'
   ```

4. If it is the same as the recorded one, this is the key. Give the wrong file a different name: do not write on it. Then
   put the correct one there, with the path from step 2, and restart:

   ```bash
   mv /opt/n3xu5d/keys/seal.key /opt/n3xu5d/keys/seal.key.wrong
   install -m 600 -o 10001 -g 10001 <the path> /opt/n3xu5d/keys/seal.key && docker restart n3xu5d
   ```

5. Delete the private folder.

### If no copy is correct (D-44)

Then nobody can open those secrets again. `n3x seal prune` removes them. Each member who had one must set it up again. **If files of
members are in the B2 bucket, nobody can open those files again,** because this key also locks their keys.

Do this together with an agent or a second person. All commands run as root.

1. The next command deletes backups older than two weeks from `snapshots/`. Copy each one that you still need to a different
   folder first. Then stop the server and make a cold backup, so that you can go back after an error:

   ```bash
   ssh n3xu5-box 'docker stop n3xu5d; /usr/local/sbin/n3xu5d-backup.sh --stopped'
   ```

   The last line must say `success`. If not, stop here and read the message. If it says that a WAL is left over, run these lines on
   the server. Then make the backup again:

   ```bash
   python3 -I -c 'import sqlite3; c=sqlite3.connect("/opt/n3xu5d/data/n3xu5.db"); print(c.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()); c.close()'
   chown --reference=/opt/n3xu5d/data/n3xu5.db /opt/n3xu5d/data/n3xu5.db-* 2>/dev/null
   ```

2. On the server, give the old key file a different name. Do not write on it. Then make a new key:

   ```bash
   openssl rand -hex 32 | install -m 600 -o 10001 -g 10001 /dev/stdin /opt/n3xu5d/keys/seal.key
   ```

3. Count the secrets. Use the command of step 1 in "Find the correct key", and add `--key-lost <the recorded fingerprint>` at the
   end. If no fingerprint is recorded, add `--key-lost none --expect <the count>`: without this, the command refuses and shows the
   count. This changes nothing. The command also refuses if the key in the file opens a secret or is the recorded key, because then
   the key is not lost.
4. Is the count what you expect? Run the same command with `--apply` at the end. Then run `docker start n3xu5d`. The server records
   the new key.

After that:

- The members sign in with what they still have: the password, a passkey, or a recovery code.
- Crew and admins possibly have only a password now. Speak with each of them. Make sure that the password is safe, and tell
  them to add a second factor again at once.
- A member who had codes by email cannot use email to get the account back, until they add the address again.
- The links to accounts at other services do not work, and the links to a member's Jellyfin also do not work. The members must make
  them again.

Without `--key-lost`, `n3x seal prune` counts single secrets that do not open, when others do. With `--apply`, it removes them.

---

## Sign in through other providers

This is off. The code is live since 2026-12-16, and shows nothing until the configuration has a provider. Each provider is a step of
its own, with its own yes from Nova. The design is [`design/UPSTREAM-SIGNIN.md`](design/UPSTREAM-SIGNIN.md). Below, `<id>` is `github`,
`gitlab` or `google`.

1. **Register the app** at the provider, with n3xu5's own account there. The callback is
   `https://sso.n3xu5.art/upstream/<id>/callback`. The menus of the providers can change. The callback and the scope are what counts.
   - GitHub: Settings › Developer settings › OAuth Apps › New OAuth App. The homepage is `https://n3xu5.art`. The callback is the
     "Authorization callback URL". No scope. Leave the device flow off.
   - GitLab: Preferences › Applications › Add new application. "Confidential" is on. The only scope is `openid`.
   - Google: Google Cloud console › APIs & Services. First the OAuth consent screen: External, the name n3xu5, a support address, and
     only the scope `openid`, so that Google needs no review. Then Credentials › Create credentials › OAuth client ID › Web application,
     with the callback as the redirect URI.
2. **Put the client secret on the server.** The command asks for it, and does not show it or keep it in a log:

   ```bash
   ssh -t n3xu5-box 'bash -c '\''read -rsp "client secret: " s; echo; printf %s "$s" | install -m 600 -o 10001 -g 10001 /dev/stdin /opt/n3xu5d/keys/upstream-<id>.secret'\'''
   ```

3. **Add the provider** to `/opt/n3xu5d/config.toml`. The client id is not a secret:

   ```toml
   [[upstream]]
   id = "github"
   label = "GitHub"
   kind = "github"
   client_id = "<the client id that GitHub shows>"
   client_secret_file = "/keys/upstream-github.secret"
   ```

   For GitLab and Google, use `kind = "oidc"` and add an issuer: `issuer = "https://gitlab.com"` or
   `issuer = "https://accounts.google.com"`. Then restart:

   ```bash
   ssh n3xu5-box 'docker restart n3xu5d && sleep 3 && docker logs --since 1m n3xu5d 2>&1 | tail -5'
   ```

   If the provider has an error, the server does not start, and the message names the provider. Take it out and restart.
4. **Try it** with an account at the provider that you do not need. On `https://sso.n3xu5.art/login`, use the new button to make an
   account. Sign out, and sign in again with the button. Give the account a password. Then remove the link on
   `https://sso.n3xu5.art/`.

**To go back:** take the provider out of `config.toml` and run `docker restart n3xu5d`. The links stay in the database, with no effect.
This shows the accounts that then have no way in:

```bash
ssh n3xu5-box 'docker exec n3xu5d n3x upstream orphans --db /data/n3xu5.db --provider <id>'
```

## Steps that are still open

Each one needs its own yes from Nova. [`SSO.md`](SSO.md) explains the commands for clients.

**The sign-in clients of MythOS and Forsyth Zines.** Nobody can sign in to these two sites with n3xu5 until this is done. Each command
shows a secret one time, so have the place for the secret open.

1. MythOS:

   ```bash
   ssh n3xu5-box 'docker exec n3xu5d n3x oidc client add --db /data/n3xu5.db --id mythos --label "MythOS" --redirect https://<the MythOS host>/auth/callback'
   ```

2. Forsyth Zines:

   ```bash
   ssh n3xu5-box 'docker exec n3xu5d n3x oidc client add --db /data/n3xu5.db --id forsythzines --label "Forsyth Zines research" --redirect https://forsythzines.art/research/callback --require-scope zines:research'
   ```

3. Do the other steps of each site: `~/DevOps/WebDev/mythos-os/worker/README.md` ("Moving to OIDC") and
   `~/DevOps/WebDev/ForsythZines/gate/README.md`. Forsyth Zines deploys when somebody pushes its `main` to GitHub, so that push is its
   deploy.
4. Give the grant `zines:research` to the members who can go into the research section. The grants did not come over from the
   old site.

**The mail Worker.** One deploy from `workers/email-gate/` shows that Cloudflare runs exactly the code in this repository. Its README
has the command.

**The watch from outside.** `deploy/outside-watch.sh` runs on the laptop since 2026-11-27, with the timer
`n3xu5-outside-watch.timer`. If you change the script, install it again:

```bash
install -m 755 deploy/outside-watch.sh ~/.local/bin/n3xu5-outside-watch.sh
```

To move it to a computer that is always on:

1. Copy the script to `/usr/local/sbin/n3xu5-outside-watch.sh`.
2. Copy `deploy/outside-watch.service` and `deploy/outside-watch.timer` to `/etc/systemd/system/`.
3. Write `NTFY_URL=…` in `/etc/n3xu5-outside-watch.env`.
4. Run `systemctl enable --now outside-watch.timer`.
