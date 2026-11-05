# 0001: two small lemmy-client-rs PRs (project: LemmyNet/lemmy-client-rs, shape: PRs)

**State:** posted 2026-11-04 after Nova's OK, from her fork N0V4P4X/lemmy-client-rs, both mergeable,
no review yet: L-C1 [#95](https://github.com/LemmyNet/lemmy-client-rs/pull/95), L-C2 [#96](https://github.com/LemmyNet/lemmy-client-rs/pull/96).
**Noticed:** 2026-11-04, while porting lemmy-ui-leptos to Lemmy 1.0 (`upstream/lemmy/0001`).

Their CI (`.woodpecker.yml`): taplo, nightly rustfmt, cargo-shear, clippy `-D warnings`, build,
test. Both pass all of it here.

---

## L-C1 — `derive-clone` (local commit `dea4985` in `DevOps/OSS/forks/lemmy-client-rs`)

`src/lemmy_client.rs` (+5 −0).

> **Derive `Clone` for `LemmyClient`**
>
> In 1.0 the client keeps the JWT in its own headers (`set_jwt`), which is nicer than passing it
> with every request. But a server that acts for many users (a front end like lemmy-ui-leptos)
> can't share one client then: setting one user's JWT would affect everyone's requests. Today it
> has to build a new client, and so a new connection pool, per request.
>
> With `Clone`, it can clone one shared client per request: the clone shares reqwest's
> connection pool (reqwest's `Client` is an `Arc` inside) and gets its own copy of the headers.
> The doc comment says so.
>
> *Written with help from an AI coding agent (Claude Code); I've reviewed and tested it.*

## L-C2 — `resolve-community-report-type` (uncommitted, worktree `DevOps/OSS/forks/wt/client-resolve-community-report`)

`src/endpoints/community.rs` (+2 −2). Drafted by OpenCode from a written spec; reviewed and
re-checked here.

> **`resolve_community_report` takes `ResolveCommunityReport`**
>
> `resolve_community_report` (PUT `community/report/resolve`) takes `CreateCommunityReport`,
> so there's no way to say which report to resolve or whether to resolve it. It should take
> `ResolveCommunityReport` (`report_id`, `resolved`, `conclusion`), like `resolve_post_report`
> and `resolve_comment_report`.
>
> This is a breaking change for anyone calling it, but the current signature can't produce a
> valid request, so nobody can be relying on it working.
>
> *Written with help from AI coding agents (OpenCode and Claude Code); I've reviewed and tested it.*

## Log
- 2026-11-04: L-C1 committed locally earlier; L-C2 built by OpenCode, verified (their full CI
  set, tests 3/3); texts drafted for Nova.
- 2026-11-04: Nova approved; pushed to her fork, opened #95 and #96 (L-C1 re-authored with GitHub's noreply address first).
