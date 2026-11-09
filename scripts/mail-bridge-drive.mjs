// RS-41 interop driver: runs a copy of the reference `email-gate` with
// `deploy/email-gate-bridge.patch` applied, against an in-memory D1/R2 shim, and delivers one
// message. The patched worker asks a running n3xu5d who the address belongs to, encrypts to
// those keys and POSTs the signed ciphertext there. `crates/web/tests/mail_bridge.rs` runs this, then checks
// what n3xu5d stored.
//
//   node scripts/mail-bridge-drive.mjs <patched email-gate index.js> <args.json>
//
// args.json: { url, host, jwk, address }. Prints one JSON line:
// { reject, r2key, logged }.
import { readFileSync } from 'node:fs';
import { request } from 'node:http';

const [, , workerPath, argsPath] = process.argv;
const args = JSON.parse(readFileSync(argsPath, 'utf8'));

// n3xu5d picks its tenant from Host, and node's fetch won't send a custom one.
let r2key = null;
const attachments = [];
globalThis.fetch = (url, init) => new Promise((resolve, reject) => {
  const u = new URL(url);
  if (u.pathname === '/internal/mail') {
    const sent = JSON.parse(init.body);
    if (sent.parent) attachments.push(sent.key); else r2key = sent.key;
  }
  const req = request({ hostname: u.hostname, port: u.port, path: u.pathname, method: init.method,
    headers: { ...init.headers, host: args.host } }, res => {
    const chunks = [];
    res.on('data', c => chunks.push(c));
    res.on('end', () => resolve(new Response(Buffer.concat(chunks), { status: res.statusCode })));
  });
  req.on('error', reject);
  req.end(init.body);
});

const logged = [];
console.error = (...a) => logged.push(a.join(' '));

// Nothing may touch the old site's stores.
const unused = () => { throw new Error('the old stores were used'); };
const env = {
  DB: { prepare: unused },
  MAIL: { put: unused },
  N3XU5D_MAIL_URL: args.url,
  MAIL_BRIDGE_KEY: args.jwk,
};

const raw = [
  'From: Someone <someone@example.org>',
  `To: ${args.address}`,
  'Subject: Hello bridge',
  'Date: Thu, 30 Oct 2026 12:00:00 +0000',
  'MIME-Version: 1.0',
  'Content-Type: multipart/mixed; boundary="b1"',
  '',
  '--b1',
  'Content-Type: text/plain; charset=utf-8',
  '',
  'The body, only ever plaintext inside email-gate.',
  '--b1',
  'Content-Type: application/octet-stream; name="data.bin"',
  'Content-Disposition: attachment; filename="data.bin"',
  'Content-Transfer-Encoding: base64',
  '',
  Buffer.from([0, 1, 2, 250, 251, 252, 13, 10]).toString('base64'),
  '--b1--',
  '',
].join('\r\n');
let reject = null;
const message = {
  to: args.address,
  from: 'someone@example.org',
  raw: new Blob([raw]).stream(),
  setReject: r => { reject = r; },
  forward: async () => {},
};

const worker = (await import(new URL(`file://${workerPath}`).href)).default;
await worker.email(message, env);
process.stdout.write(JSON.stringify({ reject, r2key, attachments, logged }) + '\n');
