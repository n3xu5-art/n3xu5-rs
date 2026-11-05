# 0003: first replies from the Lemmy team (2026-11-05)

**State:** replies drafted, waiting for Nova's approval. Nothing posted.

## What dessalines said

- **lemmy-ui-leptos#320:** help is wanted; the main contributor is on hiatus and he's busy with 1.0,
  so reviews may be slow and pinging is fine. Dev chat: `#lemmydev:matrix.org`. Follow the existing
  components, and the Leptos and daisyUI docs.
- **On AI:** not a fan, and no "vibe/slop" code. Acceptable only if we know the frameworks and review
  and test everything, and it must not rewrite massive parts of the codebase inefficiently.
- **#321 (recursion limit) approved**, not merged yet. **lemmy-client-rs#96 approved**, "good find".
- **lemmy-client-rs#95 (`Clone`) questioned:** a new client should be made per server-side request,
  and sharing one across users could be dangerous.

## What it changes

- **#95:** he's right for how this UI works. The port already makes a client per request
  (`get_client_and_session`), and the pool cost was never measured. Withdraw it.
- **The port is 71 changed files.** It can't land as one PR under this rule. U1 (the 1.0 API) has to be
  split as small as it can go and agreed first, and each PR needs real human review.

## Draft: lemmy-ui-leptos#320

> Thanks, and no rush on reviews; good luck with 1.0.
>
> Understood on AI. I review and test everything before it goes up, and I'll keep to the existing
> components and read the Leptos and daisyUI docs for anything new. Small PRs, no rewrites.
>
> I'd start with the 1.0 API, since sign-up, posting and comments all depend on it. That change
> touches a lot of files because the types moved, so before opening anything: would you rather
> have it split by area, or is one mechanical PR for the renames easier to review?

## Draft: lemmy-client-rs#95

> You're right, thanks. The per-request client fits how this UI works, and I hadn't measured any
> real cost from it. Closing this one.
