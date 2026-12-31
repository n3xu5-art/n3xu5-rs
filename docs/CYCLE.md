# The weekly cycle (the Magnum Opus, one week at a time)

```
type: procedure
class: C0
status: active
stage: nigredo
enforced-by: n3xu5-cycle (rules C, W and P below; `just cycle`, and CI on every pull request)
```

Nova, 2026-12-14: set up "the Magnum Opus inspired week-by-week development cycle" for n3xu5 and WebCraft, and get agents to follow it reliably. This document is that cycle.

It puts the cycle of the charter (Vault `00-core/charter.md`, and §3 of `/learn/the-standards`) on top of the week that we already have. We merge work during the whole week. Production changes go out in one window: **Wednesdays at about 01:00 US
Eastern, with Nova's yes** (`docs/RUNBOOK-weekly-deploy.md`). Production is the live server, the Workers, and all else that members use.

The cycle keeps fast work honest. It must not make the work slow. No stage forbids a merge, and a day that nobody used gives a warning, and not a red build.

## 1. The three stages and the exit

Each artifact is in one stage. An artifact is a standard, a library, a service, a procedure or a function of an app. Each stage ends with evidence, and never with a feeling.

| Stage | What we do | It ends when there is this evidence |
|---|---|---|
| **Nigredo** | Make it exist, or repair what is broken. It can be ugly, but not unverified | A human saw it work, and the date is written down (`witnessed`) |
| **Albedo** | Write a critique of it, improve it, remove what is not necessary, and let other people use it | There is a written critique. Each ruling is resolved, or clearly deferred (`critique`) |
| **Rubedo** | Give it to a person who did not build it, and write down their friction | The friction is written down (`friction`). It is the Nigredo of the next week |
| **Exit** | It is boring: all eight conditions of the Eightfold are true (charter §3) | `eightfold` is 8/8. It leaves the active list, and needs no more attention |

If fewer than eight conditions are true, the others are the work of the next Nigredo. We do not use Citrinitas, the fourth stage of the old texts, because the charter puts it into Albedo.

## 2. The week

The name of a week is the Wednesday of its window. For example, the week of `2026-12-16` goes from Wednesday 12-09, after the window, to Tuesday 12-15. Each day has a **focus**: the stage that agents prefer when they choose work. It is only a
preference. If something breaks on Sunday, repair it on Sunday.

| Day | Focus | What we do |
|---|---|---|
| Wednesday (after the window) | **Open** | Write `docs/cycle/weeks/<next Wednesday>.md` from `WEEK-TEMPLATE.md`. The friction from the Rubedo of last week is the first Nigredo of this week |
| Thursday to Saturday | **Nigredo** | Build. Take the queue (`tasks/QUEUE.md`, and `docs/gaps.md` for WebCraft) and the friction. Merge when the gate is green |
| Sunday | **Albedo** | Write a critique of the work that we merged this week (`docs/cycle/critiques/<date>-<topic>.md`). Resolve or defer each ruling. Merge the cleanups: remove duplicates, and make the checks of the standards pass |
| Monday | **Rubedo** | Human tasks: Nova, or a person who did not build it, uses what changed. Write down the friction. For WebCraft, use the newest build for real work |
| Tuesday | **Deploy day** | Nova decides what goes into the window. The agent shows Nova the list from `git log <live>..HEAD`, with the `Deploy review:` line of each pull request first, and fills in `## Deploy review`. Promotions and exits go into the ledger |
| Wednesday, about 01:00 | **The window** | The runbook, with Nova's yes for each production step |

A holiday week or a quiet week says so at the top of its record, and has only repairs. Agents never deploy, sign or publish. Only Nova does this (AGENTS.md).

## 3. The records

- **`docs/cycle/LEDGER.md`** has one row for each artifact: its stage, since when, and the evidence. Change the row in the same pull request that gives the evidence.
- **`docs/cycle/weeks/YYYY-MM-DD.md`** is the record of one week. It has these sections, in this order: `## Nigredo`, `## Albedo`, `## Rubedo`, `## Deploy review`, `## Exits`.
- **`docs/cycle/critiques/`** has the critiques that Albedo makes, or a link to one in a different place.

