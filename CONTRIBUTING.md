# Contributing to n3xu5

People and AI agents are both welcome here, under the same rules. You do not need an AI to work on n3xu5:
[`docs/guide/`](docs/guide/README.md) has all that a person needs. Start with [`develop.md`](docs/guide/develop.md), which tells how to
set up a computer, build, test and send a change.

## First: is it a job for a different project?

n3xu5 mostly connects free projects: Matrix, ArtCraft's office apps, LibreOffice, Krita, Caddy and others
([`docs/design/UPSTREAM.md`](docs/design/UPSTREAM.md)). If your change repairs something in one of them, **send it to that project first**.
Then tell us, so that we can take their new version. If you want to build something new, look at that list for a project that does it
already.

We use the same steps for other projects as we ask from you. They are in [`upstream/README.md`](upstream/README.md).

## A small change: open a pull request

A small change is a repair, a text, a test, or a function that is not there yet (`docs/design/PARITY.md` has a list). Say in the
pull request:

- what it changes and why, in some sentences
- how you checked it: `just check` passes
- for a page: a picture of it at the width of a phone, and one at the width of a desktop
- if an AI helped you

## A large change: write a proposal first

A change is large if one of these is true:

- it is a new area of n3xu5, or it changes many crates
- it changes how data is kept, or how it is encrypted
- it changes what the operator can see

Write a short page in `docs/design/`: the problem, the design, what it costs, and what other projects do. People have **three days** or
more to answer. A second maintainer must say yes before the code comes in.

## A change also changes its document

Nova, 2026-12-30: *"Documentation should always be sufficient for developers/operators to iterate without AI"*.

- If your pull request changes how something works, it also changes the document that describes it.
- If you make a decision, write the reason: in the document, or in `tasks/00-RESTACK.md` §7 if it is large.
- Write simple English. [`docs/ENGLISH.md`](docs/ENGLISH.md) has the rules, and a check gives warnings.
- If a guide was wrong, or you had to guess, correct the guide too. That is a good first contribution.

## If you work with an AI agent

Agents obey [`AGENTS.md`](AGENTS.md). It has the same rules, written for a reader that knows nothing about n3xu5.

- **You are responsible for its change.** Say in the pull request who the responsible person is: your GitHub name is enough. Read what the
  agent wrote before you send it.
- **Show evidence.** A report that says "done" is not evidence. Show the commands and their output. We run them again.

## What we do not merge

- A change that lets the operator read data of members that it could not read before. If there is a good reason, write a proposal
  that says so in its title.
- A new library that is not in the root `Cargo.toml`, without a reason. Say which one you need, and why.
- Tracking, statistics about visitors, or requests to other companies from the pages of members.
- Keys, passwords, tokens, or data of a person, in code, logs, tests or the pull request.
- Text that speaks badly of a different project. A comparison says what each one does, and is fair.

## License

Code is MIT OR Apache-2.0. Specifications and documents are CC0 1.0. The README has the details. When you contribute, you
give your work under the license of the part that you change. You keep your copyright, and you sign nothing.

## Security problems

Don't open a public issue. Mail the maintainers (address to be published with the repo) and,
if you can, encrypt to the key at the co-op's WKD.
