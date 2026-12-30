# Our package repository: the steps

**Status, 2026-12-30: nothing is live. Each part with (yes) waits for a yes from Nova.** The reasons are in
`docs/design/PACKAGES.md`.

Run the commands in the `n3xu5-rs` folder, on the computer that keeps key 1. It must be Debian or a relative (Kali, Ubuntu).

```bash
sudo apt install apt-utils createrepo-c rpm pacman-package-manager makepkg libarchive-tools rsync
```

It also needs `gh`, signed in. If `publish.sh` says that it is too old, get it from https://cli.github.com.

## 1. Make the keys (yes, one time): done by Nova on 2026-12-30

Put in a USB stick. Use its folder in this command:

```bash
packaging/repo/keys.sh /media/$USER/<the stick>
```

1. Choose a password for key 1, and then a different one for the spare key. The command asks for each one two times, in the terminal,
   and it shows nothing while you type or paste. You can go to a password manager; paste with Ctrl+Shift+V. Keep both passwords there or on paper.
2. Take the stick out, and keep it away from this computer. The secret part of the spare is on it and nowhere else. A copy on a second stick is a good idea.
3. Send the two files in `packaging/repo/keys/stable/` to GitHub. They are public. The secret parts are not in the repository folder. The push names
   GitHub, because on Nova's laptop `origin` is Gitea:

   ```bash
   git switch -c signing-public-keys
   git add packaging/repo/keys/stable
   git commit -m "Package repository: the public keys"
   git push https://github.com/n3xu5-art/n3xu5-rs.git signing-public-keys
   ```

   Make a pull request from that branch. Until it is merged and you have the new `main`, the two files are only on that branch.

Do not run this in a chat with Claude, and do not paste a key or a password in a chat.

If the command stops, run it again. It puts all back as it was. If gpg or the computer stopped in the middle, the next run gives what is
left a name with `unfinished` in it and goes on. It says so if it finds two good keys and no public parts. Delete an unfinished key only if
its public part is on no branch and in no pull request.

To make sure that the stick is good, take it out, put it in again, and run `gpg --show-keys` with the file on it. It must show `sec`.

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

Use the tag of the release. It asks for the password of key 1 in the terminal, shows what is in the repository, and asks before it sends. The last line must start with `ok:`.

Then add the repository on a clean computer with the commands on `https://packages.n3xu5.art`, before you tell anybody.

**After each later release,** run the same command with the new tag. If a package is on the box with other content under the same version,
it stops. Then make a new release with a new version.

**Before 180 days without a release,** run `packaging/repo/publish.sh --again`. If you do not, `apt update` shows an error to each person.
The apps on their computers continue to work.

## 5. If something goes wrong

**To take a bad version back.** apt, dnf, zypper and pacman do not go back. Make a new release with the old code and a newer number.

**To stop all of it.** `ssh n3xu5-box 'cd /opt/packages && docker compose down'`, and remove the block from the Caddyfile. The installed
apps continue to work. Each `apt update` shows an error until the repository is back.

**Key 1 is lost** (or the computer that had it). Put in the stick:

```bash
packaging/repo/keys.sh /media/$USER/<the stick> --replace
packaging/repo/publish.sh --again
```

The first command asks for the password of the spare, and then for a new password. The spare is key 1 now, with its own password, and the stick has a new spare. Updates operate again immediately. On a new computer,
use the tag of the last public release in place of `--again`.

If the computer loses its power during `--replace`, the next run can say that there is a newer key on the stick already. Then put all back by hand: if
there is a folder `gnupg-old-…` in `~/.n3xu5-packages/stable`, move `gnupg` away and give that folder the name `gnupg`. Give the newest
key on the stick a different name. Run `git checkout packaging/repo/keys`. Then run `--replace` again.

In the same week, bring the new keys to people:

1. Add 1 to `version` in `packaging/repo/n3xu5-repo.yaml`. Send it to GitHub in a pull request with the files in `packaging/repo/keys/stable/`.
2. Make a release, and publish it as usual.

**Key 1 is stolen.** Do all the steps for a lost key on the same day, and also:

1. Look at the box, because the thief needs the server or the connection to use the key.
2. Tell people to update. On Fedora, AlmaLinux and openSUSE, the old key stays until a person removes it. The last line of
   `keys/stable/revoked` is its fingerprint. Tell them to run these commands after the update, with its last 8 characters:

   ```bash
   sudo rpm -e $(rpm -qa 'gpg-pubkey*' | grep -i <the last 8 characters>)
   sudo dnf clean all    # not on openSUSE
   ```

**A person had access to the box.** The keys are safe. Start the container again from a clean box, and run `publish.sh --again`. Between
the break-in and that time, new people could get a bad `n3xu5-repo`. Tell them how to compare it with the one in the GitHub release.

## 6. The step in the workflow

`.github/workflows/desktop.yml`, job `draft`, runs `build.sh` before the step "Build proof". So each release has the
`.rpm` and the Arch package, with a proof and a checksum. Without public keys in the repository, `build.sh` makes the app packages
and leaves out `n3xu5-repo`.
