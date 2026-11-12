# The queue: what's ready to run, cheapest hands first

Read this before starting work. Take the first row you're allowed to take (`Who`), do it the way
`~/DevOps/WORKFLOW.md` says, move the row to "Done" with the commit, and stop at anything marked for
a stronger model: add a line under "Parked for review" instead of deciding it yourself.

**Who:** `O` OpenCode free model, from the brief, through `scripts/oc-run.sh` ·
`H` Haiku subagent · `S` Sonnet subagent or session · `C` the strongest model available (design,
cryptography, sign-in code) · `N` Nova.
**Reviewer** is who reads the result before it's committed: one step up from who did it, and `C`
for anything under "Always the strongest model" in `WORKFLOW.md`.

## Ready

| # | Task | Who | Reviewer | Brief | Notes |
|---|---|---|---|---|---|
| 1 | `just check` in `change-jar` and `sensitive-archive` | H | S | Do what `Native/littlebrother/justfile` and its `AGENTS.md` did: a gate that passes today, nothing in the app changed | **Waits on Nova:** both hold another session's uncommitted work (and sensitive-archive the archive itself). Never run anything that needs root, a key, or the network |
| 2 | Pin the newer Craft apps that document a host bridge | S | C | `docs/design/OFFICE.md`, the 11-11 note | Needs a browser: open and save a real file. Read craft-web-host's README first |
| 3 | Stale pointers to `WebDev/n3xu5` | O or H | S | `docs/ARCHIVE-JS.md` step 4 | One repo per run; docs only |
| 4 | TelevisionTimeMachine's two fixture tools to Rust | H | C | `docs/design/RUST-ALL.md` wave 1; its docs now name the Rust stack (`d9f20a7`) | Needs ffmpeg; the scorer's floors (AGENTS.md) are the parity test |
| 5 | Bring the 13 older standards up to `n3xu5.standard-document` (Scope, Rules as `**XX-NN**` formulas, Security, References, Changes; check functions named after rules) | H per standard (2 of 13 done 11-12: content-policy 0.1.1, accessibility 0.1.1; the brief works) | C reads every formula | Vault `00-core/standards/standard-document.md` (its Template); gaps per standard in Vault `00-core/reports/standard-document-compliance.md` | One standard per run; regenerate the report with `check_standard_doc.py --report`. Version each as a clarify (patch) unless a rule's meaning changes |
| 6 | p0rkch0p-intake into n3xu5d as a module (D-33 wave 2) | O | C | `docs/design/SITES.md` §1 (module), the Worker in `WebDev/p0rkch0p-intake` (56 lines) | Behaviour as tests first; deploys with n3xu5d |
| 7 | `GET /.well-known/matrix/client`: the reference's Matrix discovery JSON (CORS `*`, 404 unless `CHAT_MATRIX_HOMESERVER` is set) | O | C | `docs/audit-2026-11-11.md`, routes sorted 11-12 | Small; scenario test against the reference |

## Waiting on Nova

| What | Where the steps are |
|---|---|
| Restore a backup downloaded from B2 | `docs/RUNBOOK-b2-restore.md` |
| The weekly deploy, Wednesday 01:00 ET | `docs/RUNBOOK-weekly-deploy.md` |
| Archive decisions 2 to 4 | `docs/ARCHIVE-JS.md` |
| Where Jellyfin runs; whether friends share the library | `docs/design/MEDIA.md` §4 |
| Governance path | Vault `00-core/governance/governance-options.md` |
| MythOS licence; who LittleBrother is for | `docs/design/ALIGNMENT.md` |
| A ceiling on the server's dependency tree? Does "compatible" (for others' tools) require Rust? Our own tools: yes (D-33) | `docs/design/SLIM.md` §8 |
| Leptos as the one Rust browser UI; LicenseInjector's GUI; VIPLuxVac | `docs/design/RUST-ALL.md` §5 |
| `/api/messages` (the old public contact form and its admin list): retire it, since `/support` tickets cover it (recommended), or port it? | `docs/audit-2026-11-11.md`, routes sorted 11-12 |
| Does anything outside n3xu5d (Caddy `forward_auth`, nginx `auth_request`) still call the old `/auth/authorize` check? Not built in Rust | the same |
| Content policy: HUMAN-REVIEW sends novel suspected CSAM to human review, while CSAM-ENFORCE says humans never view it. Which wins? (carried as written into CP-05/CP-07) | Vault `standards/content-policy.md` 0.1.1, Changes |
| Accessibility AX-20 says public pages have no client JavaScript; the Learn courses use `main.js` for quizzes (all content works without it). Read the clause as "No-JS first: works fully without JS" (recommended), or drop the quizzes? | Vault `standards/accessibility.md` AX-20; `docs/design/LEARN.md` §3 |
| Accessibility's status note says `--bronze #7A6C5D` is 3.70:1; on white it's 5.08:1. Which background was meant? | Vault `standards/accessibility.md` |
| Review OpenCampus's charter draft before it's published | `WebDev/opencampus/docs/CHARTER.md` |

