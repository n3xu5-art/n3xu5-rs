# spec: the standards of n3xu5 in a notation that a program can check

Our standards system says that a rule with no check is a convention, and that "a convention that calls itself a standard is a standard you'll wrongly trust". So we write the rules of n3xu5 here, in a notation that a program can check. `just spec` fails when something breaks a rule that
has a check. CI runs it too (`.github/workflows/spec.yml`).

```bash
just spec                      # or: python3 -I scripts/spec-check.py
```

The last line is `SPEC PASS` or `SPEC FAIL`, and the exit code is 0 or 1. It needs Python 3.11 or newer, and `jsonschema` 4.26 (`python3 -m pip install 'jsonschema==4.26.0'`).

## What is here

| Path | What it has |
|---|---|
| `INDEX.json` | Each rule that is written so far. It says if the rule is a standard, a convention, a procedure or a pipeline, its stage, and the recipe that checks it. This is the template of the standards system, in a form that a program can check |
| `schema/*.schema.json` | The formats, as JSON Schema 2020-12: the index itself, scenarios, the contract of the routes, the list of courses, the manifests of static files and Craft apps, and the format of the models |
| `machines/*.json` | Behaviour, as finite state machines with rules in JsonLogic: the four kinds of rule and their promotions, the cycle of nigredo, albedo and rubedo with its exit, and one weekly deploy window |
| `pages/*.json` | The copy of an important page in logic, one statement at a time (`docs/design/TRANSLATIONS.md` §9). The English page is the one that counts. The terms page is the trial |

## What the check does

`scripts/spec-check.py` makes these checks, and some more. The text at the start of the script has the full list.

1. Each schema is valid, and each file matches its schema.
2. The references are correct:
   - the recipe of a standard is in the justfile, and its files and sources exist
   - a decision `D-<n>` is in `tasks/00-RESTACK.md`
   - files from other projects match their fixed hashes
   - the files of the courses exist, and the versions of the Craft apps agree with their tags.
3. It goes through each state of each machine:
   - each invariant is true in each state that the machine can reach
   - each action occurs at some point, so there are no dead rules
   - the machine reaches each target in `reachable`. Without this check, an invariant could pass only because the machine can do nothing
   - a state with no way forward satisfies `terminal`.

   If this fails, it prints the actions that led to the state.
4. Each copy in `pages/` quotes each word of its page, in sequence.

## Why this notation (Claude, 2026-12-14)

**For formats: JSON Schema 2020-12.** WebCraft already uses it for its files and commands (`webcraft/docs/schema/`). So the ArtCraft side and n3xu5 read one language (D-51). There are validators in each language that we use, also in Rust (`jsonschema`). So a later `xtask` can
replace the Python with no change of a schema. The check reads TOML files (scenarios) as the JSON that they become. The other candidate was CDDL. It is better for CBOR on a wire than for configuration and manifests, and nothing here is CBOR yet.

**For behaviour: state machines with rules in JsonLogic, and a check of all states.** The rules (guards, updates, invariants) are JsonLogic (jsonlogic.com). They use only `var == != < <= > >= and or ! in + - if`. So each JsonLogic library, in each language, gives the same result.
The part that goes through the states has about 150 lines, in `scripts/spec-check.py`.

The alternatives were TLA+ (TLC) and Alloy. The two are better for things that occur at the same time, and for many states. But the two need Java and a downloaded checker, in CI and on the laptop. Our models are small (8 to 115 states), finite, and have one actor. So a search through
all states is a complete check, and not an estimate.

**If a model must show things that occur at the same time,** it should move to TLA+. Then this text should change. Examples are federation, the mail bridge, and a sign-in with two servers. Each line of the machine format has a place in a TLA+ specification (`Init`, `Next`, invariant).

**Why not Lean or Coq:** they prove things about systems with no limit. None of these rules needs that yet, and it costs much more to write and to read. Nova learns the stack with the Code to Course lessons. A person can read JSON and a small set of logic words without a proof
assistant.

## Be honest in this folder

- If the only check of a rule is a model (the cycle, the deploy), this proves that the rule is **consistent**. It does not prove that anyone **obeys** it. Such a rule stays a `convention` or a `procedure` in the index, with the name of the model, until something checks real
  evidence.
- The stages in `INDEX.json` are the first estimate of Claude (2026-12-14). Nova corrects them.
- The charter and `standards-system.md` are in Nova's Vault and in `~/DevOps/STANDARDS.md` on the laptop. No repository that the cloud can read has them. So nothing checks that a source with `vault:` or `devops:` exists. The models follow these documents as
  `static/learn/the-standards/` quotes them.

## Add a rule

1. Add an entry to `INDEX.json`. If nothing fails when somebody breaks the rule, it is a `convention`, with `"enforced_by": null`. Say so.
2. To promote it, write the check: a schema in `schema/`, a model in `machines/`, or a recipe in the `justfile`. Write its name in the entry. `just spec` refuses a schema or a model that no entry names. It also refuses a standard whose recipe does not exist.
