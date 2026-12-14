# The weekly cycle (the Magnum Opus, one week at a time)

```
type: procedure
class: C0
status: active
stage: nigredo
enforced-by: n3xu5-cycle (rules C, W and P below; `just cycle`, and CI on every pull request)
```

Nova, 2026-12-14: set up "the Magnum Opus inspired week-by-week development cycle" for n3xu5 and
Webcraft, and get agents to follow it reliably. This is that cycle. It is the charter's cycle
(Vault `00-core/charter.md`, taught in `/learn/the-standards`, §3) laid over the week we already
have: work merges all week (rolling release), and production changes go out in one window,
**Wednesdays about 01:00 US Eastern, with Nova's go** (`docs/RUNBOOK-weekly-deploy.md`).

This is vibeware made with care. The cycle is here to keep a fast-moving stack honest, not to
slow it down: no stage ever forbids a merge, and a missed day costs a warning, not a red build.

## 1. The three stages and the exit

Every artifact (a standard, a library, a service, a procedure, an app feature) is in one stage.
Each stage ends with evidence, never a feeling:

| Stage | What happens | It ends when (the evidence) |
|---|---|---|
| **Nigredo** | Make it exist, or put out the fire. Ugly is allowed, unverified is not. | A human watched it work, and the date is written down (`witnessed`). |
| **Albedo** | Critique it in writing, refine, cut what's redundant, let others touch it. | A written critique exists and its rulings are resolved or explicitly deferred (`critique`). |
| **Rubedo** | Hand it to someone who didn't build it, and record their friction. | Their friction is recorded (`friction`). That friction is next week's Nigredo. |
| **Exit** | It is boring: all eight Eightfold conditions hold (charter §3). | `eightfold` is 8/8. It leaves the active list and frees the attention. |

Fewer than eight conditions, and the missing ones are the scope of the next Nigredo. Citrinitas,
the fourth classical stage, isn't used: the charter folds it into Albedo.

## 2. The week

The week is named by the Wednesday window that closes it (the week of `2026-12-16` runs from
Wednesday 12-09 after the window to Tuesday 12-15). Each day has a **focus**, the stage agents
prefer when choosing what to pick up. A focus is a preference, never a lock: a fire on Sunday is
still put out on Sunday.

| Day | Focus | What gets done |
|---|---|---|
| Wednesday (after the window) | **Open** | Write `docs/cycle/weeks/<next Wednesday>.md` from `WEEK-TEMPLATE.md`. Last week's Rubedo friction goes in as this week's first Nigredo items. |
| Thursday to Saturday | **Nigredo** | Build. Take the queue (`tasks/QUEUE.md`; WebCraft: `docs/gaps.md`) and the friction. Merge on a green gate. |
| Sunday | **Albedo** | Critique the week's merged work in writing (`docs/cycle/critiques/<date>-<topic>.md`), resolve or defer each ruling, and land the cleanups: duplicates removed, standards checks passing. |
| Monday | **Rubedo** | Human tasks: Nova or someone outside the build uses what changed, and the friction is written down. WebCraft: dogfood the newest build. |
| Tuesday | **Deploy day** | Nova decides what's worthy of the window. The agent reads her the list from `git log <live>..HEAD`, each PR's `Deploy review:` line first, and fills `## Deploy review`. Promotions and exits go into the ledger. |
| Wednesday ~01:00 | **The window** | The runbook, with Nova's go for every production step. |

Holiday or quiet weeks (12-23 and 12-30 this year) say so at the top of their record and are
fix-only. Agents never deploy, sign or publish; those stay Nova's (AGENTS.md).

## 3. The records

- **`docs/cycle/LEDGER.md`**: one row per artifact: its stage, since when, and the evidence
  that got it there. Change a row in the same PR that earns the promotion.
- **`docs/cycle/weeks/YYYY-MM-DD.md`**: one per week, named by its Wednesday window, with the
  sections `## Nigredo`, `## Albedo`, `## Rubedo`, `## Deploy review`, `## Exits`, in that order.
- **`docs/cycle/critiques/`**: the written critiques Albedo produces (or a link to one elsewhere).

## 4. Pull requests

Every pull request's description carries two lines, so deploy day can sort the week at a glance:

```
Cycle: nigredo | albedo | rubedo | exit | upkeep
Deploy review: <what deploy day should weigh: sign-in, migrations, money, members' data> or "nothing to weigh"
```

`upkeep` is for CI, dependencies and tooling that move no artifact. Name the artifact after the
stage when there is one (`Cycle: albedo, the sealing format`).

## 5. The rules, written to be checked

Notation: `a` ranges over ledger rows, `w` over week records, `p` over pull requests.
`stage(a) ∈ Stage = {nigredo < albedo < rubedo < exited}`; `⊨ x` means "x resolves" (a path that
exists in the repository, or an `https://` address); `today` is the UTC date the check runs.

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

W3 and W4 warn instead of failing on purpose: a red main would block every merge until someone
wrote a document, which is the treadmill the charter warns about. H1 and H2 are conventions and
are called that; the promotion path is a check.

The checker is one standard-library file, `bins/cycle/src/cycle.rs`; WebCraft's `cargo xtask ci`
carries a copy (`xtask/src/cycle.rs`). Change both together.

## 6. The standards this cycle works against

The n3xu5 standards are in `spec/` in checkable notation (`spec/README.md`, checked by
`just spec`). The cycle's own logic is the state machine `spec/machines/opus-cycle.json`, and the
Wednesday window is `spec/machines/weekly-deploy.json`. This procedure is `weekly-cycle` in
`spec/INDEX.json`, and the ledger check above is what makes `opus-cycle` a standard rather than a
convention. Albedo critiques against `spec/INDEX.json`; a rule added or changed in a week goes
into it with the recipe that checks it.
