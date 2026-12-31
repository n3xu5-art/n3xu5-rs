# n3xu5-rs: instructions for agents

This repository is n3xu5 in Rust: one server (`n3xu5d`), one command for the operator (`n3x`), the apps, and the crates that they share.

**Before you change anything, read `tasks/00-RESTACK.md` (why, limits, design) and `tasks/TASKS.md` (the work).** If you started with a task ID, do that task and nothing else.

A person can do all of this work without AI. The steps are in `docs/guide/`, and `docs/guide/code.md` describes each part of the code.

## The weekly cycle and the standards

Read this second. The work follows `docs/CYCLE.md`: the Nigredo, Albedo and Rubedo of the charter, one week at a time. The Wednesday window closes the week. Before you choose work, read that document and the record of
this week, `docs/cycle/weeks/<the coming Wednesday>.md`.

- **The focus of the day** is the stage that you prefer when you choose work. Thursday to Saturday: build. Sunday: critique, and remove duplicates. Monday: human tasks and friction. Tuesday: deploy day. You can always repair
  something that is broken, on each day.
- **Each pull request's description** has `Cycle: nigredo | albedo | rubedo | exit | upkeep` and `Deploy review: …`. The second line says what deploy day must think about, or "nothing to weigh". CI fails without these lines.
- **A promotion needs evidence.** Write it in `docs/cycle/LEDGER.md`, in the same pull request. Albedo needs a human witness with a date. Rubedo needs a written critique. An exit needs recorded friction from outside, and 8/8. `just cycle`
  checks the ledger and the records of the weeks.
- **The standards are in `spec/`** (`spec/README.md`, `just spec`). If you add or change a rule, put it in `spec/INDEX.json` with the recipe that checks it. If nothing checks it, write it as a convention, and say so.
- **Write what you find in the record of the week.** Friction goes below `## Rubedo`, and the rulings of a critique go below `## Albedo`. Deploy day reads them. **Agents never deploy. The window is Nova's.**

## The parts

| Path | What it is | Rule |
|---|---|---|
| `crates/core`, `crates/api` | the types and the contract of the routes | **No IO, no async, no tokio, sqlx or axum.** They must build for `wasm32-unknown-unknown` (`just wasm`) |
| `crates/podcast` | podcast feeds, notes, chapters, transcripts | **No IO.** It must build for wasm32. All that it reads is hostile: new code gets a test with a bad file |
| `crates/pgp` | OpenPGP through rPGP | It must build for wasm32. Claude checks each change of cryptography again, line by line |
| `crates/db`, `store`, `auth`, `web` | the libraries of the server | IO is allowed |
| `bins/n3xu5d`, `bins/n3x` | the server and the command | Keep them thin: only connections and configuration, and no business logic |
| `scenarios/` | HTTP scenarios | A port is complete when its scenarios pass on **the two** servers |
| `reference/` | an export of `WebDev/n3xu5` that does not change (`just ref-sync`) | **Read it, and never edit it.** We check the port against it |
| `tasks/` | the specification of the work, and `spike-pgp/` | Agents only read it |
| `human/` | the steps for Nova. `steps.json` lists what only Nova can do | If the work needs something that only Nova can do, add a step. The rules are in `human/README.md`, and `just steps-check` checks them |

## The gate

`just check` runs fmt, clippy with `-D warnings`, nextest, cargo-deny, typos, the wasm build and other checks. It does not run `just spec`, which CI also needs.

A task is complete when `just check` passes, **and** the commands below *Done when* in that task pass. Claude runs the two again, and also
`just guard`, before anything counts as complete. The words "it is done" in a report are not evidence.

**CI and merging** (`docs/HYGIENE.md`): merge only when each check on the current head commit of the pull request passed. `scripts/ci-wait.sh <PR>` waits for this, and prints the SHA to merge. Exit 2 means that the checks still run. Then run it again, and do not
stop the task.

## Rules

- **Dependencies:** each crate from other people that we allow is in the root `Cargo.toml`, in `[workspace.dependencies]`, with a fixed version. To use one, add `name = { workspace = true }` to the `Cargo.toml` of **your crate**. You can add
  `features = [...]`. **Never** add a crate that is not in that list. Stop, and say which crate you need and why. `cargo add` is blocked for this reason.
- **Guarded files:** OpenCode does not edit the root `Cargo.toml`, this file, `opencode.json`, `justfile`, `deny.toml`, `typos.toml`, `rust-toolchain.toml`, `.gitignore`, `tasks/` and `reference/`. The edit tool refuses them, and `just guard` finds all
  other ways.
- **Port the behaviour, and not the structure.** The status codes, redirects, form fields and visible text must be the same as in `reference/`. Do not translate the JavaScript file of 5,000 lines word for word.
- **No fixed tenant.** Never assume `n3xu5.art`. The tenant comes from `Host` and the configuration.
- **OpenCode never commits, pushes or deploys.** Claude commits after a review and a green gate. Claude pushes to GitHub (`github.com/n3xu5-art/n3xu5-rs`), where the pull requests, CI and merges are (`docs/HYGIENE.md`). In a cloud session, `origin` is
  GitHub. On the laptop, `origin` is the mirror on Gitea (`git.n3xu5.art/n0v4p4x/n3xu5-rs`), and
  `github` is GitHub. Look at `git remote -v` before you push.
- **Deploys wait** for the weekly window, on Wednesdays at 01:00 US Eastern, and for Nova's yes each time. This is for `deploy/redeploy.sh` and for the `email-gate` Worker.
- **Code skinny, tests fat** (Nova, 2026-12-24). Write the least code that does the job. Test its behaviour fully, also the ways in which it can fail. "Fat" means that the tests cover more behaviour. It does not mean more lines, or the same test again.
- **Write simple English** (Nova, 2026-12-29: ASD-STE100). It applies to all new text: documents, pages, comments on GitHub and pull requests. The rules and our word list are in `docs/ENGLISH.md`. `just english` gives warnings for the text that you
  changed. `docs/DOCS.md` says which old documents get new text, and when.
- **If a change alters how something works, also change the document that describes it,** in the same pull request (`CONTRIBUTING.md`). Nova, 2026-12-30: "Documentation should always be sufficient for developers/operators to iterate without AI".
- **Never print or log key material, passwords, session tokens or decrypted user data.** This applies in tests too. A test makes its own keys.
- `unsafe` is forbidden in the whole workspace.
- If a task contradicts this file or the specification, stop and report it. Do not choose one yourself.

## For OpenCode only

- The model and `small_model` are fixed in `opencode.json` (`deepseek-v4.1-flash-free`). To use a different main model, give `-m`.
- Bash has a list of allowed commands, and **refuses** all others. The error names the rule. Then continue with an allowed command, or with the read and edit tools. There is no `echo`, `printf`, `sed -i`, `cp` or `mv`. Use the edit tool. If a task
  really needs a command that is not allowed, report it at the end. Do not go around the rule.
- Outside the repository, you can **read** the source of dependencies in `~/.cargo/registry/src/`, and no other path. You cannot edit anything outside the repository.
