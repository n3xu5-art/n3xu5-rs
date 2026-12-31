# Operate a n3xu5 server

This guide tells how to set up a server, deploy a new version, make backups, restore them, and repair the usual faults.

For `n3xu5.art`, §1 is complete: start at §2. Each action on the live server needs a yes from Nova, and a deploy occurs only in its
weekly hour ([`../RUNBOOK-weekly-deploy.md`](../RUNBOOK-weekly-deploy.md)).

In the examples, the site is `example.org` and the sign-in site is `sso.example.org`. Write your own names. Run all commands of the
server as `root`.

## 1. Set up a server

You need:

- a computer with Debian 12 or 13, 2 GB of memory and 20 GB of disk, with a public address
- a domain. Two names must point to the server: `example.org` and `sso.example.org`
- on your own computer: this repository, SSH to the server, and the programs `podman`, `age` and `rclone`. The tools of
  [`develop.md`](develop.md) §1 too. To deploy with the image from GitHub, you need `gh`, signed in

### 1.1 The base

On the server:

```sh
apt update && apt install -y docker.io python3 curl age rclone
docker network create headscale-net
mkdir -p /opt/n3xu5d/{data,keys,office,snapshots} /opt/caddy
chmod 700 /opt/n3xu5d
```

The scripts expect the folder `/opt/n3xu5d` and a Docker network with the name `headscale-net`. The network has this name because
Headscale was the first service in it. You do not need Headscale.

### 1.2 The program

On your own computer, in the repository. The build takes 10 to 40 minutes:

```sh
just image-alone
podman save localhost/n3xu5d:test | gzip | ssh root@example.org 'gunzip | docker load'
```

The image has two programs: `n3xu5d`, the server, and `n3x`, the command for the operator.

### 1.3 The keys

On the server. Do not copy these keys to another computer. The encrypted backup keeps them for you.

```sh
openssl rand -hex 32 > /opt/n3xu5d/keys/seal.key
chown -R 10001:10001 /opt/n3xu5d/keys /opt/n3xu5d/data
docker run --rm --entrypoint n3x -v /opt/n3xu5d/keys:/keys localhost/n3xu5d:test oidc keygen --out /keys/oidc.jwk
chmod 600 /opt/n3xu5d/keys/*
```

The program runs as the user 10001, so the files must belong to that user.

**If you lose `seal.key`, no person can open the sign-in codes of the members again.** Do not replace it.

### 1.4 The configuration

Make the file `/opt/n3xu5d/config.toml`:

```toml
listen = "0.0.0.0:8080"   # only Caddy can reach it
data_dir = "/data"
static_dir = "/app/static"
trust_forwarded = true    # Caddy sends the address of the visitor
secrets_key_file = "/keys/seal.key"
oidc_signing_key_file = "/keys/oidc.jwk"

[env]
SESSION_TTL_H = "24"
PGP_CHALLENGE_TTL_M = "10"

[[tenant]]
domain = "sso.example.org"
kind = "idp"
email_domain = "example.org"

[[tenant]]
domain = "example.org"
kind = "coop"
idp = "sso.example.org"
sso_client = "example-site"
```

In each `[[tenant]]`, write `kind` directly below `domain`. The scripts find the names in this way.

`crates/web/src/config.rs` describes each key. A key that the program does not know stops it, so an error in a name does not stay hidden. Mail,
files in a storage service, member pages and other functions are off until you add their part.

### 1.5 Start it

```sh
docker run -d --name n3xu5d --restart unless-stopped --log-opt max-size=5m --log-opt max-file=2 --network headscale-net \
  -v /opt/n3xu5d/data:/data -v /opt/n3xu5d/keys:/keys:ro -v /opt/n3xu5d/office:/office:ro \
  -v /opt/n3xu5d/config.toml:/app/config.toml:ro localhost/n3xu5d:test
docker logs n3xu5d
```

The log must end with `n3xu5d listening`.

Make the first member, who is the administrator. The command asks for a password of 12 characters or more. Then tell the sign-in
site about the main site:

