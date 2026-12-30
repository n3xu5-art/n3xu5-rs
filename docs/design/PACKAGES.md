# Our package repository: `packages.n3xu5.art` (design, 2026-12-30)

**Nova, 2026-12-30:** *"We should really get a formal repo system set up on n3xu5"*, and then *"Yeah for apt, rpm,
whatever arch does, etc and so on"*.

**Status:** built and tested, not live. Nova made the two keys on 2026-12-30 (§4). The server and the first public
package each wait for a yes from Nova. The steps are in `docs/RUNBOOK-packages.md`.

**The goal.** A person adds n3xu5 to a computer one time. After that, the system installs our apps by name and updates
them with all other programs. One release step serves apt, dnf, zypper and pacman.

## 1. The choice: finished files that are signed before they go to the server

| | Who holds the signing key | Formats | What it needs on the box |
|---|---|---|---|
| **Static signed files (chosen)** | Nova, on Nova's computer | All that we need: each of these formats is a folder of files with a signed list | One folder and a small file server |
| Gitea's package registry | **The server.** Gitea makes the key and keeps the secret part in its database (`GetOrCreateKeyPair` in `services/packages/{debian,rpm,arch}`) | apt, rpm, pacman, Alpine and others | Nothing new, but `git.n3xu5.art` becomes a part of each computer's trust |
| Signing in GitHub Actions | GitHub, as a secret | All | As the first row |
| A hosted service | The service | Most | Nothing. We then depend on a company |

A package runs as root when it is installed. Thus a person who can sign can control each computer that uses us. With
Gitea, a person who breaks into the box gets this. With signed files, that person gets nothing to sign with.

The cost of this choice is one command for Nova after each release. For a nightly channel (§5) that is too much work,
so nightly gets its own key.

## 2. From a release to a computer

```
GitHub builds from main, and keeps a proof ─→ Nova presses Publish ─→ publish.sh on Nova's computer ─→ the box ─→ apt, dnf, zypper, pacman
```

1. The `desktop` workflow builds the `.deb`. `packaging/repo/build.sh` makes the `.rpm` and the Arch package from the files
   in that `.deb`, so all systems get the same program.
2. Nova publishes the release on GitHub, as today.
3. `packaging/repo/publish.sh <tag>` gets the packages. It stops if the release is a draft, or if GitHub has no proof that
   our workflow built the file from `main`. It makes the lists, signs them, examines each file, and asks before it sends.
4. `packaging/repo/check.sh` then reads the lists and the first packages from outside, as a new computer does.

The tools are those of the systems themselves: `apt-ftparchive`, `createrepo_c`, `rpmsign`, `repo-add` and GnuPG. `nfpm`
makes the packages. Our part is four scripts.

**What is in the folder:** `apt/`, `rpm/<channel>/<processor>/`, `arch/<channel>/<processor>/`, a short page, and the package
`n3xu5-repo` for each kind of system. The box keeps the three newest versions of each app, and only
the newest `n3xu5-repo`, because an old one can hold a key that we do not trust now. All of it can be made
again from the public releases, so it needs no backup.

**Storage and traffic.** A release is approximately 45 MB (three formats, two kinds of processor), so three versions use less
than 150 MB. An update is 6 to 8 MB for each computer. This stays on the box and costs nothing. B2 is not necessary at this
size. If large apps come, the packages can move to B2 behind the same address, because the signed lists hold their checksums.

## 3. The package `n3xu5-repo`

A person installs this one small package first. It holds the address and the public keys. Because it is a package, a normal
update can change both.

| System | What it adds |
|---|---|
| apt | `n3xu5.sources` with `Signed-By`, so our keys count for our repository only. A rule (`n3xu5.pref`) that takes only `n3xu5` and `n3xu5-*` from us |
| dnf, zypper | `n3xu5.repo` with `gpgcheck` and `repo_gpgcheck`: the lists and each package have a signature. For dnf, `includepkgs` takes only our names. zypper keeps the vendor of a package, with the same result |
| pacman | `/etc/pacman.d/n3xu5.conf` with `SigLevel = Required`, and the keys for `pacman-key`. The person adds one `Include` line to `pacman.conf` |

`apt-key` is not used. pacman has one list of keys for all repositories, so on Arch our keys can also sign for other
repositories. That is how pacman operates, and `n3xu5-repo` for Arch has this effect.

The limit on names prevents a mistake of ours. It does not stop a person who has our key, because that person can change
`n3xu5` itself.

## 4. The keys

Two Ed25519 keys (OpenPGP), made on the same day by `packaging/repo/keys.sh`:

- **Key 1 signs each release.** Its secret part is only on Nova's computer, with a password.
- **Key 2 is the spare.** Its secret part is only on a USB stick, with a different password.

Each computer trusts both from the first day. Thus the loss of key 1 stops nobody: Nova signs with the spare, and the
next `n3xu5-repo` brings a new pair.

The names on the keys are "n3xu5 packages, stable, key 1" and "key 2". They have no name of a person and no mail address.
The public parts are in `packaging/repo/keys/stable/`. Their fingerprints:

- key 1: `E968 9712 CE08 C50E F4F4 0A06 B5DB DE49 CB88 03D0`
- key 2: `1430 27F4 5CEA 4A3E 7A9C FF9F CB2F 5C40 19D9 451E`

A key has no end date, because a forgotten date stops the updates of
everybody. The date is on apt's lists instead (§6).

| What goes wrong | What we do | What a person must do |
|---|---|---|
| Key 1 is lost | `keys.sh --replace`: the spare becomes key 1, and there is a new spare. Then publish again | Nothing |
| Key 1 is stolen | The same, on the same day, and tell people | Debian, Ubuntu, Arch: update. **Fedora, AlmaLinux, openSUSE:** update, and also remove the old key with one command, because rpm keeps each key for always |
| The two keys are lost | Make new keys and tell people | Install `n3xu5-repo` again |

If a key is stolen, a computer is safe only after it gets the new `n3xu5-repo`. The thief also needs the server or the
connection to use the key.

## 5. Channels

- **stable** has the public releases. This is what we built.
- **nightly** comes when `n3xu5-rs` has nightly builds. It has the same address and its own folder, its own keys and its own
  setup package. GitHub signs it, so a person who takes over our GitHub account can send a bad nightly, but not a bad stable. The
  scripts take `CHANNEL=nightly`, but the setup package has the name of stable, so that part is not ready.

## 6. What a person who has the server can do

| They can | They cannot |
|---|---|
| Stop the updates, or give the lists of last month. apt says so after 180 days at most, from the end date in its lists. dnf, zypper and pacman have no such date | Give a changed app, or an app of their own, to a computer that has `n3xu5-repo`. All systems refuse it |
| See the addresses that ask, while they are there. We keep no log of them | Make a system go back to an older version. It keeps the newer one |
| **Give a bad `n3xu5-repo` to a new person**, who has no key of ours yet | Change the same file in the GitHub release, which has a build proof. `check.sh` finds a bad one, but not if the server gives the good file to us and the bad file to others |

After it is live, `check.sh` must run each day on GitHub's machines. It needs only the public keys. With `ALL=1` it gets
each package and compares it with the signed list. It finds a changed file, a server that is down, and lists that are two weeks
from their end date.

**A person who takes over our GitHub account** can make a bad release with a true proof, because the proof says only that GitHub
built it from `main`. Nova's command and Nova's password are then the last stop.

**Abuse.** The server gives files and takes nothing. No person can upload. The container can read one folder, has no other rights
and no network port of its own. If downloads become too many, the packages can move behind a different server with no change on
any computer.

## 7. The move to a new domain

The address stands in one file, `packaging/repo/address`, and on each computer in `n3xu5-repo`.

1. Serve the same folder at the new address.
2. Change the address file, and give `n3xu5-repo` a new version. The next normal update moves each computer.
3. Keep the old address on for as long as we own the domain, and for one year at least. A computer that was off for months then still
   finds the update.

The keys make this safe. A person who buys our old domain later cannot sign. Such a person can only give old lists.

## 8. The tests

`packaging/repo/test.sh` makes throwaway keys, publishes, and uses the repository in clean containers. The systems are Debian 12
and 13, Ubuntu 22.04 and 24.04, Kali, Fedora 43, AlmaLinux 10, openSUSE Leap 16 and Arch. On each one it does this:

- adds the repository, installs the app, runs it, and gets a normal update;
- refuses lists with a different key, with no signature and with an old signature, a changed package, and (apt) lists that are too old;
- does not go back to an older version, and does not take a part of the system from us (not on Arch);
- accepts a key 1 that somebody copied, while it is good. This shows that the next lines are real tests;
- gets an update that the spare key signed, then new keys, then refuses the old key 1, and then moves to a new address;
- removes `n3xu5-repo` and finds none of its files in `/etc`. On Arch, the keys also go. On systems with rpm, the keys stay.

The sequence for a lost key is that of the runbook. It also tries what `publish.sh` and `check.sh` must refuse. The `packages` workflow runs it when these files change, and gets the
libraries of the app from each system. A small script stands for the app there. `build.sh` stops if the real app needs a library
that the package does not name.

**Not tested:** a computer with an ARM processor (its packages are made and signed), a real desktop on Fedora, openSUSE or Arch, and the
real address with HTTPS.

## 9. The next formats

The order is our estimate of how many people each one helps. Examine each one before it starts.

1. **winget** (Windows) and **Homebrew** (Mac). They do not need our server: they are lists on GitHub that point to our release. An
   entry there is public, so it needs a yes from Nova.
2. **Flatpak**, for Steam Deck and systems that do not change. It is also a folder of signed files, so it fits here as `/flatpak`.
   Webcraft makes a Flatpak now.
3. **F-Droid** (Android), for the keyboard, as `/fdroid`. It has its own kind of key.
4. **Nix**: a file in this repository, with no server.
5. **Alpine**: it needs a build for a different C library first.

Webcraft can use the same place. It needs its name in `n3xu5.pref` and `n3xu5.repo`, and its workflow in `publish.sh`.
