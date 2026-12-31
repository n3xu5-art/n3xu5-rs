# All documents, and what we do with each one

Nova wants all documents in simple English ([`ENGLISH.md`](ENGLISH.md)). There are too many for one week. This list has
one decision for each document, and puts the documents that most people read first. WebCraft has a list of its own, in
its `docs/DOCS.md`.

When you finish a document, write the date in its "State" cell in the same pull request. If you add a document, write it in
simple English. It then needs no line here.

**How to do one.** Read the old text and find its facts. Check each fact against the code. Write the new text, then
run the check on the full file. A second reader compares the meaning of old and new before the merge.

| Decision | Meaning | Documents | Words on 2026-12-30 |
|---|---|---|---|
| Rewrite | The same facts in simple English | 44 | 84,247 |
| Shorten | Remove what is not true or not necessary, then rewrite | 36 | 92,498 |
| Nova says yes first | Nothing changes before Nova says yes to the exact words | 1 | 543 |
| Already simple | Only small corrections | 16 | 49,157 |
| Record | It tells what occurred. It does not change | 32 | 92,248 |
| Not our text | Another project, a program or a test needs it as it is | 37 | 36,274 |

## Group 1: for users and new helpers

| Document | Words | Decision | Note | State |
|---|---|---|---|---|
| `CONTRIBUTING.md` | 600 | rewrite | "Security problems" waits for #94, which changes it | 2026-12-31 |
| `README.md` | 1,312 | rewrite | also the facts: the live version, the new parts | 2026-12-31 |
| `bins/n3xu5-link/README.md` | 277 | rewrite | after #196 and #208, which change it | 2026-12-31 |
| `clients/web/PORTING.md` | 687 | rewrite | for people who build sites | 2026-12-31 |
| `docs/CONNECTOR-CALENDAR.md` | 803 | shorten | a guide for members, without the build notes | 2026-12-31 |
| `docs/SSO.md` | 1,488 | rewrite | for people who build sites | 2026-12-31 |
| `human/README.md` | 485 | rewrite |  | 2026-12-31 |

## Group 2: the courses

| Document | Words | Decision | Note | State |
|---|---|---|---|---|
| `static/learn/forum-and-lemmy/index.html` | 3,859 | rewrite | a course: about 43,000 words in all seven | |
| `static/learn/how-n3xu5-works/index.html` | 4,805 | rewrite | a course: about 43,000 words in all seven | |
| `static/learn/how-work-gets-done/index.html` | 8,080 | rewrite | a course: about 43,000 words in all seven. Also correct the quotes from AGENTS.md, HYGIENE.md and CYCLE.md, which have new words since 2026-12-31 | |
| `static/learn/sign-in-and-sites/index.html` | 5,979 | rewrite | a course: about 43,000 words in all seven | |
| `static/learn/sneakernet/index.html` | 7,720 | rewrite | a course: about 43,000 words in all seven | |
| `static/learn/the-standards/index.html` | 8,729 | rewrite | a course: about 43,000 words in all seven. Also correct the quotes from AGENTS.md, HYGIENE.md and CYCLE.md, which have new words since 2026-12-31 | |
| `static/learn/your-keys/index.html` | 3,756 | rewrite | a course: about 43,000 words in all seven | |

## Group 3: rules for the work

| Document | Words | Decision | Note | State |
|---|---|---|---|---|
| `.github/pull_request_template.md` | 104 | rewrite |  | 2026-12-31 |
| `AGENTS.md` | 997 | rewrite |  | 2026-12-31 |
| `crates/api/tests/fixtures/README.md` | 119 | rewrite |  | 2026-12-31 |
| `docs/ARCHIVE-JS.md` | 1,116 | shorten | keep only the open steps | 2026-12-31 |
| `docs/CYCLE.md` | 1,250 | rewrite |  | 2026-12-31 |
| `docs/HYGIENE.md` | 702 | rewrite |  | 2026-12-31 |
| `docs/LOGGING.md` | 319 | rewrite | it says what the logs keep. The next person on the server does "How to look" | 2026-12-31 |
| `docs/REDUNDANCY.md` | 842 | shorten | keep only the open items | 2026-12-31 |
| `docs/RUNBOOK-b2-restore.md` | 520 | rewrite |  | 2026-12-31 |
| `docs/RUNBOOK-human-test.md` | 1,442 | rewrite |  | 2026-12-31 |
| `docs/RUNBOOK-onion.md` | 942 | rewrite | before January 6 | 2026-12-31 |
| `docs/RUNBOOK-weekly-deploy.md` | 2,502 | shorten | the text about past weeks can go | 2026-12-31 |
| `docs/cycle/WEEK-TEMPLATE.md` | 168 | rewrite |  | 2026-12-31 |
| `scenarios/README.md` | 602 | rewrite |  | 2026-12-31 |
| `spec/README.md` | 765 | rewrite |  | 2026-12-31 |
| `tasks/QUEUE.md` | 9,465 | shorten | the rows that are done can go to a record | |
| `upstream/README.md` | 737 | rewrite |  | 2026-12-31 |
| `workers/email-gate/README.md` | 240 | rewrite |  | 2026-12-31 |

