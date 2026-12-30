# Our package repository: the steps

**Status, 2026-12-30: nothing is live. Each part with (yes) waits for a yes from Nova.** The reasons are in
`docs/design/PACKAGES.md`.

Run the commands in the `n3xu5-rs` folder, on the computer that keeps key 1. It must be Debian or a relative (Kali, Ubuntu).

```bash
sudo apt install apt-utils createrepo-c rpm pacman-package-manager makepkg libarchive-tools rsync
```

It also needs `gh` 2.62 or newer, signed in. If `publish.sh` says that it is too old, get it from https://cli.github.com.

## 1. Make the keys (yes, one time)

Put in a USB stick. Use its folder in this command:

```bash
packaging/repo/keys.sh /media/$USER/<the stick>
```

1. Choose a password for key 1, and then a different one for the spare key. Write both on paper.
2. Take the stick out, and keep it away from this computer. The secret part of the spare is on it and nowhere else. A copy on a second stick is a good idea.
3. Send the two files in `packaging/repo/keys/stable/` to GitHub in a pull request. They are public. The secret parts are not in the repository folder.

Do not run this in a chat with Claude, and do not paste a key or a password in a chat.

If the command stops in the middle, run it again. It then says where the unfinished keys are. Nothing uses them yet, so you can delete them and start again.

## 2. A release that has the packages

The `desktop` workflow must run `packaging/repo/build.sh` (see "The change in the workflow" below). After the pull request with
the public keys, run the workflow with `draft`, and publish the release. It then has the `.rpm`, the Arch package and `n3xu5-repo`.

## 3. Start the server (yes, on a deploy day)

1. See if the name is free and if it points to the box. `packages` is a reserved handle from this change on, so look for a member who has it already:

   ```bash
   dig +short packages.n3xu5.art
   ```

   If there is no answer, add a DNS record as for the other names.
2. Copy the files and start the container:

   ```bash
   ssh n3xu5-box 'command -v rsync && install -d /opt/packages/site'
   scp deploy/packages/Caddyfile deploy/packages/compose.yml n3xu5-box:/opt/packages/
   ssh n3xu5-box 'cd /opt/packages && docker compose up -d && docker ps --filter name=packages'
   ```

   The first command must print the path of `rsync`. If not, install it on the box.
3. Copy `/opt/caddy/Caddyfile` to a file with today's date. Then add this at its end, validate, and reload, as in `deploy/member-sites.sh`:

   ```
   packages.n3xu5.art {
   	reverse_proxy packages:8080
   }
   ```

## 4. Publish (yes, for the first time)

```bash
packaging/repo/publish.sh desktop-2027.1.6
```

Use the tag of the release. It shows what is in the repository and asks before it sends. The last line must start with `ok:`.

Then add the repository on a clean computer with the commands on `https://packages.n3xu5.art`, before you tell anybody.

**After each later release,** run the same command with the new tag.

**Before 180 days without a release,** run `packaging/repo/publish.sh --again`. If you do not, `apt update` shows an error to each person.
The apps on their computers continue to work.

## 5. If something goes wrong

**To take a bad version back.** apt, dnf, zypper and pacman do not go back. Make a new release with the old code and a newer number.

**To stop all of it.** `ssh n3xu5-box 'cd /opt/packages && docker compose down'`, and remove the block from the Caddyfile. The installed
apps continue to work. Each `apt update` shows an error until the repository is back.

**This computer is lost, but the key is safe.** All but the key can be made again: run `publish.sh` for the last public releases.

**Key 1 is lost.** Put in the stick:

```bash
mkdir -m 700 ~/.n3xu5-packages/stable/spare
gpg --homedir ~/.n3xu5-packages/stable/spare --import /media/$USER/<the stick>/n3xu5-packages-stable-spare-key.asc
KEYRING=~/.n3xu5-packages/stable/spare packaging/repo/publish.sh --again
```

Updates operate again immediately. Then make a new pair in the same week:

1. The spare becomes key 1: `keys/stable/2.asc` gets the name `1.asc`. A new spare becomes `2.asc`.
2. Give `n3xu5-repo.yaml` a new version. Make a release, and publish it with the spare key.

**Key 1 is stolen.** Do the steps for a lost key on the same day, and also:

1. Write the fingerprint of the old key in `keys/stable/revoked`. pacman needs this.
2. Look at the box, because the thief needs the server or the connection to use the key.
3. Tell people to update. On openSUSE, they must also run `sudo rpm -e gpg-pubkey-<the last 8 characters of the old fingerprint, in small letters>`.

**A person had access to the box.** The keys are safe. Start the container again from a clean box, and run `publish.sh --again`. Between
the break-in and that time, new people could get a bad `n3xu5-repo`. Tell them how to compare it with the one in the GitHub release.

## 6. The change in the workflow

In `.github/workflows/desktop.yml`, job `draft`, before the step "Build proof":

```yaml
      - name: Packages for Fedora, openSUSE and Arch, and the package that adds our repository
        run: |
          go install github.com/goreleaser/nfpm/v2/cmd/nfpm@v2.49.2
          PATH="$(go env GOPATH)/bin:$PATH" packaging/repo/build.sh downloads
```

The steps that follow then prove, count and attach the new files with no other change. Without public keys in the repository,
`build.sh` makes the app packages and leaves out `n3xu5-repo`.
