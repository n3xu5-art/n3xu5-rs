// Extract the reference worker's browser modules (RS-21).
//
// The source of truth is what the reference worker answers over HTTP, not the text of
// src/index.js. We import the pinned worker the same way scripts/ref-server.mjs does and call
// worker.fetch() for each served path, writing the response body byte for byte.
//
// Run from the workspace root:
//   node scripts/extract-browser-modules.mjs          # extract, write static/
//   node scripts/extract-browser-modules.mjs --check  # verify, write nothing
//
// /md.mjs holds Node's `renderMarkdown.toString()` bytes (what this reference server answers).
// Production serves esbuild's reprint of the same function, whose formatting may differ; parity
// is checked against these Node/reference bytes.
import { readFileSync, writeFileSync, mkdirSync, existsSync, readdirSync, readlinkSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { register } from 'node:module';
import { extname } from 'node:path';

// The worker imports 'cloudflare:workers' (Durable Objects), which Node can't resolve.
register('data:text/javascript,' + encodeURIComponent(
  `export async function resolve(s,c,n){ if(s==='cloudflare:workers') return {url:'data:text/javascript,export class DurableObject{}',shortCircuit:true}; return n(s,c); }`));

const ROOT = new URL('../', import.meta.url);
const W = new URL('reference/workers/auth/', ROOT);
const STATIC = new URL('static/', ROOT);
if (!existsSync(W)) { console.error('reference/ missing — run `just ref-sync` first'); process.exit(2); }

// Served path -> destination (relative to static/), plus the source label for MANIFEST.json.
const MODULES = [
  { path: '/mail.mjs', file: 'js/mail.mjs', source: 'inline:MAIL_SCRIPT' },
  { path: '/udk.mjs', file: 'js/udk.mjs', source: 'inline:UDK_SCRIPT' },
  { path: '/keys.mjs', file: 'js/keys.mjs', source: 'inline:KEYS_SCRIPT' },
  { path: '/login.mjs', file: 'js/login.mjs', source: 'inline:LOGIN_SCRIPT' },
  { path: '/rewrap.mjs', file: 'js/rewrap.mjs', source: 'inline:REWRAP_SCRIPT' },
  { path: '/files.mjs', file: 'js/files.mjs', source: 'inline:FILES_SCRIPT' },
  { path: '/md.mjs', file: 'js/md.mjs', source: 'function:renderMarkdown' },
  { path: '/openpgp.min.mjs', file: 'vendor/openpgp.min.mjs', source: 'vendor:openpgp.min.mjs' },
  { path: '/argon2id.min.mjs', file: 'vendor/argon2id.min.mjs', source: 'vendor:argon2id.min.mjs' },
  { path: '/eff-wordlist.mjs', file: 'vendor/eff-wordlist.mjs', source: 'vendor:eff-wordlist.mjs' },
].sort((a, b) => a.path.localeCompare(b.path));

// ── ASSETS: the vendored modules, served the way [assets] would (same shim as ref-server) ──
const TYPES = { '.mjs': 'text/javascript; charset=utf-8', '.js': 'text/javascript; charset=utf-8' };
const ASSETS = { fetch: async req => {
  const p = new URL(req.url).pathname.replace(/^\/+/, '');
  const f = new URL('vendor/' + p, W);
  if (p.includes('..') || !existsSync(f)) return new Response('not found', { status: 404 });
  return new Response(readFileSync(f), { headers: { 'content-type': TYPES[extname(p)] || 'application/octet-stream' } });
} };

const worker = (await import(new URL('src/index.js', W).href)).default;

const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');

async function fetchAll() {
  const fetched = [];
  let failed = false;
  for (const m of MODULES) {
    const res = await worker.fetch(new Request('https://n3xu5.art' + m.path), { ASSETS });
    if (res.status !== 200) {
      console.error(`FAIL ${m.path}: reference answered ${res.status}`);
      failed = true;
      continue;
    }
    fetched.push({ ...m, bytes: Buffer.from(await res.arrayBuffer()), contentType: res.headers.get('content-type') });
  }
  return { fetched, failed };
}

function expectedManifest(fetched) {
  const files = {};
  for (const m of fetched) {
    files[m.path] = { file: m.file, content_type: m.contentType, source: m.source, sha256: sha256(m.bytes) };
  }
  return {
    note: '/md.mjs is the Node/reference `export ` + renderMarkdown.toString() bytes; production may serve esbuild\'s reprint.',
    reference: readlinkSync(new URL('reference', ROOT)).split('/').pop(),
    files,
  };
}

function expectedSums(fetched) {
  return fetched.map(m => `${sha256(m.bytes)}  ${m.file}`).sort((a, b) => a.slice(66).localeCompare(b.slice(66))).join('\n') + '\n';
}

function extract(fetched) {
  for (const dir of ['js', 'vendor']) mkdirSync(new URL(dir + '/', STATIC), { recursive: true });
  for (const m of fetched) writeFileSync(new URL(m.file, STATIC), m.bytes);
  writeFileSync(new URL('SHA256SUMS', STATIC), expectedSums(fetched));
  writeFileSync(new URL('MANIFEST.json', STATIC), JSON.stringify(expectedManifest(fetched), null, 2) + '\n');
  console.log(`extracted ${fetched.length} modules from reference ${readlinkSync(new URL('reference', ROOT)).split('/').pop()}`);
}

function check(fetched) {
  const problems = [];
  const want = new Map(fetched.map(m => [m.file, m]));
  const byPath = new Map(fetched.map(m => [m.path, m]));

  // On-disk bodies.
  for (const m of fetched) {
    const f = new URL(m.file, STATIC);
    if (!existsSync(f)) { problems.push(`missing file: static/${m.file}`); continue; }
    if (!readFileSync(f).equals(m.bytes)) problems.push(`body differs: static/${m.file}`);
  }

  // Extras under the two managed directories.
  for (const dir of ['js', 'vendor']) {
    const d = new URL(dir + '/', STATIC);
    if (!existsSync(d)) continue;
    for (const name of readdirSync(d)) {
      const file = `${dir}/${name}`;
      if (!want.has(file)) problems.push(`unexpected file: static/${file}`);
    }
  }

  // SHA256SUMS: exactly the expected entries, sorted by path.
  const sumsFile = new URL('SHA256SUMS', STATIC);
  if (!existsSync(sumsFile)) problems.push('missing file: static/SHA256SUMS');
  else {
    const got = readFileSync(sumsFile, 'utf8');
    const gotMap = new Map();
    for (const line of got.trimEnd().split('\n').filter(Boolean)) {
      const m = /^([0-9a-f]{64})  (.+)$/.exec(line);
      if (!m) { problems.push(`SHA256SUMS malformed line: ${line}`); continue; }
      gotMap.set(m[2], m[1]);
    }
    const wantPaths = [...want.keys()].sort();
    for (const m of fetched) {
      const have = gotMap.get(m.file);
      if (have === undefined) problems.push(`SHA256SUMS missing: ${m.file}`);
      else if (have !== sha256(m.bytes)) problems.push(`SHA256SUMS differs: ${m.file}`);
    }
    for (const p of gotMap.keys()) if (!want.has(p)) problems.push(`SHA256SUMS has unexpected entry: ${p}`);
    const gotPaths = [...gotMap.keys()].filter(p => want.has(p));
    if (gotPaths.join('\n') !== wantPaths.join('\n')) problems.push('SHA256SUMS entries are not sorted by path');
  }

  // MANIFEST.json: exactly the expected mapping.
  const manifestFile = new URL('MANIFEST.json', STATIC);
  if (!existsSync(manifestFile)) problems.push('missing file: static/MANIFEST.json');
  else {
    let got;
    try { got = JSON.parse(readFileSync(manifestFile, 'utf8')); } catch { problems.push('MANIFEST.json is not valid JSON'); got = null; }
    if (got) {
      const wantManifest = expectedManifest(fetched);
      for (const p of Object.keys(got.files || {})) if (!byPath.has(p)) problems.push(`MANIFEST.json has unexpected entry: ${p}`);
      for (const [p, entry] of Object.entries(wantManifest.files)) {
        const have = got.files && got.files[p];
        if (!have) { problems.push(`MANIFEST.json missing: ${p}`); continue; }
        for (const k of ['file', 'content_type', 'source', 'sha256']) {
          if (have[k] !== entry[k]) problems.push(`MANIFEST.json ${p}: ${k} is ${JSON.stringify(have[k])}, expected ${JSON.stringify(entry[k])}`);
        }
      }
    }
  }

  if (problems.length) {
    for (const p of problems) console.error('MISMATCH: ' + p);
    console.error(`${problems.length} mismatch(es)`);
    return false;
  }
  console.log(`static/ matches reference ${readlinkSync(new URL('reference', ROOT)).split('/').pop()} (${fetched.length} modules)`);
  return true;
}

const isCheck = process.argv.includes('--check');
const { fetched, failed } = await fetchAll();
if (failed) {
  console.error('refusing to continue: not every module answered 200');
  process.exit(2);
}
if (isCheck) process.exit(check(fetched) ? 0 : 1);
extract(fetched);
