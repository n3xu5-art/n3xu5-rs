#!/usr/bin/env node
// Every route in docs/ROUTES-RS.md, against a local n3xu5d in test mode, with hostile input,
// as a guest and as seeded members; and every HTML page it gets back, against plain
// accessibility rules. Prints findings and writes them as JSON.
//
//   node scripts/hostile-routes.mjs http://127.0.0.1:8097 [--json out.json] [--site n3xu5.localhost]
//
// Test mode only: it posts junk to every POST route, and resets the seed (/__test/reset) after
// each one that a member could have changed something with. Never point it at a real server; it
// refuses anything but a loopback address.
//
// What counts as a finding:
//   - a 5xx, or no answer within 5 s;
//   - a hostile marker sent in and echoed back unescaped in HTML;
//   - a redirect to a host that came from the request (an open redirect);
//   - a cross-site form POST (foreign Origin) answered 2xx with anything but the page a GET
//     shows: the origin check may be missing (read the handler: some answers need a secret code);
//   - a 20 MB POST answered with anything but 4xx;
//   - on an HTML page: no <title>, no lang, no <h1>, an unlabelled field, an image with no alt,
//     a link or button with no words, a repeated id, no viewport.

import http from 'node:http';
import fs from 'node:fs';

const base = new URL(process.argv[2] || 'http://127.0.0.1:8097');
if (!['127.0.0.1', 'localhost', '[::1]'].includes(base.hostname) && !base.hostname.endsWith('.localhost')) {
  console.error('refusing: not a loopback address');
  process.exit(2);
}
const arg = (k, d) => { const i = process.argv.indexOf(k); return i > 0 ? process.argv[i + 1] : d; };
const SITE = arg('--site', 'n3xu5.localhost');
const IDP = arg('--idp', 'sso.n3xu5.art');
const OUT = arg('--json', null);

const MARK = 'zq9<svg/onload=alert(7)>';
const VALUES = ['1', '0', '-1', '99999999999999999999', '../../../../etc/passwd', '%00', MARK, 'x'.repeat(3000), 'é名🙂', '%ff%fe', 'null', '[]'];
const QUERY_KEYS = ['q', 'g', 'p', 'm', 'from', 'id', 'next', 'return_to', 'redirect_uri', 'to', 'path', 'map', 'seats', 'view', 'month', 'page'];
const EVIL = 'https://evil.example/x';

