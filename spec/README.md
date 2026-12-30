# spec: n3xu5's standards in logical notation

The standards system says a rule with no check is a convention, and "a convention that calls
itself a standard is a standard you'll wrongly trust". This folder is where n3xu5's rules stop
being only prose: each is written in a notation a machine can check, and `just spec` (CI:
`.github/workflows/spec.yml`) fails when one is broken.

```bash
just spec                      # or: python3 -I scripts/spec-check.py
```

It ends with `SPEC PASS` or `SPEC FAIL` and exits 0 or 1. Needs Python 3.11+ and
`jsonschema` 4.26 (`python3 -m pip install 'jsonschema==4.26.0'`).

## What's here

| Path | What it states |
|---|---|
| `INDEX.json` | Every rule written so far, classified as standard, convention, procedure or pipeline, with its stage and the recipe that enforces it. The standards-system template made checkable. |
| `schema/*.schema.json` | The formats, as JSON Schema 2020-12: the index itself, scenarios, the route contract, the Learn course list, the static and Craft-app manifests, and the behaviour-model format. |
| `machines/*.json` | Behaviour as finite state machines with JsonLogic rules: the four kinds of rule and their promotions, the nigredo/albedo/rubedo cycle and its exit, and one weekly deploy window. |
| `pages/*.json` | The copy in logic of an important page, statement by statement (`docs/design/TRANSLATIONS.md` §9). The English page counts. The terms page is the trial. |

`scripts/spec-check.py` checks, in order: every schema is valid; every governed file matches its
schema; the cross-references hold (a standard's recipe is in the justfile, its files and sources
exist, a cited decision `D-<n>` is in `tasks/00-RESTACK.md`, vendored files match their pinned
hashes, course files exist, Craft-app pins agree with their tags); and every machine is explored
state by state. For a machine, every invariant must hold in every reachable state, every action
must fire somewhere (no dead rules), every `reachable` target must be reached (so an invariant
can't pass by making everything impossible), and a state with no way forward must satisfy
`terminal`. A failure prints the path of actions that led there. Last, each copy in `pages/` must quote each word of its page, in
sequence.

## Decision: which notation (Claude, 2026-12-14)

**Formats: JSON Schema 2020-12.** It is the notation Webcraft already uses for its file and
command formats (`webcraft/docs/schema/`), so the ArtCraft side and n3xu5 read one language
(D-51). Validators exist in every language we touch, Rust included (`jsonschema`), so a later
`xtask` can replace the Python without changing a schema. TOML files (scenarios) are checked as
the JSON they parse to. CDDL was the other candidate; it fits CBOR wire formats better than
config and manifests, and nothing here is CBOR yet.

**Behaviour: explicit state machines with JsonLogic rules, checked exhaustively.** The rules
(guards, updates, invariants) are JsonLogic (jsonlogic.com), restricted to `var == != < <= > >=
and or ! in + - if`, so any JsonLogic library in any language evaluates them the same way. The
explorer is about 150 lines in `scripts/spec-check.py`. The obvious alternatives were TLA+ (TLC)
and Alloy; both are better tools for concurrency and larger state spaces, and both need a Java
toolchain and a downloaded checker in CI and on the laptop. The models here are small (8 to 115
states), single-actor and finite, so an exhaustive breadth-first search is a complete check, not
an approximation. **When a model needs concurrency** (federation, the mail bridge, sign-in across
two servers), it should move to TLA+ and this note should be revised; the machine format maps
onto a TLA+ `Init`/`Next`/invariant spec line for line.

**Why not Lean or Coq:** they prove properties of unbounded systems, which none of these rules
need yet, at a much higher cost to write and read. Nova is learning the stack through the Code to
Course lessons; JSON plus a small logic vocabulary is readable without a proof assistant.

## Honesty rules for this folder

- A rule whose check is only a model (the cycle, the deploy) proves the rule is **consistent**,
  not that anyone **follows** it. Those stay `convention` or `procedure` in the index, with the
  model named, until something checks real evidence.
- Stages in `INDEX.json` are Claude's first estimate (12-14). Nova corrects them.
- The charter and `standards-system.md` live in Nova's Vault and `~/DevOps/STANDARDS.md` on the
  laptop, not in any repo the cloud can read. Sources marked `vault:` or `devops:` aren't checked
  to exist; the models follow those documents as `static/learn/the-standards/` quotes them.

## Adding a rule

1. Add an entry to `INDEX.json`. If nothing fails when it's broken, it's a `convention` with
   `"enforced_by": null`. Say so; don't pretend.
2. To promote it, write the check: a schema in `schema/`, a model in `machines/`, or a recipe in
   the `justfile`, and name it in the entry. `just spec` refuses a schema or model that no entry
   names, and a standard whose recipe doesn't exist.
