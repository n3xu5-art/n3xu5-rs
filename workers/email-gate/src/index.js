// n3xu5 mail ingest — Cloudflare Email Worker (catch-all target)
//
// Every message to a registered address is ENCRYPTED AT REST to that recipient's
// PGP public key the instant it arrives, then stored as ciphertext in R2 with only
// an index row in D1. The operator sees timestamps + sizes, never sender/subject/body.
//
// Flow per message:
//   1. Resolve recipient in crew_emails → user_id, pgp_pubkey, forward_to.
//      No such address → reject at SMTP.
//   2. Crew↔crew policy: if the (SPF/DKIM-verified) sender is also crew, the message
//      must already be PGP-encrypted to the recipient's current key, else reject.
//   3. Encrypt a normalized Subject/From/Date + plain-text-body message (built from
//      the PostalMime parse, not the raw MIME source — see plaintextBody() below)
//      to the recipient key → PUT to R2. Encrypt {from,subject,date} to the same
//      key → store as enc_meta in D1.
//   4. If the recipient has forward_to set (Nova's own address, by choice), also
//      forward the plaintext to that destination for device convenience.
//
// Bindings: DB (D1, shared with auth worker), MAIL (R2 bucket n3xu5-mail).
// After the move to n3xu5d: with N3XU5D_MAIL_URL (a var, https://n3xu5.art/internal/mail) and
// MAIL_BRIDGE_KEY (a secret) set, n3xu5d says who an address belongs to and stores the
// ciphertext; D1 and R2 aren't used. A failed delivery throws, so the sender hears about it.

import PostalMime from 'postal-mime';
import * as openpgp from 'openpgp';

const enc = new TextEncoder();
async function sha256hex(s) {
  const d = await crypto.subtle.digest('SHA-256', enc.encode(s));
  return [...new Uint8Array(d)].map(b => b.toString(16).padStart(2, '0')).join('');
}

async function lookupCrew(env, address) {
  if (env.N3XU5D_MAIL_URL) {
    const res = await bridgePost(env, '/internal/mail/rcpt', env.N3XU5D_MAIL_URL + '/rcpt', { address });
    if (res.status === 404) return null;
    if (!res.ok) throw new Error(`n3xu5d answered ${res.status}`);
    return res.json();
  }
  return env.DB.prepare(
    `SELECT ce.address, ce.user_id, ce.forward_to, u.pgp_pubkey, u.data_pubkey
     FROM crew_emails ce JOIN users u ON u.id = ce.user_id
     WHERE ce.address = ? COLLATE NOCASE`).bind(address).first();
}

// Trust "internal crew" only when SPF or DKIM passes for the sender's domain.
function senderAuthenticated(parsed, fromDomain) {
  const ar = (parsed.headers || [])
    .filter(h => h.key === 'authentication-results')
    .map(h => h.value.toLowerCase()).join(' ; ');
  if (!ar || !fromDomain) return false;
  const spfPass = ar.includes('spf=pass') && ar.includes(fromDomain);
  const dkimPass = new RegExp(`dkim=pass[^;]*(header\\.d|header\\.i)=[^;]*${fromDomain.replace(/\./g, '\\.')}`).test(ar);
  return spfPass || dkimPass;
}

function pgpKind(parsed) {
  const ct = (parsed.headers.find(h => h.key === 'content-type')?.value || '').toLowerCase();
  if (ct.includes('multipart/encrypted') && ct.includes('pgp-encrypted')) return 'mime';
  if ((parsed.text || '').includes('-----BEGIN PGP MESSAGE-----')) return 'inline';
  return 'absent';
}

function extractArmored(parsed) {
  for (const att of parsed.attachments || []) {
    const body = typeof att.content === 'string' ? att.content : new TextDecoder().decode(att.content);
    if (body.includes('-----BEGIN PGP MESSAGE-----')) return body;
  }
  const m = /-----BEGIN PGP MESSAGE-----[\s\S]+?-----END PGP MESSAGE-----/.exec(parsed.text || '');
  return m ? m[0] : null;
}

