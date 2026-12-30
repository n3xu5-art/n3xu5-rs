# n3xu5-rs — agent instructions

The Rust rebuild of n3xu5: one server (`n3xu5d`), one operator CLI (`n3x`), and the crates they
share. **Read `tasks/00-RESTACK.md` (why, constraints, design) and `tasks/TASKS.md` (the work)
before touching anything.** If you were started with a task ID, do that task and nothing else.

## The weekly cycle and the standards (read this second)

Work follows `docs/CYCLE.md`: the charter's Nigredo, Albedo and Rubedo, one week at a time, closed
by the Wednesday window. Before choosing work, read it and this week's record,
`docs/cycle/weeks/<the coming Wednesday>.md`. In short:

- **The day's focus** is the stage you prefer when you pick work (Thursday to Saturday build,
  Sunday critique and cut duplicates, Monday human tasks and friction, Tuesday deploy day). It
  never stops you fixing something that's broken.
- **Every pull request's description** has `Cycle: nigredo | albedo | rubedo | exit | upkeep` and
  `Deploy review: …` (what deploy day should weigh, or "nothing to weigh"). CI fails without them.
- **Promotions need evidence**, recorded in `docs/cycle/LEDGER.md` in the same pull request: a
  dated human witness for Albedo, a written critique for Rubedo, recorded outside friction and
  8/8 for an exit. `just cycle` checks the ledger and the week records.
- **The standards are `spec/`** (`spec/README.md`, `just spec`). A rule you add or change goes
  into `spec/INDEX.json` with the recipe that checks it, or as a convention that says it has none.
- **What you find goes in the week's record:** friction under `## Rubedo`, critique rulings
  under `## Albedo`. Deploy day reads it. Agents never deploy; the window is Nova's.

## Layout

| Path | What | Rule |
|---|---|---|
| `crates/core`, `crates/api` | domain types, route contract | **No IO, no async, no tokio/sqlx/axum.** Must build for `wasm32-unknown-unknown` (`just wasm`) |
| `crates/podcast` | podcast feeds, notes, chapters, transcripts | **No IO.** Must build for wasm32. All it reads is hostile: new code gets a test with a bad file |
| `crates/pgp` | OpenPGP via rPGP | must build for wasm32; crypto changes are re-verified line by line by Claude |
| `crates/db`, `store`, `auth`, `web` | server-side libraries | IO allowed |
| `bins/n3xu5d`, `bins/n3x` | the server, the CLI | thin: wiring and config, no business logic |
| `scenarios/` | HTTP parity scenarios | a port is done when its scenarios pass on **both** servers |
| `reference/` | pinned read-only export of `WebDev/n3xu5` (`just ref-sync`) | **read it, never edit it.** It's what the port is checked against |
| `tasks/` | the round spec, `spike-pgp/` | read-only for agents |
| `human/` | Nova's steps portal: `steps.json` lists what only she can do | add a step when work reaches something only Nova can do; rules in `human/README.md`, checked by `just steps-check` |

## The gate

`just check` = fmt · clippy `-D warnings` · nextest · cargo-deny · typos · wasm build. A task is
done when `just check` **and** that task's own *Done when* commands pass. Claude re-runs both,
plus `just guard`, before anything counts as done. A self-report of "done" isn't evidence.

CI and merging (`docs/HYGIENE.md`): merge only when every check on the PR's current head commit
has passed. `scripts/ci-wait.sh <PR>` waits for that and prints the SHA to merge; exit 2 means
still running, so run it again rather than stopping the task.

## Rules

- **Dependencies:** every allowed third-party crate is pinned in the root `Cargo.toml`
  `[workspace.dependencies]`. A member crate uses one by adding `name = { workspace = true }`
  (optionally with `features = [...]`) to **its own** `Cargo.toml`. **Never** add a crate that
  isn't listed there; stop and say which crate you'd need and why. `cargo add` is blocked on
  purpose.
- **Guarded files** (root `Cargo.toml`, this file, `opencode.json`, `justfile`, `deny.toml`,
  `typos.toml`, `rust-toolchain.toml`, `.gitignore`, `tasks/`, `reference/`) aren't edited by
  OpenCode. The edit tool denies them, and `just guard` catches any other route.
- **Port behaviour, not structure.** Match status codes, redirects, form fields and visible text
  from `reference/`; don't transliterate the 5k-line JS file.
- **No hardcoded tenant.** Never assume `n3xu5.art`; the tenant comes from `Host` plus config.
- **OpenCode never commits, pushes or deploys.** Claude commits after review and a green gate, and
  pushes to `origin` = GitHub (`github.com/n3xu5-art/n3xu5-rs`), where pull requests, CI and
  merging happen (`docs/HYGIENE.md`). Gitea (`git.n3xu5.art/n0v4p4x/n3xu5-rs`) is the mirror the
  laptop pushes to (Nova, 2026-11-11; the repository moved to public GitHub 2026-12-14).
  Deploys (`deploy/redeploy.sh`, the `email-gate` Worker) wait for the weekly window, Wednesdays
  01:00 US Eastern, and for Nova's go each time.
- **Code skinny, tests fat** (Nova, 2026-12-24). Write the least code that does the job, and test
  its behaviour thoroughly, including the ways it can fail. Fat means more behaviour covered, not
  more lines or the same test again.
- **Write simple English** (Nova, 2026-12-29: ASD-STE100). It applies to all new text: documents, pages, comments on
  GitHub and pull requests. The rules and our word list are in `docs/ENGLISH.md`. `just english` gives warnings for the
  text that you changed. `docs/DOCS.md` says which old documents get new text, and when.
- **Never print or log key material, passwords, session tokens or decrypted user data**, in
  tests or otherwise. Test keys are generated inside the test.
- `unsafe` is forbidden workspace-wide.
- If something in a task contradicts this file or the spec, stop and report it. Don't pick
  one silently.

## OpenCode specifics

- The model and `small_model` are both pinned in `opencode.json` (`deepseek-v4.1-flash-free`);
  pass `-m` to override the main one.
- Bash is an allowlist: anything unlisted is **denied**. The call fails with an error naming
  the rule, and you carry on with an allowed command or the read/edit tools. No `echo`,
  `printf`, `sed -i`, `cp` or `mv`; use the edit tool. When a task genuinely needs a command
  that isn't allowed, report it at the end instead of working around it.
- Outside the repo you may **read** dependency source under `~/.cargo/registry/src/` (no
  other path), and you can't edit anything outside the repo.
