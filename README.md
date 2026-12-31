# n3xu5-rs

**Vibeware infra for the punk/DIY internet.** One server in Rust that you can run yourself, the parts that it is made of, and the
rules that keep it honest. Free forever.

> *"For now this is hobby vibeware made with drunken love."* (Nova)

"Vibeware" means that AI agents write most of the code, and that a person decides, reviews, and starts each deploy. The work is fast, and
many checks run on it. But read the code before you use it for something important.

## What n3xu5 is

n3xu5 is a home for hacker, punk and art people. An account has its own encryption keys. With it, you get encrypted mail, files, a
calendar, groups, projects, games and a site of your own. You can also sign in to other sites with it.

n3xu5 wants to be a **standards authority and staples provider**. It makes the plain, solid parts that all people need. It makes them in
public, with rules that a program can check.

- **If something does not exist, we make it and give it away.** We never own it and hide it.
- **Projects start here and then leave.** WebCraft makes web sites. Sneakernet sends sealed messages on sticks, paper, QR codes and radio. Both
  have their own repositories now.
- **If a free project does the job already, we connect to it.** Examples are Matrix, Lemmy, the ArtCraft apps and Caddy. We send our repairs
  to them.

We have three aims for later. The operator cannot read the data of members. No single computer or person can stop n3xu5. It works on each network,
from a USB stick to the internet. [`tasks/00-RESTACK.md`](tasks/00-RESTACK.md) tells why and how.

## Work on it

You do not need an AI and you do not need permission. [`docs/guide/`](docs/guide/README.md) has all that a person needs:

| You want to | Read |
|---|---|
| Build it, run it on your computer, test it, send a change | [`develop.md`](docs/guide/develop.md) |
| Know how the code is divided and why, and add a function | [`code.md`](docs/guide/code.md) |
| Set up a server, deploy, back up, restore, repair | [`operate.md`](docs/guide/operate.md) |
| Release the desktop app and the packages | [`release.md`](docs/guide/release.md) |

The short version, on Ubuntu 24.04 or Debian 13:

```bash
git clone https://github.com/n3xu5-art/n3xu5-rs && cd n3xu5-rs
sudo apt install -y build-essential pkg-config libssl-dev libwayland-dev libxkbcommon-dev git curl python3 nodejs rustup
cargo install --locked just cargo-nextest cargo-deny typos-cli
export PATH="$HOME/.cargo/bin:$PATH"
just check                                          # all checks
cargo run -p n3xu5-app --example playground         # a full n3xu5 on your computer, with test data
```

[`CONTRIBUTING.md`](CONTRIBUTING.md) has the rules for people, and [`AGENTS.md`](AGENTS.md) the rules for AI agents.

## What is live

`n3xu5.art` runs this code since 2026-11-06. It is one server on one computer. The newest list in [`docs/deploys/`](docs/deploys/) says
which version is live now.

- **Accounts** at `sso.n3xu5.art`: passwords, passkeys, codes from an app or by mail, recovery codes, and a test with a PGP key. All people can
  make an account. Other sites can use "Sign in with n3xu5" ([`docs/SSO.md`](docs/SSO.md)).
- **Keys:** your browser makes them, and nobody asks you to paste a private key. Your password or your recovery phrase opens them.
- **Mail:** it comes in through Cloudflare, where a small program of ours encrypts it. The server keeps it encrypted.
- **Other areas:** files, a calendar, groups, projects, pages and sites of members, ArtCraft's office apps, a forum, support, and the public
  finances. Claude can use the calendar if a member wants that.
- **Games:** board and card games, alone or with friends. You need no account and no JavaScript for them.
- **Sneakernet:** a guide at `/sneakernet`, and a place to leave sealed messages that n3xu5 cannot open.
- **Courses** at `/learn`: how n3xu5 works, your keys, how to build a site on it, and more.
- **Chat** is not in the site. It is on Matrix and IRC.
- **Safety of the data:** an encrypted backup each night, a restore that we tested, and a signed warrant canary.

The next changes are in [`docs/deploys/`](docs/deploys/), and the work after that is in [`tasks/QUEUE.md`](tasks/QUEUE.md).

## How the work goes

- **Agents write, people decide.** The strongest AI model reads each line of the code for encryption and sign-in.
- **The gate:** `just check`. We merge a pull request only when all checks of its last commit are green.
- **One deploy each week.** We merge on all days. A new version goes to the live server on Wednesday at about 01:00 US Eastern, and only when Nova says
  yes ([`docs/RUNBOOK-weekly-deploy.md`](docs/RUNBOOK-weekly-deploy.md)).
- **The weekly cycle** has three steps: make it, criticize it in writing, and let other people use it. Each step ends with evidence
  ([`docs/CYCLE.md`](docs/CYCLE.md)).
- **Rules that a program can check** are in `spec/`. A rule without a check has the name "convention" ([`spec/README.md`](spec/README.md)).
- **Work that only Nova can do** is in [`human/`](human/README.md).
- **All text is simple English** ([`docs/ENGLISH.md`](docs/ENGLISH.md)).

## Folders

| Folder | What is in it |
|---|---|
| `bins/` | The programs: the server `n3xu5d`, the operator's command `n3x`, the desktop app, `n3xu5-link` for Jellyfin, and `cycle` |
| `crates/` | The parts that they are made of. [`docs/guide/code.md`](docs/guide/code.md) has the list |
| `clients/web/` | "Sign in with n3xu5" for sites in JavaScript |
| `workers/` | `email-gate`, which receives mail at Cloudflare |
| `deploy/` | Backup, restore, deploy, and the alarms |
| `packaging/` | The downloads of the desktop app, and the package repository |
| `static/` | Fonts, scripts for the browser, courses, news, the office apps |
| `scenarios/` | Tests that send full requests to a server |
| `spec/` | Our rules in a form that a program can check |
| `docs/` | Guides, designs, deploy lists, records. [`docs/DOCS.md`](docs/DOCS.md) says which old documents are not in simple English yet |
| `tasks/` | Decisions, tasks and the queue |
| `human/` | The page with Nova's tasks |
| `upstream/` | What we sent to other projects |

## License

Free to copy, for each use, forever. Nobody can copy it and then own n3xu5 (Nova, 2026-12-14).

- **Code** (crates, bins, clients, workers, scripts, deploy, static/js): MIT OR Apache-2.0, as you choose. See
  [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE). The patent license of Apache-2.0 ends for a person who goes to court over the code.
- **Specifications and documents** (docs, upstream, tasks, static/learn): CC0 1.0, public domain. See [`LICENSE-CC0`](LICENSE-CC0). We publish them
  as prior art.
- **Files of other people keep their own licenses:** `static/vendor/openpgp.min.mjs` (OpenPGP.js, LGPL-3.0), the other files in
  `static/vendor/`, and the Obel Mono fonts in `static/fonts/` (SIL OFL 1.1, see `static/fonts/OFL.txt`).
- None of these licenses covers the name n3xu5 or a "n3xu5 validated" mark.

Until 2026-12-14, the license was GPL-3.0-or-later. Copies from before that day keep it.
