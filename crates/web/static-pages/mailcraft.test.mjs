// The two halves of MailCraft's token hand-off (docs/design/JMAP.md §4), run in a stand-in
// window: `mailcraft-host.js` in MailCraft's frame on the office origin, `mailcraft.mjs` on the
// co-op page. Run with `node crates/web/static-pages/mailcraft.test.mjs` (CI does).
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const dir = new URL('.', import.meta.url);
const HOST = readFileSync(new URL('mailcraft-host.js', dir), 'utf8');
const COOP = readFileSync(new URL('mailcraft.mjs', dir), 'utf8');
const OFFICE = 'https://office.n3xu5.art';

// A window whose listeners we can call, with `parent` and `location` as given.
function win({ origin, hash = '', parent = null, meta = null, elements = {} }) {
  const listeners = [];
  const w = {
    location: { origin, hash },
    addEventListener: (t, f) => { if (t === 'message') listeners.push(f); },
    removeEventListener: (t, f) => { const i = listeners.indexOf(f); if (i >= 0) listeners.splice(i, 1); },
    document: {
      querySelector: (q) => (q === 'meta[name="n3xu5-jmap"]' ? meta : null),
      getElementById: (id) => elements[id] ?? null,
    },
    setTimeout, clearTimeout, Date, Error, Promise, URLSearchParams,
    deliver: async (e) => { for (const f of [...listeners]) await f(e); },
    listening: () => listeners.length,
  };
  w.window = w;
  w.parent = parent ?? w;
  return w;
}

// The host script, framed with an account and a meta, asks its parent and takes the answer.
{
  const sent = [];
  const parent = { postMessage: (data, to) => sent.push({ data, to }) };
  const w = win({ origin: OFFICE, hash: '#account=bob%40n3xu5.art', parent, meta: { content: 'https://n3xu5.art/jmap/session' } });
  vm.runInNewContext(HOST, w);
  const j = w.mailcraftJmap;
  assert.deepEqual(JSON.parse(JSON.stringify(j.accounts)), [{ email: 'bob@n3xu5.art', session: 'https://n3xu5.art/jmap/session', bearer: true, name: 'n3xu5' }]);
  const first = j.secret();
  assert.equal(sent.length, 1);
  assert.equal(sent[0].to, OFFICE, 'asks through the same-origin relay only');
  assert.equal(sent[0].data.type, 'mailcraft:n3xu5-token-request');
  const id = sent[0].data.id;
  // Ignored: another window, another origin, another id, another type.
  await w.deliver({ source: {}, origin: OFFICE, data: { type: 'mailcraft:n3xu5-token', id, token: 'bad' } });
  await w.deliver({ source: parent, origin: 'https://evil.example', data: { type: 'mailcraft:n3xu5-token', id, token: 'bad' } });
  await w.deliver({ source: parent, origin: OFFICE, data: { type: 'mailcraft:n3xu5-token', id: id + 'x', token: 'bad' } });
  await w.deliver({ source: parent, origin: OFFICE, data: { type: 'mailcraft:other', id, token: 'bad' } });
  await w.deliver({ source: parent, origin: OFFICE, data: { type: 'mailcraft:n3xu5-token', id, token: 'tok1' } });
  assert.equal(await first, 'tok1');
  assert.equal(w.listening(), 0, 'stops listening once answered');
  // A refusal rejects with the co-op page's reason.
  const second = j.secret();
  await w.deliver({ source: parent, origin: OFFICE, data: { type: 'mailcraft:n3xu5-token', id: sent[1].data.id, error: 'signed out' } });
  await assert.rejects(second, /signed out/);
}

// Opened on its own, or framed without an account or without the meta: nothing is set.
for (const w of [
  win({ origin: OFFICE, hash: '#account=bob@n3xu5.art', meta: { content: 'x' } }),
  win({ origin: OFFICE, parent: { postMessage() {} }, meta: { content: 'x' } }),
  win({ origin: OFFICE, hash: '#account=bob@n3xu5.art', parent: { postMessage() {} } }),
  win({ origin: OFFICE, hash: '#account=not-an-address', parent: { postMessage() {} }, meta: { content: 'x' } }),
  win({ origin: OFFICE, hash: '#account=bob@n3xu5.art&session=https://evil.example', parent: { postMessage() {} }, meta: { content: 'x' } }),
]) {
  vm.runInNewContext(HOST, w);
  assert.equal(w.mailcraftJmap, undefined);
}

// The co-op page answers only its own relay frame on the office origin, and reuses a token.
{
  const posted = [];
  const relay = { postMessage: (data, to) => posted.push({ data, to }) };
  const frame = { dataset: { office: OFFICE }, contentWindow: relay };
  const note = { textContent: '' };
  let mints = 0;
  const w = win({ origin: 'https://n3xu5.art', elements: { mailcraft: frame, 'mailcraft-note': note } });
  w.fetch = async (url, opts) => {
    assert.equal(url, '/api/jmap/token');
    assert.equal(opts.method, 'POST');
    mints += 1;
    return { ok: true, status: 200, json: async () => ({ token: 'tok' + mints, expires_in: 600 }) };
  };
  vm.runInNewContext(COOP, w);
  const ask = (id, extra = {}) => w.deliver({ source: relay, origin: OFFICE, data: { type: 'mailcraft:n3xu5-token-request', id }, ...extra });
  await ask('a', { origin: 'https://evil.example' });
  await ask('b', { source: {} });
  await w.deliver({ source: relay, origin: OFFICE, data: { type: 'mailcraft:n3xu5-token-request', id: 'x'.repeat(65) } });
  assert.equal(posted.length, 0, 'nobody else gets a token');
  await ask('c');
  await ask('d');
  assert.deepEqual(posted.map((p) => [p.to, p.data.type, p.data.id, p.data.token]), [
    [OFFICE, 'mailcraft:n3xu5-token', 'c', 'tok1'],
    [OFFICE, 'mailcraft:n3xu5-token', 'd', 'tok1'],
  ]);
  assert.equal(mints, 1, 'one token serves requests close together');

  // Signed out: the refusal goes back to MailCraft and is shown on the page.
  const w2 = win({ origin: 'https://n3xu5.art', elements: { mailcraft: frame, 'mailcraft-note': note } });
  w2.fetch = async () => ({ ok: false, status: 401, json: async () => ({ error: 'no session' }) });
  vm.runInNewContext(COOP, w2);
  posted.length = 0;
  await w2.deliver({ source: relay, origin: OFFICE, data: { type: 'mailcraft:n3xu5-token-request', id: 'e' } });
  assert.equal(posted[0].data.token, undefined);
  assert.match(posted[0].data.error, /signed out/);
  assert.match(note.textContent, /signed out/);
}

console.log('mailcraft token hand-off: ok');
