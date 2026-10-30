// JS reference server (RS-02): the REAL n3xu5 auth worker (reference/workers/auth/src/index.js,
// pinned by `just ref-sync`) served over plain HTTP on 127.0.0.1, against an in-memory SQLite
// built from schema.sql + every migration, in-memory R2 buckets, and scenarios/seed.json.
// No Cloudflare, no network: every outbound fetch the worker attempts is refused.
//
// Shims are lifted from reference/workers/auth/scripts/web-smoke.mjs and widened to what the
// worker actually calls (DB.prepare/batch, R2 get/put/delete, ASSETS.fetch, rate limiters).
//
// Run from the workspace root:  node scripts/ref-server.mjs [--port 8787]
// Test-only endpoint: POST /__test/reset rebuilds DB + buckets + limiters from the seed.
import { DatabaseSync } from 'node:sqlite';
import { readFileSync, readdirSync, existsSync, readlinkSync } from 'node:fs';
import { createServer } from 'node:http';
import { createHash, pbkdf2Sync, randomBytes } from 'node:crypto';
import { register } from 'node:module';
import { extname } from 'node:path';

// The worker imports 'cloudflare:workers' (Durable Objects), which Node can't resolve.
register('data:text/javascript,' + encodeURIComponent(
  `export async function resolve(s,c,n){ if(s==='cloudflare:workers') return {url:'data:text/javascript,export class DurableObject{}',shortCircuit:true}; return n(s,c); }`));

const ROOT = new URL('../', import.meta.url);
const W = new URL('reference/workers/auth/', ROOT);
if (!existsSync(W)) { console.error('reference/ missing — run `just ref-sync` first'); process.exit(2); }
const read = p => readFileSync(new URL(p, W), 'utf8');
const seed = JSON.parse(readFileSync(new URL('scenarios/seed.json', ROOT), 'utf8'));
const pin = readlinkSync(new URL('reference', ROOT)).split('/').pop();
const port = Number((process.argv.join(' ').match(/--port[ =](\d+)/) || [])[1] || 8787);

// ── routes: exactly the n3xu5.art patterns the auth worker owns in production ──────────────
const toml = read('wrangler.toml');
const prodToml = toml.slice(0, toml.indexOf('[env.staging]'));
const routes = [...prodToml.matchAll(/pattern = "n3xu5\.art(\/[^"]*)"/g)].map(m => m[1]);
const routed = path => routes.some(r => r.endsWith('*') ? path.startsWith(r.slice(0, -1)) : path === r);

// ── state ────────────────────────────────────────────────────────────────────────────────
let db, buckets, windows;
function reset() {
  db = new DatabaseSync(':memory:');
  db.exec(read('schema.sql'));
  for (const f of readdirSync(new URL('migrations/', W)).sort()) {
    try { db.exec(read('migrations/' + f)); } catch { /* column already in schema.sql — same tolerance as web-smoke */ }
  }
  const ins = (t, o) => db.prepare(`INSERT INTO ${t} (${Object.keys(o)}) VALUES (${Object.keys(o).map(() => '?')})`).run(...Object.values(o));
  const ids = {};
  for (const u of seed.users) {
    let passHash = 'x';
    if (u.password) {
      const salt = randomBytes(16);
      passHash = `pbkdf2$100000$${salt.toString('base64')}$${pbkdf2Sync(u.password, salt, 100000, 32, 'sha256').toString('base64')}`;
    }
    ids[u.handle] = Number(ins('users', { handle: u.handle, pass_hash: passHash, role: u.role }).lastInsertRowid);
    if (u.session) ins('sessions', { token_hash: createHash('sha256').update(u.session).digest('hex'), user_id: ids[u.handle], stage: 'full', expires_at: 9999999999 });
  }
  for (const c of seed.crew_emails || []) ins('crew_emails', { address: c.address, user_id: ids[c.handle], forward_to: c.forward_to });
  buckets = { MAIL: new Map(), PAGES: new Map(), FILES: new Map() };
  // Mail fixtures (webmail, RS-33): the same rows and objects seed.rs gives n3xu5d.
  const mail = (handle, i, receivedAt, read, deletedAt, body) => {
    const key = `${ids[handle]}/seed-${String(i).padStart(4, '0')}`;
    buckets.MAIL.set(key, { bytes: new Uint8Array(body), httpMetadata: {}, customMetadata: {}, uploaded: new Date() });
    ins('mail_objects', { user_id: ids[handle], r2_key: key, size: body.length, received_at: receivedAt,
      read: read ? 1 : 0, deleted_at: deletedAt ?? null,
      enc_meta: `-----BEGIN PGP MESSAGE-----\n\nseed ${i}\n-----END PGP MESSAGE-----` });
  };
  let n = 0;
  for (const m of seed.mail || []) mail(m.handle, n++, m.received_at, m.read, m.deleted_at, Buffer.from(m.body, 'base64'));
  for (const b of seed.mail_bulk || [])
    for (let j = 0; j < b.count; j++) mail(b.handle, n++, b.start + j * b.step, j % 3 === 0, null, Buffer.from(`\xc1bulk ${j}`, 'latin1'));
  windows = new Map();
}

