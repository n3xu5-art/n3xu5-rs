# How to continue n3xu5 without AI

**Nova, 2026-12-30:** *"Documentation should always be sufficient for developers/operators to iterate without AI"*.

AI agents wrote most of this code. That must not make n3xu5 depend on them. With these guides, a person can build, change,
release and operate n3xu5 alone. You must know Rust, Git and a Linux terminal. You do not need to know n3xu5.

| You want to | Read |
|---|---|
| Build n3xu5, run it on your computer, test it, and merge a change | [`develop.md`](develop.md) |
| Know how the code is divided and why, and add a function | [`code.md`](code.md) |
| Set up a server, deploy, back up, restore, and repair the usual faults | [`operate.md`](operate.md) |
| Release the desktop app and the Linux packages, and sign the canary | [`release.md`](release.md) |

## What is not in this repository

These things are private. The operator has them, and no public document says where they are:

- the accounts: the server, the domain, the DNS, the backup storage, the mail services and GitHub
- the keys: SSH to the server, the backup key, the canary key, the two package keys
- the database and the configuration of the live server. A backup has both

To change and test the code, you need none of them. To operate `n3xu5.art`, you need all of them. To operate your own n3xu5,
make your own: [`operate.md`](operate.md) tells how.

The first n3xu5 was a JavaScript site. Some tests compare this server with it, in a folder with the name `reference/`. That
code is not public. Without the folder, `just check` does not run those tests and says so. This is not an error.

## The rule for documents

A pull request that changes how something works also changes its document. If a step in a guide fails, or if you must guess
something, the guide has an error. Correct it in your pull request, or open an issue.
