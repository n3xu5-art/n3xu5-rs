# The old n3xu5 in JavaScript: what is left to do

The first n3xu5 was a JavaScript site (`WebDev/n3xu5` on the laptop). n3xu5 in Rust took its place on 2026-11-06. On 2026-11-11 Nova
said: "abandon and archive the pre-Rust n3xu5 code." The decision is D-37 in `tasks/00-RESTACK.md`. The history of this file has the full
plan.

## What is done

- **The mail Worker** `email-gate` is in `workers/email-gate/` here. It is the only part of the old site that is still live.
- **The tests** use a copy of the old site in `.reference/`, with its own packages. They do not need the old folder.
- **The old repository** is archived on GitHub (`n3xu5-art/homepage`, read-only and private) since 2026-12-02. Its last commit has the
  tag `final-js-2026-11`. **Keep it private:** some files name a real member.
- **The old data** is in B2 since 2026-12-02, encrypted, in `b2crypt:js-archive-2026-12`. It has the two D1 databases and the 230
  objects of the R2 bucket `n3xu5-mail`. A check found no difference. The laptop has a copy too:
  `~/.local/share/devops-backups/2026-12-02-js-archive`.

Do not delete the old folder on the laptop. `just ref-sync` reads its history if it must make `.reference/` again. The scripts
`deploy/mail-on.sh` and `deploy/cutover.sh` also name it, but they ran one time and have no more use.

## What is open

1. **Old pointers.** Some documents still name the old folder. Change each line to `n3xu5-rs`, or write "archived".
   On 2026-11-11 there were 13 files in n3xu5-rs, 6 in `Native/n3xu5`, 5 in `s-ide`, 5 in `mythos-os`, 2 in `opencampus` and 1 in
   `ForsythZines`. The main documents of `~/DevOps` had some too. This is row 3 in `tasks/QUEUE.md`.
   In n3xu5-rs, keep the lines that `just ref-sync` needs: `ref_src` in the `justfile`, and `reference/` in `AGENTS.md`.
2. **The laptop's lists.** Take `WebDev/n3xu5` out of the warnings in `bin/devops-doctor.sh`, and out of the list of repositories in the
   `AGENTS.md` of `~/DevOps`.
3. **Prove the mail Worker.** Deploy it one time from `workers/email-gate/`. Then we know that Cloudflare runs this code. Its README has
   the command. Nova does this.
4. **The Cloudflare leftovers.** Nova deletes the old Workers in the Cloudflare dashboard. This changes the live account, so it waits for
   a deploy day.
   - Delete these Workers: `n3xu5-auth`, `n3xu5-auth-staging` and `p0rkch0p-intake` (D-45). There is also a *database* with the name
     `n3xu5-auth`: keep it. `n3xu5-home` and `n3xu5-pages` were already gone on 2026-12-02.
   - Delete `management-portal` only if nobody uses `management.n0v4-n3xu5.art` any more. No record says that this page moved to
     n3xu5d.
   - **Never delete `n3xu5-email-gate`:** all mail to members goes through it. Also keep `p0rkch0p-drafts`, which serves other sites.
   - Keep the D1 databases and the R2 buckets until Nova says otherwise. The buckets `family-drafts`, `management-media` and `zines-media`
     belong to other projects.
