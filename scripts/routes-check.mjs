#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const ROUTES_FILE = path.join(ROOT, 'docs', 'routes.json');
const REF = path.join(ROOT, 'reference', 'workers');

const WORKERS = ['auth', 'email-gate', 'management-portal', 'n3xu5-home', 'n3xu5-pages'];
const SOURCES = Object.fromEntries(WORKERS.map(w => [w, path.join(REF, w, 'src', 'index.js')]));
const REQUIRED_KEYS = ['worker', 'method', 'path', 'handler', 'auth', 'body', 'inputs', 'response', 'rate_limit', 'tables', 'buckets', 'port', 'source', 'notes'];
const ALLOWED = {
  worker: new Set(WORKERS),
  method: new Set(['GET', 'POST', 'PUT', 'DELETE', 'PATCH', 'ANY', 'EMAIL']),
  auth: new Set(['anon', 'user', 'crew', 'admin', 'oidc-bearer', 'rp-secret', 'basic', 'pgp-stage']),
  body: new Set(['none', 'form', 'json', 'form|json', 'multipart', 'bytes']),
  response: new Set(['page', 'redirect', 'json', 'bytes', 'zip', 'module', 'none']),
  rate_limit: new Set([null, 'RL_AUTH', 'RL_MSG']),
  port: new Set(['yes', 'no:D-8', 'no:D-9']),
};
const METHOD_ORDER = ['ANY', 'DELETE', 'EMAIL', 'GET', 'PATCH', 'POST', 'PUT'];
const IGNORED = new Map([
  ['/ws', 'Durable Object internal WebSocket path, never a Worker route'],
]);

const errors = [];
const fail = msg => errors.push(msg);

function readJson(file) {
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); }
  catch (e) { fail(`${path.relative(ROOT, file)}: ${e.message}`); return null; }
}

const routes = readJson(ROUTES_FILE);
if (!Array.isArray(routes)) {
  fail('docs/routes.json must be a JSON array');
  process.exit(report());
}

const sourceLines = {};
for (const w of WORKERS) {
  const file = SOURCES[w];
  if (!fs.existsSync(file)) { fail(`missing reference source ${path.relative(ROOT, file)}`); continue; }
  sourceLines[w] = fs.readFileSync(file, 'utf8').split('\n');
}

function sourceLine(route) {
  const m = /^(auth|email-gate|management-portal|n3xu5-home|n3xu5-pages)\/src\/index\.js:(\d+)$/.exec(route.source || '');
  if (!m) return null;
  const lines = sourceLines[m[1]];
  return lines ? { worker: m[1], line: Number(m[2]), text: lines[Number(m[2]) - 1] || '' } : null;
}

function shape(p) {
  return String(p).split('/').map(seg => seg.startsWith(':') ? ':' : seg).join('/');
}
function samePath(a, b) {
  return a === b || shape(a) === shape(b);
}
function isPrefix(prefix, p) {
  return p === prefix || p.startsWith(prefix) || shape(p).startsWith(shape(prefix));
}
function methodMatches(want, have) {
  return want === 'ANY' || have === 'ANY' || want === have;
}
function covered(candidate) {
  return routes.some(r => {
    if (candidate.method && !methodMatches(candidate.method, r.method)) return false;
    if (candidate.prefix) return isPrefix(candidate.path, r.path);
    return samePath(candidate.path, r.path);
  });
}

