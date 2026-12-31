# Releases, packages, texts and the canary

The server gets a new version by a deploy: see [`operate.md`](operate.md). This page is for all other things that n3xu5 publishes. Only a
person can do the last step of each one.

## 1. The desktop app

GitHub builds the app for Linux, macOS and Windows. A new version of the app needs no deploy. But the app of today must work with
the live server: if the app needs a new address of the server, deploy the server first.

1. Make sure that `main` has green checks.
2. Read `packaging/desktop/NOTES.md`. It is the text that people see at the download. Correct it in a pull request.
3. On GitHub, open **Actions**, select **desktop**, and press **Run workflow**. Select `main` and tick the box for the draft release. In a
   terminal, this is the same:

   ```sh
   gh workflow run desktop.yml --ref main -f draft=true
   ```

4. Wait until the run is green. It builds each download, and opens each one on a computer that did not build it. The pictures of the
   open app are at the end of the run: look at them.
5. Open **Releases**. The draft has the name `desktop-<date>`, with the date in UTC. Download the file for your computer and try it.
6. Press **Publish release**.

One day can have only one release, because the date is the version. To correct a bad release, wait for the next day in UTC and make a
new one. Do not delete a release that people already use.

To build the app only for yourself: `packaging/desktop/linux.sh 0.0.1` on Ubuntu 22.04 or 24.04, with the package `desktop-file-utils`. The files
are in `dist/`.

## 2. The packages for apt, dnf, zypper and pacman

[`../RUNBOOK-packages.md`](../RUNBOOK-packages.md) has the steps. It needs the computer that has key 1, and its password. After each
release of the app:

```sh
packaging/repo/publish.sh desktop-<date>
```

If there is no release for 180 days, `apt update` shows an error to each person. To prevent it, run
`packaging/repo/publish.sh --again` before that day.

## 3. Text on the live site

These are on the live site after the next deploy that follows the merge:

| Text | Where | Rule |
|---|---|---|
| News | `static/news/`, one Markdown file for each post | Nova says yes to the words before the merge. Its README has the form of the file |
| Courses | `static/learn/<name>/` | `static/learn/COURSES.json` lists them |
| Terms and privacy | `crates/web/static-pages/` | Nova says yes to the exact words first. Change the date too. It is in four places: both pages, `spec/pages/terms.json` and `home.html` |
| The office apps | `static/office/MANIFEST.json` | `scripts/fetch-office.sh <app> <version>` gets a new version and checks its hash |

## 4. The warrant canary

The canary is a text with a signature. It makes four statements, for example that there was no secret order. If the operator cannot say so
any more, they do not sign, and the text becomes too old. So a late canary means something, and you must be on time.

These steps are for `n3xu5.art`. For a different server, read the first lines of `scripts/canary-sign.sh`: the first canary needs three
lines in `config.toml` and the option `--first-time`.

Only the person who has the canary key can sign. The key is never on the server.

1. Get the newest `main`.
2. Read the text in `scripts/canary-sign.sh`. Sign only if each sentence is true today.
3. Run the script with the fingerprint of the key. It asks for the password in the terminal:

   ```sh
   scripts/canary-sign.sh <the fingerprint of the canary key>
   ```

   The last line must say `UPLOADED`.

4. Open `/canary` on the site. It must say "Current".

It is due again after 30 days. A workflow on GitHub gets the new canary each day and puts it on the branch `canaries`. Before the next
deploy, open a pull request from `canaries` to `main` ([`../../static/canary/README.md`](../../static/canary/README.md)).

## 5. The mail Worker

`workers/email-gate` runs at Cloudflare, and not on our server. Its [README](../../workers/email-gate/README.md) has the two commands
that deploy it. After the deploy, send a message with a file from an outside address, and look if it arrives.

## 6. After each release

Write what you did, on the same day:

- a deploy: in `docs/TEST-DEPLOY.md`, and in the line "Live now" of the next list in `docs/deploys/`
- a change that people see: in the release notes, in `docs/deploys/<date>-release-notes.md`
- a decision: in `tasks/00-RESTACK.md` §7, with its reason
