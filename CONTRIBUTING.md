# Contributing to n3xu5

People and AI agents are both welcome here, under the same rules. This follows ArtCraft's
approach (`storytold/craft-contrib`): open to anyone, small changes as ordinary pull requests,
bigger ones as a short written proposal first.

> **Status (2026-12-23):** the repository is public on GitHub at `n3xu5-art/n3xu5-rs` (Nova's
> choice, 2026-12-14). Contributions come as GitHub pull requests there, and CI runs on them.
> (Was, 2026-10-30: still private, on the co-op's own Gitea, with this file written ahead of
> opening it.)

## Before anything: upstream first

n3xu5 mostly **bridges** free projects (Matrix, ArtCraft's office apps, LibreOffice, Krita,
Caddy…) instead of building its own (`docs/design/UPSTREAM.md`). If your change would fix
something in one of those projects, **send it to them first**, then tell us so we can pick up
their release. If you're about to build something new, check that list for a project that
already does it.

## The same path we use upstream

We contribute to other projects with the steps in [`upstream/README.md`](upstream/README.md):
notice, check it's wanted, build it by their rules, prove it, a human reviews and posts, carry it
through. Contributing here works the same way, pointed at us: write down what got in your way
(an issue, or a note in your pull request), check `tasks/PLAN-2026-11.md` and the design notes for
whether it's planned, follow `AGENTS.md`, prove it with `just check`, and say if an AI helped.
Working with an agent and new to all this is fine: that's who these steps are written for.

## Small changes: open a pull request

Bug fixes, docs, tests, a missing feature from `docs/design/PARITY.md`. Include:
- what it changes and why, in a few sentences;
- how you checked it: **`just check` passes** (fmt, clippy, tests, cargo-deny, typos, the
  wasm build), plus the scenarios for any route you touched (`scenarios/`, run on both
  servers);
- for UI changes, a screenshot at phone width and at desktop width.

## Bigger changes: a proposal first

New areas, changes to the data model, crypto, anything touching several crates, or anything
that changes what the operator can see. Write a short proposal in `docs/design/` (the existing
files there are the format): the problem, the design, what it costs, and what you looked at
upstream. It gets at least **three days** of comment, and a second maintainer approves it
before code lands.

## Agents

Agents follow **`AGENTS.md`**, which is the same rulebook human contributors get, written for a
model reading it cold. In short:
- **Name the human responsible** in the pull request. An agent's change is that person's change.
- **Don't add dependencies** that aren't pinned in the workspace `Cargo.toml`; say which one
  you need and why.
- **A report isn't evidence.** Show the commands you ran and their output. Maintainers re-run
  them.
- Never put keys, passwords, tokens or anyone's decrypted data in code, logs, tests or the PR.

## What we won't merge

- Anything that lets the operator read member data it couldn't read before, without a
  proposal that says so in its title.
- Tracking, analytics or third-party requests from member-facing pages.
- Code that disparages another project. Comparisons say what each one does, fairly.

## Licence

Code is MIT OR Apache-2.0; specifications and documentation are CC0 1.0 (see the README's
License section, D-13). By contributing you agree your work is released under the licence of the
part you change. No CLA: you keep your copyright.

## Security problems

Don't open a public issue. Mail the maintainers (address to be published with the repo) and,
if you can, encrypt to the key at the co-op's WKD.
