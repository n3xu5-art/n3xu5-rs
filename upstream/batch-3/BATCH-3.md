# Upstream batch 3 (prepared 2026-12-14, not posted; the laptop posts after its Dec 16 reset, on Nova's yes)

Three public posts in Nova's name (n3xu5-art). Each was searched for duplicates first.

## 1. rpgp/rpgp: pull request, "test: encrypt and decrypt with generated keys"
Closes maintainer issue #384 (hko-s, 2024, no comments, no PR). One new file, tests/generated_key_roundtrip.rs (+168), no library code, doesn't touch builder.rs (so no conflict with #976). Body: rpgp-pr-body.md.

## 2. storytold/craft-libs: issue, "craft-openpgp: encrypt to public keys (moving WebCraft's sealing here)"
Proposal plus claim (ArtCraft rule 6) to move WebCraft's webcraft-seal into craft-libs, which its own Cargo.toml says it was written for. No code posted yet. Body: craft-libs-issue.md.

## 3. storytold/egui: issue, "eframe web: publish the AccessKit tree, so screen readers see more than one unnamed canvas"
WebCraft's docs/upstream/egui-web-accesskit.md, rechecked against the fork's `next` (2bb73d8): the web runner still drops the tree. No duplicate in the fork. egui's contributing guide holds the human poster responsible for an issue's quality. Body: egui-issue.md.

## Checked and dropped
- craft-common-actions: open issues are already covered by open PRs (#549, #548, #162 and others).
- WebCraft's craft-html tree/CSS proposal: craft-libs has several open craft-html PRs in that area; it needs a fresh read against them before posting.

Posting steps: POST-BATCH-3.md.
