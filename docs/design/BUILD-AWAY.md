# Building n3xu5d away from the laptop (proposal, 2026-12-24)

**Nova, 2026-12-24:** "U find another place or gentler way to run those builds?"

**Status:** §1 is built and can be used; §2 is a proposal, and nothing in it is set up. It waits for Nova's
choice, because it makes something public and gives a workflow the right to publish it.

## 1. The gate: what really needs the laptop

Three things, all for the same reason: they compare n3xu5d with the old JavaScript site in `reference/`,
which is only on the laptop and is never committed.

1. page parity (`crates/web/tests/parity.rs`);
2. the reference email gate's test (`mail_bridge.rs`);
3. the scenarios on the reference (`scripts/smoke-both.sh`).

`scripts/gate.sh laptop` asks GitHub whether this exact commit passed there, then runs those three and
nothing else. A deploy branch with no pull request gets its checks with
`gh workflow run check.yml --ref <branch>`.

**The end of it:** the reference no longer changes and is no longer live. Its answers to the parity pages
could be recorded once, on the laptop, from the made-up members of `scenarios/seed.json`, and committed as
fixtures. Then all three run on GitHub, and the laptop runs none of the gate. Worth a task of its own.

## 2. The image: built on GitHub, fetched by the box

Today the laptop builds it and sends it up the home line, the one films use.

**What the image holds:** Debian's own packages, `n3xu5d` and `n3x` built from this public repository, and its
`static/` folder. Config, keys and data are mounted when it runs, and the Craft apps are left out
(`deploy/Dockerfile`, `.dockerignore`). So a public image tells nobody anything the repository doesn't.

| Route | On the home line | New on the box | New on GitHub | |
|---|---|---|---|---|
| **A. GitHub builds it into its registry, as a public package** | nothing | nothing | one workflow allowed to publish packages, with the token GitHub makes for each run | **recommended** |
| B. A workflow artifact the box downloads | nothing | a GitHub token, kept and renewed: artifacts need one even on a public repository | a workflow | worse: a credential on the box |
| C. A private package | nothing | the same | as A | no reason to hide it |
| D. The box builds it | nothing | a compiler, and a long build on its 4 processors, beside everything live | nothing | slows the site and films |
| E. The laptop builds and sends it slowly (now, `scripts/watching.py`) | the whole image, slowly | nothing | nothing | the way until A |

**How A would go,** with every step of `deploy/redeploy.sh` kept:

1. A workflow, started by hand for one commit, refuses unless that commit's checks are green, builds the
   image, pushes it as `ghcr.io/n3xu5-art/n3xu5d:<commit>`, and signs a statement of which commit and
   which run made which digest (GitHub's artifact attestation).
2. The laptop runs `redeploy.sh <commit>`. It checks that statement (`gh attestation verify`), and gets
   the digest from it, not from the tag, which could be moved.
3. The box runs `docker pull ghcr.io/n3xu5-art/n3xu5d@sha256:<digest>`. Docker refuses content that
   doesn't match. The box then compares the image's own digest with the one it was sent.
4. From there on nothing changes: canary on a copy of live data, cold backup, swap, the printed rollback.

The workflow never reaches the box, and the box gets no credential. What A does add is trust in
GitHub's machines to build what the commit says; the statement in step 1 is what makes that checkable.

The Craft apps' new versions can take the same road: the box can fetch them from their makers' releases
and check them against `static/office/MANIFEST.json`, as `scripts/fetch-office.sh` does on the laptop.

**Nova's to decide:** a public package `n3xu5d` under the account, and a workflow with `packages: write`,
`id-token: write` and `attestations: write`.
