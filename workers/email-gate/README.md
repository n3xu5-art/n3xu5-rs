# email-gate: the Cloudflare Worker that receives mail for n3xu5.art

Cloudflare Email Routing hands every incoming message to this Worker. It encrypts the message and
each attachment to the recipient's key and posts them, signed, to `n3xu5d` at `/internal/mail`
(`crates/web/src/mail_bridge.rs`). It's the one piece of the old JavaScript n3xu5 still in
production; Stalwart (RS-42) is planned to replace it.

**Moved here 2026-11-11** from `WebDev/n3xu5/workers/email-gate` (`docs/ARCHIVE-JS.md`). `src/index.js`
is byte for byte what was deployed on 11-09: the pinned reference at `2a85790` with
`deploy/email-gate-bridge.patch` applied. That patch and `deploy/mail-on.sh` are the record of how
the bridge was first switched on; from here on, change `src/index.js` directly.

**Tested by** `crates/web/tests/mail_bridge.rs`, which runs this file under node against a live
in-process `n3xu5d`. It uses the reference's pinned packages (`just ref-modules`), the same versions
as `package-lock.json` here asks for (openpgp 5.11.3, postal-mime 2.7.5).

## Deploying (Nova only)

1. Install the packages once:

   ```bash
   cd ~/DevOps/Native/n3xu5-rs/workers/email-gate && npm ci
   ```

2. Deploy:

   ```bash
   cd ~/DevOps/Native/n3xu5-rs/workers/email-gate && npx --yes wrangler@4 deploy -c wrangler.toml --var N3XU5D_MAIL_URL:https://n3xu5.art/internal/mail
   ```

   Always `-c wrangler.toml`. The signing key is a Worker secret already set on Cloudflare
   (`deploy/mail-on.sh` made it); a deploy doesn't touch it.

3. Send yourself a message with an attachment from outside and check that it arrives.

The D1 and R2 bindings in `wrangler.toml` are the old site's. The Worker still writes the old
mailbox for addresses that have one there; they go when the old data does (`docs/ARCHIVE-JS.md`,
decision 3).
