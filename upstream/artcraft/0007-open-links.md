Checked 2026-12-02 against CHECK-2026-12-02.md: facts hold; citation fixed (app-agents rule 9, not RFC-0000), launcher sentence dropped, wordcraft#2060 and #4877 and figcraft#960 added; made an issue first, not an RFC.
Not posted. Post as a human, who is accountable for it. Check wordcraft#2060 for new comments first.

**Destination: issue in storytold/craft-libs (plain issue, no template). An RFC PR in storytold/craft-contrib would follow only if people are for it.**

**Title:** Proposal: a shared `<app>://open` link so a browser can hand a file to the desktop app

A person who has a Craft app installed can only open a file kept by a web host by downloading it and double-clicking it. The host can't start the installed app with a pointer to the file, because no common link scheme exists across the apps. I run a small co-op (n3xu5) that hosts the apps' web builds, and we would use such a link from our files page. Before writing an RFC I'd like to know whether anyone is for this.

**Prior art.** FigCraft already registers a scheme for invite links. `crates/collab-net/src/links.rs` in storytold/figcraft implements the engine's `LinkRegistrar`. On Windows it writes a per-user key under `HKEY_CURRENT_USER\Software\Classes\figcraft`, so no administrator rights are needed. On macOS and Linux the scheme is declared in the package (`CFBundleURLTypes`, `x-scheme-handler/figcraft` in the desktop entry), so nothing is registered at run time. I also saw figcraft#960, which says a `figcraft://join?...` link on macOS activates the app but never joins, so that needs a look before it is used as the pattern.

**Related.** wordcraft#2060 asks for a WordCraft URL scheme so a document management system can start the desktop app on a WebDAV URL (wordcraft#4877 is the desktop WebDAV part). That is the same need, "a web host starts the installed app on a remote file", with an app-specific link shape. A shared link should be able to cover it, and I'd like its author's view.

**What I'd propose.**
1. Move the registrar into `craft-libs` so any app can declare its scheme the way FigCraft does. This follows `app-agents.md` rule 9 (reusable protocols and parsers live in craft-libs). It would be its own behaviour-preserving PR, separate from any new link.
2. Agree what an `open` link may carry: a provider (an origin) and a document id, as query parameters. For example `gridcraft://open?provider=https%3A%2F%2Fdrive.example&doc=<id>`.
3. A link never carries a credential, a key or file bytes. The app resolves the link through `craft-cloud` (RFC-0024) with the account the person already set up (RFC-0025), and asks before it contacts an origin it hasn't seen.
4. A browser can't tell whether a scheme handler exists. The host page fires the link and, if the tab is still focused shortly after, shows "Didn't open? Get the app". Hosts do this themselves; nothing is needed from the apps.

**Scope.** Parsing and validating an `open` link, and per-platform registration. Which providers an app can resolve is up to its `craft-cloud` adapters. For a provider that encrypts end to end, the link only names the file; opening it needs an adapter that decrypts on the machine, which would be a separate proposal. A link that carries no secret has the same exposure as a link to the file's page.

**Tests I'd expect:** malformed, oversized and unknown-origin links refused; a registrar test per platform, as FigCraft has.

**Questions.**
- Is a shared link wanted, or should each app keep its own scheme?
- Does it belong in `craft-libs`, and does it need an RFC?
- Can it cover wordcraft#2060?

(An AI agent helped me draft this.)