```sh
docker exec -it n3xu5d n3x user add --db /data/n3xu5.db --handle yourname --role admin
docker exec n3xu5d n3x oidc client add --db /data/n3xu5.db --id example-site --label "Example" \
  --redirect https://example.org/auth/callback --public --first-party
```

### 1.6 The web server in front

Make the file `/opt/caddy/Caddyfile`:

```
example.org, sso.example.org {
	encode zstd gzip
	reverse_proxy n3xu5d:8080
}
```

```sh
docker run -d --name caddy --restart unless-stopped --network headscale-net -p 80:80 -p 443:443 -p 443:443/udp \
  -v /opt/caddy/Caddyfile:/etc/caddy/Caddyfile -v /opt/caddy/data:/data -v /opt/caddy/config:/config docker.io/library/caddy:2
```

Caddy gets the certificates by itself. Open `https://example.org` and sign in. An administrator must add a second factor at the
first sign-in.

### 1.7 The backups

A backup goes to a storage service that has the S3 protocol, for example Backblaze B2. It is encrypted before it leaves the server.

1. On your own computer, make a key for the backups. Keep the file `backup-key.txt` in two safe places, and never on the server:

   ```sh
   age-keygen -o backup-key.txt
   ```

   The command shows the public key. It starts with `age1`.