## Group 4: the designs, in quiet weeks

| Document | Words | Decision | Note | State |
|---|---|---|---|---|
| `docs/design/ABUSE-SLOWDOWN.md` | 1,443 | shorten | it is built: say what is there now | |
| `docs/design/ACHIEVEMENTS.md` | 330 | rewrite | a design that is open | |
| `docs/design/ALIGNMENT.md` | 815 | shorten | keep only what is open | |
| `docs/design/ARENA.md` | 1,259 | shorten | it is built: say what is there now | |
| `docs/design/BROWSER-WASM.md` | 1,792 | rewrite | a design that is open | |
| `docs/design/BUILD-AWAY.md` | 662 | shorten | it is built: say what is there now | |
| `docs/design/CLEAN-WITHOUT-ID.md` | 4,691 | shorten | research. Keep the results and the sources | |
| `docs/design/CLIENT-AND-TOOLS.md` | 1,029 | rewrite | a design that is open | |
| `docs/design/COLLECTION-DECK.md` | 1,675 | shorten | it is built: say what is there now | |
| `docs/design/CONNECTORS.md` | 3,735 | rewrite | a design that is open | |
| `docs/design/CONQUEST.md` | 1,153 | shorten | it is built: say what is there now | |
| `docs/design/DECKBUILDER.md` | 3,424 | shorten | it is built: say what is there now | |
| `docs/design/DOMAINS.md` | 976 | rewrite | a design that is open | |
| `docs/design/DRIVE-ADAPTER.md` | 1,801 | rewrite | a design that is open | |
| `docs/design/DRIVE.md` | 1,465 | shorten | it is built: say what is there now | |
| `docs/design/FEDERATION-TRUST.md` | 2,645 | rewrite | a design that is open | |
| `docs/design/GAME-RATINGS.md` | 1,424 | rewrite | a design that is open | |
| `docs/design/GAMES-WITH-FRIENDS.md` | 1,472 | shorten | it is built: say what is there now | |
| `docs/design/GROUPS.md` | 681 | rewrite | a design that is open | |
| `docs/design/IDENTITY-SERVICES.md` | 2,110 | rewrite | a design that is open | |
| `docs/design/JMAP.md` | 3,413 | shorten | it is built: say what is there now | |
| `docs/design/KEYS.md` | 1,857 | shorten | it is built: say what is there now | |
| `docs/design/LANDLORDS-GAME.md` | 3,375 | shorten | it is built: say what is there now | |
| `docs/design/LEARN.md` | 720 | shorten | it is built: say what is there now | |
| `docs/design/MAP-GAMES.md` | 885 | shorten | join with PLACING-GAMES.md | |
| `docs/design/MEDIA-LINKS.md` | 3,466 | shorten | it is built: say what is there now | |
| `docs/design/MEDIA-PERF.md` | 1,370 | shorten | it is built: say what is there now | |
| `docs/design/MEDIA.md` | 2,887 | shorten | MEDIA-LINKS.md replaces a part of it | |
| `docs/design/MEMBER-SITES.md` | 4,120 | shorten | it is built: say what is there now | |
| `docs/design/N3X-LIBS.md` | 1,529 | rewrite | a design that is open | |
| `docs/design/OFFICE.md` | 3,284 | shorten | it is built: say what is there now | |
| `docs/design/OPERATOR-BLIND.md` | 2,573 | rewrite | a design that is open | |
| `docs/design/PARITY.md` | 1,419 | rewrite | a design that is open | |
| `docs/design/PLACING-GAMES.md` | 811 | shorten | join with MAP-GAMES.md | |
| `docs/design/PROTECTION-MODES.md` | 1,270 | rewrite | a design that is open | |
| `docs/design/ROLE-MAILBOXES.md` | 529 | shorten | it is built: say what is there now | |
| `docs/design/RUST-ALL.md` | 1,879 | shorten | keep only what is open | |
| `docs/design/SHARING.md` | 5,717 | shorten | it is built: say what is there now | |
| `docs/design/SITES.md` | 867 | shorten | it is built: say what is there now | |
| `docs/design/SLIM.md` | 2,656 | shorten | keep only the list that is true now | |
| `docs/design/SNEAKERNET-DROPS.md` | 6,445 | shorten | it is built: say what is there now | |
| `docs/design/SNEAKERNET.md` | 10,658 | shorten | it is built: say what is there now | |
| `docs/design/THEMES.md` | 1,082 | shorten | join with UX-OPTIONS.md | |
| `docs/design/TIME.md` | 2,276 | rewrite | a design that is open | |
| `docs/design/UPSTREAM-SIGNIN.md` | 2,927 | shorten | it is built: say what is there now | |
| `docs/design/UPSTREAM.md` | 886 | rewrite | a design that is open | |
| `docs/design/UX-OPTIONS.md` | 763 | shorten | join with THEMES.md | |
| `docs/design/WHOLE-MESSAGE.md` | 1,087 | rewrite | a design that is open | |