// ── D1 shim (web-smoke's, plus batch) ────────────────────────────────────────────────────
const stmt = sql => { let a = []; const o = {
  bind: (...x) => { a = x; return o; },
  first: async (col) => { const row = db.prepare(sql).get(...a) ?? null; return col && row ? row[col] : row; },
  all: async () => ({ results: db.prepare(sql).all(...a) }),
  raw: async () => db.prepare(sql).all(...a).map(Object.values),
  run: async () => { const r = db.prepare(sql).run(...a); return { meta: { changes: Number(r.changes), last_row_id: Number(r.lastInsertRowid) } }; },
}; return o; };
const D1 = {
  prepare: stmt,
  batch: async stmts => { const out = []; db.exec('BEGIN'); try { for (const s of stmts) out.push(await s.run()); db.exec('COMMIT'); } catch (e) { db.exec('ROLLBACK'); throw e; } return out; },
  exec: async sql => { db.exec(sql); return { count: 1 }; },
};

// ── R2 shim ──────────────────────────────────────────────────────────────────────────────
const toBytes = async v => v == null ? new Uint8Array() : typeof v === 'string' ? new TextEncoder().encode(v)
  : v instanceof Uint8Array ? v : v instanceof ArrayBuffer ? new Uint8Array(v)
  : new Uint8Array(await new Response(v).arrayBuffer());
const r2 = name => ({
  get: async key => { const o = buckets[name].get(key); if (!o) return null;
    return { key, size: o.bytes.length, httpMetadata: o.httpMetadata, customMetadata: o.customMetadata, uploaded: o.uploaded,
      body: new Response(o.bytes).body, text: async () => new TextDecoder().decode(o.bytes),
      arrayBuffer: async () => o.bytes.buffer.slice(o.bytes.byteOffset, o.bytes.byteOffset + o.bytes.length) }; },
  head: async key => { const o = buckets[name].get(key); return o ? { key, size: o.bytes.length, uploaded: o.uploaded } : null; },
  put: async (key, value, opts = {}) => { const bytes = await toBytes(value);
    buckets[name].set(key, { bytes, httpMetadata: opts.httpMetadata || {}, customMetadata: opts.customMetadata || {}, uploaded: new Date() });
    return { key, size: bytes.length }; },
  delete: async keys => { for (const k of [].concat(keys)) buckets[name].delete(k); },
  list: async ({ prefix = '' } = {}) => ({ objects: [...buckets[name]].filter(([k]) => k.startsWith(prefix)).map(([k, o]) => ({ key: k, size: o.bytes.length, uploaded: o.uploaded })), truncated: false }),
});

// ── ASSETS: the vendored browser modules, served the way [assets] would ──────────────────
const TYPES = { '.mjs': 'text/javascript; charset=utf-8', '.js': 'text/javascript; charset=utf-8' };
const ASSETS = { fetch: async req => {
  const p = new URL(req.url).pathname.replace(/^\/+/, '');
  const f = new URL('vendor/' + p, W);
  if (p.includes('..') || !existsSync(f)) return new Response('not found', { status: 404 });
  return new Response(readFileSync(f), { headers: { 'content-type': TYPES[extname(p)] || 'application/octet-stream' } });
} };

