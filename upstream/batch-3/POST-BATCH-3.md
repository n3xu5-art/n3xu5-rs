# Posting batch 3 (only after Nova says yes to this batch)

Run as n3xu5-art with gh, from this folder (upstream/batch-3). Post exactly this text, once each.

## 1. rPGP pull request (patch base: rpgp main eb05aad)
git clone --depth 50 https://github.com/n3xu5-art/rpgp rpgp-b3 && cd rpgp-b3
git remote add upstream https://github.com/rpgp/rpgp && git fetch --depth 50 upstream main
git switch -c test-generated-key-roundtrip upstream/main
git am -3 ../rpgp-generated-key-roundtrip/0001-test-encrypt-and-decrypt-with-generated-keys.patch
cargo test --test generated_key_roundtrip
git push -u origin test-generated-key-roundtrip
gh pr create --repo rpgp/rpgp --base main --head n3xu5-art:test-generated-key-roundtrip \
  --title "test: encrypt and decrypt with generated keys" --body-file ../rpgp-pr-body.md
cd ..

## 2. craft-libs issue
gh issue create --repo storytold/craft-libs \
  --title "craft-openpgp: encrypt to public keys (moving WebCraft's sealing here)" \
  --body-file craft-libs-issue.md

## 3. egui fork issue
gh issue create --repo storytold/egui \
  --title "eframe web: publish the AccessKit tree, so screen readers see more than one unnamed canvas" \
  --body-file egui-issue.md

Report back: the three links. If any step fails, stop and report; don't post a different text. Delete branch upstream-batch-3 on n3xu5-rs afterwards.
