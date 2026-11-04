# 0001: finish lemmy-ui-leptos for use without JavaScript  (project: LemmyNet/lemmy-ui-leptos, shape: issue first, then PRs)

**State:** noticed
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

## Fits their rules because
It's their stated objective ("SSR only ... must be able to read and interact with all core
features"). Read their CONTRIBUTING.md before the first PR.

## Proof (their gate; n3xu5 check)
To do: their tests (Playwright) and a Tor Browser Safest pass for each feature.

## Log
- 2026-11-04: noticed and written up; nothing posted.
