# Workflow and branch hygiene

How CI, merging and branches are kept tidy while many agents merge in parallel. WebCraft has the
same page (`docs/hygiene.md` there). Rolling release: merging to `main` is not shipping; deploy day
decides what goes out (`docs/CYCLE.md`).

## CI

| Workflow | Jobs | Time | Runs on |
|---|---|---|---|
| `check` | `changes`, `rust` (fmt, clippy, nextest without page parity, wasm, tree), `checks` (routes, web client, steps, typos, cargo-deny) | `rust` about 4 to 7 min | every PR and every push to `main` |
| `spec` | `spec` (scripts/spec-check.py) | under a minute | the same |
| `Cycle` | `cycle` (ledger, week records, the PR description's two lines) | about a minute | the same, plus a PR description edit |

- **Superseded runs:** a newer push to a PR's branch cancels its older run. Every push to `main`
  runs to the end, so each merge has its own result and `main`'s dependency cache gets saved.
- **Cache:** `Swatinem/rust-cache`. Only `main` saves; pull requests restore `main`'s entry.
  Dependencies and `n3xu5-board` are built optimised in CI (the game-playing and password tests
  were most of the test time); debug assertions stay on. Bump `key: opt-deps-v1` in `check.yml`
  to start the cache afresh.
- **Docs-only pull requests** (only `docs/`, `spec/`, `human/`, `tasks/`, `upstream/`, top-level
  `*.md`) skip `rust`. `docs/routes.json` and `docs/cycle/` still run it, as does any other file.
  A skipped job counts as passed for a required check.
- **Not in cloud CI:** page parity and the reference email gate need `reference/` on the laptop.
  Run `just check-full` there before a deploy, for any PR that touched pages or sign-in.

## Merging

Merge only when every check on the PR's **current head commit** has passed, and merge that commit:

```sh
scripts/ci-wait.sh <PR number>     # blocks up to 9 min; prints the head SHA it checked
```

| Exit | Meaning |
|---|---|
| 0 | green: merge with that SHA (`gh api -X PUT repos/n3xu5-art/n3xu5-rs/pulls/<n>/merge -f sha=<sha> -f merge_method=squash`) |
| 1 | a check failed or was cancelled; the failing ones are listed |
| 2 | still running at the timeout: run it again instead of stopping the task |
| 3 | no checks appeared within 3 minutes |

It uses only `gh api` REST calls, so it works in cloud sessions where `gh pr checks` (GraphQL) is
refused. A cloud session that can subscribe to the PR's activity should do that instead of
waiting. A failure that also happens on `main` isn't the PR's to fix: link the `main` run.

Every PR description carries `Cycle:` and `Deploy review:` lines (the template has them;
`docs/CYCLE.md`). Flag in `Deploy review:` anything deploy day should weigh: sign-in, migrations,
crypto, `deploy/`, Workers, new routes.

## Branches

- After a merge, delete the PR's branch. Until the repository deletes merged branches by itself
  (proposal below), the cloud sessions can't delete branches, so it's a laptop job.
- Safe to delete: a branch whose tip is the head of a merged PR and that has no open PR. Delete it
  only if its tip hasn't moved, so a branch someone pushed to since is kept:
  `git push --force-with-lease=refs/heads/<name>:<sha> origin :refs/heads/<name>`.
  A deleted branch can be restored from its PR page, or with
  `git push origin <sha>:refs/heads/<name>` (the PR keeps the commits).
- Keep: `wip/*` hand-off branches (each has a `HANDOFF.md`; deleted only once its work is merged
  or dropped), `upstream-batch-1` until the laptop has posted from it, and any branch with an open
  PR.

## Proposals (repository settings; Nova's call)

1. **Delete head branches after merge** (`delete_branch_on_merge`), on both repositories.
2. **Protect `main` with required checks**: `rust`, `checks`, `spec` and `cycle` here
   (`gate / gate (ubuntu-24.04)`, `house-rules / …`, `git-sources / …` and `description` on
   WebCraft). Not "require up to date": with this many parallel merges it would force a rebase and
   a fresh CI run before every merge.
3. **Allow auto-merge.** With 2 in place, an agent turns on auto-merge (squash) when it opens a PR
   and moves on; GitHub merges the head commit once the required checks pass, and a new push
   waits for its own run. No thread has to stop and wait for CI at all.
