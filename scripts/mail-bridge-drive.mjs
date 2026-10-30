// RS-41 interop driver: runs a copy of the reference `email-gate` with
// `deploy/email-gate-bridge.patch` applied, against an in-memory D1/R2 shim, and delivers one
// message. The patched worker encrypts it to the recipient's key and POSTs the signed
// ciphertext to a running n3xu5d. `crates/web/tests/mail_bridge.rs` runs this, then checks
// what n3xu5d stored.
//
//   node scripts/mail-bridge-drive.mjs <patched email-gate index.js> <args.json>
//
// args.json: { url, host, jwk, user_id, address, pgp_pubkey }. Prints one JSON line:
// { reject, r2key, logged }.
import { readFileSync } from 'node:fs';
import { request } from 'node:http';

const [, , workerPath, argsPath] = process.argv;
const args = JSON.parse(readFileSync(argsPath, 'utf8'));

// n3xu5d picks its tenant from Host, and node's fetch won't send a custom one.
globalThis.fetch = (url, init) => new Promise((resolve, reject) => {
  const u = new URL(url);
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

const objects = new Map();
let r2key = null;
const DB = {
  prepare(sql) {
    let bound = [];
    const stmt = {
      bind(...v) { bound = v; return stmt; },
      async first() {
        if (sql.includes('FROM crew_emails ce JOIN users u'))
          return bound[0].toLowerCase() === args.address
            ? { address: args.address, user_id: args.user_id, forward_to: null, pgp_pubkey: args.pgp_pubkey, data_pubkey: null }
            : null;
        return null; // group_aliases, sender lookups
      },
      async all() { return { results: [] }; },
      async run() { if (sql.includes('INSERT INTO mail_objects')) r2key = bound[1]; return {}; },
    };
    return stmt;
  },
};
const env = {
  DB,
  MAIL: { put: async (k, v) => { objects.set(k, v); } },
  N3XU5D_MAIL_URL: args.url,
  MAIL_BRIDGE_KEY: args.jwk,
};

const raw = [
  'From: Someone <someone@example.org>',
  `To: ${args.address}`,
  'Subject: Hello bridge',
  'Date: Thu, 30 Oct 2026 12:00:00 +0000',
  'Content-Type: text/plain; charset=utf-8',
  '',
  'The body, only ever plaintext inside email-gate.',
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
process.stdout.write(JSON.stringify({ reject, r2key, logged }) + '\n');
