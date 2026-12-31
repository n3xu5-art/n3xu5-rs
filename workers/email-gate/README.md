# email-gate: the Cloudflare Worker that receives mail for n3xu5.art

Cloudflare Email Routing gives each message that comes in to this Worker. The Worker encrypts the message, and each file in it, to the key of the recipient. Then it signs them, and sends them to `n3xu5d` at `/internal/mail`
(`crates/web/src/mail_bridge.rs`). Mail to a role address, such as abuse@, is not encrypted. Only its text goes to `n3xu5d`.

It is the only part of the old JavaScript n3xu5 that still runs. A mail server of our own (Stalwart, RS-42) will replace it.

- **The code:** `src/index.js`. It came from the old repository on 2026-11-11 ([`docs/ARCHIVE-JS.md`](../../docs/ARCHIVE-JS.md)). Now you change it here.
- **The tests:** `crates/web/tests/mail_bridge.rs`. They run this file with node against a real `n3xu5d`. They need the packages from `just ref-modules`. These have the same versions as in `package-lock.json` here (openpgp 5.11.3, postal-mime 2.7.5).
- **The old parts:** the D1 and R2 bindings in `wrangler.toml` belong to the old site. With `N3XU5D_MAIL_URL`, the Worker does not use them. They go when the old data goes (`docs/ARCHIVE-JS.md`, open step 4).
- **The start:** `deploy/email-gate-bridge.patch` and `deploy/mail-on.sh` show how the connection to `n3xu5d` was first turned on. They are a record. Do not run `mail-on.sh` again.

## Deploy it

**Only Nova deploys this Worker for n3xu5.art.** No other person and no agent does it without Nova's yes. The Worker carries the mail of all members.

1. Install the packages. This is necessary only one time:

   ```bash
   cd ~/DevOps/Native/n3xu5-rs/workers/email-gate && npm ci
   ```

2. Deploy. Always use `-c wrangler.toml`. Without it, wrangler can use a different configuration:

   ```bash
   cd ~/DevOps/Native/n3xu5-rs/workers/email-gate && npx --yes wrangler@4 deploy -c wrangler.toml --var N3XU5D_MAIL_URL:https://n3xu5.art/internal/mail
   ```

   The key for the signature is a secret of the Worker at Cloudflare. A deploy does not change it.
3. From an outside address, send a message with a file to yourself. Make sure that it arrives.
4. If the message does not arrive, go back to the version before **at once**:

   ```bash
   cd ~/DevOps/Native/n3xu5-rs/workers/email-gate && npx --yes wrangler@4 rollback -c wrangler.toml
   ```
