# Building n3xu5d away from the laptop (2026-12-24)

**Nova, 2026-12-24:** "U find another place or gentler way to run those builds?"

**Status:** built. Nova chose route A of §2 on 2026-12-24 ("Set up public builds"). It works once the package
has been made public, which GitHub leaves to its owner (§3).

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

Until 2026-12-24 the laptop built it and sent it up the home line, the one films use.

**What the image holds:** Debian's own packages, `n3xu5d` and `n3x` built from this public repository, and its
`static/` folder. Config, keys and data are mounted when it runs, and the Craft apps are left out
(`deploy/Dockerfile`, `.dockerignore`). So a public image tells nobody anything the repository doesn't.

| Route | On the home line | New on the box | New on GitHub | |
|---|---|---|---|---|
| **A. GitHub builds it into its registry, as a public package** | nothing | nothing | one workflow allowed to publish packages, with the token GitHub makes for each run | **chosen** |
| B. A workflow artifact the box downloads | nothing | a GitHub token, kept and renewed: artifacts need one even on a public repository | a workflow | worse: a credential on the box |
| C. A private package | nothing | the same | as A | no reason to hide it |
| D. The box builds it | nothing | a compiler, and a long build on its 4 processors, beside everything live | nothing | slows the site and films |
| E. The laptop builds and sends it slowly (`scripts/watching.py`) | the whole image, slowly | nothing | nothing | kept for a day when GitHub is down |

**How a deploy goes now,** with every later step of `deploy/redeploy.sh` as it was:

1. `gh workflow run image.yml --ref <branch>` starts `.github/workflows/image.yml` for one commit. It refuses
   unless that commit's `rust` and `checks` passed, builds the image with the laptop's own recipe
   (`just image-alone`), pushes it as `ghcr.io/n3xu5-art/n3xu5d:<commit>`, and states the digest in its run.
2. On the laptop, `deploy/redeploy.sh` takes the digest from that run (`scripts/image-of.sh`), not from the tag,
   which could be moved.
3. The box pulls that digest. Docker refuses content that doesn't match it, and the script then checks
   that the commit written on the image is the one being deployed.
4. From there on nothing changed: canary on a copy of live data, cold backup, swap, the printed rollback.

The workflow can't reach the box, and the box holds no credential. `BUILD=here deploy/redeploy.sh` is the old
way, for a day when GitHub is down. New versions of the Craft apps still go up from the laptop, slowly
while something is playing.

**What it trusts:** GitHub's machines, to build what the commit says. A signed statement of which run made
which digest (GitHub's artifact attestation) would let anyone check that, at the price of a permanent public
record of every build. Not set up: that is a choice of its own.

## 3. Once, by Nova: make the package public

A new package is private, and GitHub has no way for a script to change that. After the first build, signed in to GitHub: the
package `n3xu5d` under the account, **Package settings**, **Change visibility**, **Public**. It can't be
made private again. Until then the box's fetch is refused, and a deploy stops before it changes anything.