## 4. Pull requests

The description of each pull request has two lines. So deploy day can sort the week quickly:

```
Cycle: nigredo | albedo | rubedo | exit | upkeep
Deploy review: <what deploy day should weigh: sign-in, migrations, money, members' data> or "nothing to weigh"
```

`upkeep` is for CI, dependencies and tools, when no artifact changes its stage. If there is an artifact, write its name after the stage (`Cycle: albedo, the sealing format`).

## 5. The rules, in a form that a program can check

**Notation:** `a` is a row of the ledger, `w` is the record of a week, and `p` is a pull request. `stage(a) ∈ Stage = {nigredo < albedo < rubedo < exited}`. `⊨ x` means "x resolves": it is a path that exists in the repository, or an `https://` address. `today` is the UTC date
when the check runs.

| Rule | Formally | Enforced by | On failure |
|---|---|---|---|
| C1 | `∀a. artifact(a) ≠ ∅ ∧ ∀a,b. a ≠ b ⇒ artifact(a) ≠ artifact(b)` | `n3xu5-cycle check` | error |
| C2 | `∀a. stage(a) ∈ Stage` | `n3xu5-cycle check` | error |
| C3 | `∀a. since(a) is a date ∧ since(a) ≤ today` | `n3xu5-cycle check` | error |
| C4 | `∀a. stage(a) ≥ albedo ⇒ witnessed(a) is a date ∧ witnessed(a) ≤ since(a)` | `n3xu5-cycle check` | error |
| C5 | `∀a. stage(a) ≥ rubedo ⇒ ⊨ critique(a)` | `n3xu5-cycle check` | error |
| C6 | `∀a. stage(a) = exited ⇒ ⊨ friction(a)` | `n3xu5-cycle check` | error |
| C7 | `∀a. eightfold(a) ∈ {∅} ∪ {n/8 : 0 ≤ n ≤ 8} ∧ (stage(a) = exited ⇒ eightfold(a) = 8/8)` | `n3xu5-cycle check` | error |
| W1 | `∀w. name(w) = d.md ∧ weekday(d) = Wednesday` | `n3xu5-cycle check` | error |
| W2 | `∀w. (Nigredo, Albedo, Rubedo, Deploy review, Exits) ⊑ headings(w)` (in order) | `n3xu5-cycle check` | error |
| W3 | `∃w. name(w) = the first Wednesday ≥ today` | `n3xu5-cycle check` | warning |
| W4 | `∀w. date(w) < today ⇒ body(w, Deploy review) ≠ ∅` | `n3xu5-cycle check` | warning |
| P1 | `∀p. Cycle(p) ∈ {nigredo, albedo, rubedo, exit, upkeep}` | `n3xu5-cycle pr-body` in CI | error |
| P2 | `∀p. DeployReview(p) ≠ ∅` | `n3xu5-cycle pr-body` in CI | error |
| H1 | Each day's focus is the stage in §2's table | nothing yet: a convention | — |
| H2 | Albedo produces a written critique, not only meta-docs (standards-system: "a week that produced only meta-docs is failing") | nothing yet: deploy day reads the week | — |

W3 and W4 only warn, and this is deliberate. If they made `main` red, nobody could merge until someone wrote a document. The charter warns about exactly this. H1 and H2 are conventions, and we call them that. To promote one, write a check for it.

The checker is one file with only the standard library, `bins/cycle/src/cycle.rs`. `cargo xtask ci` in WebCraft has a copy (`xtask/src/cycle.rs`). Change the two together.

## 6. The standards behind this cycle

The standards of n3xu5 are in `spec/`, in a notation that a program can check (`spec/README.md`, `just spec`).

- The logic of the cycle is the state machine `spec/machines/opus-cycle.json`. The Wednesday window is `spec/machines/weekly-deploy.json`.
- This procedure is `weekly-cycle` in `spec/INDEX.json`. The check of the ledger makes `opus-cycle` a standard, and not only a convention.
- Albedo compares the work with `spec/INDEX.json`. If a rule is new or changes in a week, it goes into that file with the recipe that checks it.