function extractCandidates(worker, text) {
  const out = [];
  const add = (method, p, source, prefix = false) => {
    if (!p || !p.startsWith('/') && p !== '*') return;
    out.push({ method, path: p, source, prefix });
  };
  const patterns = [
    [/pathname\s*===\s*'([^']+)'/g, 'ANY'],
    [/pathname\s*===\s*"([^"]+)"/g, 'ANY'],
    [/pathname\.startsWith\('([^']+)'\)/g, 'ANY', true],
    [/\bp\s*===\s*'([^']+)'/g, 'ANY'],
    [/\bp\s*===\s*P\s*\+\s*'([^']+)'/g, 'ANY', false, true],
    [/route\s*===\s*'([A-Z]+)\s+(\/[^']*)'/g, 'METHOD'],
    [/case\s+'([A-Z]+)\s+(\/[^']*)'/g, 'METHOD'],
    [/'([A-Z]+)\s+(\/[^']*)'\s*:/g, 'METHOD'],
  ];
  for (const [re, kind, prefix, project] of patterns) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(text))) {
      const line = text.slice(0, m.index).split('\n').length;
      if (kind === 'METHOD') add(m[1], m[2], `${worker}/src/index.js:${line}`);
      else if (project) add('ANY', '/project/:id' + m[1], `${worker}/src/index.js:${line}`);
      else add(kind, m[1], `${worker}/src/index.js:${line}`, !!prefix);
    }
  }
  const regexRoutes = [
    ["/^\\/board\\/f\\/(\\d+)$/", ['/board/f/:id']],
    ["/^\\/board\\/t\\/(\\d+)$/", ['/board/t/:id']],
    ["/^\\/board\\/t\\/(\\d+)\\/mod$/", ['/board/t/:id/mod']],
    ["/^\\/board\\/t\\/(\\d+)\\/delete$/", ['/board/t/:id/delete']],
    ["/^\\/board\\/p\\/(\\d+)\\/(edit|delete)$/", ['/board/p/:id/edit', '/board/p/:id/delete']],
    ["/^\\/chat\\/(\\d+)\\/ws$/", ['/chat/:id/ws']],
    ["/^\\/chat\\/(\\d+)$/", ['/chat/:id']],
    ["/^\\/cal\\/event\\/(\\d+)\\.ics$/", ['/cal/event/:id.ics']],
    ["/^\\/cal\\/([a-z0-9_-]+)\\.ics$/i", ['/cal/:project.ics']],
    ["/^\\/cal\\/me\\/([A-Za-z0-9_-]+)\\.ics$/i", ['/cal/me/:token.ics']],
    ["/^\\/p\\/([a-z0-9_-]{1,32})\\/?$/i", ['/p/:slug']],
    ["/^\\/ws$/", ['/ws']],
  ];
  for (const [needle, paths] of regexRoutes) {
    let idx = text.indexOf(needle);
    while (idx !== -1) {
      const line = text.slice(0, idx).split('\n').length;
      for (const p of paths) add('ANY', p, `${worker}/src/index.js:${line}`);
      idx = text.indexOf(needle, idx + needle.length);
    }
  }
  return out;
}

function checkShape() {
  const seen = new Set();
  routes.forEach((r, i) => {
    const at = `routes[${i}] ${r && r.worker} ${r && r.method} ${r && r.path}`;
    if (!r || typeof r !== 'object' || Array.isArray(r)) { fail(`${at}: not an object`); return; }
    const keys = Object.keys(r);
    if (keys.join('\u0000') !== REQUIRED_KEYS.join('\u0000')) {
      fail(`${at}: keys must be exactly ${REQUIRED_KEYS.join(', ')} in order (got ${keys.join(', ')})`);
    }
    for (const k of ['worker', 'method', 'path', 'handler', 'auth', 'body', 'response', 'port', 'source', 'notes']) {
      if (typeof r[k] !== 'string') fail(`${at}: ${k} must be a string`);
    }
    if (!ALLOWED.worker.has(r.worker)) fail(`${at}: invalid worker`);
    if (!ALLOWED.method.has(r.method)) fail(`${at}: invalid method ${r.method}`);
    if (!ALLOWED.auth.has(r.auth)) fail(`${at}: invalid auth ${r.auth}`);
    if (!ALLOWED.body.has(r.body)) fail(`${at}: invalid body ${r.body}`);
    if (!ALLOWED.response.has(r.response)) fail(`${at}: invalid response ${r.response}`);
    if (!ALLOWED.rate_limit.has(r.rate_limit)) fail(`${at}: invalid rate_limit ${r.rate_limit}`);
    if (!ALLOWED.port.has(r.port)) fail(`${at}: invalid port ${r.port}`);
    if (!r.path.startsWith('/') && r.path !== '*') fail(`${at}: path must start with / (or be *)`);
    if (!r.inputs || typeof r.inputs !== 'object' || Array.isArray(r.inputs)) fail(`${at}: inputs must be an object`);
    else {
      if (Object.keys(r.inputs).join('\u0000') !== 'query\u0000form\u0000json') fail(`${at}: inputs keys must be query, form, json`);
      for (const k of ['query', 'form', 'json']) {
        if (!Array.isArray(r.inputs[k]) || r.inputs[k].some(v => typeof v !== 'string')) fail(`${at}: inputs.${k} must be an array of strings`);
      }
    }
    if (!Array.isArray(r.tables) || r.tables.some(v => typeof v !== 'string')) fail(`${at}: tables must be an array of strings`);
    else if (r.tables.join('\u0000') !== [...r.tables].sort().join('\u0000')) fail(`${at}: tables must be sorted`);
    if (!Array.isArray(r.buckets) || r.buckets.some(v => typeof v !== 'string')) fail(`${at}: buckets must be an array of strings`);
    else if (r.buckets.join('\u0000') !== [...r.buckets].sort().join('\u0000')) fail(`${at}: buckets must be sorted`);
    const src = sourceLine(r);
    if (!src) fail(`${at}: source must name an existing worker source and line`);
    else if (src.worker !== r.worker) fail(`${at}: source worker does not match worker`);
    const dup = `${r.worker}\u0000${r.method}\u0000${r.path}`;
    if (seen.has(dup)) fail(`${at}: duplicate method+path`);
    seen.add(dup);
  });
}

