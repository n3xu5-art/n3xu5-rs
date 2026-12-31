# CI, merging and branches

This page tells how we keep CI, merges and branches in order while many agents and people work at the same time. WebCraft has the same page (`docs/hygiene.md` there). A merge to `main` does not ship anything. Deploy day decides what goes out
(`docs/CYCLE.md`).

## CI

These checks run on each pull request and on each push to `main`:

| Workflow | Jobs | Time |
|---|---|---|
| `check` | `changes`: finds out what changed. `rust`: fmt, clippy, tests without page parity, wasm, tree. `browser`: uses the website in Firefox and Chrome, with scripts on and off. `checks`: routes, web client, steps, typos, cargo-deny and more | `rust` needs about 4 to 8 minutes |
| `spec` | `spec`: `scripts/spec-check.py` | less than a minute |
| `Cycle` | `cycle`: the ledger, the records of the weeks, and the two lines in the description of the pull request. It also runs when you edit the description | about a minute |
| `english` | `english`: warnings for the text that you changed. It stops nothing. It runs on pull requests only | less than a minute |

Other workflows run when their own files change, or by hand: `canary-archive`, `desktop`, `image` and `packages`. `canary-archive` also runs each day.

- **Old runs:** a newer push to the branch of a pull request cancels its older run. Each push to `main` runs to the end. So each merge has its own result, and CI can save the cache of `main`.
- **Cache:** `Swatinem/rust-cache`. Only `main` saves it, and pull requests use the cache of `main`. CI builds the dependencies and `n3xu5-board` with optimization, because the tests of games and passwords are slow without it. Debug assertions stay on. To
  start with a new cache, change `key: opt-deps-v1` in `check.yml`.
- **Pull requests with documents only** skip `rust` and `browser`. These are changes only in `docs/`, `spec/`, `human/`, `tasks/`, `upstream/`, `*.md` in the root folder, and the pull request template. A change of `docs/routes.json` or `docs/cycle/`, or of any other file, runs `rust` and `browser` too. A job that CI skips
  counts as passed.
- **Not in CI:** page parity and the old email gate need `reference/` on the laptop. Before a deploy, run `just check-full` there for each pull request that changed pages or the sign-in.

## Merge

Merge only when each check on the **current head commit** of the pull request passed. Merge that commit:

```sh
scripts/ci-wait.sh <PR number>     # waits up to 9 minutes, and prints the SHA that it checked
```

| Exit | Meaning |
|---|---|
| 0 | Green. Merge with that SHA: `gh api -X PUT repos/n3xu5-art/n3xu5-rs/pulls/<n>/merge -f sha=<sha> -f merge_method=squash` |
| 1 | A check failed, or was cancelled. The script lists it |
| 2 | The checks still run. Run the script again, and do not stop the task |
| 3 | No checks started in 3 minutes |

- The script uses only REST calls of `gh api`. So it works in cloud sessions, which refuse `gh pr checks` (GraphQL).
- If a cloud session can subscribe to the activity of the pull request, do that, and do not wait.
- If a failure also occurs on `main`, do not repair it in this pull request. Put a link to the run on `main` there.
- On the laptop, `origin` is Gitea. So add `--repo n3xu5-art/n3xu5-rs` to `scripts/ci-wait.sh` there.
- The description of each pull request has the lines `Cycle:` and `Deploy review:`. They are in the template (`docs/CYCLE.md`). In `Deploy review:`, name all that deploy day must think about: sign-in, migrations, cryptography, `deploy/`, Workers and new routes.

**What GitHub itself stops:** `main` is protected, with the necessary checks `rust`, `checks`, `spec` and `cycle`. But GitHub does not stop an admin, and our agents use an admin account. So obey the rule above for each check, `browser` too.

- Auto-merge is on, but it does not wait for `browser`. Use it only when `browser` passed, or when CI skipped it.
- Do not turn on "require branches to be up to date". Each merge would then need a rebase and a new CI run.

## Branches

GitHub deletes the branch of a pull request after the merge. A cloud session cannot delete a branch, so delete an old one on the laptop. There, write `github` in place of `origin` in these commands:

1. Make sure that its last commit is the head of a merged pull request, and that no pull request is open for it.
2. Delete it only if nobody pushed to it after that:

   ```sh
   git push --force-with-lease=refs/heads/<name>:<sha> origin :refs/heads/<name>
   ```

To get a deleted branch back, use the page of its pull request, or `git push origin <sha>:refs/heads/<name>`. The pull request keeps the commits.

Keep these branches:

- `wip/*`, for work that somebody hands over. Each has a `HANDOFF.md`. Delete it only when its work is merged, or when we stop that work
- `canaries`, where a workflow keeps each new canary
- each branch with an open pull request.
