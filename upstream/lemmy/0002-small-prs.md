# 0002: five small lemmy-ui-leptos PRs (project: LemmyNet/lemmy-ui-leptos, shape: PRs)

**State:** posted 2026-11-04 after Nova's OK, from her fork N0V4P4X/lemmy-ui-leptos, all mergeable,
no review yet: S1 [#323](https://github.com/LemmyNet/lemmy-ui-leptos/pull/323), S2 [#322](https://github.com/LemmyNet/lemmy-ui-leptos/pull/322), S3 [#321](https://github.com/LemmyNet/lemmy-ui-leptos/pull/321), S4 [#324](https://github.com/LemmyNet/lemmy-ui-leptos/pull/324),
S5 [#325](https://github.com/LemmyNet/lemmy-ui-leptos/pull/325). Commits use GitHub's noreply address, so no local address went public.
**Noticed:** 2026-11-04, while porting to Lemmy 1.0 ([0001](0001-no-js-front-end.md)).

They're independent, except that **S2's tests need S3** to build on current rustc (say so in S2).
The disclosure line in each is our rule (upstream/README.md step 5); LemmyNet has no written
policy on AI-assisted contributions that I could find.

---

## S1 — `s1-eruda-debug-only`: Load the eruda debug console in debug builds only

`src/main.rs` (1 file, +7 −3).

> **Load the eruda debug console in debug builds only**
>
> Every page currently includes `<script src="//cdn.jsdelivr.net/npm/eruda">` and
> `eruda.init()`, in release builds too. That means every visitor to an instance loads unpinned
> third-party code, and every visitor's address goes to the CDN.
>
> This keeps eruda for development (`cfg!(debug_assertions)`), where it's useful on devices
> without a console, and leaves it out of release builds.
>
> Checked: a release build's pages no longer mention eruda (debug builds are unchanged by the
> condition, but I didn't run one with this patch).
>
> *Written with help from an AI coding agent (Claude Code); I've reviewed and tested it.*

## S2 — `s2-session-key-from-config`: Read the session key from configuration

`src/cookie_middleware.rs`, `src/main.rs`, `CONTRIBUTING.md` (3 files, +78 −18).

> **Read the session key from `LEMMY_UI_SESSION_KEY`**
>
> The session cookie is encrypted with `Key::from(&[0; 64])` (there's a TODO about it). The
> cookie holds the user's Lemmy JWT, so with a key everyone knows, anyone who gets hold of a
> session cookie can read the JWT out of it.
>
> This reads the key from `LEMMY_UI_SESSION_KEY` (at least 64 bytes, e.g.
> `openssl rand -base64 64`). A **release build refuses to start** without one, with a message
> saying what to set; a **debug build** keeps the fixed key and prints a warning, so
> development doesn't change. The key is checked once in `main`, before binding, rather than in
> each worker. CONTRIBUTING.md mentions it next to the other variables.
>
> No new dependencies: the variable is used as raw bytes.
>
> Note: the new unit test needs #S3 (or any build fix for the recursion-limit error) to compile
> on current rustc.
>
> Checked: unit test for too-short, set, and unset (debug); a release build exits with the
> message when the variable is missing and starts when it's set.
>
> *Written with help from an AI coding agent (Claude Code); I've reviewed and tested it.*

## S3 — `s3-recursion-limit`: Fix "queries overflow the depth limit" on current rustc

`src/lib.rs` (1 file, +2).

> **Raise the recursion limit so full builds work on current rustc**
>
> On rustc 1.99, `cargo build --features ssr` on `main` fails while computing the layout of
> the view types: "queries overflow the depth limit!" (`cargo check` still passes, so CI
> doesn't see it). `#![recursion_limit = "256"]` in `lib.rs`, as the compiler suggests, fixes it.
>
> Checked: `main` fails to build; `main` plus this builds.
>
> *Written with help from an AI coding agent (Claude Code); I've reviewed and tested it.*

## S4 — `s4-contributing-tailwind`: CONTRIBUTING.md names Tailwind v3, the project uses v4

`CONTRIBUTING.md` (1 line).

> **CONTRIBUTING: use the Tailwind version the project uses**
>
> CONTRIBUTING.md says `export LEPTOS_TAILWIND_VERSION=v3.4.1`, but `package.json` has
> `tailwindcss ^4.0.14` and the styles use v4 syntax. This changes the example to `v4.0.14`.
>
> *Written with help from an AI coding agent (Claude Code); I've reviewed it.*

## S5 — `s5-unused-imports`: Fix the compiler warnings

14 files under `src/` (+30 −51). Drafted by OpenCode from a written spec; reviewed and
re-checked here.

> **Fix the unused-import warnings on both targets**
>
> `cargo clippy --features ssr -- -D warnings` fails on unused re-exports in
> `serverfns/communities.rs`, and the hydrate build has 18 warnings, mostly imports that only
> the server functions use. This moves those imports into the `#[server]` function bodies (or
> behind `#[cfg(feature = "ssr")]`), gates two server-only constants, and removes the unused
> re-exports. No behaviour changes.
>
> Checked: no warnings from `src/` on either target; clippy with `-D warnings` clean; tests pass;
> rustfmt and leptosfmt clean; cargo-shear clean.
>
> *Written with help from AI coding agents (OpenCode and Claude Code); I've reviewed and tested it.*

## Log
- 2026-11-04: all five built and checked; texts drafted for Nova.
- 2026-11-04: S1, S2 and S3 together in a real release build: no key or a short key exits 1 with
  a clear message; a good key starts, and pages carry no eruda.
- 2026-11-04: Nova approved; committed, pushed to her fork, opened #321–#325. S2's text links #321.
