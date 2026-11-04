# 0001: finish lemmy-ui-leptos for use without JavaScript  (project: LemmyNet/lemmy-ui-leptos, shape: issue first, then PRs)

**State:** posted https://github.com/LemmyNet/lemmy-ui-leptos/issues/320 (2026-11-04)
**Noticed:** 2026-11-04, choosing n3xu5's forum (D-30, `docs/design/FORUM-SPIKE-LEMMY.md`).

## What happens
Lemmy's default front end is read-only without JavaScript. lemmy-ui-leptos aims to work fully
without JS or WASM, but is early: no sign-up, posting, replying, moderation or OIDC, and it
targets Lemmy's 0.19 API.

## How to see it
Run lemmy-ui with JS disabled: "Javascript is disabled. Actions will not work." Read
lemmy-ui-leptos's `src/serverfns/` for what exists.

## What we propose
Open an issue (or join their chat) offering to work on, in their order: the 1.0 API port;
sign-up, posts and replies as `ActionForm`s; OIDC sign-in from a plain link with server-side
PKCE; moderation pages; IP logging off by default. Ask what they want first and what they'd
rather keep for themselves.

## The message (posted as issue #320 by N0V4P4X, 2026-11-04)

Where: a new issue on LemmyNet/lemmy-ui-leptos. Checked 2026-11-04: their CONTRIBUTING.md has no
rule on AI-assisted work, and nothing in Lemmy's repositories does either; we say so anyway.
Related: #302 (dessalines: move `main` to the newer API, keep `release/v0.19`), #85 (post page
and listings).

> **Title:** Offering help: features that work without JavaScript, starting with the 1.0 API
>
> Hi! I run a small community project (n3xu5, a co-op of hosted services) and we'd like
> lemmy-ui-leptos to be the front end for our forum. A big part of our audience uses Tor
> Browser at its "Safest" level, where JavaScript and WebAssembly are off, so the README's goal
> that SSR alone should let people "read and interact with all core features" is exactly what
> we need. In a test, lemmy-ui on 1.0.0-beta.3 was read-only without JavaScript, so we'd rather
> help finish this than build something separate.
>
> We'd like to contribute, in whatever order suits you:
>
> 1. **The API move from #302:** `main` on the 1.0 API, with a `release/v0.19` branch for the
>    current code.
> 2. **Sign-up, new posts and replies** as `ActionForm`s, so they work with SSR alone and get
>    enhanced when JS is available, like login and voting already do.
> 3. **OAuth/OIDC sign-in** (Lemmy 1.0's providers) starting from a plain link, with PKCE done on
>    the server, so it also works without JS.
> 4. **Moderation pages:** the report queue, removals, bans and the modlog.
>
> Each would come as a PR following CONTRIBUTING.md and `format.sh`, with tests, and checked
> in a browser with JavaScript off.
>
> A few questions before we start:
> - Which of these would you want first, and are any already in progress, or ones you'd rather
>   do yourselves?
> - Is there a design or component convention you'd like new pages to follow, beyond what's in
>   the repo?
> - Is there a chat room where you'd rather discuss this than in issues?
>
> One disclosure: I work with an AI coding agent. I read and test everything before it's
> submitted, PRs will say where the agent helped, and I'm the one answerable for them.
>
> Thanks for the project, and for writing the no-JS goal down in the README.

## Fits their rules because
It's their stated objective ("SSR only ... must be able to read and interact with all core
features"). Read their CONTRIBUTING.md before the first PR.

## Proof (their gate; n3xu5 check)
To do: their tests (Playwright) and a Tor Browser Safest pass for each feature.

## Log
- 2026-11-04: noticed and written up.
- 2026-11-04: first message drafted for Nova's review.
- 2026-11-04: Nova approved; posted as LemmyNet/lemmy-ui-leptos#320.