const routes = fs.readFileSync(new URL('../docs/ROUTES-RS.md', import.meta.url), 'utf8')
  .split('\n')
  .map((l) => l.match(/^\| (GET|POST|PUT|DELETE|ANY|OPTIONS) \| `([^`]+)` \| `[^`]*` \| `([^`]*)` \| (\w+) \|/))
  .filter(Boolean)
  .map(([, method, path, where, host]) => ({ method, path, where, host }))
  .filter((r) => r.host !== 'any');

function request(method, path, { host, cookie, headers = {}, body } = {}) {
  return new Promise((resolve) => {
    const t0 = Date.now();
    const req = http.request({
      host: base.hostname, port: base.port, method, path,
      headers: { host: `${host}:${base.port}`, ...(cookie ? { cookie } : {}), ...headers,
        ...(body ? { 'content-length': Buffer.byteLength(body) } : {}) },
      timeout: 5000,
      agent: false,
    }, (res) => {
      const chunks = [];
      let size = 0;
      res.on('data', (c) => { size += c.length; if (size < 4e6) chunks.push(c); });
      res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, body: Buffer.concat(chunks).toString('utf8'), ms: Date.now() - t0 }));
    });
    req.on('timeout', () => { req.destroy(); resolve({ status: 0, headers: {}, body: '', ms: Date.now() - t0, timeout: true }); });
    req.on('socket', (sock) => sock.once('error', () => {}));
    req.on('error', (e) => resolve({ status: 0, headers: {}, body: String(e), ms: Date.now() - t0, error: true }));
    if (body) req.write(body);
    req.end();
  });
}

const findings = [];
const seen = new Set();
function find(kind, route, detail) {
  const key = `${kind} ${route}`;
  if (seen.has(key)) return;
  seen.add(key);
  findings.push({ kind, route, detail });
}

const who = [
  { name: 'guest', cookie: null },
  { name: 'alice', cookie: 'n3xu5_session=alice' },
  { name: 'root', cookie: 'n3xu5_session=root' },
];
const hostFor = (r) => (r.host === 'idp' ? IDP : SITE);
const fill = (path, v) => path.replace(/\{[^}]+\}/g, encodeURIComponent(v));

function checkHtml(route, res) {
  const ct = String(res.headers['content-type'] || '');
  if (!ct.includes('text/html') || res.status !== 200) return;
  const b = res.body;
  const where = route;
  if (!/<title>[^<]+<\/title>/i.test(b)) find('a11y: no title', where, '');
  if (!/<html[^>]*\blang=/i.test(b)) find('a11y: no lang', where, '');
  if (!/<h1[\s>]/i.test(b)) find('a11y: no h1', where, '');
  if (!/name="viewport"/i.test(b)) find('ux: no viewport', where, '');
  const ids = [...b.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]);
  const dup = ids.filter((x, i) => ids.indexOf(x) !== i);
  if (dup.length) find('a11y: repeated id', where, [...new Set(dup)].slice(0, 5).join(', '));
  const labels = new Set([...b.matchAll(/<label[^>]*\bfor="([^"]+)"/g)].map((m) => m[1]));
  // A field wrapped by a <label>...</label> counts as labelled.
  const wrapped = [...b.matchAll(/<label\b[^>]*>([\s\S]*?)<\/label>/g)].map((m) => m[1]).join('\n');
  for (const m of b.matchAll(/<(input|select|textarea)\b([^>]*)>/g)) {
    const attrs = m[2];
    const type = (attrs.match(/\btype="([^"]+)"/) || [])[1] || 'text';
    if (['hidden', 'submit', 'button', 'image', 'reset'].includes(type)) continue;
    const id = (attrs.match(/\bid="([^"]+)"/) || [])[1];
    const ok = /aria-label(ledby)?=/.test(attrs) || /\btitle="/.test(attrs) || (id && labels.has(id)) || wrapped.includes(m[0]);
    if (!ok) find('a11y: unlabelled field', where, m[0].slice(0, 100));
  }
  for (const m of b.matchAll(/<img\b([^>]*)>/g)) if (!/\balt=/.test(m[1])) find('a11y: image without alt', where, m[0].slice(0, 80));
  for (const m of b.matchAll(/<a\b([^>]*)>([\s\S]*?)<\/a>/g)) {
    const words = m[2].replace(/<title>([\s\S]*?)<\/title>/g, '$1').replace(/<[^>]+>/g, '').trim();
    if (!words && !/aria-label=/.test(m[1])) find('a11y: link without words', where, m[0].slice(0, 100));
  }
  for (const m of b.matchAll(/<button\b([^>]*)>([\s\S]*?)<\/button>/g)) {
    if (!m[2].replace(/<[^>]+>/g, '').trim() && !/aria-label=/.test(m[1])) find('a11y: button without words', where, m[0].slice(0, 100));
  }
}

function checkAnswer(r, label, res, sent) {
  const id = `${r.method} ${r.path}`;
  if (res.timeout) find('slow: no answer in 5 s', id, label);
  else if (res.error) find('error: connection', id, `${label}: ${res.body}`);
  else if (res.status >= 500) find('5xx', id, `${label}: ${res.status} ${res.body.slice(0, 160).replace(/\s+/g, ' ')}`);
  if (sent && res.body.includes(MARK) && String(res.headers['content-type'] || '').includes('html')) find('xss: marker echoed unescaped', id, label);
  const loc = res.headers.location;
  if (loc && /^(https?:)?\/\/evil\.example/i.test(loc)) find('open redirect', id, `${label}: ${loc}`);
}

async function reset() {
  await request('POST', '/__test/reset', { host: SITE });
}

let requests = 0;
const t0 = Date.now();
for (const r of routes) {
  const host = hostFor(r);
  if (r.method === 'GET' || r.method === 'ANY') {
    for (const w of who) {
      for (const v of r.path.includes('{') ? VALUES : ['1']) {
        const path = fill(r.path, v);
        const plain = await request('GET', path, { host, cookie: w.cookie });
        requests++;
        checkAnswer(r, `${w.name} ${path.slice(0, 60)}`, plain, v === MARK);
        if (v === '1' || !r.path.includes('{')) checkHtml(`${r.method} ${r.path} (${w.name})`, plain);
      }
      for (const v of [MARK, EVIL, 'x'.repeat(3000), '%ff']) {
        const q = QUERY_KEYS.map((k) => `${k}=${encodeURIComponent(v)}`).join('&');
        const res = await request('GET', `${fill(r.path, '1')}?${q}`, { host, cookie: w.cookie });
        requests++;
        checkAnswer(r, `${w.name} ?…=${v.slice(0, 20)}`, res, true);
      }
    }
  }
  if (r.method === 'POST' || r.method === 'ANY' || r.method === 'PUT' || r.method === 'DELETE') {
    const method = r.method === 'ANY' ? 'POST' : r.method;
    const path = fill(r.path, '1');
    const form = QUERY_KEYS.concat(['handle', 'name', 'title', 'body', 'confirm', 'password', 'email'])
      .map((k) => `${k}=${encodeURIComponent(MARK)}`).join('&');
    for (const w of who) {
      // Cross-site form post: should never be 2xx for a member.
      const cross = await request(method, path, { host, cookie: w.cookie, body: form,
        headers: { 'content-type': 'application/x-www-form-urlencoded', origin: 'https://evil.example', 'sec-fetch-site': 'cross-site' } });
      requests++;
      checkAnswer(r, `${w.name} cross-site`, cross, true);
      // A 2xx that is the same page a GET shows did nothing; anything else is worth a look.
      const same = cross.status >= 200 && cross.status < 300
        ? (await request('GET', path, { host, cookie: w.cookie })).body.replace(/\s+/g, ' ') === cross.body.replace(/\s+/g, ' ')
        : true;
      if (w.cookie && !same && !/^\/(api|jmap|mcp|oidc|token|\.well-known)/.test(r.path)) {
        find('csrf: cross-site form post answered 2xx', `${r.method} ${r.path}`, `${w.name}: ${cross.status} ${cross.body.slice(0, 100).replace(/\s+/g, ' ')}`);
      }
      // Same-site junk.
      const junk = await request(method, path, { host, cookie: w.cookie, body: form,
        headers: { 'content-type': 'application/x-www-form-urlencoded', origin: `http://${host}:${base.port}` } });
      requests++;
      checkAnswer(r, `${w.name} junk form`, junk, true);
      const json = await request(method, path, { host, cookie: w.cookie, body: '{"a":' + '['.repeat(4000),
        headers: { 'content-type': 'application/json', origin: `http://${host}:${base.port}` } });
      requests++;
      checkAnswer(r, `${w.name} deep json`, json, false);
      if (w.cookie) await reset();
    }
    const big = await request(method, path, { host, cookie: 'n3xu5_session=alice', body: 'a='.padEnd(20 * 1024 * 1024, 'x'),
      headers: { 'content-type': 'application/x-www-form-urlencoded', origin: `http://${host}:${base.port}` } });
    requests++;
    if (big.status && ((big.status >= 200 && big.status < 300) || big.status >= 500)) find('oversize: 20 MB post not refused', `${r.method} ${r.path}`, String(big.status));
    await reset();
  }
}

const byKind = {};
for (const f of findings) (byKind[f.kind] ||= []).push(f);
console.log(`${routes.length} routes, ${requests} requests, ${((Date.now() - t0) / 1000).toFixed(0)} s, ${findings.length} findings`);
for (const [kind, list] of Object.entries(byKind).sort()) {
  console.log(`\n## ${kind} (${list.length})`);
  for (const f of list.slice(0, 40)) console.log(`- ${f.route}${f.detail ? `: ${f.detail}` : ''}`);
}
if (OUT) fs.writeFileSync(OUT, JSON.stringify({ routes: routes.length, requests, findings }, null, 1));
