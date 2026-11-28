# 0007: `<app>://open` links, so a browser can hand a file to the desktop app  (project: storytold/craft-libs, shape: RFC first, then a shared crate)

**State:** drafted (2026-11-27, CONNECTORS.md §2 Stage 1); not posted.
**Noticed:** 2026-11-26, while planning an "Open in desktop app" choice for files that live on a host's drive.

## What happens
A member who has a Craft app installed can only open a file kept by a web host by downloading it and double-clicking it. The host can't start the installed app with a pointer to the file, because no common link scheme exists across the apps.

## Prior art
FigCraft already registers a scheme for invite links. `crates/collab-net/src/links.rs` in storytold/figcraft implements the engine's `LinkRegistrar`: on Windows a per-user key under `HKEY_CURRENT_USER\Software\Classes\figcraft` (no administrator rights), and on macOS and Linux the scheme is declared in the package (`CFBundleURLTypes`, `x-scheme-handler/figcraft` in the desktop entry) so nothing is registered at run time. (Read with `gh api`, 2026-11-27.) CONNECTORS.md also says the Craft launcher deep-links *(not verified)*.

## What we propose (the RFC text)
**Title:** A shared `<app>://open` link and its registrar

**Proposal.**
1. Move the registrar into `craft-libs` so any app can declare its scheme the way FigCraft does.
2. Agree what an `open` link may carry: a provider (an origin) and a document id, as query parameters. Example shape: `gridcraft://open?provider=https%3A%2F%2Fdrive.example&doc=<id>`.
3. **A link never carries a credential, a key or file bytes.** The app resolves the link through `craft-cloud` (RFC-0024) with the account the person already set up (RFC-0025), and asks before it contacts an origin it hasn't seen.
4. A browser can't tell whether a scheme handler exists. The page fires the link and, if the tab is still focused shortly after, shows "Didn't open? Get the app". Hosts do this themselves; nothing is needed from the apps.

**Scope.** Parsing and validating an `open` link, and the per-platform registration. Which providers an app can resolve is up to its `craft-cloud` adapters. For a provider that encrypts end to end, the link only names the file; opening it needs an adapter that decrypts on the machine, which is a separate proposal.

**Prior use.** n3xu5 would use the links from its files page, ahead of its current download-and-upload route.

## Fits their rules because
It reuses FigCraft's existing pattern, adds no network code of its own, and puts the shared logic in `craft-libs` as RFC-0000 and RFC-0024 ask. A link that carries no secret has the same exposure as a link to the file's page.

## Proof (their gate; n3xu5 check)
To do, after acceptance: tests for link parsing (malformed, oversized and unknown-origin links refused); a registrar test per platform as FigCraft's has; on n3xu5, a link from the files page opens a file in an installed app.

## Log
- 2026-11-27: drafted from CONNECTORS.md §2.