// deliver() encrypts to exactly one key with no error handling — a sign-only key (no
// encryption subkey) throws there uncaught, which for a Cloudflare Email Worker means
// the whole `email()` invocation fails. For the 1:1 path that turns "recipient has a
// bad key" into a hard failure instead of a clean SMTP reject; for the group-alias
// fan-out loop it's worse — one bad member's key aborts delivery to every member after
// them in iteration order. Same root cause as the board/chat fix in workers/auth
// (readEncryptableKey there) — this worker doesn't share code with that one, so it
// gets its own copy of the same check.
async function canEncryptTo(pubkeyArmored) {
  try {
    const key = await openpgp.readKey({ armoredKey: pubkeyArmored });
    await key.getEncryptionKey();
    return true;
  } catch { return false; }
}

async function encryptedToRecipient(armored, recipientPubkey) {
  try {
    const key = await openpgp.readKey({ armoredKey: recipientPubkey });
    const keyIds = new Set([key.getKeyID().toHex(), ...key.getSubkeys().map(sk => sk.getKeyID().toHex())]);
    const msg = await openpgp.readMessage({ armoredMessage: armored });
    const targets = msg.getEncryptionKeyIDs().map(id => id.toHex());
    if (targets.every(t => /^0+$/.test(t))) return { ok: true };  // anonymous recipients
    return targets.some(t => keyIds.has(t))
      ? { ok: true }
      : { ok: false, why: `encrypted to a non-current key — stale recipient key?` };
  } catch (e) {
    return { ok: false, why: `unparseable pgp: ${e.message}` };
  }
}