2. On the server, write the public key and the access to the storage:

   ```sh
   mkdir -p /etc/gitea-backup && chmod 700 /etc/gitea-backup
   echo 'age1…' > /etc/gitea-backup/age-recipient.pub
   cat > /etc/gitea-backup/env <<'END'
   B2_KEY_ID=…
   B2_APP_KEY=…
   B2_BUCKET=…
   B2_ENDPOINT=s3.eu-central-003.backblazeb2.com
   END
   echo 'NTFY_URL=https://ntfy.sh/a-long-secret-name' > /etc/gitea-backup/ntfy.env
   chmod 600 /etc/gitea-backup/*
   ```

   The folder has the name of the Gitea backup, which was there first. `NTFY_URL` is where the alarms go: install the app of
   [ntfy](https://ntfy.sh) on your phone and follow that name.

3. From your own computer, in the repository, install the scripts and their timers:

   ```sh
   scp deploy/n3xu5d-{backup,restore,watch}.sh root@example.org:/usr/local/sbin/
   scp deploy/n3xu5d-{backup,backup-failed,watch}.service deploy/n3xu5d-{backup,watch}.timer root@example.org:/etc/systemd/system/
   ssh root@example.org 'chmod 755 /usr/local/sbin/n3xu5d-*.sh; systemctl daemon-reload; systemctl enable --now n3xu5d-backup.timer n3xu5d-watch.timer'
   ```

4. On the server, make a first backup now. The last line must end with `success`:

   ```sh
   n3xu5d-backup.sh
   ```

   The watch can send one alarm before this step, because there is no backup yet. The next message says that the backups work.

5. Do §4.1. A backup that nobody restored is not a backup.

The backup runs each night at 03:45 UTC. The watch runs each 5 minutes. It sends an alarm in these cases:

- a site does not answer
- the disk is almost full
- the last good backup is older than 30 hours
- the canary is too old

It cannot send an alarm when the server itself is dead. `deploy/outside-watch.sh` does that from another computer.

## 2. Deploy a new version

`deploy/redeploy.sh` does all of it, from your own computer. It does these steps, and it stops at the first one that fails:

1. It gets the image of the exact commit. The commit must be on GitHub, with green checks.
2. It runs the new version on a copy of the live data, beside the live server. This is the *deploy canary*. The new migrations run
   there first.
3. It stops the live server and makes a cold backup. The site is off from here until step 5.
4. It keeps the old image with the name `n3xu5d:prev`.
5. It starts the new version and waits until both sites answer.

Before you start:

1. Read all changes since the live version. The newest list in `docs/deploys/` has the live commit, in the line "Live now":

   ```sh
   git log --oneline <the live commit>..HEAD
   ls crates/db/migrations
   ```

2. Read that list. It has the risk of each change, and the things to check after the deploy.
3. If a file `deploy/n3xu5d-*` changed since the live version, do step 3 of §1.7 again. `redeploy.sh` uses these scripts, but it does not
   install them. If the list says that a script waits for a yes, do not copy that script.
4. Tell GitHub to build the image. Wait until the run is green:

   ```sh
   gh workflow run image.yml --ref main
   ```

Then:

```sh
deploy/redeploy.sh
```

The first deploy also sends the Craft apps, about 640 MB. After that, only new versions of them go to the server.

`VPS=root@example.org deploy/redeploy.sh` does it on another server. `BUILD=here deploy/redeploy.sh` builds the image on your
computer. Use it if GitHub does not work.

If the last line starts with `deployed`, look at the site:

```sh
curl -s -o /dev/null -w "%{http_code}\n" https://example.org/
curl -s -o /dev/null -w "%{http_code}\n" https://sso.example.org/.well-known/openid-configuration
```

Both must say `200`. Sign in, and open mail, files and settings. Then write the deploy in `docs/TEST-DEPLOY.md`: the date, the commit
and the migrations. Write the new commit also in the line "Live now" of the next list in `docs/deploys/`.

**Add new keys to `config.toml` only after the deploy.** An old version does not start with a key that it does not know. If the
deploy fails before step 5, the old version must be able to start again.

## 3. Go back to the version before

If the new version does not start, `redeploy.sh` shows one command with the name of the cold backup. Run that command on the server:

```sh
n3xu5d-restore.sh rollback /opt/n3xu5d/snapshots/pre-deploy-n3xu5d-<date>.tar
```

It puts the data of the backup back and starts the old image. Everything that members did after the deploy is not in that data. The
command does not delete it: it is in `/opt/n3xu5d/data.replaced-<date>`. That folder has data of members, so delete it when you do not
need it.

Do not start the old image with the new data. The old version refuses a database with migrations that it does not know.

Then find the fault on your own computer. Do not try a second deploy in the same night.

## 4. Restore a backup

### 4.1 Test a backup

Do this each three months, and after each change of the backup. It does not touch the live server.

1. On your own computer, set the four values of `/etc/gitea-backup/env` and get the newest backup:

   ```sh
   export RCLONE_CONFIG_B2_TYPE=s3 RCLONE_CONFIG_B2_PROVIDER=Other RCLONE_CONFIG_B2_ENDPOINT="https://$B2_ENDPOINT" \
     RCLONE_CONFIG_B2_ACCESS_KEY_ID="$B2_KEY_ID" RCLONE_CONFIG_B2_SECRET_ACCESS_KEY="$B2_APP_KEY"
   newest=$(rclone lsf "B2:$B2_BUCKET/daily/" --include 'n3xu5d-*' | sort | tail -1)
   rclone copy "B2:$B2_BUCKET/daily/$newest" .
   ```

2. Open it with your key:

   ```sh
   age -d -i backup-key.txt -o n3xu5d-test.tar "$newest"
   ```

3. Send it to the server, test it, and delete it:

   ```sh
   scp n3xu5d-test.tar root@example.org:/root/
   ssh root@example.org 'n3xu5d-restore.sh test /root/n3xu5d-test.tar; rm /root/n3xu5d-test.tar'
   rm n3xu5d-test.tar
   ```

   It must say `PASS: restored, integrity ok, both sites answer`. The open file has the keys of the server, so do not keep it.

### 4.2 The server is lost

You need the backup, your key `backup-key.txt`, and the domain.

1. Set up a new server: §1.1 and §1.2. The image must be the same version as the backup, or newer.
2. Get the backup and open it, as in §4.1. Send the open file to the new server.
3. On the new server, put the parts in their places:

   ```sh
   cd /root && tar --numeric-owner -xf n3xu5d-test.tar
   cat n3xu5d/MANIFEST
   mv n3xu5d/n3xu5.db n3xu5d/objects /opt/n3xu5d/data/
   mv n3xu5d/keys/* /opt/n3xu5d/keys/
   mv n3xu5d/config.toml /opt/n3xu5d/
   chown -R 10001:10001 /opt/n3xu5d/data /opt/n3xu5d/keys
   rm -r n3xu5d n3xu5d-test.tar
   ```

4. Start it: the first command of §1.5. Do not make a member or a client: they are in the database.
5. Do §1.6. Then point the domain to the new address.
6. Do §1.7 again, with the same public key.

These things are not in this backup:

- **The canary.** Sign it again: [`release.md`](release.md).
- **The Craft apps** in `/opt/n3xu5d/office`. The next `deploy/redeploy.sh` sends them again.
- **The files that you wrote by hand:** `/opt/caddy/Caddyfile`, the folder `/etc/gitea-backup`, and the keys of a storage service in
  `/opt/n3xu5d/b2` and `/opt/n3xu5d/b2-read`. Keep the keys in your password manager.
- **Files of members in a storage service**, if you use one. They are still there. Do
  [`../RUNBOOK-b2-files.md`](../RUNBOOK-b2-files.md), "After a restore".
- **The other services on the same computer** (Matrix, Gitea, the forum). `deploy/services-backup.sh` and `deploy/lemmy-backup.sh` make their backups.

## 5. The usual faults

Start with these three commands:

```sh
docker ps -a
docker logs --tail 50 n3xu5d
df -h /opt/n3xu5d
```

| What you see | Cause | What to do |
|---|---|---|
| The log says `unknown field` | `config.toml` has a key that this version does not know, or an error in a name | Remove or correct the key. Then `docker restart n3xu5d` |
| The log says that `secrets_key_file` `isn't the key this database was first started with` | `seal.key` is a different file | Put the correct file back from a backup. Do not make a new one, and do not go back to an old version. More: [`../RUNBOOK-weekly-deploy.md`](../RUNBOOK-weekly-deploy.md), "the sealing key" |
| The log says `migration … was previously applied but is missing` | The program is older than the database | Start the newer image, or do §3 with the backup from before the deploy |
| The browser says `502` | Caddy works and `n3xu5d` does not | `docker logs n3xu5d`, then `docker start n3xu5d` |
| The browser says `unknown host` | The name is in no `[[tenant]]` | Add it, and restart |
| The browser shows an error about the certificate | Caddy cannot get one: the DNS is wrong, or ports 80 and 443 are closed | `docker logs caddy`. Correct the DNS record |
| Uploads stop | The server keeps 2 GB free and refuses more | Delete old files in `/opt/n3xu5d/snapshots`, but keep the newest `pre-deploy-…tar`. Run `docker image prune`, without `-a`: `-a` also deletes the image `n3xu5d:prev`, which a rollback needs. Or get a larger disk |
| `BACKUP FAILED` in a deploy | The storage service refused the upload | The old version runs again by itself. Read `/var/log/n3xu5d-backup.log`. Often a key is too old, or the bucket is full |
| `CANARY FAILED` in a deploy | The new version does not work with the live data | Nothing changed on the live server. Read `/var/log/n3xu5d-canary.log` and correct the program |
| A person lost the second factor and all recovery codes | | There is no way in, also not for an administrator. A new password does not remove the second factor. Tell each member to keep the recovery codes on paper, and to add two different factors |

If you find a new fault, add a line to this table.

## 6. Work that comes back

| When | What |
|---|---|
| Each day | Read the alarms on your phone. No alarm is good |
| Each week | Deploy, or write why not |
| Each 30 days | Sign the canary, if you have one |
| Each month | `apt update && apt upgrade` on the server, then restart it |
| Each five months | If you have a package repository and made no release: `packaging/repo/publish.sh --again`. After 180 days, `apt update` shows an error to each person |
| Each three months | §4.1. Look at the disk, and at the bill of each service |
| Each year | Look at the end date of the domain and of each key |