## No rewrite

### Nova says yes first

| Document | Words | Note |
|---|---|---|
| `crates/web/static-pages/opencampus-charter.md` | 543 | a draft that Nova reviews |

### Already simple

| Document | Words | Note |
|---|---|---|
| `docs/RUNBOOK-b2-files.md` | 865 |  |
| `docs/RUNBOOK-packages.md` | 1,284 |  |
| `docs/deploys/2027-01-06.md` | 1,143 | the next deploy |
| `docs/design/COMMUNITY-VOTES.md` | 3,956 |  |
| `docs/design/DESKTOP.md` | 2,987 |  |
| `docs/design/PACKAGES.md` | 1,976 |  |
| `docs/design/PODCAST-PUBLISHING.md` | 3,435 |  |
| `docs/design/PODCASTS.md` | 8,390 |  |
| `docs/design/STORAGE.md` | 3,295 |  |
| `docs/design/SWARM.md` | 9,452 |  |
| `docs/design/TRAFFIC-NOTE.md` | 1,060 |  |
| `docs/design/VOTES.md` | 7,297 |  |
| `docs/design/WEB-AND-APP.md` | 2,888 |  |
| `packaging/desktop/NOTES.md` | 514 |  |
| `static/canary/README.md` | 364 |  |
| `static/news/README.md` | 251 |  |

### Record

| Document | Words | Note |
|---|---|---|
| `docs/RUNBOOK-cutover.md` | 592 | done on 2026-11-06 |
| `docs/TEST-DEPLOY.md` | 6,416 | the history of the deploys. New entries in simple English |
| `docs/audit-2026-11-11.md` | 4,508 |  |
| `docs/audit-2026-12-02.md` | 5,001 |  |
| `docs/audit-2026-12-23.md` | 1,055 |  |
| `docs/cycle/LEDGER.md` | 165 | new rows in simple English |
| `docs/cycle/critiques/2026-12-20-redundancy.md` | 995 |  |
| `docs/cycle/weeks/2026-12-16.md` | 215 |  |
| `docs/cycle/weeks/2026-12-23.md` | 864 |  |
| `docs/cycle/weeks/2026-12-30.md` | 392 |  |
| `docs/deploys/2026-12-16-release-notes.md` | 461 |  |
| `docs/deploys/2026-12-16.md` | 5,852 |  |
| `docs/deploys/2026-12-23-release-notes.md` | 291 |  |
| `docs/deploys/2026-12-23.md` | 2,061 |  |
| `docs/deploys/2026-12-24-jellyfin.md` | 992 |  |
| `docs/deploys/2026-12-30-release-notes.md` | 325 |  |
| `docs/deploys/2026-12-30.md` | 5,302 |  |
| `docs/deps-2026-12-23.md` | 721 |  |
| `docs/design/FORUM-SPIKE-LEMMY.md` | 1,066 | a test that is complete |
| `docs/design/MAILCRAFT.md` | 1,809 | a survey |
| `docs/design/PASSWORD-SPLIT.md` | 1,347 | a migration that is complete |
| `docs/design/PROPOSAL-2026-12-02-holds-and-mail.md` | 741 |  |
| `docs/design/REVIEW-2026-11-10.md` | 826 |  |
| `docs/design/WEBCRAFT-MACAW.md` | 1,376 | a survey. It proves where our ideas come from |
| `docs/design/WEBCRAFT.md` | 2,224 | a survey. It proves where our ideas come from |
| `docs/docs-2026-12-23.md` | 211 |  |
| `docs/tests-2026-12-23.md` | 482 |  |
| `tasks/00-RESTACK.md` | 9,520 | the decisions (D-n). New ones in simple English |
| `tasks/PLAN-2026-11.md` | 2,952 |  |
| `tasks/REVIEW-2026-10-30.md` | 1,780 |  |
| `tasks/TASKS.md` | 31,062 |  |
| `tasks/spike-pgp/FINDINGS.md` | 644 |  |