export default {
  async email(message, env) {
    const to = message.to.toLowerCase();
    const from = message.from.toLowerCase();

    // resolve the recipient BEFORE parsing, so unknown addresses (catch-all spam)
    // are rejected without doing any work
    const rcpt = await lookupCrew(env, to);
    const alias = rcpt || env.N3XU5D_MAIL_URL ? null
      : await env.DB.prepare(`SELECT group_id, forward_to FROM group_aliases WHERE address = ? COLLATE NOCASE`).bind(to).first();
    if (!rcpt && !alias) { message.setReject('no such address'); return; }

    const raw = new Uint8Array(await new Response(message.raw).arrayBuffer());
    const parsed = await new PostalMime().parse(raw);
    const kind = pgpKind(parsed);
    const meta = {
      from: message.from,
      subject: parsed.subject || '(no subject)',
      date: parsed.date || new Date().toISOString(),
      pgp: kind,
    };

    // ── role address (abuse@, security@…): the co-op's, kept for admins, not encrypted ──
    // n3xu5d answers {role} for these (crates/web/src/role_mail.rs). Only the text goes;
    // attachments are counted, never sent.
    if (rcpt && rcpt.role) {
      // The topmost one only: each server adds its own above what was there, so any further
      // down came with the message and says whatever its sender liked.
      const checked = (parsed.headers || []).find(h => h.key === 'authentication-results');
      const auth = (checked?.value.toLowerCase().match(/\b(spf|dkim|dmarc)=[a-z]+/g) || []).join(' ');
      const res = await bridgePost(env, '/internal/mail/role', env.N3XU5D_MAIL_URL + '/role', {
        key: `role/${crypto.randomUUID()}`,
        to: rcpt.role,
        from: message.from,
        subject: meta.subject,
        date: String(meta.date),
        auth,
        // n3xu5d keeps 64 KiB and says so where it cuts; the rest needn't travel.
        text: plaintextBody(parsed, meta).split('\n\n').slice(1).join('\n\n').slice(0, 65 * 1024),
        attachments: (parsed.attachments || []).length,
      });
      if (!res.ok) throw new Error(`n3xu5d answered ${res.status} for role mail`);
      return;
    }

    // ── personal address (1:1) ────────────────────────────────────────────────
    if (rcpt) {
      const rcptKey = rcpt.pgp_pubkey || rcpt.data_pubkey;
      if (!rcptKey) { message.setReject('recipient has no key on file'); return; }
      if (!(await canEncryptTo(rcptKey))) {
        message.setReject('recipient\'s pgp key has no encryption subkey — it can sign but mail can\'t be encrypted to it; ask them to fix their key');
        return;
      }
      // crew↔crew must be PGP-encrypted to the recipient's current key
      const senderRow = rcpt.pgp_pubkey ? await lookupCrew(env, from) : null;
      const fromDomain = from.split('@')[1] || '';
      if (senderRow && senderAuthenticated(parsed, fromDomain)) {
        if (kind === 'absent') {
          message.setReject('n3xu5 policy: crew-to-crew mail must be PGP encrypted to ' + to);
          return;
        }
        const armored = extractArmored(parsed);
        const check = armored ? await encryptedToRecipient(armored, rcpt.pgp_pubkey)
                              : { ok: false, why: 'pgp indicated but no payload found' };
        if (!check.ok) { message.setReject('n3xu5 policy: pgp check failed — ' + check.why); return; }
      }
      await deliver(env, rcpt.user_id, rcpt.pgp_pubkey, rcpt.forward_to, parsed, meta, rcpt.data_pubkey);
      if (rcpt.forward_to) {
        const h = new Headers(); h.set('X-N3xu5-Stored', 'encrypted');
        await message.forward(rcpt.forward_to, h);
      }
      return;
    }

    // ── group alias (1:many fan-out) ──────────────────────────────────────────
    if (alias) {
      const members = await env.DB.prepare(
        `SELECT u.id AS user_id, u.pgp_pubkey, u.data_pubkey,
                (SELECT forward_to FROM crew_emails WHERE user_id = u.id LIMIT 1) AS forward_to
         FROM group_members gm JOIN users u ON u.id = gm.user_id
         WHERE gm.group_id = ? AND u.pgp_pubkey IS NOT NULL AND u.disabled = 0`)
        .bind(alias.group_id).all();
      const deliverable = [];
      for (const m of members.results) { if (await canEncryptTo(m.pgp_pubkey)) deliverable.push(m); }
      if (!deliverable.length) { message.setReject('group has no deliverable members'); return; }
      for (const m of deliverable) {
        await deliver(env, m.user_id, m.pgp_pubkey, m.forward_to, parsed, meta, m.data_pubkey);
        if (m.forward_to) {
          const h = new Headers(); h.set('X-N3xu5-Stored', 'encrypted');
          await message.forward(m.forward_to, h);   // each verified destination
        }
      }
      // optional external forward for the whole alias (e.g. a business inbox);
      // must be a verified Email Routing destination. Sent once, plaintext.
      if (alias.forward_to) {
        const h = new Headers(); h.set('X-N3xu5-Group', to);
        await message.forward(alias.forward_to, h);
      }
      return;
    }
  },
};

// Build the plaintext that actually gets encrypted for the body. Previously this
// was the full raw MIME source (headers, multipart boundaries, quoted-printable/
// base64-encoded parts) — correct for archival fidelity, but the webmail inline
// reader (mail.mjs `openMsg()`) does a naive Subject:/From:/Date:-then-blank-line
// split expecting a *simple* message, not a MIME tree. The mismatch meant both
// the inline reader AND the manual `gpg -d` download path showed a wall of raw
// MIME instead of readable text — encrypting the raw bytes made both paths
// equally unreadable, not just the inline one. This builds the simple shape both
// consumers actually expect, from the same PostalMime parse already done for the
// policy check above. Attachments and HTML formatting are not preserved by this
// trade-off — worth revisiting if attachment support (Phase 2 roadmap item) lands.
function plaintextBody(parsed, meta) {
  const body = parsed.text
    || (parsed.html ? parsed.html.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim() : '')
    || '(no readable body found)';
  return `Subject: ${meta.subject}\nFrom: ${meta.from}\nDate: ${meta.date}\n\n${body}`;
}

