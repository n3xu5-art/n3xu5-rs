# Work for other projects

n3xu5 connects free projects, and does not build them again (D-24). If we use a project and find something that is missing or broken, we repair it **in that project**, by its rules. We do not keep our own copy of anything that they would take (PLAN-2026-11 §0.2).

This folder has the steps and the record. It is for a person who works with an AI agent, and cares more about the result than about the tools. The steps also work without an agent. **People who contribute to n3xu5 use the same steps in the other direction** (see `CONTRIBUTING.md`).

## The steps

1. **Notice it.** Something in the app of another project causes a problem when you use it on n3xu5. Write it down immediately, in `upstream/<project>/NNNN-short-name.md`, with the template below. Write what occurred, how to see it, and what we think is the
   repair. Give evidence, and not opinions.
2. **Find out if they want it.** First read the rules of the project. For ArtCraft, these are `craft-contrib` RFC-0000, and `AGENTS.md` or `CLAUDE.md` of each app. Look in their issues and RFCs: perhaps they know it, plan it or refused it. Then choose the shape:
   - **an issue,** if they must decide how to do it
   - **a pull request,** if it is small and clearly in their direction
   - **an RFC,** if it changes more than one app, or behaviour that the apps share (a rule of ArtCraft).
3. **Build it in their project.** Make a clone in `DevOps/OSS/forks/<project>/` with two remotes: `upstream` is theirs, and `origin` is the fork of Nova. Obey their `AGENTS.md` exactly: their gate (`cargo xtask ci` for the Craft apps), the style of their
   commits (a task id), and their limits. For example, they permit no change of CI in a pull request that adds a feature, only clean-room assets, and no panics. Never put our own conventions into their repository.
4. **Prove it.** Their gate passes. If n3xu5 needs the change, also show that it works in n3xu5 (the office host, or a test). Write this in the file of the entry.
5. **Nova reviews it and posts it.** Everything goes out with Nova's account. So Nova reads the final text and the diff, and posts it. Nova can also tell the agent to post it, with a clear yes for each post. If an AI agent helped, say so plainly, in the way
   that the project asks. Credit follows their rules. For ArtCraft, this is `contributors/people.toml`: only Nova's own entry, and only if Nova wants it.
6. **Stay with it.** Answer a review on the same day if you can. Write the link and each change of its state in the file. When they merge it, increase the version that we use (`fetch-office.sh`), and remove our own workaround.
7. **Say thanks in public.** Work that they merged goes on the page of partners, with a link (UPSTREAM.md §5). Their work saved us months, so our work must help them too.

## The template

```
# NNNN: <short name>  (project: <repo>, shape: issue | PR | RFC)

**State:** noticed | drafted | posted <link> | in review | merged <version> | declined (why)
**Noticed:** <date>, while <doing what> on n3xu5.

## What happens
## How to see it
## What we propose
## Fits their rules because
## Proof (their gate; n3xu5 check)
## Log (dated, one line per change)
```

## Open entries

| # | Project | What | Shape | State |
|---|---|---|---|---|
| [artcraft/0001](artcraft/0001-cross-origin-host-bridge.md) | craft-contrib (WordCraft, GridCraft, PdfCraft, DeckCraft) | the host bridge talks to a parent on another origin | RFC | drafted |
| [artcraft/0002](artcraft/0002-deckcraft-host-bridge.md) | deckcraft | a host bridge like its siblings' | PR | closed: done upstream (v0.17+) |
| [artcraft/0003](artcraft/0003-gridcraft-ods.md) | gridcraft | LibreOffice Calc files: PR #1575 tested with our own CC0 fixtures (public gist); two bugs found | test report, then fixtures PR | comment drafted |
| [artcraft/0004](artcraft/0004-webcraft.md) | artcraft (app requests #2220, #2133) | a visual web design app built on FigCraft's crates, offered as a candidate app | comment, then candidate app | posted on #2220 and #2133; one positive community reply (11-18); waiting for maintainers |
| [lemmy/0001](lemmy/0001-no-js-front-end.md) | lemmy-ui-leptos | finish it for use without JavaScript (1.0 API, posting, OIDC, moderation) | issue, then PRs | posted ([#320](https://github.com/LemmyNet/lemmy-ui-leptos/issues/320)); all four steps built locally, 95 no-JS checks pass |
| [lemmy/MAP](lemmy/MAP.md) | lemmy-ui-leptos, lemmy-client-rs, Lemmy, leptos-fluent, n3xu5 | everything found along the way: the PR stack, small PRs, issues, n3xu5 tasks | map | first batch posted; stack and issues to go |
| [lemmy/0002](lemmy/0002-small-prs.md) | lemmy-ui-leptos | five small PRs: eruda debug-only, session key from config, recursion limit, Tailwind docs, warnings | PRs | posted ([#321](https://github.com/LemmyNet/lemmy-ui-leptos/pull/321)–[#325](https://github.com/LemmyNet/lemmy-ui-leptos/pull/325)) |
| [lemmy-client-rs/0001](lemmy-client-rs/0001-two-small-prs.md) | lemmy-client-rs | `derive(Clone)`; `resolve_community_report` request type | PRs | posted ([#95](https://github.com/LemmyNet/lemmy-client-rs/pull/95), [#96](https://github.com/LemmyNet/lemmy-client-rs/pull/96)) |
| [jellyfin/0001](jellyfin/0001-lockout-help.md) | jellyfin-web | the lockout help promises administrators five tries; it's three | issue, **in Nova's own words** ([why](jellyfin/README.md)) | noticed |