function checkSort() {
  const workerIndex = Object.fromEntries(WORKERS.map((w, i) => [w, i]));
  const key = p => p.replace(/\.mjs$/, '/');
  for (let i = 1; i < routes.length; i++) {
    const a = routes[i - 1], b = routes[i];
    const wa = workerIndex[a.worker], wb = workerIndex[b.worker];
    if (wa > wb) fail(`sort: ${b.worker} appears after ${a.worker}`);
    if (wa !== wb) continue;
    const ka = key(a.path), kb = key(b.path);
    if (ka > kb) fail(`sort: ${a.path} (${a.method}) must come after ${b.path} (${b.method})`);
    else if (ka === kb && a.path !== b.path && a.path.length > b.path.length) {
      fail(`sort: ${a.path} (${a.method}) must come after ${b.path} (${b.method})`);
    } else if (ka === kb && a.path === b.path && METHOD_ORDER.indexOf(a.method) > METHOD_ORDER.indexOf(b.method)) {
      fail(`sort: ${a.path} method ${a.method} must come after ${b.method}`);
    }
  }
}

function checkAccuracy() {
  routes.forEach((r, i) => {
    const src = sourceLine(r);
    if (!src) return;
    const at = `routes[${i}] ${r.method} ${r.path}`;
    const text = src.text.replace(/\\\//g, '/');
    const prefix = r.path.includes(':') ? r.path.slice(0, r.path.indexOf(':')) : r.path;
    const needles = [r.path, prefix, r.handler, `${r.method} ${r.path}`].filter(Boolean);
    if (!needles.some(n => text.includes(n))) {
      fail(`${at}: ${r.source} does not contain the path, its static prefix, the handler, or the method+path`);
    }
  });
}

function checkCompleteness() {
  for (const w of WORKERS) {
    if (!sourceLines[w]) continue;
    const text = sourceLines[w].join('\n');
    const seen = new Set();
    for (const c of extractCandidates(w, text)) {
      if (IGNORED.has(c.path)) continue;
      const key = `${c.method}\u0000${c.path}\u0000${c.prefix}`;
      if (seen.has(key)) continue;
      seen.add(key);
      if (!covered(c)) {
        const where = c.source || `${w}/src/index.js`;
        fail(`completeness: ${where} has ${c.method || 'ANY'} ${c.path}${c.prefix ? ' (prefix)' : ''}, not covered by routes.json`);
      }
    }
  }
}

function report() {
  if (errors.length) {
    for (const e of errors) console.error(e);
    console.error(`\n${errors.length} problem${errors.length === 1 ? '' : 's'}`);
    return 1;
  }
  console.log(`ok: ${routes.length} routes`);
  return 0;
}

checkShape();
checkSort();
checkAccuracy();
checkCompleteness();
process.exit(report());