// encrypt the normalized body + metadata to one recipient's key, store ciphertext in R2, index in D1
// Encrypts to the PGP key AND, when the member has enrolled for passphrase unlock, their
// browser-generated data key (users.data_pubkey) — so gpg/C2-Panel keep working while the
// browser can read it with a passphrase. A data key that has gone bad is skipped, never
// fatal: the PGP key alone is always enough to deliver.
async function deliver(env, userId, pubkeyArmored, forwardTo, parsed, meta, dataPubkeyArmored) {
  const pubkey = pubkeyArmored ? [await openpgp.readKey({ armoredKey: pubkeyArmored })] : [];
  if (dataPubkeyArmored && await canEncryptTo(dataPubkeyArmored)) pubkey.push(await openpgp.readKey({ armoredKey: dataPubkeyArmored }));
  const bodyCipher = await openpgp.encrypt({
    message: await openpgp.createMessage({ text: plaintextBody(parsed, meta) }),
    encryptionKeys: pubkey,
    format: 'binary',
  });
  const metaCipher = await openpgp.encrypt({
    message: await openpgp.createMessage({ text: JSON.stringify(meta) }),
    encryptionKeys: pubkey,
  });
  const cipherBytes = bodyCipher instanceof Uint8Array ? bodyCipher : new Uint8Array(bodyCipher);
  const r2key = `${userId}/${crypto.randomUUID()}`;
  if (env.N3XU5D_MAIL_URL) {
    const res = await bridgePost(env, '/internal/mail', env.N3XU5D_MAIL_URL,
      { user_id: userId, key: r2key, enc_meta: metaCipher, body: b64(cipherBytes) });
    if (!res.ok) throw new Error(`n3xu5d answered ${res.status}`);
    // Each attachment as its own encrypted object under the message, its name and type sealed too.
    for (const att of parsed.attachments || []) {
      const content = typeof att.content === 'string' ? enc.encode(att.content) : new Uint8Array(att.content);
      const body = await openpgp.encrypt({
        message: await openpgp.createMessage({ binary: content }), encryptionKeys: pubkey, format: 'binary',
      });
      const name = await openpgp.encrypt({
        message: await openpgp.createMessage({ text: JSON.stringify({ name: att.filename || 'attachment', type: att.mimeType || '' }) }),
        encryptionKeys: pubkey,
      });
      const bytes = body instanceof Uint8Array ? body : new Uint8Array(body);
      const sent = await bridgePost(env, '/internal/mail', env.N3XU5D_MAIL_URL,
        { user_id: userId, key: `${userId}/${crypto.randomUUID()}`, enc_meta: name, body: b64(bytes), parent: r2key });
      if (!sent.ok) throw new Error(`n3xu5d answered ${sent.status} for an attachment`);
    }
    return;
  }
  await env.MAIL.put(r2key, cipherBytes);
  await env.DB.prepare(
    `INSERT INTO mail_objects (user_id, r2_key, enc_meta, size) VALUES (?, ?, ?, ?)`)
    .bind(userId, r2key, metaCipher, cipherBytes.length).run();
}

function b64(bytes) {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

// Signed with the ed25519 key only this worker holds (the MAIL_BRIDGE_KEY secret, a JWK made by
// `n3x mail-bridge keygen`), over n3xu5d's canonical message for internal requests
// (crates/auth/src/signed.rs in n3xu5-rs): method, path, time, nonce and the body's SHA-256.
async function bridgePost(env, path, url, payload) {
  const body = JSON.stringify(payload);
  const ts = Math.floor(Date.now() / 1000);
  const nonce = b64(crypto.getRandomValues(new Uint8Array(16))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  const message = `n3xu5-internal-v1\nPOST\n${path}\n${ts}\n${nonce}\n${await sha256hex(body)}`;
  const key = await crypto.subtle.importKey('jwk', JSON.parse(env.MAIL_BRIDGE_KEY), { name: 'Ed25519' }, false, ['sign']);
  const sig = new Uint8Array(await crypto.subtle.sign('Ed25519', key, enc.encode(message)));
  return fetch(url, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-N3xu5-Timestamp': String(ts), 'X-N3xu5-Nonce': nonce, 'X-N3xu5-Signature': b64(sig) },
    body,
  });
}
