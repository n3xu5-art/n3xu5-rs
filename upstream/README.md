# Contributing upstream (PLAN-2026-11 §0.2)

n3xu5 bridges free projects instead of rebuilding them (D-24). When using one shows us something
missing or broken, we fix it **in that project**, by its rules, and carry nothing of our own that
they'd take. This folder is the pipeline and its record. It's written for a vibe coder: a
person working with an AI agent, who cares about the result more than the mechanics. **The same
steps, pointed the other way, are how people contribute to n3xu5** (see `CONTRIBUTING.md`).

## The steps

1. **Notice.** Something in a partner's app gets in the way while using it on n3xu5. Write it
   down at once as `upstream/<project>/NNNN-short-name.md` (template below): what happened, how
   to see it, what we think would fix it. Evidence over opinion.
2. **Check it's theirs to want.** Read the project's own rules first (ArtCraft:
   `craft-contrib` RFC-0000, each app's `AGENTS.md`/`CLAUDE.md`). Search their issues and RFCs:
   maybe it's known, planned or refused. Decide the shape:
   - **an issue** when they should decide how;
   - **a pull request** when it's small and clearly in their direction;
   - **an RFC** when it touches several apps or changes shared behaviour (ArtCraft's rule).
3. **Build it where it belongs.** A clone under `DevOps/OSS/forks/<project>/` with two remotes,
   `upstream` (theirs) and `origin` (Nova's fork). Follow their `AGENTS.md` to the letter: their
   gate (`cargo xtask ci` for the craft apps), their commit style (a task id), their limits (no
   CI changes in a feature PR, clean-room assets, no panics). Never commit our own conventions
   into their repo.
4. **Prove it.** Their gate passes. For anything n3xu5 needs, also show it working in n3xu5
   (the office host, a test) and say so in the write-up.
5. **Nova reviews and posts.** Everything goes out under Nova's account, so she reads the final
   text and diff and posts it herself (or tells the agent to, explicitly, per post). Say plainly
   that an AI agent helped, the way the project asks; credit follows their rules (ArtCraft:
   `contributors/people.toml`, only her own entry, only if she opts in).
6. **Carry it through.** Answer review the same day if possible. Record the link and every
   state change in the write-up. When it merges, bump our pinned version (`fetch-office.sh`) and
   drop any local workaround.
7. **Say thanks, in public.** Merged work goes into the partners page (UPSTREAM.md §5) with a
   link. Their work saved us months; ours should show up for them.

## Write-up template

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