// ── rate limiters: fixed window per key, config from the seed (mirrors wrangler.toml) ─────
const limiter = name => ({ limit: async ({ key }) => {
  const { limit, period } = seed.rate_limits[name]; const now = Date.now(); const k = name + '|' + key;
  const w = windows.get(k);
  if (!w || now - w.start >= period * 1000) { windows.set(k, { start: now, n: 1 }); return { success: true }; }
  w.n += 1; return { success: w.n <= limit };
} });

// ── no network: the reference must never talk to Resend, WKD hosts, or anything else ──────
globalThis.fetch = async (u) => { console.error(`  [ref-server] blocked outbound fetch: ${String(u).split('?')[0]}`); return new Response('', { status: 404 }); };

const env = () => ({
  ...seed.env, DB: D1, MAIL: r2('MAIL'), PAGES: r2('PAGES'), FILES: r2('FILES'), ASSETS,
  RL_AUTH: limiter('RL_AUTH'), RL_MSG: limiter('RL_MSG'),
  CHAT_ROOMS: { idFromName: () => ({}), get: () => ({ fetch: async () => new Response('chat is not part of the reference (D-8)', { status: 501 }) }) },
});

reset();
const worker = (await import(new URL('src/index.js', W).href)).default;
// The two public workers on the same zone (RS-32), routed as Cloudflare does: the auth
// worker's routes on the apex, n3xu5-home for the rest of the apex, n3xu5-pages for
// `*.n3xu5.art`. They share the auth worker's D1 and PAGES bucket.
const homeWorker = (await import(new URL('../n3xu5-home/src/index.js', W).href)).default;
const pagesWorker = (await import(new URL('../n3xu5-pages/src/index.js', W).href)).default;

createServer(async (req, res) => {
  try {
    const chunks = []; for await (const c of req) chunks.push(c);
    const body = Buffer.concat(chunks);
    if (req.method === 'POST' && req.url === '/__test/reset') { reset(); res.writeHead(204).end(); return; }
    const host = (req.headers.host || 'n3xu5.art').replace(/:\d+$/, '');
    const path = req.url.split('?')[0];
    const apex = host === 'n3xu5.art';
    const memberSite = /^[^.]+\.n3xu5\.art$/.test(host) && host !== 'sso.n3xu5.art';
    const target = apex && routed(path) ? worker : apex ? homeWorker : memberSite ? pagesWorker : null;
    if (!target) {
      res.writeHead(404, { 'content-type': 'text/plain' }).end(`not routed to a worker in the reference server: ${host}${path}\n`);
      return;
    }
    const headers = new Headers();
    for (const [k, v] of Object.entries(req.headers)) if (k !== 'host') headers.set(k, Array.isArray(v) ? v.join(', ') : v);
    const request = new Request(`https://${host}${req.url}`, {
      method: req.method, headers, redirect: 'manual',
      body: ['GET', 'HEAD'].includes(req.method) ? undefined : body,
    });
    const r = await target.fetch(request, env(), { waitUntil: p => Promise.resolve(p).catch(() => {}), passThroughOnException() {} });
    const out = {};
    r.headers.forEach((v, k) => { if (k !== 'set-cookie') out[k] = v; });
    const cookies = r.headers.getSetCookie();
    if (cookies.length) out['set-cookie'] = cookies;
    res.writeHead(r.status, out).end(Buffer.from(await r.arrayBuffer()));
  } catch (e) {
    console.error('  [ref-server] worker threw:', e);
    res.writeHead(500, { 'content-type': 'text/plain' }).end('reference server error\n');
  }
}).listen(port, '127.0.0.1', () => console.log(`ref-server: n3xu5 auth worker @ ${pin} on http://127.0.0.1:${port} (${routes.length} routes)`));