### Not our text

| Document | Words | Note |
|---|---|---|
| `docs/ROUTES-RS.md` | 5,021 | a script makes it |
| `docs/ROUTES.md` | 5,354 | a script makes it |
| `upstream/artcraft/0001-cross-origin-host-bridge.md` | 427 | text for other projects |
| `upstream/artcraft/0002-deckcraft-host-bridge.md` | 199 | text for other projects |
| `upstream/artcraft/0003-fixtures/01-formulas.md` | 280 | text for other projects |
| `upstream/artcraft/0003-fixtures/02-cross-sheet.md` | 203 | text for other projects |
| `upstream/artcraft/0003-fixtures/03-array.md` | 166 | text for other projects |
| `upstream/artcraft/0003-fixtures/04-names.md` | 200 | text for other projects |
| `upstream/artcraft/0003-fixtures/05-styles.md` | 181 | text for other projects |
| `upstream/artcraft/0003-fixtures/06-number-formats.md` | 301 | text for other projects |
| `upstream/artcraft/0003-fixtures/07-hidden.md` | 241 | text for other projects |
| `upstream/artcraft/0003-fixtures/08-active-sheet.md` | 99 | text for other projects |
| `upstream/artcraft/0003-fixtures/09-errors.md` | 172 | text for other projects |
| `upstream/artcraft/0003-fixtures/10-warn-only.md` | 149 | text for other projects |
| `upstream/artcraft/0003-fixtures/README.md` | 570 | text for other projects |
| `upstream/artcraft/0003-fixtures/results-0.19.1.md` | 699 | text for other projects |
| `upstream/artcraft/0003-fixtures/results-pr1575.md` | 359 | text for other projects |
| `upstream/artcraft/0003-gridcraft-ods.md` | 1,793 | text for other projects |
| `upstream/artcraft/0004-webcraft.md` | 1,286 | text for other projects |
| `upstream/artcraft/0005-web-gateway.md` | 773 | text for other projects |
| `upstream/artcraft/0006-release-json.md` | 732 | text for other projects |
| `upstream/artcraft/0007-open-links.md` | 586 | text for other projects |
| `upstream/artcraft/0008-web-host-lightcraft-photocraft.md` | 560 | text for other projects |
| `upstream/artcraft/0009-founder-note.md` | 375 | text for other projects |
| `upstream/artcraft/0010-seal-into-craft-openpgp.md` | 1,197 | text for other projects |
| `upstream/artcraft/0011-craft-openpgp-seal-pr.md` | 726 | text for other projects |
| `upstream/artcraft/0012-craft-openpgp-hold-pr.md` | 988 | text for other projects |
| `upstream/artcraft/0013-craft-libs-10933-bot-review.md` | 640 | text for other projects |
| `upstream/artcraft/0014-craft-openpgp-seal-follow-ups.md` | 1,671 | text for other projects |
| `upstream/artcraft/CHECK-2026-12-02.md` | 4,109 | text for other projects |
| `upstream/jellyfin/0001-lockout-help.md` | 211 | text for other projects |
| `upstream/jellyfin/README.md` | 143 | text for other projects |
| `upstream/lemmy-client-rs/0001-two-small-prs.md` | 348 | text for other projects |
| `upstream/lemmy/0001-no-js-front-end.md` | 2,538 | text for other projects |
| `upstream/lemmy/0002-small-prs.md` | 812 | text for other projects |
| `upstream/lemmy/0003-first-replies.md` | 462 | text for other projects |
| `upstream/lemmy/MAP.md` | 1,703 | text for other projects |

## Text that is not in a document

| Text | Place | Decision |
|---|---|---|
| The terms, the privacy page and the page about a full privacy bucket (about 2,000 words) | `crates/web/static-pages/` | Nova says yes first |
| The canary and its archive | `static/canary/` | keep. Nova: "Keep the same words" |
| The forms for reports, and the safety pages | `crates/web/src/apps/safety.rs` | Nova says yes first |
| The words of all other pages, forms and errors (about 15,000 words in the code) | `crates/web/src/apps/`, `crates/web/templates/` | rewrite, area by area, after the work of `design/WEB-AND-APP.md` on the same pages |
| The words of the desktop app | `bins/n3xu5-app/`, `crates/member/` | the same: one word for the website and the app |
| The help of the command `n3x` | `bins/n3x/` | rewritten, 2026-12-31 |
| Nova's steps | `human/steps.json` | new steps in simple English. Old steps are a record |
| The credits | `crates/web/static-pages/credits*.html` | keep: names and licenses |