## Needs the strongest model (don't start these with less)

| Task | Why |
|---|---|
| `chacha20poly1305` → `aes-gcm` for sealed secrets, with a re-encrypt migration (`SLIM.md` §2) | Cryptography and a data migration |
| `/login/salt` tells old accounts apart (audit top ten, 8) | Sign-in design |
| Uploads are buffered before the quota check (audit 9) | Needs a streaming design |
| One Markdown renderer in `crates/core` (`SLIM.md` §4) | Two renderers with different rules: decide which behaviour wins, then it's an `O` task |
| The JSON reply builders (`SLIM.md` §4) | They differ by module; decide the one shape |
| Browser crypto onto Rust through WebAssembly (PLAN 4.1) | The largest piece; design first |
| Federation ladder step 1: pinned, reproducible build and published hashes (`FEDERATION-TRUST.md`) | Changes the deploy build |

## Parked for review

*(A weaker model that hits a judgment call writes one line here: date, task, the question, what it
did meanwhile. The next stronger session answers and removes it.)*

## Done

| Date | Task | Who | Commit |
|---|---|---|---|
| 11-12 | The 29 "listed, not found" routes sorted: 8 retired, 18 served another way, 3 owed | S; checked by C | `4a1527b` |
| 11-12 | `n3xu5.standard-document` 0.1.0 (18 formal rules, check, 27 tests, compliance report); media-record 0.2.1 and script-transcript-record 0.3.1 check paths fixed | C, reviews S/H/S | Vault (not in git) |
| 11-12 | Learn courses 2 to 6 (keys, sign-in and sites, standards, how work gets done, forum and Lemmy) | S x5; reviewed by C | `7f3fd3c` |
| 11-12 | `/learn` (Docs + OpenCampus charter), course 1 "How n3xu5 works", publishing-rules test | C, S; reviewed by C | `01f2023` |
| 11-12 | OpenCampus server in Rust on `n3xu5-site`; enrollments keyed on `sub` (decision 0009); charter draft | S, C; reviewed by C | opencampus `c084100` `90f58f1` `c475392` `2a0054d` |
| 11-12 | S2: `crates/site` and `docs/design/SITES.md`, one way to run a site; n3xu5d shares its headers and cookie reader | C | `cc68338` |
| 11-12 | S1: `crates/oidc-rp`, Rust sign-in for ported sites; n3xu5d's `rp.rs` verifies with it | C | `e1432f2` |
| 11-12 | forge CLI and LicenseInjector CLI in Rust (D-33 wave 1) · TelevisionTimeMachine docs onto the Rust stack | H, C; reviewed by C | forge `aa5d9cc` · LicenseInjector `6fb7233` · TTM `65f5d52` `d9f20a7` |
| 11-12 | One constant-time compare (`n3xu5_auth::ct_eq`), one RNG path (`getrandom`) | C | `f075b1b` |
| 11-12 | `just check` gates: opencampus (C), forge (H), s-ide (H) | H, C; reviewed by C | opencampus `558604a` · forge `fd0d870` `ab0472b` · s-ide `5d52c1d` |
| 11-12 | OpenCampus sign-in onto OIDC (in `WebDev/opencampus`) | H, reviewed by C | `adcad43` |
| 11-12 | RS-103 one copy of each helper (`util.rs`) · RS-106 text size | O, reviewed by C | `cd1aa8a` `dd55942` |
| 11-11 | RS-97 attachments in the app · RS-98 audit bounds · RS-99 accessible shell · RS-100 routes list · RS-101 looks | O | `5ab13f4` `d670fae` `62568c2` `75777a7` `8d482f1` |
